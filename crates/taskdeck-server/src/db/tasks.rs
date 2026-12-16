//! Tasks and subtasks.
//!
//! Rules enforced here, beyond what the types already guarantee:
//! * Subtasks nest one level deep, and a subtask lives in its parent's list.
//! * A category or project must exist (and not be deleted) to be assigned.
//! * Positions are assigned here, never by clients (see [`taskdeck_core::ordering`]).
//! * Every change is recorded in the task's history with the acting token's name.
//! * Only a top-level task with a due date repeats. Completing or skipping it
//!   moves it to its next occurrence ([`advance`]) instead of closing it.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use rusqlite::types::ToSql;
use rusqlite::{Connection, Row, params};
use serde_json::json;
use taskdeck_core::api::{
    EventKind, MoveTask, NewTask, StatusFilter, Task, TaskPatch, TaskQuery, TaskStatus,
};
use taskdeck_core::dates::check_due;
use taskdeck_core::{
    DueDate, DueTime, Recurrence, Slug, Timestamp, ValidationError, ordering, patch, slug, text,
};

use super::rows::{self, col};
use super::{Writer, blocks, categories, events, lists, new_id, projects};
use crate::error::{AppError, AppResult};

/// The most free tags one task can carry.
pub const MAX_TAGS: usize = 20;

/// Every column, qualified with the `t` alias every query here uses.
const COLUMNS: &str = "t.id, t.list_id, t.parent_id, t.title, t.notes, t.status, t.due_date, \
    t.due_time, t.remind_at, t.priority, t.category_id, t.project_id, t.tags, t.position, \
    t.completed_at, t.created_by, t.external_id, t.created_at, t.updated_at, t.deleted_at, t.rev, \
    t.recurrence, t.remind_before, t.minutes, t.routine_id";

fn from_row(row: &Row<'_>) -> AppResult<Task> {
    let status: String = col(row, "status")?;
    let due_date = rows::opt_due_date(row, "due_date")?;
    let recurrence = rows::opt_recurrence(row, "recurrence")?;
    let next_due_date = match (&recurrence, &due_date) {
        (Some(rule), Some(due)) if status == "open" => {
            rule.next_after(due.date(), due.date()).map(DueDate::from_date)
        }
        _ => None,
    };
    Ok(Task {
        id: col(row, "id")?,
        list_id: col(row, "list_id")?,
        parent_id: col(row, "parent_id")?,
        title: col(row, "title")?,
        notes: col(row, "notes")?,
        status: match status.as_str() {
            "open" => TaskStatus::Open,
            "done" => TaskStatus::Done,
            other => return Err(AppError::Corrupt(format!("unknown task status `{other}`"))),
        },
        due_date,
        due_time: rows::opt_due_time(row, "due_time")?,
        remind_at: rows::opt_timestamp(row, "remind_at")?,
        remind_before: col(row, "remind_before")?,
        recurrence,
        next_due_date,
        priority: col(row, "priority")?,
        minutes: col(row, "minutes")?,
        category_id: col(row, "category_id")?,
        project_id: col(row, "project_id")?,
        tags: rows::json(row, "tags")?,
        routine_id: col(row, "routine_id")?,
        position: col(row, "position")?,
        completed_at: rows::opt_timestamp(row, "completed_at")?,
        created_by: col(row, "created_by")?,
        external_id: col(row, "external_id")?,
        created_at: rows::timestamp(row, "created_at")?,
        updated_at: rows::timestamp(row, "updated_at")?,
        deleted_at: rows::opt_timestamp(row, "deleted_at")?,
        rev: col(row, "rev")?,
    })
}

// ---------------------------------------------------------------------------
// Reading

/// The live task `id`.
pub fn get(conn: &Connection, id: &str) -> AppResult<Task> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM tasks t WHERE t.id = ?1 AND t.deleted_at IS NULL"
    ))?;
    rows::first(stmt.query([id])?, from_row)?.ok_or(AppError::NotFound("task"))
}

/// The tags on live tasks, alphabetically, at most `limit` of them.
pub fn tags_in_use(conn: &Connection, limit: usize) -> AppResult<Vec<Slug>> {
    let mut stmt = conn.prepare_cached(
        "SELECT DISTINCT tag.value FROM tasks t, json_each(t.tags) tag
         WHERE t.deleted_at IS NULL ORDER BY tag.value LIMIT ?1",
    )?;
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let tags = stmt
        .query_map([limit], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(tags.into_iter().filter_map(|tag| Slug::parse(tag).ok()).collect())
}

/// Live tasks matching `query`, in display order: by list, then each
/// top-level task followed by its subtasks.
pub fn list(conn: &Connection, query: &TaskQuery) -> AppResult<Vec<Task>> {
    let mut sql = format!(
        "SELECT {COLUMNS} FROM tasks t
         JOIN lists l ON l.id = t.list_id
         LEFT JOIN tasks p ON p.id = t.parent_id
         WHERE t.deleted_at IS NULL"
    );
    let due_by = query.due_by.as_ref().map(DueDate::as_str);
    let filters: [(&str, Option<&dyn ToSql>); 6] = [
        ("t.list_id = ?", query.list_id.as_ref().map(|v| v as &dyn ToSql)),
        (
            "t.project_id = ?",
            query.project_id.as_ref().map(|v| v as &dyn ToSql),
        ),
        (
            "t.category_id = ?",
            query.category_id.as_ref().map(|v| v as &dyn ToSql),
        ),
        ("t.due_date <= ?", due_by.as_ref().map(|v| v as &dyn ToSql)),
        (
            "t.external_id = ?",
            query.external_id.as_ref().map(|v| v as &dyn ToSql),
        ),
        (
            "EXISTS (SELECT 1 FROM json_each(t.tags) WHERE json_each.value = ?)",
            query.tag.as_ref().map(|v| v as &dyn ToSql),
        ),
    ];
    let mut args: Vec<&dyn ToSql> = Vec::new();
    for (clause, value) in filters {
        if let Some(value) = value {
            sql.push_str(" AND ");
            sql.push_str(clause);
            args.push(value);
        }
    }
    match query.status.unwrap_or_default() {
        StatusFilter::Open => sql.push_str(" AND t.status = 'open'"),
        StatusFilter::Done => sql.push_str(" AND t.status = 'done'"),
        StatusFilter::All => {}
    }
    // A template's tasks are never due.
    if due_by.is_some() {
        sql.push_str(" AND l.template = 0");
    }
    sql.push_str(
        " ORDER BY l.position, l.id,
                   COALESCE(p.position, t.position), COALESCE(p.id, t.id),
                   t.parent_id IS NOT NULL, t.position, t.id",
    );
    let mut stmt = conn.prepare(&sql)?;
    rows::collect(stmt.query(args.as_slice())?, from_row)
}

/// Open live tasks due on or before `due_by`, by due date, then time (a set
/// time first), then priority. Tasks in template lists are left out: they
/// are never due.
pub fn open_due_by(conn: &Connection, due_by: &DueDate) -> AppResult<Vec<Task>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM tasks t JOIN lists l ON l.id = t.list_id
         WHERE t.deleted_at IS NULL AND t.status = 'open' AND t.due_date <= ?1 AND l.template = 0
         ORDER BY t.due_date, t.due_time IS NULL, t.due_time, t.priority DESC, t.position, t.id"
    ))?;
    rows::collect(stmt.query([due_by.as_str()])?, from_row)
}

/// Open live top-level tasks in list `list_id` with no due date, highest
/// priority first, then in list order; at most `limit`.
pub fn open_undated_in(conn: &Connection, list_id: &str, limit: usize) -> AppResult<Vec<Task>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM tasks t
         WHERE t.deleted_at IS NULL AND t.status = 'open' AND t.due_date IS NULL
           AND t.parent_id IS NULL AND t.list_id = ?1
         ORDER BY t.priority DESC, t.position, t.id LIMIT ?2"
    ))?;
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    rows::collect(stmt.query(params![list_id, limit])?, from_row)
}

/// Every task written after `rev`, deleted ones included.
pub fn changed_since(conn: &Connection, rev: i64) -> AppResult<Vec<Task>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM tasks t WHERE t.rev > ?1 ORDER BY t.rev"
    ))?;
    rows::collect(stmt.query([rev])?, from_row)
}

fn has_subtasks(conn: &Connection, id: &str) -> AppResult<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM tasks WHERE parent_id = ?1 AND deleted_at IS NULL)",
        [id],
        |row| row.get(0),
    )?)
}

/// The ids of a sibling group in order, leaving out `exclude`.
fn sibling_ids(
    conn: &Connection,
    list_id: &str,
    parent_id: Option<&str>,
    exclude: Option<&str>,
) -> AppResult<Vec<(String, i64)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, position FROM tasks
         WHERE list_id = ?1 AND parent_id IS ?2 AND deleted_at IS NULL AND id IS NOT ?3
         ORDER BY position, id",
    )?;
    let rows = stmt.query_map(params![list_id, parent_id, exclude], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// ---------------------------------------------------------------------------
// Validation helpers

/// Loads `parent_id` and checks a task may be nested under it in `list_id`.
fn check_parent(conn: &Connection, parent_id: &str, list_id: Option<&str>) -> AppResult<Task> {
    let parent = get(conn, parent_id).map_err(|e| match e {
        AppError::NotFound(_) => ValidationError::new("parent_id", "no such task").into(),
        other => other,
    })?;
    if parent.parent_id.is_some() {
        return Err(ValidationError::new("parent_id", "subtasks can't have subtasks").into());
    }
    if list_id.is_some_and(|list_id| list_id != parent.list_id) {
        return Err(ValidationError::new("list_id", "a subtask must be in its parent's list").into());
    }
    Ok(parent)
}

fn check_labels(conn: &Connection, category_id: Option<&str>, project_id: Option<&str>) -> AppResult<()> {
    let missing = |field: &'static str| {
        move |e: AppError| match e {
            AppError::NotFound(_) => AppError::from(ValidationError::new(field, "no such label")),
            other => other,
        }
    };
    if let Some(id) = category_id {
        categories::get(conn, id).map_err(missing("category_id"))?;
    }
    if let Some(id) = project_id {
        projects::get(conn, id).map_err(missing("project_id"))?;
    }
    Ok(())
}

fn check_priority(priority: u8) -> AppResult<u8> {
    if priority > 3 {
        return Err(ValidationError::new("priority", "must be 0 to 3").into());
    }
    Ok(priority)
}

/// The shortest and longest a task's length estimate can be, the same as a
/// time block's.
const MINUTES: std::ops::RangeInclusive<u16> = 5..=1440;

fn check_minutes(minutes: Option<u16>) -> AppResult<Option<u16>> {
    if minutes.is_some_and(|m| !MINUTES.contains(&m)) {
        return Err(ValidationError::new("minutes", "must be 5 to 1440").into());
    }
    Ok(minutes)
}

fn check_tags(tags: Vec<Slug>) -> AppResult<Vec<Slug>> {
    let tags = slug::dedupe(tags);
    if tags.len() > MAX_TAGS {
        return Err(ValidationError::new("tags", format!("at most {MAX_TAGS} tags")).into());
    }
    Ok(tags)
}

// ---------------------------------------------------------------------------
// Writing

/// Where in a sibling group to place a task.
enum Slot<'a> {
    First,
    Last,
    After(&'a str),
}

/// Picks a position for a task entering a sibling group, re-spacing the group
/// when there is no room at the chosen slot.
fn position_for(
    w: &mut Writer<'_>,
    list_id: &str,
    parent_id: Option<&str>,
    moving: Option<&str>,
    slot: &Slot<'_>,
) -> AppResult<i64> {
    let siblings = sibling_ids(w.conn(), list_id, parent_id, moving)?;
    let index = match slot {
        Slot::First => 0,
        Slot::Last => siblings.len(),
        Slot::After(after) => {
            siblings
                .iter()
                .position(|(id, _)| id == after)
                .ok_or_else(|| ValidationError::new("after", "is not a task in the destination group"))?
                + 1
        }
    };
    let prev = index.checked_sub(1).map(|i| siblings[i].1);
    let next = siblings.get(index).map(|(_, position)| *position);
    if let Some(position) = ordering::between(prev, next) {
        return Ok(position);
    }

    // No room: re-space the whole group, keeping a slot free at `index`.
    let rev = w.rev()?;
    let now = w.now().as_str().to_owned();
    let mut fresh = ordering::respaced(siblings.len() + 1);
    let mut reserved = 0;
    for (i, position) in fresh.by_ref().enumerate() {
        if i == index {
            reserved = position;
            continue;
        }
        let sibling = &siblings[if i < index { i } else { i - 1 }].0;
        w.conn().execute(
            "UPDATE tasks SET position = ?2, updated_at = ?3, rev = ?4 WHERE id = ?1",
            params![sibling, position, now, rev],
        )?;
    }
    Ok(reserved)
}

/// Stamps `task` with this transaction's rev and time and writes every
/// mutable column.
fn save(w: &mut Writer<'_>, task: &mut Task) -> AppResult<()> {
    task.rev = w.rev()?;
    task.updated_at = w.now().clone();
    w.conn().execute(
        "UPDATE tasks SET list_id = ?2, parent_id = ?3, title = ?4, notes = ?5, status = ?6,
             due_date = ?7, due_time = ?8, remind_at = ?9, priority = ?10, category_id = ?11,
             project_id = ?12, tags = ?13, position = ?14, completed_at = ?15,
             updated_at = ?16, deleted_at = ?17, rev = ?18, recurrence = ?19,
             remind_before = ?20, minutes = ?21
         WHERE id = ?1",
        params![
            task.id,
            task.list_id,
            task.parent_id,
            task.title,
            task.notes,
            task.status.as_str(),
            task.due_date.as_ref().map(DueDate::as_str),
            task.due_time.as_ref().map(DueTime::as_str),
            task.remind_at.as_ref().map(Timestamp::as_str),
            task.priority,
            task.category_id,
            task.project_id,
            serde_json::to_string(&task.tags).expect("slugs always serialize"),
            task.position,
            task.completed_at.as_ref().map(Timestamp::as_str),
            task.updated_at.as_str(),
            task.deleted_at.as_ref().map(Timestamp::as_str),
            task.rev,
            task.recurrence.as_ref().map(ToString::to_string),
            task.remind_before,
            task.minutes,
        ],
    )?;
    Ok(())
}

/// Creates a task. A top-level task goes first in its list; a subtask goes
/// last under its parent.
pub fn create(w: &mut Writer<'_>, actor: &str, input: NewTask) -> AppResult<Task> {
    insert(w, actor, input, None, json!({}))
}

/// Creates a copy of a template's task, as [`create`] does. `routine_id`
/// marks a copy made by a routine's run; the history records the template.
pub fn create_copy(
    w: &mut Writer<'_>,
    actor: &str,
    input: NewTask,
    template_id: &str,
    routine_id: Option<&str>,
) -> AppResult<Task> {
    insert(w, actor, input, routine_id, json!({ "template": template_id }))
}

fn insert(
    w: &mut Writer<'_>,
    actor: &str,
    input: NewTask,
    routine_id: Option<&str>,
    created: serde_json::Value,
) -> AppResult<Task> {
    let title = text::title("title", &input.title)?;
    let notes = input
        .notes
        .as_deref()
        .map(text::notes)
        .transpose()?
        .unwrap_or_default();
    let (due_date, recurrence) = match input.recurrence {
        Some(rule) => {
            if input.parent_id.is_some() {
                return Err(ValidationError::new("recurrence", "a subtask can't repeat").into());
            }
            let (due, rule) = start_series(rule, input.due_date.as_ref(), w.today())?;
            (Some(due), Some(rule))
        }
        None => (input.due_date, None),
    };
    check_due(due_date.as_ref(), input.due_time.as_ref())?;
    let (remind_at, remind_before) = new_reminder(
        input.remind_at,
        input.remind_before,
        due_date.as_ref(),
        input.due_time.as_ref(),
        w.zone(),
    )?;
    let priority = check_priority(input.priority.unwrap_or(0))?;
    let minutes = check_minutes(input.minutes)?;
    let tags = check_tags(input.tags.unwrap_or_default())?;
    check_labels(
        w.conn(),
        input.category_id.as_deref(),
        input.project_id.as_deref(),
    )?;

    let parent = input
        .parent_id
        .as_deref()
        .map(|id| check_parent(w.conn(), id, input.list_id.as_deref()))
        .transpose()?;
    let list_id = match (&input.list_id, &parent) {
        (_, Some(parent)) => parent.list_id.clone(),
        (Some(list_id), None) => lists::get(w.conn(), list_id)?.id,
        (None, None) => lists::first(w.conn())?.id,
    };
    let parent_id = parent.map(|p| p.id);
    let slot = if parent_id.is_some() {
        Slot::Last
    } else {
        Slot::First
    };
    let position = position_for(w, &list_id, parent_id.as_deref(), None, &slot)?;

    let id = new_id();
    let rev = w.rev()?;
    let now = w.now().as_str().to_owned();
    let external_id = input
        .external_id
        .as_deref()
        .map(|id| text::title("external_id", id))
        .transpose()?;
    w.conn()
        .execute(
            "INSERT INTO tasks (id, list_id, parent_id, title, notes, status, due_date, due_time,
                 remind_at, priority, category_id, project_id, tags, position, created_by,
                 external_id, created_at, updated_at, rev, recurrence, remind_before, minutes,
                 routine_id)
             VALUES (?1, ?2, ?3, ?4, ?5, 'open', ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?16, ?17, ?18,
                 ?19, ?20, ?21)",
            params![
                id,
                list_id,
                parent_id,
                title,
                notes,
                due_date.as_ref().map(DueDate::as_str),
                input.due_time.as_ref().map(DueTime::as_str),
                remind_at.as_ref().map(Timestamp::as_str),
                priority,
                input.category_id,
                input.project_id,
                serde_json::to_string(&tags).expect("slugs always serialize"),
                position,
                actor,
                external_id,
                now,
                rev,
                recurrence.as_ref().map(ToString::to_string),
                remind_before,
                minutes,
                routine_id,
            ],
        )
        .map_err(|e| {
            AppError::on_unique_violation(e, || {
                format!(
                    "a task with external_id `{}` already exists",
                    external_id.unwrap_or_default()
                )
            })
        })?;
    events::record(w, &id, EventKind::Created, actor, created)?;
    get(w.conn(), &id)
}

/// Applies a partial update and records which fields changed.
pub fn update(w: &mut Writer<'_>, actor: &str, id: &str, input: TaskPatch) -> AppResult<Task> {
    update_noting(w, actor, id, input, serde_json::Map::new())
}

/// Like [`update`], adding `note` to the recorded event's data alongside the
/// changed fields. The curator uses it to keep the title it replaced.
pub fn update_noting(
    w: &mut Writer<'_>,
    actor: &str,
    id: &str,
    input: TaskPatch,
    mut note: serde_json::Map<String, serde_json::Value>,
) -> AppResult<Task> {
    let mut task = get(w.conn(), id)?;
    let mut changed: Vec<&'static str> = Vec::new();
    let had_due_time = task.due_time.is_some();

    if let Some(title) = input.title {
        let title = text::title("title", &title)?;
        if title != task.title {
            task.title = title;
            changed.push("title");
        }
    }
    if let Some(notes) = input.notes {
        let notes = text::notes(&notes)?;
        if notes != task.notes {
            task.notes = notes;
            changed.push("notes");
        }
    }
    // Clearing the date also clears the time, unless the patch sets a time
    // (which `check_due` then rejects).
    let clears_date = matches!(input.due_date, Some(None));
    if patch::apply(&mut task.due_date, input.due_date) {
        changed.push("due_date");
    }
    let due_time = match input.due_time {
        None if clears_date => Some(None),
        other => other,
    };
    if patch::apply(&mut task.due_time, due_time) {
        changed.push("due_time");
    }
    // A new rule starts from the due date (or today) on a day it names;
    // clearing the due date ends the series.
    match input.recurrence {
        Some(Some(rule)) => {
            if task.parent_id.is_some() {
                return Err(ValidationError::new("recurrence", "a subtask can't repeat").into());
            }
            let (due, rule) = start_series(rule, task.due_date.as_ref(), w.today())?;
            if task.due_date.as_ref() != Some(&due) {
                task.due_date = Some(due);
                if !changed.contains(&"due_date") {
                    changed.push("due_date");
                }
            }
            if task.recurrence.as_ref() != Some(&rule) {
                task.recurrence = Some(rule);
                changed.push("recurrence");
            }
        }
        Some(None) => {
            if task.recurrence.take().is_some() {
                changed.push("recurrence");
            }
        }
        None => {
            if clears_date && task.recurrence.take().is_some() {
                changed.push("recurrence");
            }
        }
    }
    check_due(task.due_date.as_ref(), task.due_time.as_ref())?;
    changed.extend(patch_reminder(
        &mut task,
        input.remind_at,
        input.remind_before,
        had_due_time,
        w.zone(),
    )?);
    if let Some(priority) = input.priority {
        let priority = check_priority(priority)?;
        if priority != task.priority {
            task.priority = priority;
            changed.push("priority");
        }
    }
    if let Some(minutes) = input.minutes {
        let minutes = check_minutes(minutes)?;
        if minutes != task.minutes {
            task.minutes = minutes;
            changed.push("minutes");
        }
    }
    changed.extend(patch_labels(
        w.conn(),
        &mut task,
        input.category_id,
        input.project_id,
        input.tags,
    )?);

    if changed.is_empty() {
        return Ok(task);
    }
    save(w, &mut task)?;
    note.insert("fields".to_owned(), json!(changed));
    events::record(w, id, EventKind::Updated, actor, serde_json::Value::Object(note))?;
    Ok(task)
}

/// Applies a patch's category, project and tags to `task`, and returns the
/// fields that changed.
#[allow(clippy::option_option, reason = "absent, null or a value, as in the request")]
fn patch_labels(
    conn: &Connection,
    task: &mut Task,
    category_id: Option<Option<String>>,
    project_id: Option<Option<String>>,
    tags: Option<Vec<Slug>>,
) -> AppResult<Vec<&'static str>> {
    let mut changed = Vec::new();
    if let Some(Some(category_id)) = &category_id {
        check_labels(conn, Some(category_id), None)?;
    }
    if patch::apply(&mut task.category_id, category_id) {
        changed.push("category_id");
    }
    if let Some(Some(project_id)) = &project_id {
        check_labels(conn, None, Some(project_id))?;
    }
    if patch::apply(&mut task.project_id, project_id) {
        changed.push("project_id");
    }
    if let Some(tags) = tags {
        let tags = check_tags(tags)?;
        if tags != task.tags {
            task.tags = tags;
            changed.push("tags");
        }
    }
    Ok(changed)
}

/// Marks a task done or open again. Setting the status it already has is a no-op.
///
/// A repeating task isn't closed: completing it moves it to its next
/// occurrence (see [`advance`]). `occurrence`, if given, is the due date the
/// client saw; when the task has already moved past it, nothing changes.
/// Reopening a repeating task with an `occurrence` undoes the completion that
/// moved it from that day, if it was the last thing to move it.
pub fn set_status(
    w: &mut Writer<'_>,
    actor: &str,
    id: &str,
    status: TaskStatus,
    occurrence: Option<&DueDate>,
) -> AppResult<Task> {
    let task = get(w.conn(), id)?;
    if let Some(rule) = task.recurrence.clone()
        && task.status == TaskStatus::Open
    {
        return match status {
            TaskStatus::Done => advance(w, actor, task, &rule, Step::Complete, occurrence),
            TaskStatus::Open => undo_advance(w, actor, task, occurrence),
        };
    }
    if task.status == status {
        return Ok(task);
    }
    close_or_open(w, actor, task, status, EventKind::Completed, json!({}))
}

/// Skips the current occurrence of a repeating task, moving it to the next
/// without counting it as done. `occurrence` works as in [`set_status`].
pub fn skip(w: &mut Writer<'_>, actor: &str, id: &str, occurrence: Option<&DueDate>) -> AppResult<Task> {
    let task = get(w.conn(), id)?;
    let Some(rule) = task.recurrence.clone() else {
        return Err(ValidationError::new("id", "only a repeating task can be skipped").into());
    };
    if task.status == TaskStatus::Done {
        return Ok(task);
    }
    advance(w, actor, task, &rule, Step::Skip, occurrence)
}

/// Sets the status and records it. Closing a task ends its repeating blocks.
fn close_or_open(
    w: &mut Writer<'_>,
    actor: &str,
    mut task: Task,
    status: TaskStatus,
    done_kind: EventKind,
    done_data: serde_json::Value,
) -> AppResult<Task> {
    task.status = status;
    task.completed_at = match status {
        TaskStatus::Done => Some(w.now().clone()),
        TaskStatus::Open => None,
    };
    task.next_due_date = None;
    save(w, &mut task)?;
    let (kind, data) = match status {
        TaskStatus::Done => {
            let today = w.today();
            blocks::end_for_task(w, &task.id, today)?;
            (done_kind, done_data)
        }
        TaskStatus::Open => (EventKind::Reopened, json!({})),
    };
    events::record(w, &task.id, kind, actor, data)?;
    Ok(task)
}

/// Why a repeating task moves on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Complete,
    Skip,
}

/// Moves a repeating task from its current occurrence to the next one.
///
/// On a fixed schedule the next occurrence is the first after both the
/// current one and today, so finishing early waits for the next slot and
/// finishing late doesn't land on a day already gone. An `after done` rule
/// counts from today. The reminder moves by the same number of days, keeping
/// its local clock time, and subtasks reopen and move with it. When the rule
/// has no occurrence left (`until`), the task is closed instead.
fn advance(
    w: &mut Writer<'_>,
    actor: &str,
    mut task: Task,
    rule: &Recurrence,
    step: Step,
    occurrence: Option<&DueDate>,
) -> AppResult<Task> {
    let Some(due) = task.due_date.clone() else {
        return Err(AppError::Corrupt(format!(
            "repeating task {} has no due date",
            task.id
        )));
    };
    if occurrence.is_some_and(|seen| *seen != due) {
        // Another device (or a retry) already moved it on.
        return Ok(task);
    }
    let kind = match step {
        Step::Complete => EventKind::Completed,
        Step::Skip => EventKind::Skipped,
    };
    let today = w.today();
    let next = if rule.is_after_done() {
        rule.next_after_done(today)
    } else {
        rule.next_after(due.date(), due.date().max(today))
    };
    let Some(next) = next else {
        let data = json!({ "occurrence": due, "next": null });
        return close_or_open(w, actor, task, TaskStatus::Done, kind, data);
    };
    let days = i64::from(next.since(due.date()).map_or(0, |span| span.get_days()));
    let zone = w.zone().clone();
    task.due_date = Some(DueDate::from_date(next));
    task.remind_at = task.remind_at.take().map(|at| shift(&at, days, &zone));
    follow_due(&mut task, &zone);
    save(w, &mut task)?;
    task.next_due_date = rule.next_after(next, next).map(DueDate::from_date);
    for mut sub in subtasks(w.conn(), &task.id)? {
        sub.status = TaskStatus::Open;
        sub.completed_at = None;
        sub.due_date = sub.due_date.map(|d| shift_date(&d, days));
        sub.remind_at = sub.remind_at.map(|at| shift(&at, days, &zone));
        follow_due(&mut sub, &zone);
        save(w, &mut sub)?;
    }
    let next = DueDate::from_date(next);
    events::record(
        w,
        &task.id,
        kind,
        actor,
        json!({ "occurrence": due, "next": next }),
    )?;
    Ok(task)
}

/// Undoes the last move of a repeating task, if it moved from `occurrence`
/// to where it is now. Subtasks stay as they are.
fn undo_advance(
    w: &mut Writer<'_>,
    actor: &str,
    mut task: Task,
    occurrence: Option<&DueDate>,
) -> AppResult<Task> {
    let (Some(occurrence), Some(due)) = (occurrence, task.due_date.clone()) else {
        return Ok(task);
    };
    let last = events::for_task(w.conn(), &task.id)?.into_iter().rev().find(|e| {
        matches!(
            e.kind,
            EventKind::Completed | EventKind::Skipped | EventKind::Reopened
        )
    });
    let moved_here = last.is_some_and(|e| {
        e.kind != EventKind::Reopened
            && e.data["occurrence"] == occurrence.as_str()
            && e.data["next"] == due.as_str()
    });
    if !moved_here {
        return Ok(task);
    }
    let days = i64::from(
        occurrence
            .date()
            .since(due.date())
            .map_or(0, |span| span.get_days()),
    );
    let zone = w.zone().clone();
    task.due_date = Some(occurrence.clone());
    task.remind_at = task.remind_at.take().map(|at| shift(&at, days, &zone));
    follow_due(&mut task, &zone);
    save(w, &mut task)?;
    task.next_due_date = task
        .recurrence
        .as_ref()
        .and_then(|rule| rule.next_after(occurrence.date(), occurrence.date()))
        .map(DueDate::from_date);
    events::record(
        w,
        &task.id,
        EventKind::Reopened,
        actor,
        json!({ "occurrence": occurrence }),
    )?;
    Ok(task)
}

/// Where a new or changed rule starts: the due date, or today without one,
/// moved forward to the first day the rule names. Returns that day and the
/// rule anchored to it.
fn start_series(rule: Recurrence, due: Option<&DueDate>, today: Date) -> AppResult<(DueDate, Recurrence)> {
    let from = due.map_or(today, DueDate::date);
    let start = rule
        .first_on_or_after(from)
        .ok_or_else(|| ValidationError::new("recurrence", "ends before its first occurrence"))?;
    Ok((DueDate::from_date(start), rule.anchored(start)))
}

/// The live subtasks of `parent`.
fn subtasks(conn: &Connection, parent: &str) -> AppResult<Vec<Task>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM tasks t WHERE t.parent_id = ?1 AND t.deleted_at IS NULL"
    ))?;
    rows::collect(stmt.query([parent])?, from_row)
}

/// The most minutes a reminder can go off before the due time: four weeks.
const MAX_REMIND_BEFORE: u32 = 40_320;

fn check_remind_before(minutes: u32) -> AppResult<u32> {
    if minutes > MAX_REMIND_BEFORE {
        return Err(
            ValidationError::new("remind_before", "must be at most 40320 minutes (four weeks)").into(),
        );
    }
    Ok(minutes)
}

fn both_reminders() -> AppError {
    ValidationError::new("remind_before", "set remind_at or remind_before, not both").into()
}

fn needs_due_time() -> AppError {
    ValidationError::new("remind_before", "needs a due time").into()
}

/// When a reminder `minutes` before `time` on `date` in `zone` goes off.
fn relative_reminder(date: &DueDate, time: &DueTime, minutes: u32, zone: &TimeZone) -> Option<Timestamp> {
    let due = date.date().to_datetime(time.time()).to_zoned(zone.clone()).ok()?;
    let span = jiff::Span::new().try_minutes(i64::from(minutes)).ok()?;
    due.checked_sub(span)
        .ok()
        .map(|at| Timestamp::from_instant(at.timestamp()))
}

/// Keeps a relative reminder in step with the due date and time. Without a
/// due time there is nothing to count back from, so the reminder goes.
fn follow_due(task: &mut Task, zone: &TimeZone) {
    let Some(minutes) = task.remind_before else {
        return;
    };
    if let (Some(date), Some(time)) = (&task.due_date, &task.due_time) {
        task.remind_at = relative_reminder(date, time, minutes, zone);
    } else {
        task.remind_before = None;
        task.remind_at = None;
    }
}

/// The reminder a new task starts with: the one asked for, or by default one
/// at the due time when there is a due time.
#[allow(clippy::option_option, reason = "absent, null or a value, as in the request")]
fn new_reminder(
    remind_at: Option<Timestamp>,
    remind_before: Option<Option<u32>>,
    due_date: Option<&DueDate>,
    due_time: Option<&DueTime>,
    zone: &TimeZone,
) -> AppResult<(Option<Timestamp>, Option<u32>)> {
    let (remind_at, remind_before) = match (remind_at, remind_before) {
        (Some(_), Some(Some(_))) => return Err(both_reminders()),
        (_, Some(Some(minutes))) => (None, Some(check_remind_before(minutes)?)),
        (at, Some(None)) => (at, None),
        (Some(at), None) => (Some(at), None),
        (None, None) => (None, due_time.is_some().then_some(0)),
    };
    let Some(minutes) = remind_before else {
        return Ok((remind_at, None));
    };
    match (due_date, due_time) {
        (Some(date), Some(time)) => Ok((relative_reminder(date, time, minutes, zone), Some(minutes))),
        _ => Err(needs_due_time()),
    }
}

/// Applies a patch's reminder fields to `task`, whose due date and time are
/// already patched, and returns the fields that changed. A task that gains a
/// due time, with no reminder and none in the patch, is reminded at it.
#[allow(clippy::option_option, reason = "absent, null or a value, as in the request")]
fn patch_reminder(
    task: &mut Task,
    remind_at: Option<Option<Timestamp>>,
    remind_before: Option<Option<u32>>,
    had_due_time: bool,
    zone: &TimeZone,
) -> AppResult<Vec<&'static str>> {
    let (old_at, old_before) = (task.remind_at.clone(), task.remind_before);
    match (remind_at, remind_before) {
        (Some(Some(_)), Some(Some(_))) => return Err(both_reminders()),
        (_, Some(Some(minutes))) => {
            if task.due_time.is_none() {
                return Err(needs_due_time());
            }
            task.remind_before = Some(check_remind_before(minutes)?);
        }
        (Some(Some(at)), _) => {
            task.remind_at = Some(at);
            task.remind_before = None;
        }
        (Some(None), _) | (None, Some(None)) => {
            task.remind_at = None;
            task.remind_before = None;
        }
        (None, None) => {
            if !had_due_time && task.due_time.is_some() && task.remind_at.is_none() {
                task.remind_before = Some(0);
            }
        }
    }
    follow_due(task, zone);
    let mut changed = Vec::new();
    if task.remind_at != old_at {
        changed.push("remind_at");
    }
    if task.remind_before != old_before {
        changed.push("remind_before");
    }
    Ok(changed)
}

/// `at` moved by `days` calendar days, keeping its local clock time in `zone`
/// (so a 9:00 reminder stays at 9:00 across a daylight-saving change).
fn shift(at: &Timestamp, days: i64, zone: &TimeZone) -> Timestamp {
    let zoned = at.instant().to_zoned(zone.clone());
    jiff::Span::new()
        .try_days(days)
        .ok()
        .and_then(|span| zoned.checked_add(span).ok())
        .map_or_else(|| at.clone(), |moved| Timestamp::from_instant(moved.timestamp()))
}

fn shift_date(date: &DueDate, days: i64) -> DueDate {
    jiff::Span::new()
        .try_days(days)
        .ok()
        .and_then(|span| date.date().checked_add(span).ok())
        .map_or_else(|| date.clone(), DueDate::from_date)
}

/// Moves a task to another place: another list, under another parent, or
/// after another sibling. Subtasks follow their parent to a new list.
pub fn move_to(w: &mut Writer<'_>, actor: &str, id: &str, input: &MoveTask) -> AppResult<Task> {
    let mut task = get(w.conn(), id)?;
    let list_id = match input.list_id.as_deref() {
        Some(list_id) => lists::get(w.conn(), list_id)?.id,
        None => task.list_id.clone(),
    };
    let parent_id = match input.parent_id.as_deref() {
        Some(parent_id) if parent_id == id => {
            return Err(ValidationError::new("parent_id", "a task can't be its own parent").into());
        }
        Some(parent_id) => {
            if task.recurrence.is_some() {
                return Err(
                    ValidationError::new("parent_id", "a repeating task can't become a subtask").into(),
                );
            }
            if has_subtasks(w.conn(), id)? {
                return Err(
                    ValidationError::new("parent_id", "a task with subtasks can't become a subtask").into(),
                );
            }
            Some(check_parent(w.conn(), parent_id, Some(&list_id))?.id)
        }
        None => None,
    };
    let slot = match input.after.as_deref() {
        Some(after) if after == id => {
            return Err(ValidationError::new("after", "a task can't be placed after itself").into());
        }
        Some(after) => Slot::After(after),
        None => Slot::First,
    };
    task.position = position_for(w, &list_id, parent_id.as_deref(), Some(id), &slot)?;

    let list_changed = list_id != task.list_id;
    task.list_id.clone_from(&list_id);
    task.parent_id.clone_from(&parent_id);
    save(w, &mut task)?;
    if list_changed {
        w.conn().execute(
            "UPDATE tasks SET list_id = ?2, updated_at = ?3, rev = ?4
             WHERE parent_id = ?1 AND deleted_at IS NULL",
            params![id, list_id, task.updated_at.as_str(), task.rev],
        )?;
    }
    events::record(
        w,
        id,
        EventKind::Moved,
        actor,
        json!({ "list_id": list_id, "parent_id": parent_id, "after": input.after }),
    )?;
    Ok(task)
}

/// Deletes a task and its subtasks, and their time blocks.
pub fn delete(w: &mut Writer<'_>, actor: &str, id: &str) -> AppResult<()> {
    get(w.conn(), id)?;
    let rev = w.rev()?;
    let now = w.now().as_str().to_owned();
    w.conn().execute(
        "UPDATE blocks SET deleted_at = ?2, updated_at = ?2, rev = ?3
         WHERE deleted_at IS NULL
           AND task_id IN (SELECT id FROM tasks WHERE id = ?1 OR parent_id = ?1)",
        params![id, now, rev],
    )?;
    w.conn().execute(
        "UPDATE tasks SET deleted_at = ?2, updated_at = ?2, rev = ?3
         WHERE (id = ?1 OR parent_id = ?1) AND deleted_at IS NULL",
        params![id, now, rev],
    )?;
    events::record(w, id, EventKind::Deleted, actor, json!({}))?;
    Ok(())
}
