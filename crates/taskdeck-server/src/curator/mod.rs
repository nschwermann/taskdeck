//! The curator: Claude tidies tasks that people add from their devices.
//!
//! Typing a task on a phone is quick and messy: "call the dentist tomorrow at
//! 3 urgent". Right after such a task is created, the curator sends it to
//! Claude with today's date and the existing projects, categories and tags,
//! and gets back the fields to change. It then:
//!
//! * moves dates, times and urgency out of the title into `due_date`,
//!   `due_time` and `priority`,
//! * trims the title, moving detail that belongs in the notes there,
//! * files the task under a project, category or tags that already exist.
//!
//! It only fills in what the person left empty, never invents projects or
//! tags, and gives up if anyone touches the task while Claude is thinking. Its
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
use taskdeck_core::api::{Category, Project, Task, TaskPatch, TaskStatus};
use taskdeck_core::{DueDate, DueTime, Slug, text};
use tokio::sync::mpsc;

use crate::db::{Db, categories, projects, tasks};
use crate::error::AppError;

/// The name the curator's edits are recorded under.
pub const ACTOR: &str = "curator";
/// How many tasks may wait for the curator before new ones are skipped.
const QUEUE: usize = 64;
/// How many existing tags to offer Claude.
const MAX_TAGS: usize = 200;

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
}

impl fmt::Debug for CuratorConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CuratorConfig")
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .field("time_zone", &self.time_zone.iana_name())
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
        let zone = var("TASKDECK_TIME_ZONE").unwrap_or_else(|| "UTC".to_owned());
        let time_zone = TimeZone::get(&zone).map_err(|_| {
            CuratorError::Config(format!(
                "TASKDECK_TIME_ZONE must be an IANA time zone such as America/Chicago, got `{zone}`"
            ))
        })?;
        Ok(Some(Self {
            api_key,
            model,
            time_zone,
        }))
    }
}

/// Something that can suggest how to tidy a task. [`claude::Claude`] in
/// production; tests substitute their own.
pub trait Model: Send + Sync + 'static {
    /// Asks for a suggestion. Blocks until the answer arrives.
    fn suggest(&self, brief: &Brief) -> Result<Suggestion, CuratorError>;
}

/// The existing labels a task may be filed under.
#[derive(Debug, Clone, Default)]
pub struct Labels {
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
        Ok(Self {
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

    /// The user message: the date, the labels to choose from, and the task.
    pub fn prompt(&self) -> String {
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
            "due_date": task.due_date,
            "due_time": task.due_time,
            "priority": task.priority,
            "project_id": task.project_id,
            "category_id": task.category_id,
            "tags": task.tags,
        });
        format!(
            "The task was added on {} ({}).\n\n\
             Projects: {}\nCategories: {}\nTags in use: {}\n\n\
             The task as typed:\n<task>\n{}\n</task>",
            self.created_local,
            self.time_zone,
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
    /// A priority, 1 (low) to 3 (high).
    pub priority: Option<i64>,
    /// The id of an existing project.
    pub project_id: Option<String>,
    /// The id of an existing category.
    pub category_id: Option<String>,
    /// Existing tags to add.
    pub tags: Option<Vec<String>>,
}

/// Turns a suggestion into a patch for `task`, keeping only changes that are
/// valid and fill in something the person left empty.
pub fn plan(task: &Task, suggestion: Suggestion, labels: &Labels) -> TaskPatch {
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

    let mut tags = task.tags.clone();
    for tag in suggestion.tags.into_iter().flatten() {
        if let Ok(tag) = Slug::parse(tag)
            && labels.tags.contains(&tag)
            && !tags.contains(&tag)
        {
            tags.push(tag);
        }
    }
    if tags.len() > task.tags.len() {
        patch.tags = Some(tags);
    }

    patch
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

/// A handle for queueing tasks; cheap to clone.
#[derive(Clone)]
pub struct Curator {
    queue: mpsc::Sender<String>,
}

impl Curator {
    /// Starts curating in the background on the current Tokio runtime.
    pub fn start(db: Arc<Db>, model: Arc<dyn Model>, time_zone: TimeZone) -> Self {
        let (queue, mut tasks) = mpsc::channel::<String>(QUEUE);
        tokio::spawn(async move {
            while let Some(id) = tasks.recv().await {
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
        if current.rev != brief.task.rev || current.status != TaskStatus::Open {
            return Ok(Outcome::Skipped);
        }
        let patch = plan(&current, suggestion, &brief.labels);
        let mut note = Map::new();
        if patch.title.is_some() {
            note.insert("title_was".to_owned(), Value::String(current.title.clone()));
        }
        let task = tasks::update_noting(w, ACTOR, id, patch, note)?;
        Ok(if task.rev == current.rev {
            Outcome::Unchanged
        } else {
            Outcome::Curated(Box::new(task))
        })
    })?;
    Ok(outcome)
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

    fn labels() -> Labels {
        let project = serde_json::from_value(json!({
            "id": "p1", "slug": "finance", "name": "Finance", "color": "blue",
            "archived": false, "created_at": "2026-12-01T00:00:00.000Z",
            "updated_at": "2026-12-01T00:00:00.000Z", "deleted_at": null, "rev": 1
        }))
        .unwrap();
        Labels {
            projects: vec![project],
            categories: vec![],
            tags: vec![Slug::parse("errand").unwrap()],
        }
    }

    #[test]
    fn moves_the_date_out_of_the_title() {
        let task = task("Review Amex cards before renewal @April 1 2027");
        let patch = plan(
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
    fn never_overrides_what_the_person_set() {
        let mut task = task("Pay rent");
        task.due_date = Some(DueDate::parse("2026-12-31").unwrap());
        task.priority = 2;
        task.project_id = Some("p9".into());
        let patch = plan(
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
        let patch = plan(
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
        let patch = plan(&task, suggestion.clone(), &labels());
        assert_eq!(
            patch.notes.as_deref(),
            Some("Ask about fees.\n\nAccount ending 1234")
        );
        task.notes = patch.notes.unwrap();
        assert_eq!(plan(&task, suggestion, &labels()).notes, None);
    }

    #[test]
    fn briefs_in_the_persons_time_zone() {
        let chicago = TimeZone::get("America/Chicago").unwrap();
        let brief = Brief::new(task("Dentist tomorrow"), labels(), &chicago).unwrap();
        // 03:27 UTC on the 9th is still the evening of the 8th in Chicago.
        assert_eq!(brief.created_local, "Tuesday, 2026-12-08 21:27");
        assert_eq!(brief.time_zone, "America/Chicago");
        let prompt = brief.prompt();
        assert!(prompt.contains("Tuesday, 2026-12-08 21:27 (America/Chicago)"));
        assert!(prompt.contains(r#"{"id":"p1","name":"Finance"}"#));
        assert!(prompt.contains(r#"Tags in use: ["errand"]"#));
        assert!(prompt.contains(r#""title": "Dentist tomorrow""#));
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
