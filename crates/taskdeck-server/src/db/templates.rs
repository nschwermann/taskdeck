//! Templates and routines: copying a template list's tasks onto a day.
//!
//! A template is a list marked `template`, built from ordinary tasks and
//! subtasks. [`apply`] copies its open top-level tasks, in order, with their
//! open subtasks, into another list, due on the day asked for; given a start
//! time it also lays out a time block for each copy, one after another.
//!
//! A routine is a template with a repeat rule. Nothing runs it on a timer:
//! [`catch_up`] runs any routine whose `next_run` has come, lazily, before
//! the reads that show tasks (`/v1/changes`, `/v1/agenda`, `/v1/tasks` and
//! their MCP tools). One indexed lookup answers "nothing to do" on every other
//! request, so it costs no thread, no task and next to no time. A run deletes
//! the routine's earlier copies that are still open and overdue, applies the
//! template for today if the rule names today, and moves `next_run` past
//! today, all in one transaction, so two requests at once can't run it twice.
//! Days missed while nobody asked are not back-filled.

use std::collections::HashMap;

use jiff::civil::Date;
use rusqlite::params;
use taskdeck_core::api::{Applied, ApplyTemplate, List, NewBlock, NewTask, StatusFilter, Task, TaskQuery};
use taskdeck_core::{DueDate, DueTime, ValidationError};

use super::{Db, Writer, blocks, lists, tasks};
use crate::error::AppResult;

/// The name a routine's own changes are recorded under.
pub const ACTOR: &str = "routine";

/// How long a block lasts for a task without a length estimate.
pub const DEFAULT_BLOCK_MINUTES: u16 = 30;

const MINUTES_PER_DAY: u16 = 24 * 60;

/// Copies the template `template_id` onto `input.date`, as `actor`.
pub fn apply(
    w: &mut Writer<'_>,
    actor: &str,
    template_id: &str,
    input: &ApplyTemplate,
) -> AppResult<Applied> {
    let template = lists::get(w.conn(), template_id)?;
    if !template.template {
        return Err(ValidationError::new("id", "is not a template list").into());
    }
    let target = match &input.list_id {
        Some(list_id) => {
            let list = lists::get(w.conn(), list_id)?;
            if list.template {
                return Err(
                    ValidationError::new("list_id", "is a template; apply into an ordinary list").into(),
                );
            }
            list
        }
        None => lists::first(w.conn())?,
    };
    copy(
        w,
        actor,
        &template,
        &target.id,
        &input.date,
        input.start.as_ref(),
        None,
    )
}

/// Copies `template`'s open tasks into `list_id`, due on `date`, with blocks
/// from `start` if given. `routine_id` marks the copies of a routine's run.
fn copy(
    w: &mut Writer<'_>,
    actor: &str,
    template: &List,
    list_id: &str,
    date: &DueDate,
    start: Option<&DueTime>,
    routine_id: Option<&str>,
) -> AppResult<Applied> {
    let items = tasks::list(
        w.conn(),
        &TaskQuery {
            list_id: Some(template.id.clone()),
            status: Some(StatusFilter::Open),
            ..TaskQuery::default()
        },
    )?;
    let (tops, subs): (Vec<Task>, Vec<Task>) = items.into_iter().partition(|t| t.parent_id.is_none());
    let mut children: HashMap<String, Vec<Task>> = HashMap::new();
    for sub in subs {
        if let Some(parent) = sub.parent_id.clone() {
            children.entry(parent).or_default().push(sub);
        }
    }

    // A new top-level task goes first in its list, so copying the last item
    // first leaves the copies in the template's order.
    let mut groups: Vec<(Task, Task, Vec<Task>)> = Vec::with_capacity(tops.len());
    for item in tops.into_iter().rev() {
        let input = NewTask {
            list_id: Some(list_id.to_owned()),
            ..copy_of(&item, Some(date))
        };
        let top = tasks::create_copy(w, actor, input, &template.id, routine_id)?;
        let mut copied = Vec::new();
        for sub in children.remove(&item.id).unwrap_or_default() {
            // A subtask is due on the day only if the template's one is dated.
            let due = sub.due_date.as_ref().map(|_| date);
            let input = NewTask {
                parent_id: Some(top.id.clone()),
                ..copy_of(&sub, due)
            };
            copied.push(tasks::create_copy(w, actor, input, &template.id, routine_id)?);
        }
        groups.push((item, top, copied));
    }
    groups.reverse();

    let mut made_blocks = Vec::new();
    if let Some(start) = start {
        let mut at = minutes_of(start);
        for (item, top, _) in &groups {
            if item.due_time.is_some() {
                continue;
            }
            let length = item.minutes.unwrap_or(DEFAULT_BLOCK_MINUTES);
            if at + length > MINUTES_PER_DAY {
                break;
            }
            let block = blocks::create(
                w,
                actor,
                NewBlock {
                    task_id: Some(top.id.clone()),
                    title: None,
                    date: date.clone(),
                    start: time_of(at),
                    minutes: length,
                    protected: None,
                    recurrence: None,
                },
            )?;
            made_blocks.push(block);
            at += length;
        }
    }

    let tasks = groups
        .into_iter()
        .flat_map(|(_, top, subs)| std::iter::once(top).chain(subs))
        .collect();
    Ok(Applied {
        tasks,
        blocks: made_blocks,
    })
}

/// The body that creates a copy of `item`, due on `date` (if any) at the
/// item's own due time. Reminders relative to the due time come along; a
/// fixed one doesn't, and neither does the repeat rule.
fn copy_of(item: &Task, date: Option<&DueDate>) -> NewTask {
    let due_time = date.and(item.due_time.clone());
    NewTask {
        title: item.title.clone(),
        notes: Some(item.notes.clone()),
        due_date: date.cloned(),
        remind_before: Some(due_time.as_ref().and(item.remind_before)),
        due_time,
        priority: Some(item.priority),
        minutes: item.minutes,
        category_id: item.category_id.clone(),
        project_id: item.project_id.clone(),
        tags: Some(item.tags.clone()),
        ..NewTask::default()
    }
}

fn minutes_of(time: &DueTime) -> u16 {
    let time = time.time();
    u16::try_from(time.hour()).unwrap_or(0) * 60 + u16::try_from(time.minute()).unwrap_or(0)
}

/// `minutes` after midnight as a time; callers keep it under a day.
fn time_of(minutes: u16) -> DueTime {
    DueTime::parse(&format!("{:02}:{:02}", minutes / 60, minutes % 60)).expect("a time within the day")
}

// ---------------------------------------------------------------------------
// Routines

/// What one routine's run did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Run {
    /// The routine.
    pub list_id: String,
    /// How many earlier copies were deleted.
    pub removed: usize,
    /// How many tasks were copied in.
    pub created: usize,
}

/// Runs every routine whose `next_run` is on or before `today`. Idempotent:
/// each run moves `next_run` past `today`, so a second call does nothing.
pub fn run_due(w: &mut Writer<'_>, today: Date) -> AppResult<Vec<Run>> {
    let day = DueDate::from_date(today);
    let mut runs = Vec::new();
    for mut routine in lists::routines_due(w.conn(), &day)? {
        let removed = remove_leftovers(w, &routine.id, &day)?;
        let base = routine.next_run.clone();
        let occurs_today = match (&routine.recurrence, &base) {
            (Some(rule), Some(base)) => rule.occurrences(base.date(), today, today).contains(&today),
            _ => false,
        };
        let created = if occurs_today {
            let inbox = lists::first(w.conn())?;
            copy(
                w,
                ACTOR,
                &routine,
                &inbox.id,
                &day,
                routine.start_time.as_ref(),
                Some(&routine.id),
            )?
            .tasks
            .len()
        } else {
            0
        };
        lists::advance_routine(w, &mut routine, today, occurs_today)?;
        runs.push(Run {
            list_id: routine.id,
            removed,
            created,
        });
    }
    Ok(runs)
}

/// Deletes the routine's copies that are still open and were due before
/// `today`, with their subtasks and blocks.
fn remove_leftovers(w: &mut Writer<'_>, routine_id: &str, today: &DueDate) -> AppResult<usize> {
    let ids: Vec<String> = {
        let mut stmt = w.conn().prepare_cached(
            "SELECT id FROM tasks
             WHERE routine_id = ?1 AND parent_id IS NULL AND status = 'open'
               AND due_date < ?2 AND deleted_at IS NULL",
        )?;
        stmt.query_map(params![routine_id, today.as_str()], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };
    for id in &ids {
        tasks::delete(w, ACTOR, id)?;
    }
    Ok(ids.len())
}

/// Runs the routines that are due, if any. Called before reads that show
/// tasks; when nothing is due it is one indexed lookup. A failure is logged
/// rather than failing the read it came before.
pub fn catch_up(db: &Db) {
    let day = DueDate::from_date(db.today());
    let due = match db.read(|conn| lists::any_routine_due(conn, &day)) {
        Ok(due) => due,
        Err(error) => {
            tracing::error!(%error, "couldn't check routines");
            return;
        }
    };
    if !due {
        return;
    }
    match db.write(|w| {
        let today = w.today();
        run_due(w, today)
    }) {
        Ok(runs) => {
            for run in runs {
                tracing::info!(routine = %run.list_id, created = run.created, removed = run.removed, "ran routine");
            }
        }
        Err(error) => {
            tracing::error!(%error, "couldn't run routines");
        }
    }
}
