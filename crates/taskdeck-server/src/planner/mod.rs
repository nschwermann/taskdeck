//! Planning a day: Claude proposes blocks of time for the day's tasks, and
//! which tasks to move to a later day. It proposes only; nothing is written.
//!
//! `POST /v1/plan` gathers the day ([`DayBrief`]): its calendar events and
//! time blocks (both fixed), the open tasks due on or before it (overdue
//! first), those due in the following week, and undated tasks in the inbox,
//! at most [`MAX_TASKS`] in all. Template tasks and done tasks are never
//! sent. One Claude call ([`claude`]) answers with JSON in a fixed schema,
//! and [`check`] keeps only what holds up: blocks of open, real tasks (or
//! with a title of their own) that fit inside the day and after the current
//! time, and deferrals of open tasks to a later day.
//!
//! It uses the curator's key, model and HTTP client. A call borrows a
//! blocking thread while it is in flight; one plan is made at a time, and at
//! most `TASKDECK_PLAN_DAILY_LIMIT` a day.

pub mod claude;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use jiff::ToSpan;
use jiff::civil::{Date, Time};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use taskdeck_core::api::{
    AgendaBlock, AgendaQuery, CalendarEvent, DayPlan, PlanRequest, PlannedBlock, PlannedDeferral, Task,
    TaskStatus,
};
use taskdeck_core::{DueDate, DueTime, ValidationError};
use tokio::sync::Semaphore;

use crate::curator::{CuratorError, DailyBudget};
use crate::db::{Db, lists, projects, tasks, templates};
use crate::error::{AppError, AppResult};
use crate::gcal::GoogleCalendar;

/// How many days a day the server plans unless `TASKDECK_PLAN_DAILY_LIMIT`
/// says otherwise. Plenty for one person; a guard against a leaked token.
pub const DEFAULT_DAILY_LIMIT: u32 = 50;
/// The most tasks described to Claude.
pub const MAX_TASKS: usize = 60;
/// Of those, the most due on or before the day.
const MAX_DUE: usize = 40;
/// Of those, the most due in the week after it.
const MAX_UPCOMING: usize = 10;
/// Of those, the most undated inbox tasks.
const MAX_UNDATED: usize = 20;
/// How many days after the planned day count as upcoming.
const UPCOMING_DAYS: i64 = 7;
/// The longest guidance accepted, in characters.
pub const MAX_GUIDANCE_CHARS: usize = 2000;
/// The most blocks and deferrals a plan keeps.
const MAX_BLOCKS: usize = 48;
const MAX_DEFERRALS: usize = 60;
/// The shortest and longest block, in minutes.
const MIN_MINUTES: i64 = 5;
const MAX_MINUTES: i64 = 480;
/// The longest summary, reason and free-standing title kept, in characters.
const MAX_SUMMARY_CHARS: usize = 1000;
const MAX_REASON_CHARS: usize = 300;
const MAX_TITLE_CHARS: usize = 200;

/// Something that can propose a plan for a day. [`crate::curator::claude::Claude`]
/// in production; tests substitute their own.
pub trait DayModel: Send + Sync + 'static {
    /// Asks for a plan. Blocks until the answer arrives.
    fn plan_day(&self, brief: &DayBrief) -> Result<Proposal, CuratorError>;
}

/// Where a task stands relative to the planned day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Due before today.
    Overdue,
    /// Due on or before the planned day, but not before today.
    Due,
    /// Due in the week after the planned day.
    Upcoming,
    /// In the inbox, with no due date.
    Undated,
}

impl Standing {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Overdue => "overdue",
            Self::Due => "due",
            Self::Upcoming => "upcoming",
            Self::Undated => "undated",
        }
    }
}

/// A task as Claude is told about it.
#[derive(Debug, Clone)]
pub struct BriefTask {
    /// The task.
    pub task: Task,
    /// Where it stands.
    pub standing: Standing,
    /// Its list's name.
    pub list: String,
    /// Its project's name, if any.
    pub project: Option<String>,
}

/// Everything Claude is told about the day.
#[derive(Debug, Clone)]
pub struct DayBrief {
    /// The day to plan.
    pub date: Date,
    /// The local time now, when the day is today.
    pub now: Option<Time>,
    /// The person's time zone, such as `America/Chicago`.
    pub time_zone: String,
    /// What the person asked for, if anything.
    pub guidance: Option<String>,
    /// The day's calendar events.
    pub events: Vec<CalendarEvent>,
    /// Why there are no events to go by, if there aren't.
    pub calendar_note: Option<String>,
    /// The day's existing time blocks.
    pub blocks: Vec<AgendaBlock>,
    /// The tasks to plan from, most pressing first.
    pub tasks: Vec<BriefTask>,
}

impl DayBrief {
    /// The user message: the day, the guidance, what's fixed, and the tasks.
    pub fn prompt(&self) -> String {
        let day = DueDate::from_date(self.date);
        let events: Vec<Value> = self.events.iter().map(|e| event_json(e, &day)).collect();
        let blocks: Vec<Value> = self
            .blocks
            .iter()
            .map(|b| {
                json!({
                    "title": b.title, "start": b.start, "end": b.end,
                    "task_id": b.task_id, "protected": b.is_protected,
                })
            })
            .collect();
        let tasks: Vec<Value> = self.tasks.iter().map(task_json).collect();
        let mut parts = vec![format!(
            "Plan {}, {} ({}).\n",
            self.date.strftime("%A"),
            self.date,
            self.time_zone
        )];
        if let Some(now) = self.now {
            parts.push(format!(
                "That is today, and it is now {}: start nothing before then.\n",
                now.strftime("%H:%M")
            ));
        }
        parts.push(match &self.guidance {
            Some(guidance) => {
                format!("\nThe person's guidance for the day:\n<guidance>\n{guidance}\n</guidance>\n")
            }
            None => "\nThe person gave no guidance.\n".to_owned(),
        });
        if let Some(note) = &self.calendar_note {
            parts.push(format!("\n{note}\n"));
        }
        parts.push(format!(
            "\nCalendar events that day:\n<events>\n{}\n</events>\n\
             \nTime blocks already set that day:\n<blocks>\n{}\n</blocks>\n\
             \nOpen tasks, most pressing first:\n<tasks>\n{}\n</tasks>",
            Value::Array(events),
            Value::Array(blocks),
            Value::Array(tasks),
        ));
        parts.concat()
    }
}

/// An event as the prompt shows it, its times clipped to `day`.
fn event_json(event: &CalendarEvent, day: &DueDate) -> Value {
    if event.all_day {
        return json!({ "title": event.title, "all_day": true, "busy": event.busy });
    }
    let start = match &event.start_time {
        Some(time) if event.start_date == *day => time.as_str().to_owned(),
        _ => "00:00".to_owned(),
    };
    let end = match &event.end_time {
        Some(time) if event.end_date == *day => time.as_str().to_owned(),
        _ => "24:00".to_owned(),
    };
    json!({ "title": event.title, "start": start, "end": end, "busy": event.busy })
}

/// A task as the prompt shows it, leaving out what it doesn't have.
fn task_json(brief: &BriefTask) -> Value {
    let task = &brief.task;
    let mut map = Map::new();
    map.insert("id".into(), json!(task.id));
    map.insert("title".into(), json!(task.title));
    map.insert("standing".into(), json!(brief.standing.as_str()));
    map.insert("priority".into(), json!(task.priority));
    if let Some(date) = &task.due_date {
        map.insert("due_date".into(), json!(date));
    }
    if let Some(time) = &task.due_time {
        map.insert("due_time".into(), json!(time));
    }
    if let Some(minutes) = task.minutes {
        map.insert("minutes".into(), json!(minutes));
    }
    map.insert("list".into(), json!(brief.list));
    if let Some(project) = &brief.project {
        map.insert("project".into(), json!(project));
    }
    if task.recurrence.is_some() {
        map.insert("repeats".into(), json!(true));
    }
    Value::Object(map)
}

/// Claude's answer, as sent. Nothing here is trusted; [`check`] decides
/// what's kept. Entries are raw JSON so one malformed entry costs only
/// itself.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Proposal {
    /// The shape of the day.
    #[serde(default)]
    pub summary: String,
    /// Proposed blocks.
    #[serde(default)]
    pub blocks: Vec<Value>,
    /// Proposed deferrals.
    #[serde(default)]
    pub defer: Vec<Value>,
}

#[derive(Deserialize)]
struct RawBlock {
    task_id: Option<String>,
    title: Option<String>,
    start_time: String,
    minutes: i64,
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize)]
struct RawDeferral {
    task_id: String,
    to_date: String,
    #[serde(default)]
    reason: String,
}

/// The ids `proposal` names, to check against the database.
fn named_ids(proposal: &Proposal) -> HashSet<String> {
    proposal
        .blocks
        .iter()
        .chain(&proposal.defer)
        .filter_map(|entry| entry["task_id"].as_str())
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty())
        .collect()
}

/// Whether `id` is a live open task outside the templates.
fn plannable(conn: &Connection, id: &str) -> AppResult<bool> {
    let task = match tasks::get(conn, id) {
        Ok(task) => task,
        Err(AppError::NotFound(_)) => return Ok(false),
        Err(e) => return Err(e),
    };
    Ok(task.status == TaskStatus::Open && !lists::get(conn, &task.list_id)?.template)
}

/// `text` on one line, trimmed and cut to `max` characters.
fn line(text: &str, max: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(max) {
        None => text,
        Some((cut, _)) => text[..cut].trim_end().to_owned(),
    }
}

/// Keeps what holds up in `proposal` for the day `brief` describes. Task
/// ids must be in `plannable` (open, live, not in a template).
///
/// A block keeps a known task id (its title dropped) or else needs a title;
/// its start must be `HH:MM`, not before `brief.now`; its length is clamped
/// to 5..480 minutes and it must end by midnight. A deferral needs a known
/// task id that no block uses, and a date after the planned day. Duplicate
/// deferrals of one task keep the first.
pub fn check<S: std::hash::BuildHasher>(
    proposal: Proposal,
    brief: &DayBrief,
    plannable: &HashSet<String, S>,
) -> DayPlan {
    let now = brief
        .now
        .map(|t| i64::from(t.hour()) * 60 + i64::from(t.minute()));
    let mut blocks = Vec::new();
    for entry in proposal.blocks {
        let Ok(raw) = serde_json::from_value::<RawBlock>(entry) else {
            continue;
        };
        let Ok(start) = DueTime::parse(raw.start_time.trim()) else {
            continue;
        };
        let begins = i64::from(start.time().hour()) * 60 + i64::from(start.time().minute());
        let minutes = raw.minutes.clamp(MIN_MINUTES, MAX_MINUTES);
        if begins + minutes > 24 * 60 || now.is_some_and(|now| begins < now) {
            continue;
        }
        let task_id = raw
            .task_id
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty());
        let (task_id, title) = match task_id {
            Some(id) if plannable.contains(&id) => (Some(id), None),
            Some(_) => continue,
            None => {
                let title = line(raw.title.as_deref().unwrap_or_default(), MAX_TITLE_CHARS);
                if title.is_empty() {
                    continue;
                }
                (None, Some(title))
            }
        };
        blocks.push(PlannedBlock {
            task_id,
            title,
            start_time: start,
            minutes: u16::try_from(minutes).unwrap_or(30),
            reason: line(&raw.reason, MAX_REASON_CHARS),
        });
    }
    blocks.sort_by(|a, b| a.start_time.cmp(&b.start_time));
    blocks.truncate(MAX_BLOCKS);

    let scheduled: HashSet<&str> = blocks.iter().filter_map(|b| b.task_id.as_deref()).collect();
    let mut deferred: HashSet<String> = HashSet::new();
    let mut defer = Vec::new();
    for entry in proposal.defer {
        let Ok(raw) = serde_json::from_value::<RawDeferral>(entry) else {
            continue;
        };
        let id = raw.task_id.trim().to_owned();
        let Ok(to) = DueDate::parse(raw.to_date.trim()) else {
            continue;
        };
        if to.date() <= brief.date
            || !plannable.contains(&id)
            || scheduled.contains(id.as_str())
            || !deferred.insert(id.clone())
        {
            continue;
        }
        defer.push(PlannedDeferral {
            task_id: id,
            to_date: to,
            reason: line(&raw.reason, MAX_REASON_CHARS),
        });
    }
    defer.truncate(MAX_DEFERRALS);

    DayPlan {
        summary: line(&proposal.summary, MAX_SUMMARY_CHARS),
        blocks,
        defer,
    }
}

/// The open tasks to plan `date` from, most pressing first, at most
/// [`MAX_TASKS`]: due on or before it (overdue first, then by priority),
/// due in the week after, then undated tasks in the inbox. Template tasks
/// are never among them.
pub fn gather_tasks(conn: &Connection, date: Date, today: Date) -> AppResult<Vec<BriefTask>> {
    let lists = lists::all(conn)?;
    let projects = projects::all(conn)?;
    let horizon = date.checked_add(UPCOMING_DAYS.days()).unwrap_or(date);
    let open = tasks::open_due_by(conn, &DueDate::from_date(horizon))?;
    let day = DueDate::from_date(date);
    let (mut due, mut upcoming): (Vec<Task>, Vec<Task>) = open
        .into_iter()
        .partition(|task| task.due_date.as_ref().is_some_and(|d| *d <= day));
    let today = DueDate::from_date(today);
    let overdue = |task: &Task| task.due_date.as_ref().is_some_and(|d| *d < today);
    // Stable: within each group, the earliest due come first.
    due.sort_by_key(|task| (!overdue(task), std::cmp::Reverse(task.priority)));
    due.truncate(MAX_DUE);
    upcoming.truncate(MAX_UPCOMING);
    let room = MAX_TASKS
        .saturating_sub(due.len() + upcoming.len())
        .min(MAX_UNDATED);
    let inbox = lists::first(conn)?;
    let undated = tasks::open_undated_in(conn, &inbox.id, room)?;

    let describe = |task: Task, standing: Standing| BriefTask {
        list: lists
            .iter()
            .find(|l| l.id == task.list_id)
            .map(|l| l.name.clone())
            .unwrap_or_default(),
        project: task
            .project_id
            .as_ref()
            .and_then(|id| projects.iter().find(|p| p.id == *id))
            .map(|p| p.name.clone()),
        task,
        standing,
    };
    let mut out = Vec::with_capacity(due.len() + upcoming.len() + undated.len());
    for task in due {
        let standing = if overdue(&task) {
            Standing::Overdue
        } else {
            Standing::Due
        };
        out.push(describe(task, standing));
    }
    out.extend(upcoming.into_iter().map(|t| describe(t, Standing::Upcoming)));
    out.extend(undated.into_iter().map(|t| describe(t, Standing::Undated)));
    Ok(out)
}

/// Proposes plans with a model, within a daily budget, one at a time.
pub struct Planner {
    model: Arc<dyn DayModel>,
    budget: Mutex<DailyBudget>,
    one_at_a_time: Semaphore,
}

impl Planner {
    /// Plans with `model`, at most `daily_limit` days a day.
    pub fn new(model: Arc<dyn DayModel>, daily_limit: u32) -> Self {
        Self {
            model,
            budget: Mutex::new(DailyBudget::new(daily_limit)),
            one_at_a_time: Semaphore::new(1),
        }
    }

    /// Proposes a plan for `request.date`, reading the tasks from `db` and
    /// the events from `calendar`. Writes nothing.
    pub async fn plan(
        &self,
        db: &Arc<Db>,
        calendar: Option<&Arc<GoogleCalendar>>,
        request: PlanRequest,
    ) -> AppResult<DayPlan> {
        let zone = db.time_zone().clone();
        let now = jiff::Timestamp::now().to_zoned(zone.clone());
        let today = now.date();
        let date = request.date.date();
        if date < today {
            return Err(ValidationError::new("date", "must be today or later").into());
        }
        let guidance = request
            .guidance
            .as_deref()
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(str::to_owned);
        if guidance
            .as_ref()
            .is_some_and(|g| g.chars().count() > MAX_GUIDANCE_CHARS)
        {
            return Err(ValidationError::new(
                "guidance",
                format!("must be at most {MAX_GUIDANCE_CHARS} characters"),
            )
            .into());
        }
        let Ok(_permit) = self.one_at_a_time.try_acquire() else {
            return Err(AppError::TooManyRequests(
                "a plan is already being made; try again when it's done".into(),
            ));
        };
        let spent = self
            .budget
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .spend(today);
        if !spent {
            return Err(AppError::TooManyRequests(
                "today's plans are used up (TASKDECK_PLAN_DAILY_LIMIT); try again tomorrow".into(),
            ));
        }

        templates::catch_up(db);
        let query = AgendaQuery {
            from: Some(request.date.clone()),
            to: Some(request.date.clone()),
        };
        let agenda = crate::gcal::agenda(db, calendar, &query).await?;
        let calendar_note = match (&agenda.calendar_error, calendar) {
            (Some(_), _) => Some("The calendar couldn't be read, so meetings may be missing.".to_owned()),
            (None, None) => Some("No calendar is connected, so meetings aren't listed.".to_owned()),
            (None, Some(_)) if !db.read(crate::db::calendar::status)?.connected => {
                Some("No calendar is connected, so meetings aren't listed.".to_owned())
            }
            _ => None,
        };
        let brief = DayBrief {
            date,
            now: (date == today).then(|| now.time()),
            time_zone: zone.iana_name().unwrap_or("UTC").to_owned(),
            guidance,
            events: agenda.events,
            calendar_note,
            blocks: agenda.blocks,
            tasks: db.read(|conn| gather_tasks(conn, date, today))?,
        };

        let model = Arc::clone(&self.model);
        let (brief, answer) = tokio::task::spawn_blocking(move || {
            let answer = model.plan_day(&brief);
            (brief, answer)
        })
        .await
        .map_err(|e| AppError::Upstream(format!("the planning call failed: {e}")))?;
        // A 502 is logged on its way out, like any server error.
        let proposal = answer.map_err(|e| AppError::Upstream(e.to_string()))?;
        let known = db.read(|conn| {
            let mut known = HashSet::new();
            for id in named_ids(&proposal) {
                if plannable(conn, &id)? {
                    known.insert(id);
                }
            }
            Ok(known)
        })?;
        Ok(check(proposal, &brief, &known))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brief(now: Option<&str>) -> DayBrief {
        DayBrief {
            date: jiff::civil::date(2026, 12, 16),
            now: now.map(|t| t.parse().unwrap()),
            time_zone: "America/Chicago".into(),
            guidance: None,
            events: Vec::new(),
            calendar_note: None,
            blocks: Vec::new(),
            tasks: Vec::new(),
        }
    }

    fn known(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|&id| id.to_owned()).collect()
    }

    #[test]
    fn keeps_only_blocks_that_hold_up() {
        let proposal: Proposal = serde_json::from_value(json!({
            "summary": "  A focused\nmorning.  ",
            "blocks": [
                { "task_id": "t1", "title": "ignored", "start_time": "09:00", "minutes": 45, "reason": "due" },
                { "task_id": null, "title": " Lunch ", "start_time": "12:00", "minutes": 2, "reason": "" },
                { "task_id": "gone", "title": null, "start_time": "10:00", "minutes": 30, "reason": "" },
                { "task_id": null, "title": "  ", "start_time": "10:00", "minutes": 30, "reason": "" },
                { "task_id": "t2", "title": null, "start_time": "9am", "minutes": 30, "reason": "" },
                { "task_id": "t2", "title": null, "start_time": "23:30", "minutes": 60, "reason": "" },
                { "task_id": "t2", "title": null, "start_time": "07:00", "minutes": 30, "reason": "" },
                { "task_id": "t3", "title": null, "start_time": "13:00", "minutes": 9000, "reason": "" },
                { "nonsense": true },
                "not even an object",
            ],
            "defer": [],
        }))
        .unwrap();
        let plan = check(proposal, &brief(Some("08:30")), &known(&["t1", "t2", "t3"]));
        assert_eq!(plan.summary, "A focused morning.");
        let kept: Vec<(Option<&str>, Option<&str>, &str, u16)> = plan
            .blocks
            .iter()
            .map(|b| {
                (
                    b.task_id.as_deref(),
                    b.title.as_deref(),
                    b.start_time.as_str(),
                    b.minutes,
                )
            })
            .collect();
        assert_eq!(
            kept,
            [
                (Some("t1"), None, "09:00", 45),
                (None, Some("Lunch"), "12:00", 5),
                (Some("t3"), None, "13:00", 480),
            ]
        );
    }

    #[test]
    fn keeps_only_deferrals_to_a_later_day() {
        let proposal: Proposal = serde_json::from_value(json!({
            "summary": "",
            "blocks": [{ "task_id": "t1", "title": null, "start_time": "09:00", "minutes": 30, "reason": "" }],
            "defer": [
                { "task_id": "t2", "to_date": "2026-12-17", "reason": "no room" },
                { "task_id": "t2", "to_date": "2026-12-18", "reason": "again" },
                { "task_id": "t3", "to_date": "2026-12-16", "reason": "same day" },
                { "task_id": "t3", "to_date": "next week", "reason": "" },
                { "task_id": "t1", "to_date": "2026-12-20", "reason": "already planned" },
                { "task_id": "nope", "to_date": "2026-12-20", "reason": "" },
            ],
        }))
        .unwrap();
        let plan = check(proposal, &brief(None), &known(&["t1", "t2", "t3"]));
        assert_eq!(plan.defer.len(), 1);
        assert_eq!(plan.defer[0].task_id, "t2");
        assert_eq!(plan.defer[0].to_date.as_str(), "2026-12-17");
        assert_eq!(plan.defer[0].reason, "no room");
    }

    #[test]
    fn the_prompt_names_the_day_and_clips_events_to_it() {
        let mut brief = brief(Some("14:05"));
        brief.guidance = Some("gym at 5".into());
        brief.events = vec![
            serde_json::from_value(json!({
                "id": "e", "calendar_id": "c", "calendar_name": "Me", "color": null,
                "title": "Offsite", "all_day": false,
                "start_date": "2026-12-15", "start_time": "09:00",
                "end_date": "2026-12-16", "end_time": "11:00",
                "busy": true, "html_link": null, "join_url": null,
            }))
            .unwrap(),
        ];
        let prompt = brief.prompt();
        assert!(
            prompt.starts_with("Plan Wednesday, 2026-12-16 (America/Chicago)."),
            "{prompt}"
        );
        assert!(prompt.contains("it is now 14:05"));
        assert!(prompt.contains("<guidance>\ngym at 5\n</guidance>"));
        assert!(prompt.contains(r#"{"busy":true,"end":"11:00","start":"00:00","title":"Offsite"}"#));
    }
}
