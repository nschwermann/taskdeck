//! Task lists.

use rusqlite::{Connection, OptionalExtension, Row, params};
use taskdeck_core::api::{List, ListPatch};
use taskdeck_core::{ordering, text};

use super::rows::{self, col};
use super::{Writer, new_id};
use crate::error::{AppError, AppResult};

const COLUMNS: &str = "id, name, position, created_at, updated_at, deleted_at, rev";

fn from_row(row: &Row<'_>) -> AppResult<List> {
    Ok(List {
        id: col(row, "id")?,
        name: col(row, "name")?,
        position: col(row, "position")?,
        created_at: rows::timestamp(row, "created_at")?,
        updated_at: rows::timestamp(row, "updated_at")?,
        deleted_at: rows::opt_timestamp(row, "deleted_at")?,
        rev: col(row, "rev")?,
    })
}

/// Whether any list exists that hasn't been deleted.
pub fn any_live(conn: &Connection) -> AppResult<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM lists WHERE deleted_at IS NULL)",
        [],
        |row| row.get(0),
    )?)
}

/// All live lists, in order.
pub fn all(conn: &Connection) -> AppResult<Vec<List>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM lists WHERE deleted_at IS NULL ORDER BY position, id"
    ))?;
    rows::collect(stmt.query([])?, from_row)
}

/// The live list `id`.
pub fn get(conn: &Connection, id: &str) -> AppResult<List> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM lists WHERE id = ?1 AND deleted_at IS NULL"
    ))?;
    rows::first(stmt.query([id])?, from_row)?.ok_or(AppError::NotFound("list"))
}

/// The first live list, where tasks go when no list is named.
pub fn first(conn: &Connection) -> AppResult<List> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM lists WHERE deleted_at IS NULL ORDER BY position, id LIMIT 1"
    ))?;
    rows::first(stmt.query([])?, from_row)?.ok_or(AppError::NotFound("list"))
}

/// Every list written after `rev`, deleted ones included.
pub fn changed_since(conn: &Connection, rev: i64) -> AppResult<Vec<List>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM lists WHERE rev > ?1 ORDER BY rev"
    ))?;
    rows::collect(stmt.query([rev])?, from_row)
}

/// Creates a list at the end.
pub fn create(w: &mut Writer<'_>, name: &str) -> AppResult<List> {
    let name = text::title("name", name)?;
    let last: Option<i64> = w
        .conn()
        .query_row(
            "SELECT MAX(position) FROM lists WHERE deleted_at IS NULL",
            [],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    // `between(last, None)` only fails at i64::MAX, which spaced inserts never reach.
    let position = ordering::between(last, None).unwrap_or(i64::MAX);
    let id = new_id();
    let rev = w.rev()?;
    w.conn().execute(
        "INSERT INTO lists (id, name, position, created_at, updated_at, rev)
         VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
        params![id, name, position, w.now().as_str(), rev],
    )?;
    get(w.conn(), &id)
}

/// Applies a partial update.
pub fn update(w: &mut Writer<'_>, id: &str, patch: ListPatch) -> AppResult<List> {
    let mut list = get(w.conn(), id)?;
    let Some(name) = patch.name else {
        return Ok(list);
    };
    let name = text::title("name", &name)?;
    if name == list.name {
        return Ok(list);
    }
    let rev = w.rev()?;
    w.conn().execute(
        "UPDATE lists SET name = ?2, updated_at = ?3, rev = ?4 WHERE id = ?1",
        params![id, name, w.now().as_str(), rev],
    )?;
    list.name = name;
    list.updated_at = w.now().clone();
    list.rev = rev;
    Ok(list)
}

/// Deletes a list and every task in it. The last list can't be deleted.
pub fn delete(w: &mut Writer<'_>, id: &str) -> AppResult<()> {
    get(w.conn(), id)?;
    let live: i64 = w
        .conn()
        .query_row("SELECT COUNT(*) FROM lists WHERE deleted_at IS NULL", [], |row| {
            row.get(0)
        })?;
    if live <= 1 {
        return Err(AppError::Conflict("the last list can't be deleted".to_owned()));
    }
    let rev = w.rev()?;
    let now = w.now().as_str().to_owned();
    w.conn().execute(
        "UPDATE tasks SET deleted_at = ?2, updated_at = ?2, rev = ?3
         WHERE list_id = ?1 AND deleted_at IS NULL",
        params![id, now, rev],
    )?;
    w.conn().execute(
        "UPDATE lists SET deleted_at = ?2, updated_at = ?2, rev = ?3 WHERE id = ?1",
        params![id, now, rev],
    )?;
    Ok(())
}
