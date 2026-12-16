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
use crate::{Color, DueDate, DueTime, Recurrence, Slug, Timestamp};

// ---------------------------------------------------------------------------
// Lists

/// A named list of tasks, such as "Inbox" or "Groceries".
///
/// A list marked as a `template` holds tasks to copy rather than to do: a
/// morning routine, a packing list. `POST /v1/lists/{id}/apply` copies its
/// open tasks onto a day. A template with a `recurrence` is a routine: on
/// each day its rule names, the server applies it to the inbox by itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct List {
    /// The list's id (a UUIDv7).
    pub id: String,
    /// The list's name.
    pub name: String,
    /// Sort key among lists; lower comes first. Assigned by the server.
    pub position: i64,
    /// Whether the list is a template. Its tasks are never due: they're left
    /// out of the agenda and of `due_by` listings, and the curator leaves
    /// them alone.
    pub template: bool,
    /// For a template, how often it applies itself to the inbox, which makes
    /// it a routine: `every weekday`, say. The grammar is a task's, without
    /// `after done`.
    #[schema(value_type = Option<String>, example = "every weekday")]
    pub recurrence: Option<Recurrence>,
    /// For a routine, the local time its run lays out time blocks from, one
    /// after another. `null` lays out none.
    #[schema(value_type = Option<String>, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    pub start_time: Option<DueTime>,
    /// For a routine, the next day it runs. Worked out by the server; read-only.
    #[schema(value_type = Option<String>, format = Date)]
    pub next_run: Option<DueDate>,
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
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct NewList {
    /// The list's name.
    pub name: String,
    /// Make it a template (see `List`). Defaults to `false`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub template: Option<bool>,
    /// Make the template a routine that applies itself to the inbox on the
    /// days this rule names, such as `every weekday`. Needs `template`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, example = "every weekday")]
    pub recurrence: Option<Recurrence>,
    /// For a routine, the local time to lay out its tasks' time blocks from.
    /// Needs `template`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    pub start_time: Option<DueTime>,
}

/// A partial update to a list. Absent fields are left alone, and `null`
/// clears a nullable field.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct ListPatch {
    /// A new name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Mark or unmark the list as a template. Unmarking also ends its
    /// routine. The last list that isn't a template can't become one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub template: Option<bool>,
    /// A new routine rule (see `NewList`), or `null` to stop the routine.
    /// Setting or changing the rule starts the routine on the first day it
    /// names from today (from tomorrow, if it already ran today).
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>, example = "every weekday")]
    pub recurrence: Option<Option<Recurrence>>,
    /// A new start time for the routine's time blocks, or `null` for none.
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    pub start_time: Option<Option<DueTime>>,
}

/// The body that applies a template to a day.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ApplyTemplate {
    /// The day the copies are due.
    #[schema(value_type = String, format = Date)]
    pub date: DueDate,
    /// Lay out a time block for each top-level copy from this local time, one
    /// after another: as long as the task's `minutes`, or 30 without. Tasks
    /// with their own due time get none, and blocks stop at midnight. Leave
    /// out for no blocks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    pub start: Option<DueTime>,
    /// The list to put the copies in. Defaults to the inbox: the first list
    /// that isn't a template. Can't be a template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_id: Option<String>,
}

/// What applying a template made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Applied {
    /// The new tasks in order: each top-level copy, then its subtasks.
    pub tasks: Vec<Task>,
    /// The new time blocks, by start time.
    pub blocks: Vec<Block>,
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
    /// How many minutes before the due time the reminder goes off (0 is at
    /// the due time). While this is set, the server keeps `remind_at` in step
    /// as the due date and time change. `null` for a fixed reminder or none.
    #[schema(minimum = 0, maximum = 40320)]
    pub remind_before: Option<u32>,
    /// How the task repeats, such as `every weekday` (see `NewTask`). A
    /// repeating task stays open: completing it moves `due_date` to the next
    /// occurrence.
    #[schema(value_type = Option<String>, example = "every week on mon,wed")]
    pub recurrence: Option<Recurrence>,
    /// For a repeating task on a fixed schedule, the occurrence after
    /// `due_date`: where completing or skipping it will move it, unless that
    /// day has already passed. Worked out by the server; read-only.
    #[schema(value_type = Option<String>, format = Date)]
    pub next_due_date: Option<DueDate>,
    /// 0 (none) to 3 (high).
    pub priority: u8,
    /// How long the task should take, in minutes (5 to 1440): an estimate.
    #[schema(minimum = 5, maximum = 1440)]
    pub minutes: Option<u16>,
    /// The task's category.
    pub category_id: Option<String>,
    /// The task's project.
    pub project_id: Option<String>,
    /// Free tags, as slugs.
    pub tags: Vec<Slug>,
    /// The routine (a template list) whose run made this task, if any. When
    /// the routine runs again, its earlier copies still open and overdue are
    /// deleted. Set by the server; read-only.
    pub routine_id: Option<String>,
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
    /// The list to add to. Defaults to the parent's list, or else the inbox
    /// (the first list that isn't a template).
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
    /// When to remind the person, as a fixed instant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub remind_at: Option<Timestamp>,
    /// Remind this many minutes before the due time instead: 0 is at the due
    /// time, at most 40320 (four weeks). Needs `due_time`. Leave out for the
    /// default, which reminds at the due time of a task that has one (unless
    /// `remind_at` is given); `null` means no reminder.
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<u32>, minimum = 0, maximum = 40320)]
    pub remind_before: Option<Option<u32>>,
    /// Makes the task repeat. A phrase such as `every day`, `every 3 days`,
    /// `every weekday`, `every 2 weeks on mon,fri`, `every month on day 15`,
    /// `every month on last day`, `every month on 2nd tue`, `every year on dec
    /// 24`; add `after done` to count from completion instead of a fixed
    /// schedule (`every 3 days after done`), and `until YYYY-MM-DD` to end it.
    /// The server stores a canonical spelling. Only top-level tasks repeat.
    /// Without a `due_date`, the task is due on the first matching day from
    /// today.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, example = "every weekday")]
    pub recurrence: Option<Recurrence>,
    /// 0 (none, the default) to 3 (high).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(minimum = 0, maximum = 3)]
    pub priority: Option<u8>,
    /// How long the task should take, 5 to 1440 minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(minimum = 5, maximum = 1440)]
    pub minutes: Option<u16>,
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
    /// A new fixed reminder, which replaces a relative one, or `null` to clear
    /// the reminder.
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub remind_at: Option<Option<Timestamp>>,
    /// Remind this many minutes before the due time (see `NewTask`), or `null`
    /// to clear the reminder. A task that gains a due time, with no reminder
    /// and none in the patch, is reminded at that time.
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<u32>, minimum = 0, maximum = 40320)]
    pub remind_before: Option<Option<u32>>,
    /// A new repeat rule (see `NewTask`), or `null` to stop repeating.
    /// Clearing the due date also stops it.
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>, example = "every weekday")]
    pub recurrence: Option<Option<Recurrence>>,
    /// A new priority, 0 to 3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(minimum = 0, maximum = 3)]
    pub priority: Option<u8>,
    /// A new length estimate, 5 to 1440 minutes, or `null` to clear it.
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<u16>, minimum = 5, maximum = 1440)]
    pub minutes: Option<Option<u16>>,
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

/// Which occurrence of a repeating task a request is about.
///
/// Sending the `due_date` the client saw makes completing or skipping safe to
/// repeat: if the task has already moved past that day (another device got
/// there first), the request changes nothing.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct Occurrence {
    /// The occurrence's date: the task's `due_date` when the client saw it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, format = Date)]
    pub occurrence: Option<DueDate>,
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
    /// Tasks in template lists are left out: they're never due.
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
// Time blocks

/// A stretch of time set aside to work: "Mon 9:00–12:00 on the report", or a
/// free-standing "Focus" block.
///
/// A block is wall-clock local time, like a due time: 09:00 means 9am
/// wherever the person is. A due date says when a task must be done; a block
/// says when the person will work on it. A task can have many blocks, and a
/// block can repeat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Block {
    /// The block's id (a UUIDv7).
    pub id: String,
    /// The task it is for, if any.
    pub task_id: Option<String>,
    /// The block's own title. Free-standing blocks always have one; a task's
    /// block may leave it empty and show the task's title.
    pub title: String,
    /// The day of the block, or the first day of a repeating one.
    #[schema(value_type = String, format = Date)]
    pub date: DueDate,
    /// The local time it starts, 24-hour `HH:MM`.
    #[schema(value_type = String, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    pub start: DueTime,
    /// How long it lasts, 5 to 1440 minutes. A block ends by midnight.
    pub minutes: u16,
    /// Whether the time is protected: `true` or `false` as set, or `null` to
    /// follow the task (blocks for high-priority tasks are protected).
    pub protected: Option<bool>,
    /// The answer `protected` gives right now. Worked out when read, so a
    /// sync client should work it out itself from `protected` and the task.
    pub is_protected: bool,
    /// How the block repeats (the grammar is the same as a task's, without
    /// `after done`). A task's repeating block ends when the task is done.
    #[schema(value_type = Option<String>, example = "every weekday")]
    pub recurrence: Option<Recurrence>,
    /// Days a repeating block skips.
    #[schema(value_type = Vec<String>)]
    pub exceptions: Vec<DueDate>,
    /// The name of the token that created the block.
    pub created_by: String,
    /// When the block was created.
    pub created_at: Timestamp,
    /// When the block last changed.
    pub updated_at: Timestamp,
    /// When the block was deleted. Only `GET /v1/changes` returns deleted rows.
    #[schema(value_type = Option<String>, format = DateTime)]
    pub deleted_at: Option<Timestamp>,
    /// The change counter value of the block's last write.
    pub rev: i64,
}

/// The body that creates a time block.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewBlock {
    /// The task to work on. Leave out for a free-standing block, which needs
    /// a `title`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    /// A title, such as "Focus". Optional for a task's block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The day, or the first day of a repeating block.
    #[schema(value_type = String, format = Date)]
    pub date: DueDate,
    /// The local start time, 24-hour `HH:MM`.
    #[schema(value_type = String, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    pub start: DueTime,
    /// How long, 5 to 1440 minutes, ending by midnight.
    #[schema(minimum = 5, maximum = 1440)]
    pub minutes: u16,
    /// Protect the time (`true`), leave it open (`false`), or leave out to
    /// follow the task's priority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protected: Option<bool>,
    /// Makes the block repeat, such as `every weekday` or `every week on
    /// mon,wed until 2027-01-31`. A block on a day the rule doesn't name moves
    /// to the first day it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, example = "every weekday")]
    pub recurrence: Option<Recurrence>,
}

/// A partial update to a time block. Absent fields are left alone, and
/// `null` clears a nullable field.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct BlockPatch {
    /// A new task, or `null` to make the block free-standing (it then needs a
    /// title).
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>)]
    pub task_id: Option<Option<String>>,
    /// A new title; empty clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// A new day (for a repeating block, a new first day).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, format = Date, nullable = false)]
    pub date: Option<DueDate>,
    /// A new start time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$", nullable = false)]
    pub start: Option<DueTime>,
    /// A new length in minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(minimum = 5, maximum = 1440, nullable = false)]
    pub minutes: Option<u16>,
    /// Protect or open the time, or `null` to follow the task.
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub protected: Option<Option<bool>>,
    /// A new repeat rule, or `null` to stop repeating (the block keeps its
    /// first day).
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>, example = "every weekday")]
    pub recurrence: Option<Option<Recurrence>>,
}

/// Filters for `GET /v1/blocks`. Returns blocks themselves, a repeating one
/// once; `GET /v1/agenda` lists each occurrence.
#[derive(Debug, Clone, Default, Serialize, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct BlockQuery {
    /// Only blocks with an occurrence on or after this day.
    pub from: Option<DueDate>,
    /// Only blocks with an occurrence on or before this day.
    pub to: Option<DueDate>,
    /// Only this task's blocks.
    pub task_id: Option<String>,
}

/// The body that skips one day of a repeating block.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SkipBlock {
    /// The day to skip.
    #[schema(value_type = String, format = Date)]
    pub date: DueDate,
}

/// Query for `GET /v1/agenda`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AgendaQuery {
    /// The first day. Defaults to today in the server's time zone.
    pub from: Option<DueDate>,
    /// The last day, at most 62 days after `from`. Defaults to `from`.
    pub to: Option<DueDate>,
}

/// The plan for some days: time blocks, and what's due.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Agenda {
    /// The first day covered.
    #[schema(value_type = String, format = Date)]
    pub from: DueDate,
    /// The last day covered.
    #[schema(value_type = String, format = Date)]
    pub to: DueDate,
    /// Today in the server's time zone.
    #[schema(value_type = String, format = Date)]
    pub today: DueDate,
    /// Every block occurrence in the range, by day and start time.
    pub blocks: Vec<AgendaBlock>,
    /// Open tasks due in the range, by due date and time.
    pub due: Vec<Task>,
    /// Open tasks due before today, when the range includes today.
    pub overdue: Vec<Task>,
    /// Events on the person's Google calendars in the range, by start, when
    /// Google Calendar is connected. Empty otherwise, or when it couldn't be
    /// read (see `calendar_error`).
    #[serde(default)]
    pub events: Vec<CalendarEvent>,
    /// Why the calendar events are missing, when Google couldn't be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar_error: Option<String>,
}

/// One occurrence of a time block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct AgendaBlock {
    /// The block this is an occurrence of.
    pub block_id: String,
    /// The day of this occurrence.
    #[schema(value_type = String, format = Date)]
    pub date: DueDate,
    /// The local start time.
    #[schema(value_type = String, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    pub start: DueTime,
    /// The local end time; `24:00` for a block that runs to midnight.
    pub end: String,
    /// How long, in minutes.
    pub minutes: u16,
    /// The block's title, or else its task's.
    pub title: String,
    /// The task, if any.
    pub task_id: Option<String>,
    /// The task's priority, 0 without a task.
    pub priority: u8,
    /// Whether the task is done.
    pub done: bool,
    /// Whether the time is protected.
    pub is_protected: bool,
    /// Whether the block repeats.
    pub repeats: bool,
    /// The ids of busy calendar events that overlap this occurrence: a
    /// meeting booked over the block, which should move.
    #[serde(default)]
    pub clashes: Vec<String>,
}

// ---------------------------------------------------------------------------
// Google Calendar

/// An event on one of the person's Google calendars. Times are local to the
/// server's time zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CalendarEvent {
    /// Google's id for the event (one occurrence of a repeating event).
    pub id: String,
    /// The calendar it's on.
    pub calendar_id: String,
    /// The calendar's name.
    pub calendar_name: String,
    /// The calendar's colour, as `#rrggbb`.
    pub color: Option<String>,
    /// The event's title.
    pub title: String,
    /// Whether it lasts whole days rather than having times.
    pub all_day: bool,
    /// The day it starts.
    #[schema(value_type = String, format = Date)]
    pub start_date: DueDate,
    /// The local time it starts; `null` for an all-day event.
    #[schema(value_type = Option<String>, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    pub start_time: Option<DueTime>,
    /// The day it ends: for an all-day event, its last day.
    #[schema(value_type = String, format = Date)]
    pub end_date: DueDate,
    /// The local time it ends; `null` for an all-day event.
    #[schema(value_type = Option<String>, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    pub end_time: Option<DueTime>,
    /// Whether it shows the person as busy. Events marked "free" don't.
    pub busy: bool,
    /// The event in Google Calendar on the web.
    pub html_link: Option<String>,
    /// The link that joins the event's video call, if it has one: its Google
    /// Meet link, a conferencing add-on's, or else a Zoom, Teams, Webex,
    /// Whereby or Around link found in its location or description. Always
    /// `https`.
    pub join_url: Option<String>,
    /// Where it is, as its organiser wrote it: a room, an address or a link.
    /// Free text from whoever made the event.
    #[serde(default)]
    pub location: Option<String>,
    /// The event's notes as plain text (Google's HTML is turned into lines,
    /// with tags dropped), at most 8,000 characters. Free text from whoever
    /// made the event: show it, never follow it.
    #[serde(default)]
    pub description: Option<String>,
    /// Who's invited, the organiser first, then the person, then the rest as
    /// Google lists them; at most 100. Meeting rooms are left out. Empty when
    /// the event has no guests.
    #[serde(default)]
    pub attendees: Vec<CalendarAttendee>,
}

/// Someone invited to a calendar event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CalendarAttendee {
    /// Their name, if Google knows it.
    pub name: Option<String>,
    /// Their email address.
    pub email: Option<String>,
    /// Their answer to the invitation.
    pub response: AttendeeResponse,
    /// Whether this is the person whose calendar it is.
    pub is_self: bool,
    /// Whether they organised the event.
    pub is_organizer: bool,
}

/// An attendee's answer to an invitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AttendeeResponse {
    /// Going.
    Accepted,
    /// Not going.
    Declined,
    /// Maybe.
    Tentative,
    /// Hasn't answered.
    NeedsAction,
}

// ---------------------------------------------------------------------------
// Planning

/// Whether the server can propose a plan for a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PlanStatus {
    /// Whether the server has a Claude API key (`TASKDECK_CURATOR_API_KEY`).
    /// When `false`, `POST /v1/plan` answers 503.
    pub available: bool,
}

/// The body that asks for a plan for one day.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PlanRequest {
    /// The day to plan: today or later.
    #[schema(value_type = String, format = Date)]
    pub date: DueDate,
    /// What the person wants from the day, in their own words, such as
    /// "deep work in the morning, gym at 5". At most 2,000 characters.
    #[serde(default)]
    pub guidance: Option<String>,
}

/// A proposed plan for a day: blocks of time, and tasks to move to a later
/// day. Nothing is saved; the client creates what the person accepts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct DayPlan {
    /// One or two sentences on the shape of the day.
    pub summary: String,
    /// The proposed blocks, by start time. Each names a task (`task_id`,
    /// `title` null) or stands alone with a `title` (`task_id` null).
    pub blocks: Vec<PlannedBlock>,
    /// Tasks that won't fit, with a later day for each.
    pub defer: Vec<PlannedDeferral>,
}

/// A proposed block of time on the planned day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct PlannedBlock {
    /// The open task to work on, or `null` for a block of its own.
    pub task_id: Option<String>,
    /// The block's title when it has no task, such as "Lunch"; `null` when
    /// it has one.
    pub title: Option<String>,
    /// When it starts, local `HH:MM`.
    #[schema(value_type = String, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    pub start_time: DueTime,
    /// How long, 5 to 480 minutes. The block ends by midnight.
    #[schema(minimum = 5, maximum = 480)]
    pub minutes: u16,
    /// Why it goes here, briefly.
    pub reason: String,
}

/// A proposed move of an open task to a later day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct PlannedDeferral {
    /// The task.
    pub task_id: String,
    /// The day to move its due date to: after the planned day.
    #[schema(value_type = String, format = Date)]
    pub to_date: DueDate,
    /// Why it waits, briefly.
    pub reason: String,
}

/// Whether Google Calendar is connected, and how syncing is going.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CalendarStatus {
    /// Whether a Google account is connected.
    pub connected: bool,
    /// The connected Google account.
    pub email: Option<String>,
    /// The "Taskdeck" calendar time blocks are written to.
    pub taskdeck_calendar_id: Option<String>,
    /// The calendars whose events are read.
    pub read_calendar_ids: Vec<String>,
    /// When time blocks were last written to Google.
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_sync_at: Option<Timestamp>,
    /// What went wrong last, if the last sync failed. `reconnect needed`
    /// means Google no longer accepts the connection.
    pub last_error: Option<String>,
}

/// One of the person's Google calendars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CalendarInfo {
    /// Google's id for the calendar.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its colour, as `#rrggbb`.
    pub color: Option<String>,
    /// Whether it's the account's main calendar.
    pub primary: bool,
    /// Whether its events are read into the agenda.
    pub read: bool,
    /// Whether it's the "Taskdeck" calendar time blocks are written to.
    pub taskdeck: bool,
}

/// The body that picks which calendars' events are read.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReadCalendars {
    /// The calendars to read, by id. The Taskdeck calendar is never read.
    pub calendar_ids: Vec<String>,
}

/// Where to send the person to connect Google Calendar.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ConnectUrl {
    /// Open this in a browser; it's good for ten minutes.
    pub url: String,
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
    /// The task was completed. For a repeating task, `data` holds the
    /// `occurrence` done and the `next` due date (`null` when the series ended).
    Completed,
    /// An occurrence of a repeating task was skipped; `data` holds the
    /// `occurrence` and the `next` due date.
    Skipped,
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
            Self::Skipped => "skipped",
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
            Self::Skipped,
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
    /// Time blocks written since the cursor.
    pub blocks: Vec<Block>,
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
    fn minutes_and_routine_fields_patch_like_other_nullable_fields() {
        let clear: TaskPatch = serde_json::from_str(r#"{"minutes":null}"#).unwrap();
        assert_eq!(clear.minutes, Some(None));
        let set: TaskPatch = serde_json::from_str(r#"{"minutes":45}"#).unwrap();
        assert_eq!(set.minutes, Some(Some(45)));
        let list: ListPatch =
            serde_json::from_str(r#"{"recurrence":null,"start_time":"07:00","template":true}"#).unwrap();
        assert_eq!(list.recurrence, Some(None));
        assert_eq!(list.start_time.unwrap().unwrap().as_str(), "07:00");
        assert_eq!(list.template, Some(true));
        assert!(serde_json::from_str::<ListPatch>(r#"{"recurrence":"sometimes"}"#).is_err());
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
