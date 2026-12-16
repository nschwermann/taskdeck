//! The curator: Claude tidies tasks that people add from their devices.
//!
//! Typing a task on a phone is quick and messy: "call the dentist tomorrow at
//! 3 urgent". Right after such a task is created, the curator sends it to
//! Claude with today's date and the existing projects, categories and tags,
//! and gets back the fields to change. It then:
//!
//! * moves dates, times and urgency out of the title into `due_date`,
//!   `due_time` and `priority`,
//! * turns "remind me" into a reminder (`remind_at`),
//! * turns "every Sunday" into a repeat rule (`recurrence`),
//! * trims the title, moving detail that belongs in the notes there,
//! * files the task under a project or category that already exists, and
//!   tags it with tags in use or `#hashtags` the person typed,
//! * moves it out of the default list into another list it plainly belongs in.
//!
//! It only fills in what the person left empty, never invents projects,
//! categories or lists, and gives up if anyone touches the task while Claude
//! is thinking. A task in a template list is never curated (its dates are
//! the template's, not deadlines), and no task is moved into one. Its
//! edits are recorded like anyone else's, as the actor `curator`, with the
//! title it replaced. Tasks from agent tokens, and imports, are left alone:
//! they arrive structured already.
//!
//! The work runs one task at a time. The request borrows a blocking thread
//! only while it is in flight, so an idle curator costs a channel and nothing
//! else.

pub mod claude;

use std::fmt;
use std::sync::Arc;

use jiff::tz::TimeZone;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use taskdeck_core::api::{Category, List, MoveTask, Project, Task, TaskPatch, TaskStatus};
use taskdeck_core::{DueDate, DueTime, Recurrence, Slug, Timestamp, text};
use tokio::sync::mpsc;

use crate::db::{Db, categories, lists, projects, tasks};
use crate::error::AppError;

/// The name the curator's edits are recorded under.
pub const ACTOR: &str = "curator";
/// How many tasks may wait for the curator before new ones are skipped.
const QUEUE: usize = 64;
/// How many existing tags to offer Claude.
const MAX_TAGS: usize = 200;
/// When a reminder goes off if the person gave no time and the task has none.
const DEFAULT_REMINDER_TIME: &str = "09:00";

/// Anything curating a task can fail with.
#[derive(Debug, thiserror::Error)]
pub enum CuratorError {
    /// The curator settings are invalid.
    #[error("curator configuration: {0}")]
    Config(String),
    /// The request never got a response.
    #[error("Claude API request failed: {0}")]
    Http(#[from] ureq::Error),
    /// The API answered with an error.
    #[error("Claude API returned {status}: {message}")]
    Api {
        /// The HTTP status.
        status: u16,
        /// The API's error message.
        message: String,
    },
    /// The reply wasn't a usable suggestion.
    #[error("unusable reply from Claude: {0}")]
    Reply(String),
    /// The database failed.
    #[error(transparent)]
    Db(#[from] AppError),
}

/// Curator settings, read from the environment.
#[derive(Clone)]
pub struct CuratorConfig {
    /// The Anthropic API key.
    pub api_key: String,
    /// The Claude model to ask.
    pub model: String,
    /// The person's time zone, for resolving "tomorrow".
    pub time_zone: TimeZone,
    /// The most tasks to send to Claude per day (in `time_zone`).
    pub daily_limit: u32,
    /// The most days to plan with Claude per day (see [`crate::planner`]).
    pub plan_daily_limit: u32,
}

impl fmt::Debug for CuratorConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CuratorConfig")
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .field("time_zone", &self.time_zone.iana_name())
            .field("daily_limit", &self.daily_limit)
            .field("plan_daily_limit", &self.plan_daily_limit)
            .finish()
    }
}

impl CuratorConfig {
    /// Reads the settings from the environment. The curator is off
    /// (`Ok(None)`) unless `TASKDECK_CURATOR_API_KEY` is set.
    pub fn from_env() -> Result<Option<Self>, CuratorError> {
        Self::from_lookup(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
    }

    /// Reads the settings through `var`, which returns a variable's value.
    pub fn from_lookup(var: impl Fn(&str) -> Option<String>) -> Result<Option<Self>, CuratorError> {
        let Some(api_key) = var("TASKDECK_CURATOR_API_KEY") else {
            return Ok(None);
        };
        let model = var("TASKDECK_CURATOR_MODEL").unwrap_or_else(|| claude::DEFAULT_MODEL.to_owned());
        let time_zone =
            crate::config::time_zone(var("TASKDECK_TIME_ZONE").as_deref()).map_err(CuratorError::Config)?;
        let limit = |name: &str, default: u32| match var(name) {
            None => Ok(default),
            Some(text) => text
                .parse()
                .map_err(|_| CuratorError::Config(format!("{name} must be a whole number, got `{text}`"))),
        };
        Ok(Some(Self {
            api_key,
            model,
            time_zone,
            daily_limit: limit("TASKDECK_CURATOR_DAILY_LIMIT", DEFAULT_DAILY_LIMIT)?,
            plan_daily_limit: limit("TASKDECK_PLAN_DAILY_LIMIT", crate::planner::DEFAULT_DAILY_LIMIT)?,
        }))
    }
}

/// Something that can suggest how to tidy a task. [`claude::Claude`] in
/// production; tests substitute their own.
pub trait Model: Send + Sync + 'static {
    /// Asks for a suggestion. Blocks until the answer arrives.
    fn suggest(&self, brief: &Brief) -> Result<Suggestion, CuratorError>;
}

/// The existing lists and labels a task may be filed under.
#[derive(Debug, Clone, Default)]
pub struct Labels {
    /// The lists that aren't templates, in order. The first is the default
    /// list (the inbox), where tasks land when no list is named.
    pub lists: Vec<List>,
    /// Projects that aren't archived.
    pub projects: Vec<Project>,
    /// All categories.
    pub categories: Vec<Category>,
    /// Tags already on some task.
    pub tags: Vec<Slug>,
}

impl Labels {
    fn load(conn: &rusqlite::Connection) -> Result<Self, AppError> {
        let mut projects = projects::all(conn)?;
        projects.retain(|project| !project.archived);
        let mut lists = lists::all(conn)?;
        lists.retain(|list| !list.template);
        Ok(Self {
            lists,
            projects,
            categories: categories::all(conn)?,
            tags: tasks::tags_in_use(conn, MAX_TAGS)?,
        })
    }
}

/// Everything Claude is told about one task.
#[derive(Debug, Clone)]
pub struct Brief {
    /// The task as it was created.
    pub task: Task,
    /// What it may be filed under.
    pub labels: Labels,
    /// When it was created, in the person's time zone, such as
    /// `Tuesday, 2026-12-08 21:27`.
    pub created_local: String,
    /// The person's time zone, such as `America/Chicago`.
    pub time_zone: String,
}

impl Brief {
    /// Describes `task` as seen from `time_zone`.
    pub fn new(task: Task, labels: Labels, time_zone: &TimeZone) -> Result<Self, CuratorError> {
        let created: jiff::Timestamp = task
            .created_at
            .as_str()
            .parse()
            .map_err(|e| CuratorError::Reply(format!("task timestamp: {e}")))?;
        let created_local = created
            .to_zoned(time_zone.clone())
            .strftime("%A, %Y-%m-%d %H:%M")
            .to_string();
        Ok(Self {
            task,
            labels,
            created_local,
            time_zone: time_zone.iana_name().unwrap_or("UTC").to_owned(),
        })
    }

    /// The user message: the date, the lists and labels to choose from, and
    /// the task.
    pub fn prompt(&self) -> String {
        let lists: Vec<Value> = self
            .labels
            .lists
            .iter()
            .enumerate()
            .map(|(i, l)| json!({ "id": l.id, "name": l.name, "default": i == 0 }))
            .collect();
        let projects: Vec<Value> = self
            .labels
            .projects
            .iter()
            .map(|p| json!({ "id": p.id, "name": p.name }))
            .collect();
        let categories: Vec<Value> = self
            .labels
            .categories
            .iter()
            .map(|c| json!({ "id": c.id, "name": c.name }))
            .collect();
        let task = &self.task;
        let typed = json!({
            "title": task.title,
            "notes": task.notes,
            "list_id": task.list_id,
            "due_date": task.due_date,
            "due_time": task.due_time,
            "has_reminder": task.remind_at.is_some(),
            "recurrence": task.recurrence,
            "priority": task.priority,
            "project_id": task.project_id,
            "category_id": task.category_id,
            "tags": task.tags,
        });
        format!(
            "The task was added on {} ({}).\n\n\
             Lists: {}\nProjects: {}\nCategories: {}\nTags in use: {}\n\n\
             The task as typed:\n<task>\n{}\n</task>",
            self.created_local,
            self.time_zone,
            Value::Array(lists),
            Value::Array(projects),
            Value::Array(categories),
            json!(self.labels.tags),
            serde_json::to_string_pretty(&typed).expect("JSON values always serialize"),
        )
    }
}

/// Claude's answer: the fields it would change, `None` where it would leave
/// the task alone. Nothing here is trusted; [`plan`] checks every field.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Suggestion {
    /// A tidier title.
    pub title: Option<String>,
    /// Text to add to the notes.
    pub notes: Option<String>,
    /// A due date, `YYYY-MM-DD`.
    pub due_date: Option<String>,
    /// A due time, `HH:MM`.
    pub due_time: Option<String>,
    /// When to remind the person, `YYYY-MM-DD` in their time zone.
    pub remind_date: Option<String>,
    /// What time to remind them, `HH:MM` in their time zone.
    pub remind_time: Option<String>,
    /// A repeat rule, such as `every week on sun`.
    pub recurrence: Option<String>,
    /// A priority, 1 (low) to 3 (high).
    pub priority: Option<i64>,
    /// The id of an existing list to move the task to.
    pub list_id: Option<String>,
    /// The id of an existing project.
    pub project_id: Option<String>,
    /// The id of an existing category.
    pub category_id: Option<String>,
    /// Tags to add: tags in use, or hashtags the person typed.
    pub tags: Option<Vec<String>>,
}

/// What the curator will change: field edits, and perhaps a move to
/// another list.
#[derive(Debug, Default)]
pub struct Changes {
    /// The field edits.
    pub patch: TaskPatch,
    /// The list to move the task to.
    pub list_id: Option<String>,
}

/// The `#hashtags` in `text`, lowercased and without the `#`.
fn hashtags(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|word| word.strip_prefix('#'))
        .map(|tag| {
            tag.trim_end_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|tag| !tag.is_empty())
        .collect()
}

/// The instant `date` at `time` in `time_zone`.
fn instant(date: &DueDate, time: &str, time_zone: &TimeZone) -> Option<jiff::Timestamp> {
    let date: jiff::civil::Date = date.as_str().parse().ok()?;
    let time: jiff::civil::Time = time.parse().ok()?;
    let zoned = date.to_datetime(time).to_zoned(time_zone.clone()).ok()?;
    Some(zoned.timestamp())
}

/// Turns a suggestion into changes to `task`, keeping only those that are
/// valid and fill in something the person left empty. Reminders are worked
/// out in `time_zone`, and only kept if they fall after `now`.
pub fn plan(
    task: &Task,
    suggestion: Suggestion,
    labels: &Labels,
    time_zone: &TimeZone,
    now: jiff::Timestamp,
) -> Changes {
    let mut patch = TaskPatch::default();

    if let Some(title) = suggestion.title.as_deref().map(str::trim)
        && title != task.title
        && let Ok(title) = text::title("title", title)
    {
        patch.title = Some(title);
    }

    if let Some(extra) = suggestion.notes.as_deref().map(str::trim)
        && !extra.is_empty()
        && !task.notes.contains(extra)
    {
        let notes = match task.notes.trim_end() {
            "" => extra.to_owned(),
            existing => format!("{existing}\n\n{extra}"),
        };
        if let Ok(notes) = text::notes(&notes) {
            patch.notes = Some(notes);
        }
    }

    let new_date = suggestion
        .due_date
        .as_deref()
        .filter(|_| task.due_date.is_none())
        .and_then(|date| DueDate::parse(date).ok());
    let has_date = task.due_date.is_some() || new_date.is_some();
    if let Some(date) = new_date {
        patch.due_date = Some(Some(date));
    }
    if has_date
        && task.due_time.is_none()
        && let Some(time) = suggestion
            .due_time
            .as_deref()
            .and_then(|t| DueTime::parse(t).ok())
    {
        patch.due_time = Some(Some(time));
    }

    if task.remind_at.is_none()
        && let Some(at) = reminder(task, &patch, &suggestion, time_zone)
        && at > now
    {
        patch.remind_at = Some(Some(Timestamp::from_instant(at)));
    }

    // The server starts the series on the first day the rule names, from
    // the due date if there is one, else today.
    if task.recurrence.is_none()
        && task.parent_id.is_none()
        && let Some(rule) = suggestion
            .recurrence
            .as_deref()
            .and_then(|rule| Recurrence::parse(rule).ok())
    {
        patch.recurrence = Some(Some(rule));
    }

    if task.priority == 0
        && let Some(priority) = suggestion.priority.and_then(|p| u8::try_from(p).ok())
        && (1..=3).contains(&priority)
    {
        patch.priority = Some(priority);
    }

    if task.project_id.is_none()
        && let Some(id) = suggestion.project_id
        && labels.projects.iter().any(|p| p.id == id)
    {
        patch.project_id = Some(Some(id));
    }
    if task.category_id.is_none()
        && let Some(id) = suggestion.category_id
        && labels.categories.iter().any(|c| c.id == id)
    {
        patch.category_id = Some(Some(id));
    }

    let typed = hashtags(&format!("{} {}", task.title, task.notes));
    let mut tags = task.tags.clone();
    for tag in suggestion.tags.into_iter().flatten() {
        let tag = tag.trim().to_lowercase();
        let known = typed.contains(&tag);
        if let Ok(tag) = Slug::parse(tag)
            && (known || labels.tags.contains(&tag))
            && !tags.contains(&tag)
        {
            tags.push(tag);
        }
    }
    if tags.len() > task.tags.len() {
        patch.tags = Some(tags);
    }

    // Only a task that landed in the default list is moved: one added to a
    // particular list is where the person put it.
    let in_default_list = labels.lists.first().is_some_and(|list| list.id == task.list_id);
    let list_id = suggestion.list_id.filter(|id| {
        task.parent_id.is_none()
            && in_default_list
            && *id != task.list_id
            && labels.lists.iter().any(|list| list.id == *id)
    });

    Changes { patch, list_id }
}

/// When the suggested reminder should go off. A reminder time with no date
/// is on the due date. With no time, it is at the due time if the reminder
/// is on the due date, otherwise at [`DEFAULT_REMINDER_TIME`].
fn reminder(
    task: &Task,
    patch: &TaskPatch,
    suggestion: &Suggestion,
    time_zone: &TimeZone,
) -> Option<jiff::Timestamp> {
    let due_date = patch.due_date.clone().flatten().or_else(|| task.due_date.clone());
    let due_time = patch.due_time.clone().flatten().or_else(|| task.due_time.clone());
    let time = suggestion
        .remind_time
        .as_deref()
        .and_then(|t| DueTime::parse(t).ok());
    let date = match suggestion.remind_date.as_deref() {
        Some(date) => DueDate::parse(date).ok()?,
        None if time.is_some() => due_date.clone()?,
        None => return None,
    };
    let time = match (time, due_time) {
        (Some(time), _) => time.as_str().to_owned(),
        (None, Some(due)) if Some(&date) == due_date.as_ref() => due.as_str().to_owned(),
        _ => DEFAULT_REMINDER_TIME.to_owned(),
    };
    instant(&date, &time, time_zone)
}

/// What happened to a task the curator looked at.
#[derive(Debug)]
pub enum Outcome {
    /// The curator changed it.
    Curated(Box<Task>),
    /// It was already tidy.
    Unchanged,
    /// It was edited, completed or deleted before Claude answered.
    Skipped,
}

/// How many tasks a day the curator sends to Claude unless
/// `TASKDECK_CURATOR_DAILY_LIMIT` says otherwise. Far more than one person
/// types; it's there so a leaked token can't run up the bill.
pub const DEFAULT_DAILY_LIMIT: u32 = 200;

/// Counts the day's calls to Claude against a limit.
#[derive(Debug)]
pub struct DailyBudget {
    limit: u32,
    day: Option<jiff::civil::Date>,
    used: u32,
}

impl DailyBudget {
    /// A budget of `limit` calls a day.
    pub fn new(limit: u32) -> Self {
        Self {
            limit,
            day: None,
            used: 0,
        }
    }

    /// Takes one call on `today` if any are left. Returns `false` once the
    /// day's calls are used up, until the day changes.
    pub fn spend(&mut self, today: jiff::civil::Date) -> bool {
        if self.day != Some(today) {
            self.day = Some(today);
            self.used = 0;
        }
        if self.used >= self.limit {
            return false;
        }
        self.used += 1;
        true
    }
}

/// A handle for queueing tasks; cheap to clone.
#[derive(Clone)]
pub struct Curator {
    queue: mpsc::Sender<String>,
}

impl Curator {
    /// Starts curating in the background on the current Tokio runtime.
    /// At most `daily_limit` tasks a day go to the model; the rest stay as
    /// typed.
    pub fn start(db: Arc<Db>, model: Arc<dyn Model>, time_zone: TimeZone, daily_limit: u32) -> Self {
        let (queue, mut tasks) = mpsc::channel::<String>(QUEUE);
        tokio::spawn(async move {
            let mut budget = DailyBudget::new(daily_limit);
            while let Some(id) = tasks.recv().await {
                let today = jiff::Timestamp::now().to_zoned(time_zone.clone()).date();
                if !budget.spend(today) {
                    tracing::warn!(task = %id, limit = daily_limit, "curator's daily limit reached; task saved as typed");
                    continue;
                }
                match curate(&db, &model, &time_zone, &id).await {
                    Ok(Outcome::Curated(task)) => {
                        tracing::info!(task = %id, rev = task.rev, "curated task");
                    }
                    Ok(Outcome::Unchanged) => tracing::debug!(task = %id, "task already tidy"),
                    Ok(Outcome::Skipped) => {
                        tracing::info!(task = %id, "task changed while curating; left alone");
                    }
                    Err(error) => tracing::warn!(task = %id, %error, "couldn't curate task"),
                }
            }
        });
        Self { queue }
    }

    /// Queues a task for curating. If the queue is full the task is skipped:
    /// it was saved as typed, which is fine.
    pub fn submit(&self, task_id: String) {
        if self.queue.try_send(task_id).is_err() {
            tracing::warn!("curator queue full; a task was saved as typed");
        }
    }
}

/// Curates one task: brief Claude, wait for the answer, apply what holds up.
pub async fn curate(
    db: &Arc<Db>,
    model: &Arc<dyn Model>,
    time_zone: &TimeZone,
    id: &str,
) -> Result<Outcome, CuratorError> {
    let task = match db.read(|conn| tasks::get(conn, id)) {
        Ok(task) => task,
        Err(AppError::NotFound(_)) => return Ok(Outcome::Skipped),
        Err(error) => return Err(error.into()),
    };
    if db.read(|conn| in_template(conn, &task))? {
        return Ok(Outcome::Skipped);
    }
    let labels = db.read(Labels::load)?;
    let brief = Brief::new(task, labels, time_zone)?;

    let asked = Arc::clone(model);
    let sent = brief.clone();
    let suggestion = tokio::task::spawn_blocking(move || asked.suggest(&sent))
        .await
        .map_err(|e| CuratorError::Reply(format!("the request thread failed: {e}")))??;

    let outcome = db.write(|w| {
        let current = match tasks::get(w.conn(), id) {
            Ok(task) => task,
            Err(AppError::NotFound(_)) => return Ok(Outcome::Skipped),
            Err(error) => return Err(error),
        };
        if current.rev != brief.task.rev
            || current.status != TaskStatus::Open
            || in_template(w.conn(), &current)?
        {
            return Ok(Outcome::Skipped);
        }
        let changes = plan(
            &current,
            suggestion,
            &brief.labels,
            time_zone,
            jiff::Timestamp::now(),
        );
        let mut note = Map::new();
        if changes.patch.title.is_some() {
            note.insert("title_was".to_owned(), Value::String(current.title.clone()));
        }
        let mut task = tasks::update_noting(w, ACTOR, id, changes.patch, note)?;
        if let Some(list_id) = changes.list_id {
            let to = MoveTask {
                list_id: Some(list_id),
                ..MoveTask::default()
            };
            task = tasks::move_to(w, ACTOR, id, &to)?;
        }
        Ok(if task.rev == current.rev {
            Outcome::Unchanged
        } else {
            Outcome::Curated(Box::new(task))
        })
    })?;
    Ok(outcome)
}

/// Whether `task` is in a template list, which the curator never touches.
fn in_template(conn: &rusqlite::Connection, task: &Task) -> Result<bool, AppError> {
    Ok(lists::get(conn, &task.list_id)?.template)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(title: &str) -> Task {
        serde_json::from_value(json!({
            "id": "t1", "list_id": "l1", "parent_id": null, "title": title, "notes": "",
            "status": "open", "due_date": null, "due_time": null, "remind_at": null,
            "priority": 0, "category_id": null, "project_id": null, "tags": [],
            "position": 0, "completed_at": null, "created_by": "phone", "external_id": null,
            "created_at": "2026-12-09T03:27:45.698Z", "updated_at": "2026-12-09T03:27:45.698Z",
            "deleted_at": null, "rev": 5
        }))
        .unwrap()
    }

    /// When the test tasks were added: Tuesday evening in Chicago.
    fn now() -> jiff::Timestamp {
        "2026-12-09T03:27:45Z".parse().unwrap()
    }

    fn chicago() -> TimeZone {
        TimeZone::get("America/Chicago").unwrap()
    }

    fn changes(task: &Task, suggestion: Suggestion, labels: &Labels) -> Changes {
        plan(task, suggestion, labels, &chicago(), now())
    }

    fn planned(task: &Task, suggestion: Suggestion, labels: &Labels) -> TaskPatch {
        changes(task, suggestion, labels).patch
    }

    fn list(id: &str, name: &str) -> List {
        serde_json::from_value(json!({
            "id": id, "name": name, "position": 0, "template": false,
            "created_at": "2026-12-01T00:00:00.000Z", "updated_at": "2026-12-01T00:00:00.000Z",
            "deleted_at": null, "rev": 1
        }))
        .unwrap()
    }

    fn labels() -> Labels {
        let project = serde_json::from_value(json!({
            "id": "p1", "slug": "finance", "name": "Finance", "color": "blue",
            "archived": false, "created_at": "2026-12-01T00:00:00.000Z",
            "updated_at": "2026-12-01T00:00:00.000Z", "deleted_at": null, "rev": 1
        }))
        .unwrap();
        Labels {
            lists: vec![list("l1", "Inbox"), list("l2", "Shopping")],
            projects: vec![project],
            categories: vec![],
            tags: vec![Slug::parse("errand").unwrap()],
        }
    }

    #[test]
    fn moves_the_date_out_of_the_title() {
        let task = task("Review Amex cards before renewal @April 1 2027");
        let patch = planned(
            &task,
            Suggestion {
                title: Some("Review Amex cards before renewal".into()),
                due_date: Some("2027-04-01".into()),
                project_id: Some("p1".into()),
                ..Suggestion::default()
            },
            &labels(),
        );
        assert_eq!(patch.title.as_deref(), Some("Review Amex cards before renewal"));
        assert_eq!(patch.due_date, Some(Some(DueDate::parse("2027-04-01").unwrap())));
        assert_eq!(patch.project_id, Some(Some("p1".into())));
        assert!(patch.due_time.is_none() && patch.priority.is_none() && patch.tags.is_none());
    }

    #[test]
    fn a_repeat_becomes_a_rule_unless_one_is_set_or_it_is_a_subtask() {
        let suggestion = Suggestion {
            recurrence: Some("every sunday".into()),
            ..Suggestion::default()
        };
        let rule = Recurrence::parse("every sunday").unwrap();
        let fresh = task("Water the plants every Sunday");
        assert_eq!(
            planned(&fresh, suggestion.clone(), &labels()).recurrence,
            Some(Some(rule.clone()))
        );

        let mut set = fresh.clone();
        set.due_date = Some(DueDate::parse("2026-12-14").unwrap());
        set.recurrence = Some(Recurrence::parse("every day").unwrap());
        assert_eq!(planned(&set, suggestion.clone(), &labels()).recurrence, None);

        let mut subtask = fresh.clone();
        subtask.parent_id = Some("t0".into());
        assert_eq!(planned(&subtask, suggestion, &labels()).recurrence, None);

        let nonsense = Suggestion {
            recurrence: Some("whenever I feel like it".into()),
            ..Suggestion::default()
        };
        assert_eq!(planned(&fresh, nonsense, &labels()).recurrence, None);
    }

    #[test]
    fn never_overrides_what_the_person_set() {
        let mut task = task("Pay rent");
        task.due_date = Some(DueDate::parse("2026-12-31").unwrap());
        task.priority = 2;
        task.project_id = Some("p9".into());
        let patch = planned(
            &task,
            Suggestion {
                due_date: Some("2027-01-01".into()),
                due_time: Some("09:00".into()),
                priority: Some(3),
                project_id: Some("p1".into()),
                ..Suggestion::default()
            },
            &labels(),
        );
        assert_eq!(patch.due_date, None);
        assert_eq!(patch.due_time, Some(Some(DueTime::parse("09:00").unwrap())));
        assert_eq!(patch.priority, None);
        assert_eq!(patch.project_id, None);
    }

    #[test]
    fn rejects_invented_labels_and_bad_values() {
        let patch = planned(
            &task("Buy milk"),
            Suggestion {
                title: Some("   ".into()),
                due_date: Some("next tuesday".into()),
                due_time: Some("15:00".into()),
                priority: Some(7),
                project_id: Some("made-up".into()),
                category_id: Some("also-made-up".into()),
                tags: Some(vec!["errand".into(), "groceries".into(), "Not A Slug".into()]),
                ..Suggestion::default()
            },
            &labels(),
        );
        assert_eq!(patch.title, None);
        assert_eq!(patch.due_date, None);
        // A time without a date is meaningless.
        assert_eq!(patch.due_time, None);
        assert_eq!(patch.priority, None);
        assert_eq!(patch.project_id, None);
        assert_eq!(patch.category_id, None);
        assert_eq!(patch.tags, Some(vec![Slug::parse("errand").unwrap()]));
    }

    #[test]
    fn appends_notes_once() {
        let mut task = task("Call bank");
        task.notes = "Ask about fees.".into();
        let suggestion = Suggestion {
            notes: Some("Account ending 1234".into()),
            ..Suggestion::default()
        };
        let patch = planned(&task, suggestion.clone(), &labels());
        assert_eq!(
            patch.notes.as_deref(),
            Some("Ask about fees.\n\nAccount ending 1234")
        );
        task.notes = patch.notes.unwrap();
        assert_eq!(planned(&task, suggestion, &labels()).notes, None);
    }

    #[test]
    fn briefs_in_the_persons_time_zone() {
        let brief = Brief::new(task("Dentist tomorrow"), labels(), &chicago()).unwrap();
        // 03:27 UTC on the 9th is still the evening of the 8th in Chicago.
        assert_eq!(brief.created_local, "Tuesday, 2026-12-08 21:27");
        assert_eq!(brief.time_zone, "America/Chicago");
        let prompt = brief.prompt();
        assert!(prompt.contains("Tuesday, 2026-12-08 21:27 (America/Chicago)"));
        assert!(prompt.contains(r#"{"default":true,"id":"l1","name":"Inbox"}"#));
        assert!(prompt.contains(r#"{"id":"p1","name":"Finance"}"#));
        assert!(prompt.contains(r#"Tags in use: ["errand"]"#));
        assert!(prompt.contains(r#""title": "Dentist tomorrow""#));
    }

    #[test]
    fn remind_me_sets_a_reminder_in_the_persons_time_zone() {
        let at = |s: &str| Some(Some(Timestamp::parse(s).unwrap()));
        let task = task("remind me to review amex renewal due april 1");
        // A reminder on the due date with no time goes off at 9 in the morning.
        let suggestion = Suggestion {
            due_date: Some("2027-04-01".into()),
            remind_date: Some("2027-04-01".into()),
            ..Suggestion::default()
        };
        // April is daylight time in Chicago: UTC-5.
        assert_eq!(
            planned(&task, suggestion, &labels()).remind_at,
            at("2027-04-01T14:00:00Z")
        );

        // With a due time, a reminder on the due date goes off then.
        let suggestion = Suggestion {
            due_date: Some("2026-12-10".into()),
            due_time: Some("15:00".into()),
            remind_date: Some("2026-12-10".into()),
            ..Suggestion::default()
        };
        assert_eq!(
            planned(&task, suggestion, &labels()).remind_at,
            at("2026-12-10T21:00:00Z")
        );

        // A reminder time on its own is on the due date.
        let suggestion = Suggestion {
            due_date: Some("2026-12-10".into()),
            remind_time: Some("08:30".into()),
            ..Suggestion::default()
        };
        assert_eq!(
            planned(&task, suggestion, &labels()).remind_at,
            at("2026-12-10T14:30:00Z")
        );

        // A reminder the day before, with no time, is at 9 that morning.
        let suggestion = Suggestion {
            due_date: Some("2026-12-10".into()),
            due_time: Some("15:00".into()),
            remind_date: Some("2026-12-09".into()),
            ..Suggestion::default()
        };
        assert_eq!(
            planned(&task, suggestion, &labels()).remind_at,
            at("2026-12-09T15:00:00Z")
        );
    }

    #[test]
    fn reminders_in_the_past_or_already_set_are_left_out() {
        // 8am on the 8th in Chicago had already passed when the task was added.
        let suggestion = Suggestion {
            remind_date: Some("2026-12-08".into()),
            remind_time: Some("08:00".into()),
            ..Suggestion::default()
        };
        assert_eq!(
            planned(&task("Call mom"), suggestion.clone(), &labels()).remind_at,
            None
        );

        let mut task = task("Call mom");
        task.remind_at = Some(Timestamp::parse("2026-12-20T15:00:00Z").unwrap());
        let suggestion = Suggestion {
            remind_date: Some("2026-12-10".into()),
            ..suggestion
        };
        assert_eq!(planned(&task, suggestion, &labels()).remind_at, None);
    }

    #[test]
    fn typed_hashtags_become_tags() {
        let patch = planned(
            &task("Buy stamps #errand #Post-Office, soon"),
            Suggestion {
                title: Some("Buy stamps soon".into()),
                tags: Some(vec!["errand".into(), "post-office".into(), "mail".into()]),
                ..Suggestion::default()
            },
            &labels(),
        );
        // `errand` is in use and `post-office` was typed; `mail` is neither.
        assert_eq!(
            patch.tags,
            Some(vec![
                Slug::parse("errand").unwrap(),
                Slug::parse("post-office").unwrap()
            ])
        );
    }

    #[test]
    fn moves_tasks_only_out_of_the_default_list() {
        let suggestion = Suggestion {
            list_id: Some("l2".into()),
            ..Suggestion::default()
        };
        let milk = task("Buy milk");
        assert_eq!(
            changes(&milk, suggestion.clone(), &labels()).list_id.as_deref(),
            Some("l2")
        );

        // Not into a list that doesn't exist.
        let nowhere = Suggestion {
            list_id: Some("l9".into()),
            ..Suggestion::default()
        };
        assert_eq!(changes(&milk, nowhere, &labels()).list_id, None);

        // Not out of a list the person picked.
        let mut picked = task("Buy milk");
        picked.list_id = "l3".into();
        assert_eq!(changes(&picked, suggestion.clone(), &labels()).list_id, None);

        // Not a subtask, which follows its parent.
        let mut subtask = task("Buy milk");
        subtask.parent_id = Some("t0".into());
        assert_eq!(changes(&subtask, suggestion, &labels()).list_id, None);
    }

    #[test]
    fn the_daily_budget_resets_each_day() {
        let mut budget = DailyBudget::new(2);
        let monday = jiff::civil::date(2026, 12, 7);
        assert!(budget.spend(monday));
        assert!(budget.spend(monday));
        assert!(!budget.spend(monday));
        assert!(budget.spend(monday.tomorrow().unwrap()));
        assert!(!DailyBudget::new(0).spend(monday));
    }

    #[test]
    fn config_is_off_without_a_key_and_checks_the_zone() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_owned())
            }
        };
        assert!(CuratorConfig::from_lookup(env(&[])).unwrap().is_none());
        let config = CuratorConfig::from_lookup(env(&[("TASKDECK_CURATOR_API_KEY", "k")]))
            .unwrap()
            .unwrap();
        assert_eq!(config.model, claude::DEFAULT_MODEL);
        assert_eq!(config.time_zone.iana_name(), Some("UTC"));
        assert_eq!(config.daily_limit, DEFAULT_DAILY_LIMIT);
        assert_eq!(config.plan_daily_limit, crate::planner::DEFAULT_DAILY_LIMIT);
        assert!(
            CuratorConfig::from_lookup(env(&[
                ("TASKDECK_CURATOR_API_KEY", "k"),
                ("TASKDECK_PLAN_DAILY_LIMIT", "-1"),
            ]))
            .is_err()
        );
        assert!(
            CuratorConfig::from_lookup(env(&[
                ("TASKDECK_CURATOR_API_KEY", "k"),
                ("TASKDECK_CURATOR_DAILY_LIMIT", "lots"),
            ]))
            .is_err()
        );
        assert!(!format!("{config:?}").contains("\"k\""));
        assert!(
            CuratorConfig::from_lookup(env(&[
                ("TASKDECK_CURATOR_API_KEY", "k"),
                ("TASKDECK_TIME_ZONE", "Mars/Olympus"),
            ]))
            .is_err()
        );
    }
}
