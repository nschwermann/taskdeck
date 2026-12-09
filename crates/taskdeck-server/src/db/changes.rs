//! The sync feed: everything written since a client's cursor.

use rusqlite::Connection;
use taskdeck_core::api::Changes;

use super::{blocks, categories, lists, projects, tasks};
use crate::error::AppResult;

/// Every row written after `since`, plus the cursor to ask from next time.
///
/// The caller holds the database lock for the whole read, and writers bump
/// the counter inside their transaction, so the cursor and the rows always
/// agree: nothing at or below the cursor can be missed.
pub fn since(conn: &Connection, since: i64) -> AppResult<Changes> {
    let cursor: i64 = conn.query_row("SELECT value FROM change_counter WHERE id = 1", [], |row| {
        row.get(0)
    })?;
    Ok(Changes {
        cursor,
        lists: lists::changed_since(conn, since)?,
        tasks: tasks::changed_since(conn, since)?,
        projects: projects::changed_since(conn, since)?,
        categories: categories::changed_since(conn, since)?,
        blocks: blocks::changed_since(conn, since)?,
    })
}
