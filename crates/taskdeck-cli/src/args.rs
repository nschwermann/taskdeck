//! The command line, and how its flags become API requests.
//!
//! The mapping functions here are pure (rows and clock in, request body out),
//! so the rules — `--no-due` clears the time too, `--tag` replaces the set,
//! and so on — are unit-tested without a server.

use clap::{Args, Parser, Subcommand};
use taskdeck_core::api::{BlockPatch, ListPatch, NewBlock, NewList, NewTask, Task, TaskPatch};
use taskdeck_core::{DueTime, Recurrence, Slug};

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
    /// Mark a task done. A repeating task moves to its next due date instead.
    Done {
        /// The task's id (or short id).
        id: String,
    },
    /// Skip a repeating task's current occurrence, moving it to the next.
    Skip {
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
    /// Add or change a list, or make it a template or a routine.
    #[command(subcommand)]
    List(ListCommand),
    /// Show the template lists, and when each routine runs next.
    Templates,
    /// Copy a template's open tasks onto a day, in the inbox unless --list.
    Apply(ApplyArgs),
    /// Show the projects.
    Projects,
    /// Show the categories.
    Categories,
    /// Time blocks: time set aside to work on a task, or free-standing.
    #[command(subcommand)]
    Block(BlockCommand),
    /// Show the plan for a day: time blocks and calendar events by time, then
    /// what's due.
    Agenda(AgendaArgs),
    /// Ask Claude, on the server, to propose time blocks for a day and which
    /// tasks to move. Prints the proposal; changes nothing.
    Plan(PlanArgs),
    /// Google Calendar: connect it, and choose which calendars to read.
    #[command(subcommand)]
    Calendar(CalendarCommand),
}

/// `list` subcommands.
#[derive(Debug, Subcommand)]
pub enum ListCommand {
    /// Add a list: `list add Morning --template --repeat "every weekday" --at 07:00`.
    Add(ListAddArgs),
    /// Change a list: rename it, mark or unmark it as a template, set its routine.
    Edit(ListEditArgs),
}

/// `list add`
#[derive(Debug, Args)]
pub struct ListAddArgs {
    /// The name. Several words are joined, so quotes are optional.
    #[arg(required = true, num_args = 1..)]
    pub name: Vec<String>,
    /// Make it a template: tasks to copy onto a day with `apply`, never due themselves.
    #[arg(long)]
    pub template: bool,
    /// Make the template a routine that applies itself to the inbox on these
    /// days: "every weekday", "every week on sat".
    #[arg(long, value_name = "RULE", requires = "template")]
    pub repeat: Option<String>,
    /// Lay out the routine's tasks as time blocks from this time, HH:MM.
    #[arg(long, value_name = "HH:MM", requires = "template")]
    pub at: Option<String>,
}

/// `list edit`
#[derive(Debug, Args)]
#[allow(clippy::struct_excessive_bools, reason = "each bool is a flag")]
pub struct ListEditArgs {
    /// The list (name or id).
    pub list: String,
    /// A new name.
    #[arg(long, value_name = "NAME")]
    pub rename: Option<String>,
    /// Make it a template.
    #[arg(long, conflicts_with = "no_template")]
    pub template: bool,
    /// Make it an ordinary list again (which also ends its routine).
    #[arg(long, conflicts_with_all = ["repeat", "at"])]
    pub no_template: bool,
    /// Run the template as a routine on these days: "every weekday".
    #[arg(long, value_name = "RULE", conflicts_with = "no_repeat")]
    pub repeat: Option<String>,
    /// Stop the routine (the template stays).
    #[arg(long)]
    pub no_repeat: bool,
    /// Lay out the routine's tasks as time blocks from this time, HH:MM.
    #[arg(long, value_name = "HH:MM", conflicts_with = "no_at")]
    pub at: Option<String>,
    /// Lay out no time blocks.
    #[arg(long)]
    pub no_at: bool,
}

/// `apply`
#[derive(Debug, Args)]
pub struct ApplyArgs {
    /// The template (name or id), as `taskdeck templates` shows it.
    pub template: String,
    /// The day: YYYY-MM-DD, today or tomorrow. Defaults to today.
    #[arg(long, value_name = "DATE")]
    pub date: Option<String>,
    /// Lay out a time block for each task from this time, HH:MM, one after
    /// another (a task's --minutes, or 30).
    #[arg(long, value_name = "HH:MM")]
    pub at: Option<String>,
    /// Put the copies in this list (name or id) instead of the inbox.
    #[arg(long, short)]
    pub list: Option<String>,
}

/// `calendar` subcommands.
#[derive(Debug, Subcommand)]
pub enum CalendarCommand {
    /// Connect Google Calendar: opens Google's consent page in your browser.
    Connect,
    /// Show whether it's connected and how writing blocks to it went.
    Status,
    /// List your Google calendars; `*` marks the ones whose events are read.
    Ls,
    /// Read these calendars' events too (by name or id), or stop with --off.
    Read {
        /// Calendar names or ids, as `calendar ls` shows them.
        #[arg(required = true)]
        calendars: Vec<String>,
        /// Stop reading them instead.
        #[arg(long)]
        off: bool,
    },
    /// Disconnect Google Calendar. The "Taskdeck" calendar stays in Google.
    Disconnect,
}

/// `block` subcommands.
#[derive(Debug, Subcommand)]
pub enum BlockCommand {
    /// Set time aside: `block add <task> --on today --start 09:00 --length 3h`.
    Add(BlockAddArgs),
    /// List blocks (a repeating block once; see `agenda` for each day).
    Ls(BlockLsArgs),
    /// Change a block.
    Edit(BlockEditArgs),
    /// Delete a block (every day of it, if it repeats).
    Rm {
        /// The block's id (or short id).
        id: String,
    },
    /// Skip one day of a repeating block.
    Skip {
        /// The block's id (or short id).
        id: String,
        /// The day to skip: YYYY-MM-DD, today or tomorrow.
        date: String,
    },
}

/// `block add`
#[derive(Debug, Args)]
pub struct BlockAddArgs {
    /// The task to work on (id or short id). Leave out for a free-standing block.
    #[arg(required_unless_present = "title")]
    pub task: Option<String>,
    /// A title, such as "Focus". Needed without a task.
    #[arg(long)]
    pub title: Option<String>,
    /// The day: YYYY-MM-DD, today or tomorrow. Defaults to today.
    #[arg(long, value_name = "DATE")]
    pub on: Option<String>,
    /// Local start time, 24-hour HH:MM.
    #[arg(long, value_name = "HH:MM")]
    pub start: String,
    /// How long: 90m, 1h30m, 3h.
    #[arg(long, value_name = "LENGTH")]
    pub length: String,
    /// Repeat it: "every weekday", "every week on mon,wed until 2027-01-31".
    #[arg(long, value_name = "RULE")]
    pub repeat: Option<String>,
    /// Protect the time (the default for high-priority tasks).
    #[arg(long, conflicts_with = "no_protect")]
    pub protect: bool,
    /// Leave the time open, even for a high-priority task.
    #[arg(long)]
    pub no_protect: bool,
}

/// `block ls`
#[derive(Debug, Args)]
pub struct BlockLsArgs {
    /// Only blocks on or after this day.
    #[arg(long, value_name = "DATE")]
    pub from: Option<String>,
    /// Only blocks on or before this day.
    #[arg(long, value_name = "DATE")]
    pub to: Option<String>,
    /// Only this task's blocks (id or short id).
    #[arg(long)]
    pub task: Option<String>,
}

/// `block edit`
#[derive(Debug, Args)]
#[allow(clippy::struct_excessive_bools, reason = "each bool is a flag")]
pub struct BlockEditArgs {
    /// The block's id (or short id).
    pub id: String,
    /// Attach it to this task (id or short id).
    #[arg(long, conflicts_with = "no_task")]
    pub task: Option<String>,
    /// Make it free-standing (it then needs a title).
    #[arg(long)]
    pub no_task: bool,
    /// A new title.
    #[arg(long)]
    pub title: Option<String>,
    /// A new day (for a repeating block, its first day).
    #[arg(long, value_name = "DATE")]
    pub on: Option<String>,
    /// A new start time, HH:MM.
    #[arg(long, value_name = "HH:MM")]
    pub start: Option<String>,
    /// A new length: 90m, 1h30m, 3h.
    #[arg(long, value_name = "LENGTH")]
    pub length: Option<String>,
    /// A new repeat rule.
    #[arg(long, value_name = "RULE", conflicts_with = "no_repeat")]
    pub repeat: Option<String>,
    /// Stop repeating (the block keeps its first day).
    #[arg(long)]
    pub no_repeat: bool,
    /// Protect the time.
    #[arg(long, conflicts_with_all = ["no_protect", "auto_protect"])]
    pub protect: bool,
    /// Leave the time open.
    #[arg(long, conflicts_with = "auto_protect")]
    pub no_protect: bool,
    /// Follow the task's priority again.
    #[arg(long)]
    pub auto_protect: bool,
}

/// `agenda`
#[derive(Debug, Args)]
pub struct AgendaArgs {
    /// The first day: YYYY-MM-DD, today or tomorrow. Defaults to today.
    pub date: Option<String>,
    /// How many days to show, 1 to 63.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=63))]
    pub days: u8,
}

/// `plan`
#[derive(Debug, Args)]
pub struct PlanArgs {
    /// The day: YYYY-MM-DD, today or tomorrow. Defaults to today.
    pub date: Option<String>,
    /// What you want from the day, such as "deep work in the morning, gym at 5".
    #[arg(long, short)]
    pub guidance: Option<String>,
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
    #[arg(long, value_name = "WHEN", conflicts_with = "remind_before")]
    pub remind: Option<String>,
    /// Remind this long before the due time: 0 (at the due time), 10m, 1h,
    /// 1d. Follows the task when its due time moves. Needs a due time; a task
    /// with one is reminded at it unless told otherwise.
    #[arg(long, value_name = "DURATION")]
    pub remind_before: Option<String>,
    /// Priority: 0 (none) to 3 (high).
    #[arg(long, short, value_parser = clap::value_parser!(u8).range(0..=3))]
    pub priority: Option<u8>,
    /// How long it should take, in minutes (5 to 1440).
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u16).range(5..=1440))]
    pub minutes: Option<u16>,
    /// Project slug.
    #[arg(long)]
    pub project: Option<String>,
    /// Category slug.
    #[arg(long)]
    pub category: Option<String>,
    /// A tag (repeatable). On `edit`, replaces the task's tags.
    #[arg(long = "tag", short = 't', value_name = "TAG")]
    pub tags: Vec<String>,
    /// Repeat it: "every weekday", "every 2 weeks on mon", "on last fri",
    /// "every 3 days after done", "… until 2027-06-01". Needs a due date
    /// (or starts from today).
    #[arg(long, value_name = "RULE")]
    pub repeat: Option<String>,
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
    /// No reminder, even with a due time.
    #[arg(long, conflicts_with_all = ["remind", "remind_before"])]
    pub no_remind: bool,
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
    /// Clear the due date (and time, and any repeat).
    #[arg(long, conflicts_with_all = ["due", "time"])]
    pub no_due: bool,
    /// Stop repeating, keeping the current due date.
    #[arg(long, conflicts_with = "repeat")]
    pub no_repeat: bool,
    /// Clear the due time, keeping the date.
    #[arg(long, conflicts_with = "time")]
    pub no_time: bool,
    /// Clear the reminder.
    #[arg(long, conflicts_with_all = ["remind", "remind_before"])]
    pub no_remind: bool,
    /// Clear the project.
    #[arg(long, conflicts_with = "project")]
    pub no_project: bool,
    /// Clear the category.
    #[arg(long, conflicts_with = "category")]
    pub no_category: bool,
    /// Clear the length estimate.
    #[arg(long, conflicts_with = "minutes")]
    pub no_minutes: bool,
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
        remind_before: if args.no_remind {
            Some(None)
        } else {
            f.remind_before
                .as_deref()
                .map(parse_minutes_before)
                .transpose()?
                .map(Some)
        },
        priority: f.priority,
        minutes: f.minutes,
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
        recurrence: f.repeat.as_deref().map(parse_rule).transpose()?,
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
    } else if let Some(before) = &f.remind_before {
        patch.remind_before = Some(Some(parse_minutes_before(before)?));
    }
    if args.no_minutes {
        patch.minutes = Some(None);
    } else if let Some(minutes) = f.minutes {
        patch.minutes = Some(Some(minutes));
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
    if args.no_repeat {
        patch.recurrence = Some(None);
    } else if let Some(rule) = &f.repeat {
        patch.recurrence = Some(Some(parse_rule(rule)?));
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

/// Builds the body of `POST /v1/blocks`. `task_id` is filled in by the
/// caller, which has to look it up.
pub fn new_block(args: &BlockAddArgs, clock: Clock) -> Result<NewBlock, CliError> {
    Ok(NewBlock {
        task_id: None,
        title: args.title.clone(),
        date: clock.due_date(args.on.as_deref().unwrap_or("today"))?,
        start: parse_flag_time("--start", &args.start)?,
        minutes: crate::clock::length(&args.length)?,
        protected: protect_flag(args.protect, args.no_protect),
        recurrence: args.repeat.as_deref().map(parse_rule).transpose()?,
    })
}

/// Builds the body of `PATCH /v1/blocks/{id}`, except a new `task_id`, which
/// the caller looks up.
pub fn block_patch(args: &BlockEditArgs, clock: Clock) -> Result<BlockPatch, CliError> {
    let mut patch = BlockPatch {
        title: args.title.clone(),
        date: args.on.as_deref().map(|d| clock.due_date(d)).transpose()?,
        start: args
            .start
            .as_deref()
            .map(|t| parse_flag_time("--start", t))
            .transpose()?,
        minutes: args.length.as_deref().map(crate::clock::length).transpose()?,
        ..BlockPatch::default()
    };
    if args.no_task {
        patch.task_id = Some(None);
    }
    if args.no_repeat {
        patch.recurrence = Some(None);
    } else if let Some(rule) = &args.repeat {
        patch.recurrence = Some(Some(parse_rule(rule)?));
    }
    if args.auto_protect {
        patch.protected = Some(None);
    } else if let Some(protected) = protect_flag(args.protect, args.no_protect) {
        patch.protected = Some(Some(protected));
    }
    Ok(patch)
}

/// Builds the body of `POST /v1/lists`.
pub fn new_list(args: &ListAddArgs) -> Result<NewList, CliError> {
    let name = args.name.join(" ");
    if name.trim().is_empty() {
        return Err(CliError::Usage("the name is empty".into()));
    }
    Ok(NewList {
        name,
        template: args.template.then_some(true),
        recurrence: args.repeat.as_deref().map(parse_rule).transpose()?,
        start_time: args
            .at
            .as_deref()
            .map(|t| parse_flag_time("--at", t))
            .transpose()?,
    })
}

/// Builds the body of `PATCH /v1/lists/{id}`.
pub fn list_patch(args: &ListEditArgs) -> Result<ListPatch, CliError> {
    let mut patch = ListPatch {
        name: args.rename.clone(),
        ..ListPatch::default()
    };
    if args.template {
        patch.template = Some(true);
    } else if args.no_template {
        patch.template = Some(false);
    }
    if args.no_repeat {
        patch.recurrence = Some(None);
    } else if let Some(rule) = &args.repeat {
        patch.recurrence = Some(Some(parse_rule(rule)?));
    }
    if args.no_at {
        patch.start_time = Some(None);
    } else if let Some(at) = &args.at {
        patch.start_time = Some(Some(parse_flag_time("--at", at)?));
    }
    Ok(patch)
}

/// Parses `--at`.
pub fn parse_at(value: &str) -> Result<DueTime, CliError> {
    parse_flag_time("--at", value)
}

fn protect_flag(protect: bool, no_protect: bool) -> Option<bool> {
    match (protect, no_protect) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    }
}

fn parse_rule(value: &str) -> Result<Recurrence, CliError> {
    Recurrence::parse(value).map_err(|e| CliError::Usage(format!("--repeat: {}", e.message)))
}

/// `0`, `at`, `15`, `15m`, `2h` or `1d` as minutes.
fn parse_minutes_before(value: &str) -> Result<u32, CliError> {
    let value = value.trim().to_ascii_lowercase();
    let bad = || {
        CliError::Usage(format!(
            "--remind-before: `{value}` is not a duration: use 0, 10m, 1h or 1d"
        ))
    };
    if value == "at" || value == "0" {
        return Ok(0);
    }
    let (number, unit) = match value.char_indices().find(|(_, c)| !c.is_ascii_digit()) {
        Some((at, _)) => value.split_at(at),
        None => (value.as_str(), "m"),
    };
    let number: u32 = number.parse().map_err(|_| bad())?;
    let scale = match unit {
        "m" | "min" | "mins" => 1,
        "h" | "hr" | "hrs" => 60,
        "d" | "day" | "days" => 1440,
        _ => return Err(bad()),
    };
    number.checked_mul(scale).ok_or_else(bad)
}

fn parse_time(value: &str) -> Result<DueTime, CliError> {
    parse_flag_time("--time", value)
}

fn parse_flag_time(flag: &str, value: &str) -> Result<DueTime, CliError> {
    DueTime::parse(value.trim()).map_err(|e| CliError::Usage(format!("{flag}: {}", e.message)))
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
    fn repeat_rules_are_read_and_cleared() {
        let task = add(&["Water", "plants", "--due", "today", "--repeat", "every Sunday"]).unwrap();
        assert_eq!(task.recurrence.unwrap().to_string(), "every week on sun");
        assert!(
            add(&["x", "--repeat", "sometimes"])
                .unwrap_err()
                .to_string()
                .contains("--repeat")
        );
        let current = task_with("019b0000-aaaa-7000-8000-00000000a1b2", "x");
        assert_eq!(
            serde_json::to_value(edit(&["--no-repeat"], &current).unwrap()).unwrap(),
            serde_json::json!({"recurrence": null})
        );
        assert!(
            Cli::try_parse_from(["taskdeck", "edit", "a1b2", "--repeat", "daily", "--no-repeat"]).is_err()
        );
    }

    #[test]
    fn block_flags_map_to_a_new_block() {
        let Command::Block(BlockCommand::Add(args)) = parse(&[
            "block",
            "add",
            "a1b2",
            "--on",
            "tomorrow",
            "--start",
            "09:00",
            "--length",
            "3h",
            "--repeat",
            "weekdays",
            "--no-protect",
        ]) else {
            unreachable!()
        };
        let block = new_block(&args, clock()).unwrap();
        assert_eq!(block.date.as_str(), "2026-12-09");
        assert_eq!(block.start.as_str(), "09:00");
        assert_eq!(block.minutes, 180);
        assert_eq!(block.protected, Some(false));
        assert_eq!(block.recurrence.unwrap().to_string(), "every weekday");
        // A block needs a task or a title.
        assert!(
            Cli::try_parse_from(["taskdeck", "block", "add", "--start", "09:00", "--length", "1h"]).is_err()
        );
        assert!(
            Cli::try_parse_from([
                "taskdeck", "block", "add", "--title", "Focus", "--start", "09:00", "--length", "1h"
            ])
            .is_ok()
        );
    }

    #[test]
    fn block_edit_sends_only_what_changed() {
        let Command::Block(BlockCommand::Edit(args)) = parse(&[
            "block",
            "edit",
            "b1",
            "--length",
            "45m",
            "--auto-protect",
            "--no-repeat",
        ]) else {
            unreachable!()
        };
        assert_eq!(
            serde_json::to_value(block_patch(&args, clock()).unwrap()).unwrap(),
            serde_json::json!({"minutes": 45, "protected": null, "recurrence": null})
        );
    }

    #[test]
    fn minutes_are_set_and_cleared() {
        assert_eq!(add(&["Read", "--minutes", "45"]).unwrap().minutes, Some(45));
        assert!(Cli::try_parse_from(["taskdeck", "add", "x", "--minutes", "2"]).is_err());
        let current = task_with("019b0000-aaaa-7000-8000-00000000a1b2", "x");
        assert_eq!(
            serde_json::to_value(edit(&["--minutes", "90"], &current).unwrap()).unwrap(),
            serde_json::json!({"minutes": 90})
        );
        assert_eq!(
            serde_json::to_value(edit(&["--no-minutes"], &current).unwrap()).unwrap(),
            serde_json::json!({"minutes": null})
        );
    }

    #[test]
    fn list_flags_make_templates_and_routines() {
        let Command::List(ListCommand::Add(args)) = parse(&[
            "list",
            "add",
            "Morning",
            "--template",
            "--repeat",
            "weekdays",
            "--at",
            "07:00",
        ]) else {
            unreachable!()
        };
        assert_eq!(
            serde_json::to_value(new_list(&args).unwrap()).unwrap(),
            serde_json::json!({
                "name": "Morning", "template": true, "recurrence": "every weekday", "start_time": "07:00"
            })
        );
        // A routine needs a template.
        assert!(Cli::try_parse_from(["taskdeck", "list", "add", "x", "--repeat", "daily"]).is_err());

        let Command::List(ListCommand::Edit(args)) =
            parse(&["list", "edit", "Morning", "--no-repeat", "--no-at"])
        else {
            unreachable!()
        };
        assert_eq!(
            serde_json::to_value(list_patch(&args).unwrap()).unwrap(),
            serde_json::json!({"recurrence": null, "start_time": null})
        );
        let Command::List(ListCommand::Edit(args)) = parse(&["list", "edit", "Morning", "--no-template"])
        else {
            unreachable!()
        };
        assert_eq!(
            serde_json::to_value(list_patch(&args).unwrap()).unwrap(),
            serde_json::json!({"template": false})
        );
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

    #[test]
    fn remind_before_reads_durations() {
        for (text, minutes) in [
            ("0", 0),
            ("at", 0),
            ("15", 15),
            ("10m", 10),
            ("2h", 120),
            ("1d", 1440),
        ] {
            assert_eq!(parse_minutes_before(text).unwrap(), minutes, "{text}");
        }
        for text in ["", "soon", "5w", "-5m"] {
            assert!(parse_minutes_before(text).is_err(), "{text}");
        }
    }
}
