//! Storage: one SQLite database behind one connection.
//!
//! Taskdeck serves a single person, so one connection guarded by a mutex is
//! plenty. It also keeps memory flat: no pool, no extra threads, and a small,
//! fixed page cache (see [`Db::configure`]).
//!
//! All access goes through two doors:
//! * [`Db::read`] runs a closure against the connection.
//! * [`Db::write`] runs a closure inside an `IMMEDIATE` transaction through a
//!   [`Writer`], which stamps every row it touches with the same `rev` and
//!   timestamp, then commits. If the closure fails, nothing is written.
//!
//! The per-resource modules (`lists`, `tasks`, …) are plain functions over a
//! `&Connection` or a `&Writer`, so they compose inside one transaction.

pub mod blocks;
pub mod calendar;
pub mod categories;
pub mod changes;
pub mod events;
pub mod lists;
pub mod oauth;
pub mod projects;
mod rows;
pub mod tasks;
pub mod templates;
pub mod tokens;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use rusqlite::{Connection, Transaction, TransactionBehavior};
use taskdeck_core::Timestamp;

use crate::error::AppResult;

/// Schema migrations, applied in order. A database's `user_version` records
/// how many have run.
const MIGRATIONS: &[&str] = &[
    include_str!("../../migrations/0001_init.sql"),
    include_str!("../../migrations/0002_oauth.sql"),
    include_str!("../../migrations/0003_recurrence_blocks.sql"),
    include_str!("../../migrations/0004_remind_before.sql"),
    include_str!("../../migrations/0005_google_calendar.sql"),
    include_str!("../../migrations/0006_templates_routines.sql"),
];

/// The schema version this build migrates databases to.
pub const SCHEMA_VERSION: usize = MIGRATIONS.len();

/// The name new databases give their first list.
pub const DEFAULT_LIST_NAME: &str = "Inbox";

/// The Taskdeck database.
pub struct Db {
    conn: Mutex<Connection>,
    /// The person's time zone: what "today" means for repeating tasks, and
    /// the zone a moved reminder keeps its clock time in.
    zone: TimeZone,
    /// Told after every committed write that changed something (bumped the
    /// change counter); see [`Db::on_change`].
    changed: OnceLock<Arc<tokio::sync::Notify>>,
}

impl Db {
    /// Opens (creating if needed) the database file at `path` and migrates it.
    pub fn open(path: &Path) -> AppResult<Self> {
        Self::init(Connection::open(path)?)
    }

    /// Opens a fresh in-memory database, for tests.
    pub fn open_in_memory() -> AppResult<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> AppResult<Self> {
        Self::configure(&conn)?;
        Self::migrate(&mut conn)?;
        let db = Self {
            conn: Mutex::new(conn),
            zone: TimeZone::UTC,
            changed: OnceLock::new(),
        };
        db.ensure_a_list()?;
        Ok(db)
    }

    /// Wakes `notify` after every committed write that changed data, from
    /// any caller: the API, MCP tools or the curator. Set once; later calls
    /// are ignored.
    pub fn on_change(&self, notify: Arc<tokio::sync::Notify>) {
        let _ = self.changed.set(notify);
    }

    /// Uses `zone` (rather than UTC) for "today" and for moving reminders.
    #[must_use]
    pub fn with_time_zone(self, zone: TimeZone) -> Self {
        Self { zone, ..self }
    }

    /// The person's time zone.
    pub fn time_zone(&self) -> &TimeZone {
        &self.zone
    }

    /// Today's date in the person's time zone.
    pub fn today(&self) -> Date {
        jiff::Timestamp::now().to_zoned(self.zone.clone()).date()
    }

    /// Sets the connection up for a small, single-writer server.
    fn configure(conn: &Connection) -> AppResult<()> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             -- A 1 MiB page cache. The whole working set of one person's tasks
             -- fits comfortably, and it caps the server's memory.
             PRAGMA cache_size = -1024;
             PRAGMA temp_store = FILE;
             PRAGMA mmap_size = 0;",
        )?;
        Ok(())
    }

    fn migrate(conn: &mut Connection) -> AppResult<()> {
        let applied: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let applied = usize::try_from(applied).unwrap_or(usize::MAX);
        for (version, sql) in (1u32..).zip(MIGRATIONS).skip(applied) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", version)?;
            tx.commit()?;
            tracing::info!(version, "applied migration");
        }
        Ok(())
    }

    /// Makes sure at least one list exists, so a new task always has a home.
    fn ensure_a_list(&self) -> AppResult<()> {
        let has_list = self.read(lists::any_live)?;
        if !has_list {
            self.write(|w| lists::create(w, DEFAULT_LIST_NAME).map(drop))?;
        }
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        // A panic mid-request leaves no half-written state: an open transaction
        // rolls back when it is dropped. So a poisoned lock is safe to reuse.
        self.conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Runs `f` against the connection, outside any transaction.
    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> AppResult<T>) -> AppResult<T> {
        f(&self.lock())
    }

    /// Runs `f` inside a write transaction and commits if it succeeds.
    pub fn write<T>(&self, f: impl FnOnce(&mut Writer<'_>) -> AppResult<T>) -> AppResult<T> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut writer = Writer {
            tx,
            rev: None,
            now: Timestamp::now(),
            zone: &self.zone,
        };
        let value = f(&mut writer)?;
        let changed = writer.rev.is_some();
        writer.tx.commit()?;
        if changed && let Some(notify) = self.changed.get() {
            notify.notify_one();
        }
        Ok(value)
    }

    /// The change counter: bumped once by every committed write.
    pub fn revision(&self) -> AppResult<i64> {
        self.read(|conn| Ok(conn.query_row("SELECT value FROM change_counter", [], |row| row.get(0))?))
    }

    /// Writes a consistent copy of the database to `path` (`VACUUM INTO`) and
    /// returns the revision it captured. `path` must not exist.
    ///
    /// This holds the connection for the whole copy, so requests wait for it.
    /// For one person's tasks (a few MB at most) that's milliseconds; a much
    /// larger database would want a second, read-only connection here.
    pub fn snapshot_to(&self, path: &Path) -> AppResult<i64> {
        let conn = self.lock();
        let rev = conn.query_row("SELECT value FROM change_counter", [], |row| row.get(0))?;
        conn.execute("VACUUM INTO ?1", [path.to_string_lossy().as_ref()])?;
        Ok(rev)
    }
}

/// A write transaction in progress.
///
/// Every row written through one `Writer` gets the same `rev` and the same
/// `updated_at`, so a client never sees half of a change.
pub struct Writer<'conn> {
    tx: Transaction<'conn>,
    rev: Option<i64>,
    now: Timestamp,
    zone: &'conn TimeZone,
}

impl Writer<'_> {
    /// The connection, for queries inside this transaction.
    pub fn conn(&self) -> &Connection {
        &self.tx
    }

    /// The `rev` to stamp on written rows. The global counter is bumped the
    /// first time this is called, so a transaction that ends up writing
    /// nothing leaves it alone.
    pub fn rev(&mut self) -> AppResult<i64> {
        if let Some(rev) = self.rev {
            return Ok(rev);
        }
        let rev = self.tx.query_row(
            "UPDATE change_counter SET value = value + 1 WHERE id = 1 RETURNING value",
            [],
            |row| row.get(0),
        )?;
        self.rev = Some(rev);
        Ok(rev)
    }

    /// The transaction's timestamp, used for `created_at`, `updated_at` and so on.
    pub fn now(&self) -> &Timestamp {
        &self.now
    }

    /// The person's time zone.
    pub fn zone(&self) -> &TimeZone {
        self.zone
    }

    /// The transaction's date in the person's time zone.
    pub fn today(&self) -> Date {
        self.now.instant().to_zoned(self.zone.clone()).date()
    }
}

/// A new, time-ordered id (UUIDv7).
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}
