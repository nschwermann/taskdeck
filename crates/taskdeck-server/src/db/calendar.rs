//! The connected Google Calendar account: one row at most.
//!
//! Nothing here bumps the change counter. The account isn't synced to
//! devices, and the bookkeeping on blocks (which Google event each one is)
//! isn't part of a block as clients see it.

use rusqlite::{Connection, params};
use taskdeck_core::Timestamp;
use taskdeck_core::api::CalendarStatus;

use super::Writer;
use super::rows::{self, col};
use crate::error::AppResult;

/// The connected account.
#[derive(Clone, PartialEq, Eq)]
pub struct Account {
    /// The Google account's email address.
    pub email: String,
    /// Google's long-lived token. Useless without the client secret.
    pub refresh_token: String,
    /// The "Taskdeck" calendar blocks are written to.
    pub taskdeck_calendar_id: String,
    /// The calendars whose events are read.
    pub read_calendar_ids: Vec<String>,
    /// When the account was connected.
    pub connected_at: Timestamp,
    /// When blocks were last written to Google.
    pub last_sync_at: Option<Timestamp>,
    /// What went wrong last, if anything.
    pub last_error: Option<String>,
}

// By hand, so the refresh token never reaches a log.
impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account")
            .field("email", &self.email)
            .field("refresh_token", &"<redacted>")
            .field("taskdeck_calendar_id", &self.taskdeck_calendar_id)
            .field("read_calendar_ids", &self.read_calendar_ids)
            .field("last_sync_at", &self.last_sync_at)
            .field("last_error", &self.last_error)
            .finish_non_exhaustive()
    }
}

/// The last error that means Google no longer accepts the connection.
pub const RECONNECT_NEEDED: &str = "reconnect needed";

impl Account {
    /// Whether the person has to connect again before anything works.
    pub fn needs_reconnect(&self) -> bool {
        self.last_error.as_deref() == Some(RECONNECT_NEEDED)
    }
}

/// The connected account, if any.
pub fn get(conn: &Connection) -> AppResult<Option<Account>> {
    let mut stmt = conn.prepare_cached(
        "SELECT email, refresh_token, taskdeck_calendar_id, read_calendar_ids, connected_at,
                last_sync_at, last_error
         FROM google_calendar WHERE id = 1",
    )?;
    rows::first(stmt.query([])?, |row| {
        Ok(Account {
            email: col(row, "email")?,
            refresh_token: col(row, "refresh_token")?,
            taskdeck_calendar_id: col(row, "taskdeck_calendar_id")?,
            read_calendar_ids: rows::json(row, "read_calendar_ids")?,
            connected_at: rows::timestamp(row, "connected_at")?,
            last_sync_at: rows::opt_timestamp(row, "last_sync_at")?,
            last_error: col(row, "last_error")?,
        })
    })
}

/// What `GET /v1/calendar` reports.
pub fn status(conn: &Connection) -> AppResult<CalendarStatus> {
    Ok(match get(conn)? {
        Some(account) => CalendarStatus {
            connected: true,
            email: Some(account.email),
            taskdeck_calendar_id: Some(account.taskdeck_calendar_id),
            read_calendar_ids: account.read_calendar_ids,
            last_sync_at: account.last_sync_at,
            last_error: account.last_error,
        },
        None => CalendarStatus {
            connected: false,
            email: None,
            taskdeck_calendar_id: None,
            read_calendar_ids: Vec::new(),
            last_sync_at: None,
            last_error: None,
        },
    })
}

/// Stores a newly connected account, replacing any before it. Blocks are
/// written afresh when the Taskdeck calendar is a different one.
pub fn connect(
    w: &mut Writer<'_>,
    email: &str,
    refresh_token: &str,
    taskdeck_calendar_id: &str,
    read_calendar_ids: &[String],
) -> AppResult<()> {
    let previous = get(w.conn())?;
    if previous.is_none_or(|p| p.taskdeck_calendar_id != taskdeck_calendar_id) {
        forget_events(w)?;
    }
    w.conn().execute(
        "INSERT OR REPLACE INTO google_calendar
             (id, email, refresh_token, taskdeck_calendar_id, read_calendar_ids, connected_at)
         VALUES (1, ?1, ?2, ?3, ?4, ?5)",
        params![
            email,
            refresh_token,
            taskdeck_calendar_id,
            serde_json::to_string(read_calendar_ids).expect("strings always serialize"),
            w.now().as_str(),
        ],
    )?;
    Ok(())
}

/// Picks which calendars' events are read. Does nothing when not connected.
pub fn set_read(w: &mut Writer<'_>, calendar_ids: &[String]) -> AppResult<()> {
    w.conn().execute(
        "UPDATE google_calendar SET read_calendar_ids = ?1 WHERE id = 1",
        [serde_json::to_string(calendar_ids).expect("strings always serialize")],
    )?;
    Ok(())
}

/// Records how a sync went: `Ok` stamps `last_sync_at` and clears the
/// error, `Err` keeps the message.
pub fn record_sync(w: &mut Writer<'_>, outcome: Result<(), &str>) -> AppResult<()> {
    match outcome {
        Ok(()) => w.conn().execute(
            "UPDATE google_calendar SET last_sync_at = ?1, last_error = NULL WHERE id = 1",
            [w.now().as_str()],
        )?,
        Err(message) => w.conn().execute(
            "UPDATE google_calendar SET last_error = ?1 WHERE id = 1",
            [message],
        )?,
    };
    Ok(())
}

/// Forgets the account, and which event each block was written as.
pub fn disconnect(w: &mut Writer<'_>) -> AppResult<()> {
    w.conn().execute("DELETE FROM google_calendar", [])?;
    forget_events(w)
}

fn forget_events(w: &mut Writer<'_>) -> AppResult<()> {
    w.conn().execute(
        "UPDATE blocks SET gcal_event_id = NULL, gcal_hash = NULL
         WHERE gcal_event_id IS NOT NULL OR gcal_hash IS NOT NULL",
        [],
    )?;
    Ok(())
}

/// Records the Google event `block_id` is written as, and a hash of what was
/// written; `None` for both after the event was deleted.
pub fn set_block_event(
    w: &mut Writer<'_>,
    block_id: &str,
    event_id: Option<&str>,
    hash: Option<&str>,
) -> AppResult<()> {
    w.conn().execute(
        "UPDATE blocks SET gcal_event_id = ?2, gcal_hash = ?3 WHERE id = ?1",
        params![block_id, event_id, hash],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn connecting_replacing_and_disconnecting() {
        let db = Db::open_in_memory().unwrap();
        assert!(!db.read(status).unwrap().connected);
        let before = db.revision().unwrap();
        db.write(|w| connect(w, "me@example.com", "rt", "cal", &["primary".to_owned()]))
            .unwrap();
        let account = db.read(get).unwrap().unwrap();
        assert_eq!(account.read_calendar_ids, ["primary"]);
        assert!(!format!("{account:?}").contains("rt\""), "the token is redacted");

        db.write(|w| record_sync(w, Err(RECONNECT_NEEDED))).unwrap();
        assert!(db.read(get).unwrap().unwrap().needs_reconnect());
        db.write(|w| record_sync(w, Ok(()))).unwrap();
        let account = db.read(get).unwrap().unwrap();
        assert!(account.last_error.is_none() && account.last_sync_at.is_some());

        db.write(|w| set_read(w, &["a".to_owned(), "b".to_owned()]))
            .unwrap();
        assert_eq!(db.read(status).unwrap().read_calendar_ids, ["a", "b"]);
        db.write(disconnect).unwrap();
        assert!(db.read(get).unwrap().is_none());
        assert_eq!(db.revision().unwrap(), before, "no change reaches devices");
    }
}
