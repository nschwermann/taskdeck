//! Backup and restore against a fake S3 bucket served on localhost.
//!
//! The fake stores objects in memory and checks each upload's
//! `x-amz-content-sha256`, so these tests cover the whole round trip: snapshot,
//! gzip, upload, list, prune, download, verify, swap in.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use sha2::{Digest, Sha256};
use taskdeck_server::backup::sigv4::Credentials;
use taskdeck_server::backup::store::StoreConfig;
use taskdeck_server::backup::{BackupConfig, BackupError, Backups, DEFAULT_INTERVAL};
use taskdeck_server::db::{Db, lists};

type Objects = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// Starts the fake bucket on a free port and returns its endpoint.
fn fake_bucket(objects: Objects) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new()
        .route("/{bucket}", get(list))
        .route("/{bucket}/{*key}", get(fetch).put(store).delete(remove))
        .with_state(objects);
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .build()
            .unwrap();
        runtime.block_on(async {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            axum::serve(listener, app).await.unwrap();
        });
    });
    endpoint
}

async fn list(State(objects): State<Objects>, Query(query): Query<BTreeMap<String, String>>) -> String {
    let prefix = query.get("prefix").cloned().unwrap_or_default();
    let keys: String = objects
        .lock()
        .unwrap()
        .keys()
        .filter(|key| key.starts_with(&prefix))
        .fold(String::new(), |out, key| {
            out + "<Contents><Key>" + key + "</Key></Contents>"
        });
    format!("<ListBucketResult><IsTruncated>false</IsTruncated>{keys}</ListBucketResult>")
}

async fn fetch(
    State(objects): State<Objects>,
    UrlPath((_, key)): UrlPath<(String, String)>,
) -> Result<Vec<u8>, StatusCode> {
    objects
        .lock()
        .unwrap()
        .get(&key)
        .cloned()
        .ok_or(StatusCode::NOT_FOUND)
}

async fn store(
    State(objects): State<Objects>,
    UrlPath((_, key)): UrlPath<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let claimed = headers["x-amz-content-sha256"].to_str().unwrap();
    let actual = Sha256::digest(&body)
        .iter()
        .fold(String::new(), |out, byte| out + &format!("{byte:02x}"));
    if claimed != actual || !headers.contains_key("authorization") {
        return StatusCode::BAD_REQUEST;
    }
    objects.lock().unwrap().insert(key, body.to_vec());
    StatusCode::OK
}

async fn remove(State(objects): State<Objects>, UrlPath((_, key)): UrlPath<(String, String)>) -> StatusCode {
    objects.lock().unwrap().remove(&key);
    StatusCode::NO_CONTENT
}

/// A scratch directory, removed afterwards.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("taskdeck-backup-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn backups(endpoint: String, keep: usize) -> Backups {
    Backups::new(&BackupConfig {
        store: StoreConfig {
            endpoint,
            bucket: "bucket".into(),
            region: "auto".into(),
            credentials: Credentials {
                access_key_id: "id".into(),
                secret_access_key: "secret".into(),
            },
        },
        prefix: "taskdeck/".into(),
        interval: DEFAULT_INTERVAL,
        keep,
    })
    .unwrap()
}

fn list_names(path: &Path) -> Vec<String> {
    let db = Db::open(path).unwrap();
    db.read(lists::all)
        .unwrap()
        .into_iter()
        .map(|list| list.name)
        .collect()
}

#[test]
fn snapshots_round_trip_and_old_ones_are_pruned() {
    let objects = Objects::default();
    let backups = backups(fake_bucket(Arc::clone(&objects)), 2);
    let dir = TempDir::new();
    let db_path = dir.0.join("taskdeck.db");
    let db = Db::open(&db_path).unwrap();

    let first = backups.take(&db, &db_path).unwrap();
    db.write(|w| lists::create(w, "Errands").map(drop)).unwrap();
    // Snapshot keys have one-second resolution.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let second = backups.take(&db, &db_path).unwrap();
    db.write(|w| lists::create(w, "Work").map(drop)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let third = backups.take(&db, &db_path).unwrap();
    assert!(first.rev < second.rev && second.rev < third.rev);

    // keep = 2: the oldest is gone.
    let keys: Vec<String> = backups.snapshots().unwrap().into_iter().map(|s| s.key).collect();
    assert_eq!(keys, [second.key.clone(), third.key.clone()]);
    assert_eq!(objects.lock().unwrap().len(), 2);

    // No scratch files are left next to the database.
    let leftovers: Vec<_> = std::fs::read_dir(&dir.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.contains(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");

    // Restoring the middle snapshot brings back exactly its lists.
    let restored = dir.0.join("restored.db");
    backups.restore(&second, &restored).unwrap();
    assert_eq!(list_names(&restored), ["Inbox", "Errands"]);

    // Restoring over an existing database replaces it.
    backups
        .restore(&backups.latest().unwrap().unwrap(), &restored)
        .unwrap();
    assert_eq!(list_names(&restored), ["Inbox", "Errands", "Work"]);
}

#[test]
fn a_corrupt_snapshot_is_refused_and_nothing_is_replaced() {
    let objects = Objects::default();
    let backups = backups(fake_bucket(Arc::clone(&objects)), 10);
    let dir = TempDir::new();
    let db_path = dir.0.join("taskdeck.db");
    drop(Db::open(&db_path).unwrap());

    // Valid gzip, but not a database.
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut gz, b"definitely not sqlite").unwrap();
    let key = "taskdeck/20261208T000000Z-r9.db.gz";
    objects.lock().unwrap().insert(key.into(), gz.finish().unwrap());

    let snapshot = backups.latest().unwrap().unwrap();
    assert_eq!(snapshot.key, key);
    let err = backups.restore(&snapshot, &db_path).unwrap_err();
    assert!(matches!(err, BackupError::BadSnapshot { .. }), "{err}");
    assert_eq!(list_names(&db_path), ["Inbox"]);
}
