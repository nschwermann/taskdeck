//! Time blocks: time set aside to work on a task, or on nothing in particular.
//!
//! Rules enforced here:
//! * A block ends by midnight, and lasts 5 minutes to a day.
//! * A block belongs to a live task, or stands alone with a title.
//! * A repeating block starts on a day its rule names, and its rule can't be
//!   `after done` (a block isn't completed).
//! * When its task is done, a repeating block ends that day: the occurrences
//!   already past stay as a record.
//!
//! Repeating blocks are stored once; [`agenda`] expands them into days.

use jiff::civil::Date;
use rusqlite::{Connection, Row, params};
use taskdeck_core::api::{
    Agenda, AgendaBlock, AgendaQuery, Block, BlockPatch, BlockQuery, NewBlock, Task, TaskStatus,
};
use taskdeck_core::{DueDate, DueTime, Recurrence, Timestamp, ValidationError, patch, text};

use super::rows::{self, col};
use super::{Writer, new_id, tasks};
use crate::error::{AppError, AppResult};

/// The priority whose blocks are protected unless a block says otherwise.
pub const PROTECTED_PRIORITY: u8 = 3;

/// The most days one agenda covers.
pub const MAX_AGENDA_DAYS: i32 = 62;

/// The most days one repeating block can skip.
pub const MAX_EXCEPTIONS: usize = 366;

const MINUTES_PER_DAY: u16 = 24 * 60;

/// Every column, plus the linked task's title, priority and status.
const COLUMNS: &str = "b.id, b.task_id, b.title, b.date, b.start, b.minutes, b.protected, \
    b.recurrence, b.exceptions, b.created_by, b.created_at, b.updated_at, b.deleted_at, b.rev, \
    t.title AS task_title, t.priority AS task_priority, t.status AS task_status";

const FROM: &str = "FROM blocks b LEFT JOIN tasks t ON t.id = b.task_id AND t.deleted_at IS NULL";

/// A block with what it shows of its task.
struct Joined {
    block: Block,
    task_title: Option<String>,
    task_priority: u8,
    task_done: bool,
}

fn from_row(row: &Row<'_>) -> AppResult<Joined> {
    let task_priority: Option<u8> = col(row, "task_priority")?;
    let protected: Option<bool> = col(row, "protected")?;
    let minutes: u16 = col(row, "minutes")?;
    let block = Block {
        id: col(row, "id")?,
        task_id: col(row, "task_id")?,
        title: col(row, "title")?,
        date: rows::due_date(row, "date")?,
        start: rows::due_time(row, "start")?,
        minutes,
        protected,
        is_protected: resolve_protected(protected, task_priority),
        recurrence: rows::opt_recurrence(row, "recurrence")?,
        exceptions: rows::json(row, "exceptions")?,
        created_by: col(row, "created_by")?,
        created_at: rows::timestamp(row, "created_at")?,
        updated_at: rows::timestamp(row, "updated_at")?,
        deleted_at: rows::opt_timestamp(row, "deleted_at")?,
        rev: col(row, "rev")?,
    };
    let task_status: Option<String> = col(row, "task_status")?;
    Ok(Joined {
        block,
        task_title: col(row, "task_title")?,
        task_priority: task_priority.unwrap_or(0),
        task_done: task_status.as_deref() == Some(TaskStatus::Done.as_str()),
    })
}

/// Whether a block's time is protected: as set, or else when its task is
/// high priority.
pub fn resolve_protected(protected: Option<bool>, task_priority: Option<u8>) -> bool {
    protected.unwrap_or_else(|| task_priority.is_some_and(|p| p >= PROTECTED_PRIORITY))
}

// ---------------------------------------------------------------------------
// Reading

/// The live block `id`.
pub fn get(conn: &Connection, id: &str) -> AppResult<Block> {
    get_row(conn, id).map(|row| row.block)
}

fn get_row(conn: &Connection, id: &str) -> AppResult<Joined> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} {FROM} WHERE b.id = ?1 AND b.deleted_at IS NULL"
    ))?;
    rows::first(stmt.query([id])?, from_row)?.ok_or(AppError::NotFound("block"))
}

/// Live blocks matching `query`, by first day and start time.
pub fn list(conn: &Connection, query: &BlockQuery) -> AppResult<Vec<Block>> {
    let from = query.from.as_ref().map(DueDate::date);
    let to = query.to.as_ref().map(DueDate::date);
    Ok(live(conn, query.task_id.as_deref())?
        .into_iter()
        .map(|row| row.block)
        .filter(|block| match (from, to) {
            (None, None) => true,
            (from, to) => !days(block, from.unwrap_or(Date::MIN), to.unwrap_or(Date::MAX)).is_empty(),
        })
        .collect())
}

fn live(conn: &Connection, task_id: Option<&str>) -> AppResult<Vec<Joined>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} {FROM}
         WHERE b.deleted_at IS NULL AND (?1 IS NULL OR b.task_id = ?1)
         ORDER BY b.date, b.start, b.id"
    ))?;
    rows::collect(stmt.query([task_id])?, from_row)
}

/// Every block written after `rev`, deleted ones included.
pub fn changed_since(conn: &Connection, rev: i64) -> AppResult<Vec<Block>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM blocks b LEFT JOIN tasks t ON t.id = b.task_id
         WHERE b.rev > ?1 ORDER BY b.rev"
    ))?;
    Ok(rows::collect(stmt.query([rev])?, from_row)?
        .into_iter()
        .map(|row| row.block)
        .collect())
}

/// The days from `from` to `to` that `block` happens on.
fn days(block: &Block, from: Date, to: Date) -> Vec<Date> {
    let first = block.date.date();
    match &block.recurrence {
        None => {
            if (from..=to).contains(&first) {
                vec![first]
            } else {
                Vec::new()
            }
        }
        Some(rule) => rule
            .occurrences(first, from, to)
            .into_iter()
            .filter(|day| !block.exceptions.iter().any(|skipped| skipped.date() == *day))
            .collect(),
    }
}

/// The days `query` asks for: `from` (default `today`) to `to` (default
/// `from`), at most [`MAX_AGENDA_DAYS`] apart.
pub fn agenda_range(query: &AgendaQuery, today: Date) -> AppResult<(Date, Date)> {
    let from = query.from.as_ref().map_or(today, DueDate::date);
    let to = query.to.as_ref().map_or(from, DueDate::date);
    if to < from {
        return Err(ValidationError::new("to", "must not be before `from`").into());
    }
    let span = to.since(from).map_or(i32::MAX, |span| span.get_days());
    if span > MAX_AGENDA_DAYS {
        return Err(
            ValidationError::new("to", format!("at most {MAX_AGENDA_DAYS} days after `from`")).into(),
        );
    }
    Ok((from, to))
}

/// The plan for `query`'s days: each block occurrence, what's due, and,
/// when the range includes `today`, what's overdue. Calendar events are
/// added by the caller (see [`crate::gcal`]).
pub fn agenda(conn: &Connection, query: &AgendaQuery, today: Date) -> AppResult<Agenda> {
    let (from, to) = agenda_range(query, today)?;

    let mut blocks = Vec::new();
    for row in live(conn, None)? {
        for day in days(&row.block, from, to) {
            let block = &row.block;
            let title = if block.title.is_empty() {
                row.task_title.clone().unwrap_or_default()
            } else {
                block.title.clone()
            };
            blocks.push(AgendaBlock {
                block_id: block.id.clone(),
                date: DueDate::from_date(day),
                start: block.start.clone(),
                end: end_time(&block.start, block.minutes),
                minutes: block.minutes,
                title,
                task_id: block.task_id.clone(),
                priority: row.task_priority,
                done: row.task_done,
                is_protected: block.is_protected,
                repeats: block.recurrence.is_some(),
                clashes: Vec::new(),
            });
        }
    }
    blocks.sort_by(|a, b| (&a.date, &a.start, &a.title).cmp(&(&b.date, &b.start, &b.title)));

    let from_due = DueDate::from_date(from);
    let to_due = DueDate::from_date(to);
    let open = tasks::open_due_by(conn, &to_due)?;
    let (overdue, due): (Vec<Task>, Vec<Task>) = open
        .into_iter()
        .partition(|task| task.due_date.as_ref().is_some_and(|d| *d < from_due));
    let includes_today = (from..=to).contains(&today);
    Ok(Agenda {
        from: from_due,
        to: to_due,
        today: DueDate::from_date(today),
        blocks,
        due,
        overdue: if includes_today { overdue } else { Vec::new() },
        events: Vec::new(),
        calendar_error: None,
    })
}

/// A block as it is written to Google Calendar.
#[derive(Debug, Clone)]
pub struct CalendarBlock {
    /// The block, deleted or not.
    pub block: Block,
    /// Its task's title, if it has a live task.
    pub task_title: Option<String>,
    /// The Google event it was written as, if any.
    pub event_id: Option<String>,
    /// A hash of what was written.
    pub hash: Option<String>,
}

/// Every live block, and every deleted one still written to Google.
pub fn for_calendar(conn: &Connection) -> AppResult<Vec<CalendarBlock>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS}, b.gcal_event_id, b.gcal_hash {FROM}
         WHERE b.deleted_at IS NULL OR b.gcal_event_id IS NOT NULL
         ORDER BY b.date, b.start, b.id"
    ))?;
    rows::collect(stmt.query([])?, |row| {
        let joined = from_row(row)?;
        Ok(CalendarBlock {
            block: joined.block,
            task_title: joined.task_title,
            event_id: col(row, "gcal_event_id")?,
            hash: col(row, "gcal_hash")?,
        })
    })
}

/// The last day `block` happens on, or `None` if it repeats with no end.
pub fn last_day(block: &Block) -> Option<Date> {
    match &block.recurrence {
        None => Some(block.date.date()),
        Some(rule) => rule.until().map(DueDate::date),
    }
}

/// `HH:MM` `minutes` after `start`, or `24:00` at midnight.
fn end_time(start: &DueTime, minutes: u16) -> String {
    let total = start_minutes(start) + minutes;
    format!("{:02}:{:02}", total / 60, total % 60)
}

fn start_minutes(start: &DueTime) -> u16 {
    let time = start.time();
    u16::try_from(time.hour()).unwrap_or(0) * 60 + u16::try_from(time.minute()).unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Validation

fn check_length(start: &DueTime, minutes: u16) -> AppResult<()> {
    if !(5..=MINUTES_PER_DAY).contains(&minutes) {
        return Err(ValidationError::new("minutes", "must be 5 to 1440").into());
    }
    if start_minutes(start) + minutes > MINUTES_PER_DAY {
        return Err(ValidationError::new("minutes", "a block must end by midnight").into());
    }
    Ok(())
}

fn check_task(conn: &Connection, task_id: &str) -> AppResult<()> {
    tasks::get(conn, task_id).map(drop).map_err(|e| match e {
        AppError::NotFound(_) => ValidationError::new("task_id", "no such task").into(),
        other => other,
    })
}

fn check_title(title: &str, task_id: Option<&str>) -> AppResult<String> {
    if title.trim().is_empty() {
        if task_id.is_none() {
            return Err(ValidationError::new("title", "a block without a task needs a title").into());
        }
        return Ok(String::new());
    }
    Ok(text::title("title", title)?)
}

/// The first day a repeating block happens on, and its rule anchored there.
fn start_series(rule: Recurrence, date: &DueDate) -> AppResult<(DueDate, Recurrence)> {
    if rule.is_after_done() {
        return Err(ValidationError::new("recurrence", "a block can't repeat `after done`").into());
    }
    let start = rule
        .first_on_or_after(date.date())
        .ok_or_else(|| ValidationError::new("recurrence", "ends before its first occurrence"))?;
    Ok((DueDate::from_date(start), rule.anchored(start)))
}

// ---------------------------------------------------------------------------
// Writing

fn save(w: &mut Writer<'_>, block: &mut Block) -> AppResult<()> {
    block.rev = w.rev()?;
    block.updated_at = w.now().clone();
    w.conn().execute(
        "UPDATE blocks SET task_id = ?2, title = ?3, date = ?4, start = ?5, minutes = ?6,
             protected = ?7, recurrence = ?8, exceptions = ?9, updated_at = ?10,
             deleted_at = ?11, rev = ?12
         WHERE id = ?1",
        params![
            block.id,
            block.task_id,
            block.title,
            block.date.as_str(),
            block.start.as_str(),
            block.minutes,
            block.protected,
            block.recurrence.as_ref().map(ToString::to_string),
            serde_json::to_string(&block.exceptions).expect("dates always serialize"),
            block.updated_at.as_str(),
            block.deleted_at.as_ref().map(Timestamp::as_str),
            block.rev,
        ],
    )?;
    Ok(())
}

/// Creates a block.
pub fn create(w: &mut Writer<'_>, actor: &str, input: NewBlock) -> AppResult<Block> {
    if let Some(task_id) = &input.task_id {
        check_task(w.conn(), task_id)?;
    }
    let title = check_title(input.title.as_deref().unwrap_or(""), input.task_id.as_deref())?;
    check_length(&input.start, input.minutes)?;
    let (date, recurrence) = match input.recurrence {
        Some(rule) => {
            let (date, rule) = start_series(rule, &input.date)?;
            (date, Some(rule))
        }
        None => (input.date, None),
    };
    let id = new_id();
    let rev = w.rev()?;
    let now = w.now().as_str().to_owned();
    w.conn().execute(
        "INSERT INTO blocks (id, task_id, title, date, start, minutes, protected, recurrence,
             created_by, created_at, updated_at, rev)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, ?11)",
        params![
            id,
            input.task_id,
            title,
            date.as_str(),
            input.start.as_str(),
            input.minutes,
            input.protected,
            recurrence.as_ref().map(ToString::to_string),
            actor,
            now,
            rev,
        ],
    )?;
    get(w.conn(), &id)
}

/// Applies a partial update.
pub fn update(w: &mut Writer<'_>, id: &str, input: BlockPatch) -> AppResult<Block> {
    let mut block = get(w.conn(), id)?;
    let before = block.clone();
    if let Some(Some(task_id)) = &input.task_id {
        check_task(w.conn(), task_id)?;
    }
    patch::apply(&mut block.task_id, input.task_id);
    if let Some(title) = input.title {
        block.title = title;
    }
    block.title = check_title(&block.title, block.task_id.as_deref())?;
    if let Some(date) = input.date {
        block.date = date;
    }
    if let Some(start) = input.start {
        block.start = start;
    }
    if let Some(minutes) = input.minutes {
        block.minutes = minutes;
    }
    check_length(&block.start, block.minutes)?;
    patch::apply(&mut block.protected, input.protected);
    patch::apply(&mut block.recurrence, input.recurrence);
    if let Some(rule) = block.recurrence.take() {
        let (date, rule) = start_series(rule, &block.date)?;
        block.date = date;
        block.recurrence = Some(rule);
    } else {
        block.exceptions.clear();
    }
    if block == before {
        return Ok(block);
    }
    save(w, &mut block)?;
    get(w.conn(), id)
}

/// Deletes a block.
pub fn delete(w: &mut Writer<'_>, id: &str) -> AppResult<()> {
    let mut block = get(w.conn(), id)?;
    block.deleted_at = Some(w.now().clone());
    save(w, &mut block)
}

/// Skips one day of a repeating block.
pub fn skip(w: &mut Writer<'_>, id: &str, date: &DueDate) -> AppResult<Block> {
    let mut block = get(w.conn(), id)?;
    if block.recurrence.is_none() {
        return Err(
            ValidationError::new("id", "only a repeating block can skip a day; delete this one").into(),
        );
    }
    if days(&block, date.date(), date.date()).is_empty() {
        return Err(ValidationError::new("date", "the block doesn't happen that day").into());
    }
    if block.exceptions.len() >= MAX_EXCEPTIONS {
        return Err(ValidationError::new("date", format!("at most {MAX_EXCEPTIONS} skipped days")).into());
    }
    block.exceptions.push(date.clone());
    block.exceptions.sort();
    save(w, &mut block)?;
    get(w.conn(), id)
}

/// Ends the task's repeating blocks on `today`, its last day; a series that
/// hasn't started yet is deleted.
pub fn end_for_task(w: &mut Writer<'_>, task_id: &str, today: Date) -> AppResult<()> {
    let last = DueDate::from_date(today);
    for row in live(w.conn(), Some(task_id))? {
        let mut block = row.block;
        let Some(rule) = block.recurrence.clone() else {
            continue;
        };
        if block.date > last {
            block.deleted_at = Some(w.now().clone());
        } else if rule.until().is_none_or(|until| *until > last) {
            block.recurrence = Some(rule.with_until(Some(last.clone())));
        } else {
            continue;
        }
        save(w, &mut block)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn end_times_run_to_midnight() {
        let nine = DueTime::parse("09:00").unwrap();
        assert_eq!(end_time(&nine, 90), "10:30");
        assert_eq!(end_time(&DueTime::parse("00:00").unwrap(), 1440), "24:00");
    }

    #[test]
    fn protection_follows_the_task_unless_set() {
        assert!(resolve_protected(None, Some(3)));
        assert!(!resolve_protected(None, Some(2)));
        assert!(!resolve_protected(None, None));
        assert!(resolve_protected(Some(true), None));
        assert!(!resolve_protected(Some(false), Some(3)));
    }
}
