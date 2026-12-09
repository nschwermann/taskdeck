//! Off-site backups: gzipped SQLite snapshots in an S3-compatible bucket.
//!
//! The server backs itself up, so no sidecar process sits next to it costing
//! memory. Every [`BackupConfig::interval`] it checks the database's change
//! counter; if anything changed since the last snapshot it:
//!
//! 1. writes a consistent copy with `VACUUM INTO`,
//! 2. gzips it to a temporary file, hashing as it goes,
//! 3. uploads it as `<prefix><UTC time>-r<revision>.db.gz`,
//! 4. deletes all but the newest [`BackupConfig::keep`] snapshots.
//!
//! Pruning only follows a successful upload, so a quiet database never ages
//! its backups away. The work runs on a blocking thread that exits when done.
//!
//! [`Backups::restore`] reverses the process, checking the database's
//! integrity before it replaces anything. `serve` calls it automatically when
//! the database file is missing, which turns "the volume was lost" into a
//! restart.

pub mod sigv4;
pub mod store;

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use time::macros::format_description;

use crate::db::Db;
use crate::error::AppError;
use crate::hex;
use sigv4::Credentials;
use store::{Store, StoreConfig};

/// Check for changes hourly unless told otherwise.
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(60 * 60);
/// A week of hourly snapshots.
pub const DEFAULT_KEEP: usize = 168;
const MIN_INTERVAL: Duration = Duration::from_secs(60);
const SNAPSHOT_SUFFIX: &str = ".db.gz";

/// Anything a backup or restore can fail with.
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    /// The backup settings are incomplete or invalid.
    #[error("backup configuration: {0}")]
    Config(String),
    /// The request never got a response.
    #[error("object store request failed: {0}")]
    Http(#[from] ureq::Error),
    /// The store answered with an error.
    #[error("object store returned {status}: {message}")]
    Store {
        /// The HTTP status.
        status: u16,
        /// The store's error message.
        message: String,
    },
    /// Reading or writing a local file failed.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// The database failed.
    #[error(transparent)]
    Db(#[from] AppError),
    /// A downloaded snapshot is not a usable Taskdeck database.
    #[error("snapshot {key} is not a usable database: {reason}")]
    BadSnapshot {
        /// The snapshot's key.
        key: String,
        /// What was wrong with it.
        reason: String,
    },
}

impl From<rusqlite::Error> for BackupError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Db(err.into())
    }
}

/// Backup settings, read from `TASKDECK_BACKUP_*` variables.
#[derive(Debug, Clone)]
pub struct BackupConfig {
    /// The bucket and how to reach it.
    pub store: StoreConfig,
    /// Prepended to every key, so one bucket can hold several things.
    pub prefix: String,
    /// How often to check for changes.
    pub interval: Duration,
    /// How many snapshots to keep.
    pub keep: usize,
}

impl BackupConfig {
    /// Reads the settings from the environment. Backups are off (`Ok(None)`)
    /// unless `TASKDECK_BACKUP_BUCKET` is set.
    pub fn from_env() -> Result<Option<Self>, BackupError> {
        Self::from_lookup(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
    }

    /// Reads the settings through `var`, which returns a variable's value.
    pub fn from_lookup(var: impl Fn(&str) -> Option<String>) -> Result<Option<Self>, BackupError> {
        let Some(bucket) = var("TASKDECK_BACKUP_BUCKET") else {
            return Ok(None);
        };
        let required = |name: &str| {
            var(name).ok_or_else(|| BackupError::Config(format!("{name} is required when backups are on")))
        };
        let number = |name: &str, default: u64| match var(name) {
            Some(value) => value
                .parse::<u64>()
                .map_err(|_| BackupError::Config(format!("{name} must be a whole number, got `{value}`"))),
            None => Ok(default),
        };

        let interval = Duration::from_secs(number(
            "TASKDECK_BACKUP_INTERVAL_SECS",
            DEFAULT_INTERVAL.as_secs(),
        )?);
        if interval < MIN_INTERVAL {
            return Err(BackupError::Config(
                "TASKDECK_BACKUP_INTERVAL_SECS must be at least 60".into(),
            ));
        }
        let keep = usize::try_from(number("TASKDECK_BACKUP_KEEP", DEFAULT_KEEP as u64)?)
            .map_err(|_| BackupError::Config("TASKDECK_BACKUP_KEEP is too large".into()))?;
        if keep == 0 {
            return Err(BackupError::Config(
                "TASKDECK_BACKUP_KEEP must be at least 1".into(),
            ));
        }

        Ok(Some(Self {
            store: StoreConfig {
                endpoint: required("TASKDECK_BACKUP_ENDPOINT")?,
                bucket,
                region: var("TASKDECK_BACKUP_REGION").unwrap_or_else(|| "auto".into()),
                credentials: Credentials {
                    access_key_id: required("TASKDECK_BACKUP_ACCESS_KEY_ID")?,
                    secret_access_key: required("TASKDECK_BACKUP_SECRET_ACCESS_KEY")?,
                },
            },
            prefix: var("TASKDECK_BACKUP_PREFIX").unwrap_or_else(|| "taskdeck/".into()),
            interval,
            keep,
        }))
    }
}

/// One snapshot in the bucket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The object key.
    pub key: String,
    /// The database revision (change counter) it captured.
    pub rev: i64,
}

impl Snapshot {
    /// Recognises a snapshot key under `prefix`, such as
    /// `taskdeck/20261208T150000Z-r42.db.gz`.
    fn parse(prefix: &str, key: &str) -> Option<Self> {
        let name = key.strip_prefix(prefix)?.strip_suffix(SNAPSHOT_SUFFIX)?;
        let (stamp, rev) = name.rsplit_once("-r")?;
        let valid_stamp = stamp.len() == 16 && stamp.ends_with('Z') && stamp.as_bytes()[8] == b'T';
        valid_stamp.then_some(())?;
        Some(Self {
            key: key.to_owned(),
            rev: rev.parse().ok()?,
        })
    }
}

/// Takes, lists and restores snapshots of one database.
pub struct Backups {
    store: Store,
    prefix: String,
    keep: usize,
}

impl Backups {
    /// Connects to the bucket described by `config`.
    pub fn new(config: &BackupConfig) -> Result<Self, BackupError> {
        Ok(Self {
            store: Store::new(config.store.clone())?,
            prefix: config.prefix.clone(),
            keep: config.keep,
        })
    }

    /// Every snapshot in the bucket, oldest first.
    pub fn snapshots(&self) -> Result<Vec<Snapshot>, BackupError> {
        // Keys start with a fixed-width UTC timestamp, so the store's
        // lexicographic order is chronological.
        Ok(self
            .store
            .list(&self.prefix)?
            .iter()
            .filter_map(|key| Snapshot::parse(&self.prefix, key))
            .collect())
    }

    /// The newest snapshot, if there is one.
    pub fn latest(&self) -> Result<Option<Snapshot>, BackupError> {
        Ok(self.snapshots()?.pop())
    }

    /// Snapshots `db` (whose file is `db_path`), uploads it, and prunes old
    /// snapshots.
    pub fn take(&self, db: &Db, db_path: &Path) -> Result<Snapshot, BackupError> {
        let raw = TempFile::new(db_path, "backup");
        let gz = TempFile::new(db_path, "backup.gz");
        let rev = db.snapshot_to(&raw.0)?;

        let sha256 = {
            let mut encoder = GzEncoder::new(
                HashingWriter::new(BufWriter::new(File::create(&gz.0)?)),
                Compression::default(),
            );
            io::copy(&mut BufReader::new(File::open(&raw.0)?), &mut encoder)?;
            let mut hashing = encoder.finish()?;
            hashing.flush()?;
            hashing.digest()
        };
        drop(raw);

        let stamp = OffsetDateTime::now_utc()
            .format(format_description!("[year][month][day]T[hour][minute][second]Z"))
            .expect("a UTC timestamp always formats");
        let snapshot = Snapshot {
            key: format!("{}{stamp}-r{rev}{SNAPSHOT_SUFFIX}", self.prefix),
            rev,
        };
        self.store.put_file(&snapshot.key, File::open(&gz.0)?, &sha256)?;
        drop(gz);

        self.prune()?;
        Ok(snapshot)
    }

    /// Deletes all but the newest `keep` snapshots.
    fn prune(&self) -> Result<(), BackupError> {
        let snapshots = self.snapshots()?;
        let excess = snapshots.len().saturating_sub(self.keep);
        for old in &snapshots[..excess] {
            self.store.delete(&old.key)?;
            tracing::info!(key = %old.key, "pruned old backup");
        }
        Ok(())
    }

    /// Downloads `snapshot`, checks it, and moves it into place at `db_path`,
    /// replacing any database there. Nothing is replaced unless the snapshot
    /// is a sound Taskdeck database.
    pub fn restore(&self, snapshot: &Snapshot, db_path: &Path) -> Result<(), BackupError> {
        let incoming = TempFile::new(db_path, "restore");
        {
            let mut decoder = GzDecoder::new(self.store.get(&snapshot.key)?);
            let mut out = BufWriter::new(File::create(&incoming.0)?);
            io::copy(&mut decoder, &mut out)?;
            out.flush()?;
        }
        check_database(&incoming.0).map_err(|reason| BackupError::BadSnapshot {
            key: snapshot.key.clone(),
            reason,
        })?;

        for suffix in ["-wal", "-shm"] {
            remove_if_present(&sibling(db_path, suffix))?;
        }
        fs::rename(&incoming.0, db_path)?;
        Ok(())
    }
}

/// Checks every `interval` for changes and snapshots `db` when there are any.
///
/// Runs until the task is dropped. Failures are logged and retried at the
/// next tick; they never stop the server.
pub async fn run(backups: Arc<Backups>, db: Arc<Db>, db_path: PathBuf, interval: Duration) {
    let latest = {
        let backups = Arc::clone(&backups);
        tokio::task::spawn_blocking(move || backups.latest()).await
    };
    // Starting from the newest snapshot's revision means a restart doesn't
    // upload a copy of what's already there.
    let mut backed_up = match latest {
        Ok(Ok(latest)) => latest.map(|snapshot| snapshot.rev),
        Ok(Err(err)) => {
            tracing::warn!(error = %err, "could not list backups");
            None
        }
        Err(err) => {
            tracing::warn!(error = %err, "backup task failed");
            None
        }
    };
    tracing::info!(every_secs = interval.as_secs(), "backups on");

    loop {
        tokio::time::sleep(interval).await;
        let rev = match db.revision() {
            Ok(rev) => rev,
            Err(err) => {
                tracing::warn!(error = %err, "could not read the database revision");
                continue;
            }
        };
        if backed_up == Some(rev) {
            continue;
        }
        let (backups, db, db_path) = (Arc::clone(&backups), Arc::clone(&db), db_path.clone());
        match tokio::task::spawn_blocking(move || backups.take(&db, &db_path)).await {
            Ok(Ok(snapshot)) => {
                tracing::info!(key = %snapshot.key, "backed up");
                backed_up = Some(snapshot.rev);
            }
            Ok(Err(err)) => tracing::warn!(error = %err, "backup failed"),
            Err(err) => tracing::warn!(error = %err, "backup task failed"),
        }
    }
}

/// Opens `path` and confirms it is an intact Taskdeck database this server
/// can migrate.
fn check_database(path: &Path) -> Result<(), String> {
    let conn = rusqlite::Connection::open(path).map_err(|e| e.to_string())?;
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(|e| e.to_string())?;
    if integrity != "ok" {
        return Err(format!("integrity check failed: {integrity}"));
    }
    let version: usize = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|e| e.to_string())?;
    match version {
        0 => Err("it has no Taskdeck schema".into()),
        v if v > crate::db::SCHEMA_VERSION => Err(format!(
            "its schema (version {v}) is newer than this server's ({})",
            crate::db::SCHEMA_VERSION
        )),
        _ => Ok(()),
    }
}

/// `<db_path><suffix>`, such as `taskdeck.db-wal`.
fn sibling(db_path: &Path, suffix: &str) -> PathBuf {
    let mut name = db_path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// A scratch file next to the database, removed when dropped. Keeping it on
/// the same volume makes the final `rename` atomic.
struct TempFile(PathBuf);

impl TempFile {
    fn new(db_path: &Path, label: &str) -> Self {
        let path = sibling(db_path, &format!(".{label}.tmp"));
        // A crash can leave one behind, and `VACUUM INTO` refuses to overwrite.
        let _ = remove_if_present(&path);
        Self(path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = remove_if_present(&self.0);
    }
}

/// Passes writes through to `inner` while hashing them.
struct HashingWriter<W> {
    inner: W,
    hasher: Sha256,
}

impl<W: Write> HashingWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
        }
    }

    /// The hex SHA-256 of everything written.
    fn digest(self) -> String {
        hex::encode(&self.hasher.finalize())
    }
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buf)?;
        self.hasher.update(&buf[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup<'a>(vars: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<String> + 'a {
        |name| {
            vars.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    const FULL: &[(&str, &str)] = &[
        ("TASKDECK_BACKUP_BUCKET", "b"),
        ("TASKDECK_BACKUP_ENDPOINT", "https://example.com"),
        ("TASKDECK_BACKUP_ACCESS_KEY_ID", "id"),
        ("TASKDECK_BACKUP_SECRET_ACCESS_KEY", "secret"),
    ];

    #[test]
    fn backups_are_off_without_a_bucket() {
        assert!(BackupConfig::from_lookup(lookup(&[])).unwrap().is_none());
    }

    #[test]
    fn a_bucket_needs_the_rest_of_the_settings() {
        let partial = &FULL[..2];
        let err = BackupConfig::from_lookup(lookup(partial)).unwrap_err();
        assert!(err.to_string().contains("TASKDECK_BACKUP_ACCESS_KEY_ID"), "{err}");
    }

    #[test]
    fn defaults_fill_the_optional_settings() {
        let config = BackupConfig::from_lookup(lookup(FULL)).unwrap().unwrap();
        assert_eq!(config.store.region, "auto");
        assert_eq!(config.prefix, "taskdeck/");
        assert_eq!(config.interval, DEFAULT_INTERVAL);
        assert_eq!(config.keep, DEFAULT_KEEP);
    }

    #[test]
    fn rejects_silly_numbers() {
        let mut vars = FULL.to_vec();
        vars.push(("TASKDECK_BACKUP_INTERVAL_SECS", "5"));
        assert!(BackupConfig::from_lookup(lookup(&vars)).is_err());
        vars.pop();
        vars.push(("TASKDECK_BACKUP_KEEP", "0"));
        assert!(BackupConfig::from_lookup(lookup(&vars)).is_err());
    }

    #[test]
    fn parses_snapshot_keys() {
        assert_eq!(
            Snapshot::parse("p/", "p/20261208T150000Z-r42.db.gz"),
            Some(Snapshot {
                key: "p/20261208T150000Z-r42.db.gz".into(),
                rev: 42
            })
        );
        assert_eq!(Snapshot::parse("p/", "q/20261208T150000Z-r42.db.gz"), None);
        assert_eq!(Snapshot::parse("p/", "p/notes.txt"), None);
        assert_eq!(Snapshot::parse("p/", "p/2026-r1.db.gz"), None);
    }
}
