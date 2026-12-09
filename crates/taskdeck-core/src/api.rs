//! The JSON types of the Taskdeck HTTP API, version 1.
//!
//! The server serves these, the CLI sends and receives them, and the checked-in
//! OpenAPI document (`api/openapi.yaml`) is generated from them, so every
//! client sees the same contract. Field names are `snake_case` on the wire.
//!
//! Naming: `Task` is what the server returns, `NewTask` is the body that creates
//! one, and `TaskPatch` is the body of a partial update. In a patch an absent
//! field is left alone, and `null` clears a nullable field.

use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::patch::double_option;
use crate::{Color, DueDate, DueTime, Slug, Timestamp};

// ---------------------------------------------------------------------------
// Lists

/// A named list of tasks, such as "Inbox" or "Groceries".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct List {
    /// The list's id (a UUIDv7).
    pub id: String,
    /// The list's name.
    pub name: String,
    /// Sort key among lists; lower comes first. Assigned by the server.
    pub position: i64,
    /// When the list was created.
    pub created_at: Timestamp,
    /// When the list last changed.
    pub updated_at: Timestamp,
    /// When the list was deleted. Only `GET /v1/changes` returns deleted rows.
    #[schema(value_type = Option<String>, format = DateTime)]
    pub deleted_at: Option<Timestamp>,
    /// The change counter value of the list's last write (see `GET /v1/changes`).
    pub rev: i64,
}

/// The body that creates a list. New lists go at the end.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewList {
    /// The list's name.
    pub name: String,
}

/// A partial update to a list.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct ListPatch {
    /// A new name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

// ---------------------------------------------------------------------------
// Tasks

/// Whether a task is still to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    /// Still to do.
    Open,
    /// Completed.
    Done,
}

impl TaskStatus {
    /// The status's wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Done => "done",
        }
    }
}

/// A task. Subtasks are tasks with a `parent_id`, nested one level deep.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Task {
    /// The task's id (a UUIDv7).
    pub id: String,
    /// The list the task belongs to.
    pub list_id: String,
    /// The parent task, if this is a subtask.
    pub parent_id: Option<String>,
    /// A short title.
    pub title: String,
    /// Free-form notes, possibly empty.
    pub notes: String,
    /// Whether the task is open or done.
    pub status: TaskStatus,
    /// The day the task is due.
    #[schema(value_type = Option<String>, format = Date)]
    pub due_date: Option<DueDate>,
    /// The local time of day it is due. Only set together with `due_date`.
    #[schema(value_type = Option<String>, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    pub due_time: Option<DueTime>,
    /// When to remind the person, as an instant.
    #[schema(value_type = Option<String>, format = DateTime)]
    pub remind_at: Option<Timestamp>,
    /// 0 (none) to 3 (high).
    pub priority: u8,
    /// The task's category.
    pub category_id: Option<String>,
    /// The task's project.
    pub project_id: Option<String>,
    /// Free tags, as slugs.
    pub tags: Vec<Slug>,
    /// Sort key among the task's siblings; lower comes first. Assigned by the server.
    pub position: i64,
    /// When the task was completed, while it is done.
    #[schema(value_type = Option<String>, format = DateTime)]
    pub completed_at: Option<Timestamp>,
    /// The name of the token that created the task, such as `mac` or `claude`.
    pub created_by: String,
    /// An id from the system the task was imported from, if any.
    pub external_id: Option<String>,
    /// When the task was created.
    pub created_at: Timestamp,
    /// When the task last changed.
    pub updated_at: Timestamp,
    /// When the task was deleted. Only `GET /v1/changes` returns deleted rows.
    #[schema(value_type = Option<String>, format = DateTime)]
    pub deleted_at: Option<Timestamp>,
    /// The change counter value of the task's last write.
    pub rev: i64,
}

/// The body that creates a task.
///
/// A top-level task goes to the top of its list; a subtask goes to the end of
/// its parent's subtasks. Use `POST /v1/tasks/{id}/move` to place it elsewhere.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct NewTask {
    /// The list to add to. Defaults to the parent's list, or else the first list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_id: Option<String>,
    /// Makes the task a subtask of this top-level task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    /// A short title.
    pub title: String,
    /// Free-form notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// The day the task is due.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, format = Date)]
    pub due_date: Option<DueDate>,
    /// The local time of day it is due. Requires `due_date`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    pub due_time: Option<DueTime>,
    /// When to remind the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub remind_at: Option<Timestamp>,
    /// 0 (none, the default) to 3 (high).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(minimum = 0, maximum = 3)]
    pub priority: Option<u8>,
    /// The task's category.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_id: Option<String>,
    /// The task's project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    /// Free tags. Duplicates are dropped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<Slug>>,
    /// An id from the system the task is imported from. Must be unique.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_id: Option<String>,
}

/// A partial update to a task. Absent fields are left alone, and `null` clears
/// a nullable field. Status and placement have their own endpoints.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct TaskPatch {
    /// A new title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// New notes; an empty string clears them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// A new due date, or `null` to clear it (which also clears `due_time`).
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>, format = Date)]
    pub due_date: Option<Option<DueDate>>,
    /// A new due time, or `null` to clear it.
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    pub due_time: Option<Option<DueTime>>,
    /// A new reminder, or `null` to clear it.
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub remind_at: Option<Option<Timestamp>>,
    /// A new priority, 0 to 3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(minimum = 0, maximum = 3)]
    pub priority: Option<u8>,
    /// A new category, or `null` to clear it.
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>)]
    pub category_id: Option<Option<String>>,
    /// A new project, or `null` to clear it.
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>)]
    pub project_id: Option<Option<String>>,
    /// The complete new set of tags (replaces the old set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<Slug>>,
}

/// Where to move a task.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct MoveTask {
    /// The destination list. Defaults to the task's current list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_id: Option<String>,
    /// The destination parent, making the task a subtask. Absent or `null`
    /// makes it a top-level task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    /// The sibling to place the task directly after. Absent or `null` places
    /// it first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// Filters for `GET /v1/tasks`. All filters combine with AND.
#[derive(Debug, Clone, Default, Serialize, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TaskQuery {
    /// Only tasks in this list.
    pub list_id: Option<String>,
    /// `open` (the default), `done` or `all`.
    pub status: Option<StatusFilter>,
    /// Only tasks in this project.
    pub project_id: Option<String>,
    /// Only tasks in this category.
    pub category_id: Option<String>,
    /// Only tasks carrying this tag.
    pub tag: Option<String>,
    /// Only tasks due on or before this date (overdue and today, say).
    pub due_by: Option<DueDate>,
    /// Only the task with this external id.
    pub external_id: Option<String>,
}

/// Which tasks `GET /v1/tasks` returns by status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum StatusFilter {
    /// Open tasks only.
    #[default]
    Open,
    /// Completed tasks only.
    Done,
    /// Both.
    All,
}

// ---------------------------------------------------------------------------
// Projects and categories

/// A project a task can belong to, such as a codebase or a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Project {
    /// The project's id (a UUIDv7).
    pub id: String,
    /// A unique short name, used in quick add and by agents.
    pub slug: Slug,
    /// A display name.
    pub name: String,
    /// The project's colour.
    pub color: Color,
    /// Archived projects are hidden from pickers but keep their tasks.
    pub archived: bool,
    /// When the project was created.
    pub created_at: Timestamp,
    /// When the project last changed.
    pub updated_at: Timestamp,
    /// When the project was deleted. Only `GET /v1/changes` returns deleted rows.
    #[schema(value_type = Option<String>, format = DateTime)]
    pub deleted_at: Option<Timestamp>,
    /// The change counter value of the project's last write.
    pub rev: i64,
}

/// The body that creates a project.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewProject {
    /// A unique short name.
    pub slug: Slug,
    /// A display name. Defaults to the slug.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The project's colour. Defaults to gray.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub color: Option<Color>,
}

/// A partial update to a project.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct ProjectPatch {
    /// A new slug.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub slug: Option<Slug>,
    /// A new display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A new colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub color: Option<Color>,
    /// Archive or unarchive the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
}

/// A category a task can belong to, such as `admin` or `health`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Category {
    /// The category's id (a UUIDv7).
    pub id: String,
    /// A unique short name, used in quick add and by agents.
    pub slug: Slug,
    /// A display name.
    pub name: String,
    /// The category's colour.
    pub color: Color,
    /// When the category was created.
    pub created_at: Timestamp,
    /// When the category last changed.
    pub updated_at: Timestamp,
    /// When the category was deleted. Only `GET /v1/changes` returns deleted rows.
    #[schema(value_type = Option<String>, format = DateTime)]
    pub deleted_at: Option<Timestamp>,
    /// The change counter value of the category's last write.
    pub rev: i64,
}

/// The body that creates a category.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewCategory {
    /// A unique short name.
    pub slug: Slug,
    /// A display name. Defaults to the slug.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The category's colour. Defaults to gray.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub color: Option<Color>,
}

/// A partial update to a category.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct CategoryPatch {
    /// A new slug.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub slug: Option<Slug>,
    /// A new display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A new colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub color: Option<Color>,
}

// ---------------------------------------------------------------------------
// Task history

/// What happened to a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// The task was created.
    Created,
    /// Fields changed; `data.fields` lists them.
    Updated,
    /// The task was moved; `data` holds the destination.
    Moved,
    /// The task was completed.
    Completed,
    /// The task was reopened.
    Reopened,
    /// The task was deleted.
    Deleted,
    /// A client handed the task to a coding agent; `data` says where.
    AgentLaunched,
}

impl EventKind {
    /// The kind's wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Updated => "updated",
            Self::Moved => "moved",
            Self::Completed => "completed",
            Self::Reopened => "reopened",
            Self::Deleted => "deleted",
            Self::AgentLaunched => "agent_launched",
        }
    }

    /// Parses a wire name.
    pub fn parse(value: &str) -> Option<Self> {
        [
            Self::Created,
            Self::Updated,
            Self::Moved,
            Self::Completed,
            Self::Reopened,
            Self::Deleted,
            Self::AgentLaunched,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == value)
    }
}

/// One entry in a task's history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct TaskEvent {
    /// The event's id (a UUIDv7).
    pub id: String,
    /// The task it is about.
    pub task_id: String,
    /// What happened.
    pub kind: EventKind,
    /// The name of the token that did it.
    pub actor: String,
    /// When it happened.
    pub at: Timestamp,
    /// Details that depend on the kind.
    #[schema(value_type = Object)]
    pub data: serde_json::Value,
}

/// Events a client may record. The server records the rest itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClientEventKind {
    /// The client handed the task to a coding agent.
    AgentLaunched,
}

impl From<ClientEventKind> for EventKind {
    fn from(kind: ClientEventKind) -> Self {
        match kind {
            ClientEventKind::AgentLaunched => Self::AgentLaunched,
        }
    }
}

/// The body that records a client event.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewTaskEvent {
    /// What happened.
    pub kind: ClientEventKind,
    /// Details, such as `{"workspace": "app", "cwd": "~/code/app"}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Object>)]
    pub data: Option<serde_json::Value>,
}

// ---------------------------------------------------------------------------
// Sync

/// Query for `GET /v1/changes`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ChangesQuery {
    /// The `cursor` from the previous response. Omit (or send 0) for a full sync.
    pub since: Option<i64>,
}

/// Every row written since a cursor, deleted rows included.
///
/// A client applies these to its local copy (removing rows whose `deleted_at`
/// is set) and sends `cursor` back as `since` next time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Changes {
    /// The value to send as `since` on the next call.
    pub cursor: i64,
    /// Lists written since the cursor.
    pub lists: Vec<List>,
    /// Tasks written since the cursor.
    pub tasks: Vec<Task>,
    /// Projects written since the cursor.
    pub projects: Vec<Project>,
    /// Categories written since the cursor.
    pub categories: Vec<Category>,
}

// ---------------------------------------------------------------------------
// Errors

/// An error response, as RFC 9457 problem details (`application/problem+json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Problem {
    /// A URI naming the kind of problem; `about:blank` when the status says it all.
    #[serde(rename = "type")]
    pub kind: String,
    /// A short summary of the kind of problem.
    pub title: String,
    /// The HTTP status code.
    pub status: u16,
    /// What went wrong in this case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// For validation errors, the field that failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_patch_keeps_clear_apart_from_leave_alone() {
        let patch: TaskPatch = serde_json::from_str(r#"{"due_date":null,"priority":2}"#).unwrap();
        assert_eq!(patch.due_date, Some(None));
        assert_eq!(patch.due_time, None);
        assert_eq!(patch.priority, Some(2));
    }

    #[test]
    fn task_patch_validates_values() {
        assert!(serde_json::from_str::<TaskPatch>(r#"{"due_date":"2026-02-30"}"#).is_err());
        assert!(serde_json::from_str::<TaskPatch>(r#"{"tags":["Not A Slug"]}"#).is_err());
    }

    #[test]
    fn event_kinds_round_trip() {
        for kind in [EventKind::Created, EventKind::AgentLaunched] {
            assert_eq!(EventKind::parse(kind.as_str()), Some(kind));
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.as_str());
        }
    }
}
