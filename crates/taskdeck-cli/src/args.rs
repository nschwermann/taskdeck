//! The command line, and how its flags become API requests.
//!
//! The mapping functions here are pure (rows and clock in, request body out),
//! so the rules — `--no-due` clears the time too, `--tag` replaces the set,
//! and so on — are unit-tested without a server.

use clap::{Args, Parser, Subcommand};
use taskdeck_core::api::{NewTask, Task, TaskPatch};
use taskdeck_core::{DueTime, Slug};

use crate::clock::Clock;
use crate::error::CliError;
use crate::format::Names;
use crate::resolve;

/// Read and write Taskdeck tasks.
///
/// The server URL comes from `TASKDECK_URL` or `url = "…"` in
/// `~/.config/taskdeck/config.toml`. The token comes from `TASKDECK_TOKEN` or, on
/// macOS, the Keychain (service `taskdeck`, account `cli`).
#[derive(Debug, Parser)]
#[command(
    name = "taskdeck",
    version,
    about = "Read and write Taskdeck tasks.",
    long_about = "Read and write Taskdeck tasks.\n\n\
        The server URL comes from TASKDECK_URL or url = \"…\" in ~/.config/taskdeck/config.toml. \
        The token comes from TASKDECK_TOKEN or, on macOS, the Keychain (service taskdeck, account cli)."
)]
pub struct Cli {
    /// Print the API's JSON instead of text.
    #[arg(long, global = true)]
    pub json: bool,

    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// The subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// List tasks: open ones in every list, unless filtered.
    Ls(LsArgs),
    /// Add a task.
    Add(AddArgs),
    /// Show one task with its notes and subtasks.
    Show {
        /// The task's id, or an unambiguous start or end of it.
        id: String,
    },
    /// Change a task's fields.
    Edit(EditArgs),
    /// Mark a task done.
    Done {
        /// The task's id (or short id).
        id: String,
    },
    /// Mark a done task open again.
    Reopen {
        /// The task's id (or short id).
        id: String,
    },
    /// Delete a task and its subtasks.
    Rm {
        /// The task's id (or short id).
        id: String,
    },
    /// Show the lists.
    Lists,
    /// Show the projects.
    Projects,
    /// Show the categories.
    Categories,
}

/// Filters for `ls`.
#[derive(Debug, Args)]
pub struct LsArgs {
    /// Only this list (name or id).
    #[arg(long)]
    pub list: Option<String>,
    /// Only this project (slug).
    #[arg(long)]
    pub project: Option<String>,
    /// Only this category (slug).
    #[arg(long)]
    pub category: Option<String>,
    /// Only tasks with this tag.
    #[arg(long)]
    pub tag: Option<String>,
    /// today (incl. overdue), overdue, upcoming, tomorrow, or YYYY-MM-DD (due on or before).
    #[arg(long, value_name = "WHEN")]
    pub due: Option<String>,
    /// Include done tasks.
    #[arg(long, conflicts_with = "done")]
    pub all: bool,
    /// Only done tasks.
    #[arg(long)]
    pub done: bool,
}

/// Fields `add` and `edit` share.
#[derive(Debug, Args)]
pub struct TaskFields {
    /// Notes: the why, links, what "done" means.
    #[arg(long)]
    pub notes: Option<String>,
    /// Due date: YYYY-MM-DD, today or tomorrow.
    #[arg(long, value_name = "DATE")]
    pub due: Option<String>,
    /// Due time of day, 24-hour HH:MM (needs a due date).
    #[arg(long, value_name = "HH:MM")]
    pub time: Option<String>,
    /// Remind at a local "YYYY-MM-DD HH:MM", or an RFC 3339 instant.
    #[arg(long, value_name = "WHEN")]
    pub remind: Option<String>,
    /// Priority: 0 (none) to 3 (high).
    #[arg(long, short, value_parser = clap::value_parser!(u8).range(0..=3))]
    pub priority: Option<u8>,
    /// Project slug.
    #[arg(long)]
    pub project: Option<String>,
    /// Category slug.
    #[arg(long)]
    pub category: Option<String>,
    /// A tag (repeatable). On `edit`, replaces the task's tags.
    #[arg(long = "tag", short = 't', value_name = "TAG")]
    pub tags: Vec<String>,
}

/// `add`
#[derive(Debug, Args)]
pub struct AddArgs {
    /// The title. Several words are joined, so quotes are optional.
    #[arg(required = true, num_args = 1..)]
    pub title: Vec<String>,
    /// The list (name or id). Defaults to the first list.
    #[arg(long, short)]
    pub list: Option<String>,
    /// Make it a subtask of this task (id or short id).
    #[arg(long)]
    pub parent: Option<String>,
    #[command(flatten)]
    #[allow(missing_docs, reason = "flattened")]
    pub fields: TaskFields,
}

/// `edit`
#[derive(Debug, Args)]
#[allow(clippy::struct_excessive_bools, reason = "each bool is a --no-* flag")]
pub struct EditArgs {
    /// The task's id (or short id).
    pub id: String,
    /// A new title.
    #[arg(long)]
    pub title: Option<String>,
    /// Move it to this list (name or id).
    #[arg(long, short)]
    pub list: Option<String>,
    #[command(flatten)]
    #[allow(missing_docs, reason = "flattened")]
    pub fields: TaskFields,
    /// Add a tag, keeping the others (repeatable).
    #[arg(long, value_name = "TAG", conflicts_with = "tags")]
    pub add_tag: Vec<String>,
    /// Remove a tag (repeatable).
    #[arg(long, value_name = "TAG", conflicts_with = "tags")]
    pub remove_tag: Vec<String>,
    /// Clear the due date (and time).
    #[arg(long, conflicts_with_all = ["due", "time"])]
    pub no_due: bool,
    /// Clear the due time, keeping the date.
    #[arg(long, conflicts_with = "time")]
    pub no_time: bool,
    /// Clear the reminder.
    #[arg(long, conflicts_with = "remind")]
    pub no_remind: bool,
    /// Clear the project.
    #[arg(long, conflicts_with = "project")]
    pub no_project: bool,
    /// Clear the category.
    #[arg(long, conflicts_with = "category")]
    pub no_category: bool,
    /// Remove every tag.
    #[arg(long, conflicts_with_all = ["tags", "add_tag", "remove_tag"])]
    pub no_tags: bool,
}

impl AddArgs {
    /// Whether building the request needs the projects or categories.
    pub fn needs(&self) -> (bool, bool) {
        (self.fields.project.is_some(), self.fields.category.is_some())
    }
}

/// Builds the body of `POST /v1/tasks`. `list_id` and `parent_id` are filled
/// in by the caller, which has to look them up.
pub fn new_task(args: &AddArgs, names: &Names, clock: Clock) -> Result<NewTask, CliError> {
    let title = args.title.join(" ");
    if title.trim().is_empty() {
        return Err(CliError::Usage("the title is empty".into()));
    }
    let f = &args.fields;
    let due_date = f.due.as_deref().map(|d| clock.due_date(d)).transpose()?;
    let due_time = f.time.as_deref().map(parse_time).transpose()?;
    if due_time.is_some() && due_date.is_none() {
        return Err(CliError::Usage("--time needs --due".into()));
    }
    Ok(NewTask {
        title,
        notes: f.notes.clone(),
        due_date,
        due_time,
        remind_at: f.remind.as_deref().map(|r| clock.remind_at(r)).transpose()?,
        priority: f.priority,
        project_id: f
            .project
            .as_deref()
            .map(|p| resolve::project(&names.projects, p).map(|p| p.id.clone()))
            .transpose()?,
        category_id: f
            .category
            .as_deref()
            .map(|c| resolve::category(&names.categories, c).map(|c| c.id.clone()))
            .transpose()?,
        tags: if f.tags.is_empty() {
            None
        } else {
            Some(slugs(&f.tags)?)
        },
        ..NewTask::default()
    })
}

/// Builds the body of `PATCH /v1/tasks/{id}` from `current`, the task as it
/// is now (needed for `--add-tag` and `--remove-tag`).
pub fn task_patch(
    args: &EditArgs,
    current: &Task,
    names: &Names,
    clock: Clock,
) -> Result<TaskPatch, CliError> {
    let f = &args.fields;
    let mut patch = TaskPatch {
        title: args.title.clone(),
        notes: f.notes.clone(),
        priority: f.priority,
        ..TaskPatch::default()
    };
    if let Some(title) = &patch.title
        && title.trim().is_empty()
    {
        return Err(CliError::Usage("the title is empty".into()));
    }
    if args.no_due {
        patch.due_date = Some(None);
        patch.due_time = Some(None);
    } else if let Some(due) = &f.due {
        patch.due_date = Some(Some(clock.due_date(due)?));
    }
    if args.no_time {
        patch.due_time = Some(None);
    } else if let Some(time) = &f.time {
        if current.due_date.is_none() && patch.due_date.is_none() {
            return Err(CliError::Usage("--time needs a due date: add --due".into()));
        }
        patch.due_time = Some(Some(parse_time(time)?));
    }
    if args.no_remind {
        patch.remind_at = Some(None);
    } else if let Some(remind) = &f.remind {
        patch.remind_at = Some(Some(clock.remind_at(remind)?));
    }
    if args.no_project {
        patch.project_id = Some(None);
    } else if let Some(project) = &f.project {
        patch.project_id = Some(Some(resolve::project(&names.projects, project)?.id.clone()));
    }
    if args.no_category {
        patch.category_id = Some(None);
    } else if let Some(category) = &f.category {
        patch.category_id = Some(Some(resolve::category(&names.categories, category)?.id.clone()));
    }
    if args.no_tags {
        patch.tags = Some(Vec::new());
    } else if !f.tags.is_empty() {
        patch.tags = Some(slugs(&f.tags)?);
    } else if !args.add_tag.is_empty() || !args.remove_tag.is_empty() {
        let remove = slugs(&args.remove_tag)?;
        let mut tags: Vec<Slug> = current
            .tags
            .iter()
            .filter(|t| !remove.contains(t))
            .cloned()
            .collect();
        for tag in slugs(&args.add_tag)? {
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        patch.tags = Some(tags);
    }
    Ok(patch)
}

/// Whether a patch would change nothing.
pub fn is_empty(patch: &TaskPatch) -> bool {
    serde_json::to_string(patch).is_ok_and(|json| json == "{}")
}

fn parse_time(value: &str) -> Result<DueTime, CliError> {
    DueTime::parse(value.trim()).map_err(|e| CliError::Usage(format!("--time: {}", e.message)))
}

/// Tags as slugs. A leading `#` is dropped, so `#errand` works too.
fn slugs(values: &[String]) -> Result<Vec<Slug>, CliError> {
    values
        .iter()
        .map(|v| {
            let v = v.trim().trim_start_matches('#').to_ascii_lowercase();
            Slug::parse_field("tag", v).map_err(|e| CliError::Usage(format!("tag: {}", e.message)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resolve::tests::task_with;
    use clap::Parser;
    use jiff::civil::date;
    use jiff::tz::offset;
    use taskdeck_core::api::Project;
    use taskdeck_core::{Color, Timestamp};

    fn clock() -> Clock {
        Clock::fixed(date(2026, 12, 8), offset(-6))
    }

    fn names() -> Names {
        let now = Timestamp::parse("2026-12-08T00:00:00Z").unwrap();
        Names {
            projects: vec![Project {
                id: "p1".into(),
                slug: Slug::parse("home").unwrap(),
                name: "Home".into(),
                color: Color::Gray,
                archived: false,
                created_at: now.clone(),
                updated_at: now,
                deleted_at: None,
                rev: 1,
            }],
            ..Names::default()
        }
    }

    fn parse(args: &[&str]) -> Command {
        Cli::try_parse_from(std::iter::once("taskdeck").chain(args.iter().copied()))
            .unwrap()
            .command
    }

    fn add(args: &[&str]) -> Result<NewTask, CliError> {
        let Command::Add(add) = parse(&[&["add"], args].concat()) else {
            unreachable!()
        };
        new_task(&add, &names(), clock())
    }

    fn edit(args: &[&str], current: &Task) -> Result<TaskPatch, CliError> {
        let Command::Edit(edit) = parse(&[&["edit", "a1b2"], args].concat()) else {
            unreachable!()
        };
        task_patch(&edit, current, &names(), clock())
    }

    #[test]
    fn add_maps_flags_to_a_new_task() {
        let task = add(&[
            "Buy",
            "milk",
            "--notes",
            "2%",
            "--due",
            "tomorrow",
            "--time",
            "09:30",
            "-p",
            "2",
            "--project",
            "home",
            "-t",
            "#Errand",
            "--remind",
            "2026-12-09 08:00",
        ])
        .unwrap();
        assert_eq!(task.title, "Buy milk");
        assert_eq!(task.notes.as_deref(), Some("2%"));
        assert_eq!(task.due_date.unwrap().as_str(), "2026-12-09");
        assert_eq!(task.due_time.unwrap().as_str(), "09:30");
        assert_eq!(task.remind_at.unwrap().as_str(), "2026-12-09T14:00:00.000Z");
        assert_eq!(task.priority, Some(2));
        assert_eq!(task.project_id.as_deref(), Some("p1"));
        assert_eq!(task.tags.unwrap()[0].as_str(), "errand");
    }

    #[test]
    fn add_rejects_bad_input_before_sending() {
        assert!(
            add(&["x", "--time", "09:00"])
                .unwrap_err()
                .to_string()
                .contains("--due")
        );
        assert!(
            add(&["x", "--project", "nope"])
                .unwrap_err()
                .to_string()
                .contains("no project")
        );
        assert!(add(&["x", "-t", "Two Words"]).is_err());
        assert!(Cli::try_parse_from(["taskdeck", "add", "x", "-p", "4"]).is_err());
    }

    #[test]
    fn edit_sends_only_what_changed() {
        let current = task_with("019b0000-aaaa-7000-8000-00000000a1b2", "x");
        let patch = edit(&["--priority", "3"], &current).unwrap();
        assert_eq!(serde_json::to_string(&patch).unwrap(), r#"{"priority":3}"#);
        assert!(is_empty(&edit(&[], &current).unwrap()));
    }

    #[test]
    fn edit_clears_with_no_flags() {
        let current = task_with("019b0000-aaaa-7000-8000-00000000a1b2", "x");
        let patch = edit(&["--no-due", "--no-project", "--no-tags"], &current).unwrap();
        assert_eq!(
            serde_json::to_value(&patch).unwrap(),
            serde_json::json!({"due_date": null, "due_time": null, "project_id": null, "tags": []})
        );
        assert!(Cli::try_parse_from(["taskdeck", "edit", "a1b2", "--due", "today", "--no-due"]).is_err());
    }

    #[test]
    fn edit_adds_and_removes_tags_against_the_current_set() {
        let mut current = task_with("019b0000-aaaa-7000-8000-00000000a1b2", "x");
        current.tags = vec![Slug::parse("a").unwrap(), Slug::parse("b").unwrap()];
        let patch = edit(
            &["--add-tag", "c", "--add-tag", "a", "--remove-tag", "b"],
            &current,
        )
        .unwrap();
        let tags: Vec<&str> = patch.tags.as_ref().unwrap().iter().map(Slug::as_str).collect();
        assert_eq!(tags, ["a", "c"]);
    }

    #[test]
    fn edit_time_needs_a_date_somewhere() {
        let mut current = task_with("019b0000-aaaa-7000-8000-00000000a1b2", "x");
        assert!(edit(&["--time", "10:00"], &current).is_err());
        current.due_date = Some(taskdeck_core::DueDate::parse("2026-12-10").unwrap());
        assert_eq!(
            edit(&["--time", "10:00"], &current).unwrap().due_time,
            Some(Some(DueTime::parse("10:00").unwrap()))
        );
    }
}
