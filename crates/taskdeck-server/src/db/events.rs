//! Task history: an append-only log of what happened to each task, and who did it.

use rusqlite::{Connection, Row, params};
use serde_json::Value;
use taskdeck_core::api::{EventKind, TaskEvent};

use super::rows::{self, col};
use super::{Writer, new_id};
use crate::error::{AppError, AppResult};

fn from_row(row: &Row<'_>) -> AppResult<TaskEvent> {
    let kind: String = col(row, "kind")?;
    Ok(TaskEvent {
        id: col(row, "id")?,
        task_id: col(row, "task_id")?,
        kind: EventKind::parse(&kind)
            .ok_or_else(|| AppError::Corrupt(format!("unknown event kind `{kind}`")))?,
        actor: col(row, "actor")?,
        at: rows::timestamp(row, "at")?,
        data: rows::json(row, "data")?,
    })
}

/// Appends an event to a task's history.
///
/// `data` must be a JSON object; anything else is stored as `{}`.
pub fn record(
    w: &Writer<'_>,
    task_id: &str,
    kind: EventKind,
    actor: &str,
    data: Value,
) -> AppResult<TaskEvent> {
    let data = if data.is_object() {
        data
    } else {
        Value::Object(serde_json::Map::new())
    };
    let event = TaskEvent {
        id: new_id(),
        task_id: task_id.to_owned(),
        kind,
        actor: actor.to_owned(),
        at: w.now().clone(),
        data,
    };
    w.conn().execute(
        "INSERT INTO task_events (id, task_id, kind, actor, at, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            event.id,
            event.task_id,
            event.kind.as_str(),
            event.actor,
            event.at.as_str(),
            event.data.to_string()
        ],
    )?;
    Ok(event)
}

/// A task's history, oldest first.
pub fn for_task(conn: &Connection, task_id: &str) -> AppResult<Vec<TaskEvent>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, task_id, kind, actor, at, data FROM task_events
         WHERE task_id = ?1 ORDER BY at, id",
    )?;
    rows::collect(stmt.query([task_id])?, from_row)
}
