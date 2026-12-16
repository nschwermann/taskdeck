//! Task lists, and template lists with their routines.
//!
//! Rules enforced here:
//! * At least one list that isn't a template always exists: the inbox, where
//!   tasks go when no list is named. So the last one can't be deleted or
//!   become a template.
//! * Only a template has a routine rule or a start time, and the rule can't
//!   be `after done` (a routine isn't completed).
//! * Setting or changing the rule starts the routine on the first day it
//!   names from today, or from tomorrow if it already ran today, so a
//!   changed rule never runs twice in one day. Running is in
//!   [`super::templates`].

use jiff::civil::Date;
use rusqlite::{Connection, OptionalExtension, Row, params};
use taskdeck_core::api::{List, ListPatch, NewList};
use taskdeck_core::{DueDate, DueTime, Recurrence, ValidationError, ordering, text};

use super::rows::{self, col};
use super::{Writer, new_id};
use crate::error::{AppError, AppResult};

const COLUMNS: &str = "id, name, position, template, recurrence, start_time, next_run, \
    created_at, updated_at, deleted_at, rev";

fn from_row(row: &Row<'_>) -> AppResult<List> {
    Ok(List {
        id: col(row, "id")?,
        name: col(row, "name")?,
        position: col(row, "position")?,
        template: col(row, "template")?,
        recurrence: rows::opt_recurrence(row, "recurrence")?,
        start_time: rows::opt_due_time(row, "start_time")?,
        next_run: rows::opt_due_date(row, "next_run")?,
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

/// The inbox: the first live list that isn't a template, where tasks go when
/// no list is named.
pub fn first(conn: &Connection) -> AppResult<List> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM lists WHERE deleted_at IS NULL AND template = 0
         ORDER BY position, id LIMIT 1"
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

/// Live routines due to run on or before `today`, in list order.
pub fn routines_due(conn: &Connection, today: &DueDate) -> AppResult<Vec<List>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM lists
         WHERE next_run IS NOT NULL AND next_run <= ?1 AND deleted_at IS NULL
         ORDER BY position, id"
    ))?;
    rows::collect(stmt.query([today.as_str()])?, from_row)
}

/// Whether any routine is due to run on or before `today`: one lookup in an
/// index, so asking on every read costs next to nothing.
pub fn any_routine_due(conn: &Connection, today: &DueDate) -> AppResult<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM lists
             WHERE next_run IS NOT NULL AND next_run <= ?1 AND deleted_at IS NULL)",
        [today.as_str()],
        |row| row.get(0),
    )?)
}

/// The last day the routine `id` applied itself, if it ever did.
fn last_run(conn: &Connection, id: &str) -> AppResult<Option<DueDate>> {
    let text: Option<String> = conn
        .query_row("SELECT last_run FROM lists WHERE id = ?1", [id], |row| row.get(0))
        .optional()?
        .flatten();
    Ok(text.and_then(|day| DueDate::parse(&day).ok()))
}

/// How many live lists other than `except` aren't templates.
fn other_ordinary_lists(conn: &Connection, except: &str) -> AppResult<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM lists WHERE deleted_at IS NULL AND template = 0 AND id <> ?1",
        [except],
        |row| row.get(0),
    )?)
}

// ---------------------------------------------------------------------------
// Validation

fn check_rule(rule: Recurrence) -> AppResult<Recurrence> {
    if rule.is_after_done() {
        return Err(ValidationError::new("recurrence", "a routine can't repeat `after done`").into());
    }
    Ok(rule)
}

fn needs_template(field: &'static str) -> AppError {
    ValidationError::new(field, "only a template list can have one").into()
}

/// The first day a routine runs: the first its rule names from today, or
/// from tomorrow if it already ran today. Returns that day and the rule
/// anchored to it.
fn start_routine(
    rule: Recurrence,
    today: Date,
    last_run: Option<&DueDate>,
) -> AppResult<(DueDate, Recurrence)> {
    let from = if last_run.is_some_and(|last| last.date() >= today) {
        today.tomorrow().unwrap_or(today)
    } else {
        today
    };
    let start = rule
        .first_on_or_after(from)
        .ok_or_else(|| ValidationError::new("recurrence", "ends before its first occurrence"))?;
    Ok((DueDate::from_date(start), rule.anchored(start)))
}

// ---------------------------------------------------------------------------
// Writing

fn save(w: &mut Writer<'_>, list: &mut List) -> AppResult<()> {
    list.rev = w.rev()?;
    list.updated_at = w.now().clone();
    w.conn().execute(
        "UPDATE lists SET name = ?2, template = ?3, recurrence = ?4, start_time = ?5, next_run = ?6,
             updated_at = ?7, rev = ?8
         WHERE id = ?1",
        params![
            list.id,
            list.name,
            list.template,
            list.recurrence.as_ref().map(ToString::to_string),
            list.start_time.as_ref().map(DueTime::as_str),
            list.next_run.as_ref().map(DueDate::as_str),
            list.updated_at.as_str(),
            list.rev,
        ],
    )?;
    Ok(())
}

/// Creates an ordinary list called `name` at the end.
pub fn create(w: &mut Writer<'_>, name: &str) -> AppResult<List> {
    create_new(
        w,
        NewList {
            name: name.to_owned(),
            ..NewList::default()
        },
    )
}

/// Creates a list at the end: ordinary, a template, or a routine.
pub fn create_new(w: &mut Writer<'_>, input: NewList) -> AppResult<List> {
    let name = text::title("name", &input.name)?;
    let template = input.template.unwrap_or(false);
    if !template && input.recurrence.is_some() {
        return Err(needs_template("recurrence"));
    }
    if !template && input.start_time.is_some() {
        return Err(needs_template("start_time"));
    }
    let (next_run, recurrence) = match input.recurrence {
        Some(rule) => {
            let (next, rule) = start_routine(check_rule(rule)?, w.today(), None)?;
            (Some(next), Some(rule))
        }
        None => (None, None),
    };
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
        "INSERT INTO lists (id, name, position, template, recurrence, start_time, next_run,
             created_at, updated_at, rev)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9)",
        params![
            id,
            name,
            position,
            template,
            recurrence.as_ref().map(ToString::to_string),
            input.start_time.as_ref().map(DueTime::as_str),
            next_run.as_ref().map(DueDate::as_str),
            w.now().as_str(),
            rev
        ],
    )?;
    get(w.conn(), &id)
}

/// Applies a partial update.
pub fn update(w: &mut Writer<'_>, id: &str, patch: ListPatch) -> AppResult<List> {
    let mut list = get(w.conn(), id)?;
    let before = list.clone();
    if let Some(name) = patch.name {
        list.name = text::title("name", &name)?;
    }
    if let Some(template) = patch.template {
        if template && !list.template && other_ordinary_lists(w.conn(), id)? == 0 {
            return Err(AppError::Conflict(
                "the last list that isn't a template can't become one".to_owned(),
            ));
        }
        list.template = template;
    }
    if list.template {
        match patch.recurrence {
            Some(Some(rule)) => {
                let rule = check_rule(rule)?;
                // Sending back the rule as stored changes nothing.
                if list.recurrence.as_ref() != Some(&rule) {
                    let ran = last_run(w.conn(), id)?;
                    let (next, rule) = start_routine(rule, w.today(), ran.as_ref())?;
                    list.next_run = Some(next);
                    list.recurrence = Some(rule);
                }
            }
            Some(None) => {
                list.recurrence = None;
                list.next_run = None;
            }
            None => {}
        }
        if let Some(start_time) = patch.start_time {
            list.start_time = start_time;
        }
    } else {
        // Not (or no longer) a template: no routine.
        if matches!(patch.recurrence, Some(Some(_))) {
            return Err(needs_template("recurrence"));
        }
        if matches!(patch.start_time, Some(Some(_))) {
            return Err(needs_template("start_time"));
        }
        list.recurrence = None;
        list.start_time = None;
        list.next_run = None;
    }
    if list == before {
        return Ok(list);
    }
    save(w, &mut list)?;
    Ok(list)
}

/// Records that the routine `list` ran on `today` (when `applied`, it copied
/// its tasks), and moves `next_run` to its next day after `today`, or clears
/// it when the rule has run out.
pub fn advance_routine(w: &mut Writer<'_>, list: &mut List, today: Date, applied: bool) -> AppResult<()> {
    let next = match (&list.recurrence, &list.next_run) {
        (Some(rule), Some(base)) => rule.next_after(base.date(), today).map(DueDate::from_date),
        _ => None,
    };
    list.next_run = next;
    save(w, list)?;
    if applied {
        w.conn().execute(
            "UPDATE lists SET last_run = ?2 WHERE id = ?1",
            params![list.id, DueDate::from_date(today).as_str()],
        )?;
    }
    Ok(())
}

/// Deletes a list and every task in it. The last list that isn't a template
/// can't be deleted.
pub fn delete(w: &mut Writer<'_>, id: &str) -> AppResult<()> {
    let list = get(w.conn(), id)?;
    let live: i64 = w
        .conn()
        .query_row("SELECT COUNT(*) FROM lists WHERE deleted_at IS NULL", [], |row| {
            row.get(0)
        })?;
    if live <= 1 {
        return Err(AppError::Conflict("the last list can't be deleted".to_owned()));
    }
    if !list.template && other_ordinary_lists(w.conn(), id)? == 0 {
        return Err(AppError::Conflict(
            "the last list that isn't a template can't be deleted".to_owned(),
        ));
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
