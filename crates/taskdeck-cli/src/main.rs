//! `taskdeck`: the Taskdeck command line, for people and coding agents.
//!
//! Every command talks to the server over its HTTP API; nothing is cached
//! locally. `--json` prints the API's own objects, so scripts and agents parse
//! the same shapes the apps do.

mod args;
mod client;
mod clock;
mod config;
mod error;
mod format;
mod resolve;

use std::io::Write;
use std::process::ExitCode;

use clap::Parser;
use serde::Serialize;
use taskdeck_core::DueDate;
use taskdeck_core::api::{
    ApplyTemplate, Block, BlockQuery, List, MoveTask, StatusFilter, Task, TaskQuery, TaskStatus,
};

use crate::args::{
    AddArgs, AgendaArgs, ApplyArgs, BlockCommand, CalendarCommand, Cli, Command, EditArgs, ListCommand,
    LsArgs, PlanArgs,
};
use crate::client::Client;
use crate::clock::{Clock, DueFilter};
use crate::config::Config;
use crate::error::CliError;
use crate::format::Names;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("taskdeck: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), CliError> {
    let clock = Clock::system();
    let client = Client::new(&Config::load()?);
    let app = App {
        client,
        clock,
        json: cli.json,
    };
    match cli.command {
        Command::Ls(args) => app.ls(&args),
        Command::Add(args) => app.add(&args),
        Command::Show { id } => app.show(&id),
        Command::Edit(args) => app.edit(&args),
        Command::Done { id } => {
            let task = app.task(&id)?;
            let occurrence = task.recurrence.as_ref().and(task.due_date.as_ref());
            let after = app.client.complete(&task.id, occurrence)?;
            app.print_moved("Done", &task, &after)
        }
        Command::Skip { id } => {
            let task = app.task(&id)?;
            let after = app.client.skip(&task.id, task.due_date.as_ref())?;
            app.print_moved("Skipped", &task, &after)
        }
        Command::Reopen { id } => {
            let task = app.client.reopen(&app.task(&id)?.id)?;
            app.print_task("Reopened", &task)
        }
        Command::Rm { id } => {
            let task = app.task(&id)?;
            app.client.delete_task(&task.id)?;
            if app.json {
                print_json(&serde_json::json!({ "deleted": task.id }))
            } else {
                print(&format::confirmation("Deleted", &task))
            }
        }
        Command::Lists => {
            let lists = app.client.lists()?;
            app.output(&lists, || format::list_table(&lists))
        }
        Command::List(command) => app.list(command),
        Command::Templates => {
            let lists = app.client.lists()?;
            let templates: Vec<&List> = lists.iter().filter(|l| l.template).collect();
            app.output(&templates, || format::template_table(&lists))
        }
        Command::Apply(args) => app.apply(&args),
        Command::Projects => {
            let projects = app.client.projects()?;
            app.output(&projects, || format::project_table(&projects))
        }
        Command::Categories => {
            let categories = app.client.categories()?;
            app.output(&categories, || format::category_table(&categories))
        }
        Command::Block(command) => app.block(command),
        Command::Agenda(args) => app.agenda(&args),
        Command::Plan(args) => app.plan(args),
        Command::Calendar(command) => app.calendar(command),
    }
}

/// One invocation: the client, today's date, and the output mode.
struct App {
    client: Client,
    clock: Clock,
    json: bool,
}

impl App {
    fn ls(&self, args: &LsArgs) -> Result<(), CliError> {
        let due = args
            .due
            .as_deref()
            .map(|d| DueFilter::parse(d, self.clock))
            .transpose()?;
        let names = self.names(
            args.list.is_some(),
            args.project.is_some(),
            args.category.is_some(),
        )?;
        let query = TaskQuery {
            list_id: args
                .list
                .as_deref()
                .map(|l| resolve::list(&names.lists, l).map(|l| l.id.clone()))
                .transpose()?,
            status: Some(if args.all {
                StatusFilter::All
            } else if args.done {
                StatusFilter::Done
            } else {
                StatusFilter::Open
            }),
            project_id: args
                .project
                .as_deref()
                .map(|p| resolve::project(&names.projects, p).map(|p| p.id.clone()))
                .transpose()?,
            category_id: args
                .category
                .as_deref()
                .map(|c| resolve::category(&names.categories, c).map(|c| c.id.clone()))
                .transpose()?,
            tag: args
                .tag
                .as_deref()
                .map(|t| t.trim_start_matches('#').to_ascii_lowercase()),
            due_by: due.as_ref().and_then(|d| d.due_by(self.clock)),
            external_id: None,
        };
        let mut tasks = self.client.tasks(&query)?;
        if let Some(due) = &due {
            tasks.retain(|t| due.keeps(t.due_date.as_ref(), self.clock));
        }
        if self.json {
            return print_json(&tasks);
        }
        let names = self.names_for(&tasks, names)?;
        print(&format::task_table(&tasks, &names))
    }

    fn add(&self, args: &AddArgs) -> Result<(), CliError> {
        let (projects, categories) = args.needs();
        let names = self.names(args.list.is_some(), projects, categories)?;
        let mut new = args::new_task(args, &names, self.clock)?;
        if let Some(list) = &args.list {
            new.list_id = Some(resolve::list(&names.lists, list)?.id.clone());
        }
        if let Some(parent) = &args.parent {
            new.parent_id = Some(self.task(parent)?.id);
        }
        let task = self.client.create_task(&new)?;
        self.print_task("Added", &task)
    }

    fn show(&self, id: &str) -> Result<(), CliError> {
        let task = self.task(id)?;
        let subtasks: Vec<Task> = self
            .client
            .tasks(&TaskQuery {
                list_id: Some(task.list_id.clone()),
                status: Some(StatusFilter::All),
                ..TaskQuery::default()
            })?
            .into_iter()
            .filter(|t| t.parent_id.as_deref() == Some(task.id.as_str()))
            .collect();
        if self.json {
            return print_json(&task);
        }
        let names = self.names_for(std::slice::from_ref(&task), Names::default())?;
        print(&format::task_detail(&task, &subtasks, &names, self.clock))
    }

    fn edit(&self, args: &EditArgs) -> Result<(), CliError> {
        let current = self.task(&args.id)?;
        let names = self.names(
            args.list.is_some(),
            args.fields.project.is_some(),
            args.fields.category.is_some(),
        )?;
        let patch = args::task_patch(args, &current, &names, self.clock)?;
        if args::is_empty(&patch) && args.list.is_none() {
            return Err(CliError::Usage(
                "nothing to change: pass a field such as --title, --due or --priority".into(),
            ));
        }
        let mut task = current;
        if !args::is_empty(&patch) {
            task = self.client.update_task(&task.id, &patch)?;
        }
        if let Some(list) = &args.list {
            let list_id = resolve::list(&names.lists, list)?.id.clone();
            if list_id != task.list_id {
                let to = MoveTask {
                    list_id: Some(list_id),
                    ..MoveTask::default()
                };
                task = self.client.move_task(&task.id, &to)?;
            }
        }
        self.print_task("Updated", &task)
    }

    fn list(&self, command: ListCommand) -> Result<(), CliError> {
        match command {
            ListCommand::Add(args) => {
                let list = self.client.create_list(&args::new_list(&args)?)?;
                self.output(&list, || format::list_confirmation("Added", &list))
            }
            ListCommand::Edit(args) => {
                let lists = self.client.lists()?;
                let list = resolve::list(&lists, &args.list)?;
                let patch = args::list_patch(&args)?;
                if serde_json::to_string(&patch).is_ok_and(|json| json == "{}") {
                    return Err(CliError::Usage(
                        "nothing to change: pass --rename, --template, --repeat or --at".into(),
                    ));
                }
                let list = self.client.update_list(&list.id, &patch)?;
                self.output(&list, || format::list_confirmation("Updated", &list))
            }
        }
    }

    fn apply(&self, args: &ApplyArgs) -> Result<(), CliError> {
        let lists = self.client.lists()?;
        let template = resolve::list(&lists, &args.template)?;
        if !template.template {
            return Err(CliError::Usage(format!(
                "`{}` isn't a template; see `taskdeck templates`",
                template.name
            )));
        }
        let body = ApplyTemplate {
            date: self.clock.due_date(args.date.as_deref().unwrap_or("today"))?,
            start: args.at.as_deref().map(args::parse_at).transpose()?,
            list_id: args
                .list
                .as_deref()
                .map(|l| resolve::list(&lists, l).map(|l| l.id.clone()))
                .transpose()?,
        };
        let applied = self.client.apply_template(&template.id, &body)?;
        self.output(&applied, || format::applied(&template.name, &body.date, &applied))
    }

    fn block(&self, command: BlockCommand) -> Result<(), CliError> {
        match command {
            BlockCommand::Add(args) => {
                let mut new = args::new_block(&args, self.clock)?;
                if let Some(task) = &args.task {
                    new.task_id = Some(self.task(task)?.id);
                }
                let block = self.client.create_block(&new)?;
                self.output(&block, || format::block_confirmation("Blocked", &block))
            }
            BlockCommand::Ls(args) => {
                let query = BlockQuery {
                    from: args.from.as_deref().map(|d| self.clock.due_date(d)).transpose()?,
                    to: args.to.as_deref().map(|d| self.clock.due_date(d)).transpose()?,
                    task_id: args
                        .task
                        .as_deref()
                        .map(|t| self.task(t).map(|t| t.id))
                        .transpose()?,
                };
                let blocks = self.client.blocks(&query)?;
                if self.json {
                    return print_json(&blocks);
                }
                let titles = self.task_titles(&blocks)?;
                print(&format::block_table(&blocks, &titles))
            }
            BlockCommand::Edit(args) => {
                let block = self.find_block(&args.id)?;
                let mut patch = args::block_patch(&args, self.clock)?;
                if let Some(task) = &args.task {
                    patch.task_id = Some(Some(self.task(task)?.id));
                }
                if serde_json::to_string(&patch).is_ok_and(|json| json == "{}") {
                    return Err(CliError::Usage(
                        "nothing to change: pass a field such as --start, --length or --on".into(),
                    ));
                }
                let block = self.client.update_block(&block.id, &patch)?;
                self.output(&block, || format::block_confirmation("Updated", &block))
            }
            BlockCommand::Rm { id } => {
                let block = self.find_block(&id)?;
                self.client.delete_block(&block.id)?;
                if self.json {
                    print_json(&serde_json::json!({ "deleted": block.id }))
                } else {
                    print(&format::block_confirmation("Deleted", &block))
                }
            }
            BlockCommand::Skip { id, date } => {
                let block = self.find_block(&id)?;
                let block = self.client.skip_block(&block.id, self.clock.due_date(&date)?)?;
                self.output(&block, || format::block_confirmation("Skipped a day of", &block))
            }
        }
    }

    fn agenda(&self, args: &AgendaArgs) -> Result<(), CliError> {
        let from = self.clock.due_date(args.date.as_deref().unwrap_or("today"))?;
        let to = jiff::Span::new()
            .try_days(i64::from(args.days) - 1)
            .ok()
            .and_then(|span| from.date().checked_add(span).ok())
            .map(DueDate::from_date)
            .ok_or_else(|| CliError::Usage("--days goes past the last date there is".into()))?;
        let agenda = self.client.agenda(&from, &to)?;
        self.output(&agenda, || format::agenda(&agenda))
    }

    fn plan(&self, args: PlanArgs) -> Result<(), CliError> {
        let date = self.clock.due_date(args.date.as_deref().unwrap_or("today"))?;
        if !self.json {
            eprintln!("Asking Claude to plan {date}; this can take a minute…");
        }
        let plan = self.client.plan(date.clone(), args.guidance)?;
        if self.json {
            return print_json(&plan);
        }
        let titles = self
            .client
            .tasks(&TaskQuery::default())?
            .into_iter()
            .map(|task| (task.id, task.title))
            .collect();
        print(&format::plan(&date, &plan, &titles))
    }

    fn calendar(&self, command: CalendarCommand) -> Result<(), CliError> {
        match command {
            CalendarCommand::Connect => {
                let connect = self.client.calendar_connect()?;
                if self.json {
                    return print_json(&connect);
                }
                eprintln!("Open this in a browser to connect Google Calendar (it's good for ten minutes):");
                print(&format!("{}\n", connect.url))?;
                #[cfg(target_os = "macos")]
                {
                    let _ = std::process::Command::new("open").arg(&connect.url).status();
                }
                eprintln!("Then check with `taskdeck calendar status`.");
                Ok(())
            }
            CalendarCommand::Status => {
                let status = self.client.calendar_status()?;
                self.output(&status, || format::calendar_status(&status))
            }
            CalendarCommand::Ls => {
                let calendars = self.client.calendars()?;
                self.output(&calendars, || format::calendar_table(&calendars))
            }
            CalendarCommand::Read { calendars, off } => {
                let all = self.client.calendars()?;
                let mut read: Vec<String> = all.iter().filter(|c| c.read).map(|c| c.id.clone()).collect();
                for input in &calendars {
                    let id = resolve::calendar(&all, input)?.id.clone();
                    if off {
                        read.retain(|r| *r != id);
                    } else if !read.contains(&id) {
                        read.push(id);
                    }
                }
                let status = self.client.set_read_calendars(read)?;
                self.output(&status, || format::calendar_status(&status))
            }
            CalendarCommand::Disconnect => {
                self.client.calendar_disconnect()?;
                if self.json {
                    print_json(&serde_json::json!({ "connected": false }))
                } else {
                    print(
                        "Disconnected Google Calendar. The \"Taskdeck\" calendar is still in Google Calendar.\n",
                    )
                }
            }
        }
    }

    /// Finds a block from a full id, or from a short or partial one.
    fn find_block(&self, input: &str) -> Result<Block, CliError> {
        if resolve::is_full_id(input) {
            return self.client.block(input);
        }
        let all = self.client.blocks(&BlockQuery::default())?;
        resolve::block(&all, input).cloned()
    }

    /// The titles of the tasks `blocks` belong to, by task id.
    fn task_titles(&self, blocks: &[Block]) -> Result<Vec<(String, String)>, CliError> {
        if blocks.iter().all(|b| b.task_id.is_none()) {
            return Ok(Vec::new());
        }
        let tasks = self.client.tasks(&TaskQuery {
            status: Some(StatusFilter::All),
            ..TaskQuery::default()
        })?;
        Ok(tasks.into_iter().map(|t| (t.id, t.title)).collect())
    }

    /// Finds a task from a full id, or from a short or partial one.
    fn task(&self, input: &str) -> Result<Task, CliError> {
        if resolve::is_full_id(input) {
            return self.client.task(input);
        }
        let all = self.client.tasks(&TaskQuery {
            status: Some(StatusFilter::All),
            ..TaskQuery::default()
        })?;
        resolve::task(&all, input).cloned()
    }

    /// Fetches only the lookups a command needs.
    fn names(&self, lists: bool, projects: bool, categories: bool) -> Result<Names, CliError> {
        Ok(Names {
            lists: if lists { self.client.lists()? } else { Vec::new() },
            projects: if projects {
                self.client.projects()?
            } else {
                Vec::new()
            },
            categories: if categories {
                self.client.categories()?
            } else {
                Vec::new()
            },
        })
    }

    /// Fills in whatever `names` lacks for showing `tasks`.
    fn names_for(&self, tasks: &[Task], mut names: Names) -> Result<Names, CliError> {
        if names.lists.is_empty() && !tasks.is_empty() {
            names.lists = self.client.lists()?;
        }
        if names.projects.is_empty() && tasks.iter().any(|t| t.project_id.is_some()) {
            names.projects = self.client.projects()?;
        }
        if names.categories.is_empty() && tasks.iter().any(|t| t.category_id.is_some()) {
            names.categories = self.client.categories()?;
        }
        Ok(names)
    }

    fn print_task(&self, verb: &str, task: &Task) -> Result<(), CliError> {
        self.output(task, || format::confirmation(verb, task))
    }

    /// Confirms a completion or skip, saying where a repeating task moved.
    fn print_moved(&self, verb: &str, before: &Task, after: &Task) -> Result<(), CliError> {
        self.output(after, || {
            let moved = after.status == TaskStatus::Open && after.due_date != before.due_date;
            match (&after.due_date, moved) {
                (Some(next), true) => format::moved(verb, after, next),
                _ => format::confirmation(verb, after),
            }
        })
    }

    fn output<T: Serialize>(&self, value: &T, text: impl FnOnce() -> String) -> Result<(), CliError> {
        if self.json {
            print_json(value)
        } else {
            print(&text())
        }
    }
}

/// Writes `value` as pretty JSON.
fn print_json<T: Serialize>(value: &T) -> Result<(), CliError> {
    let mut json = serde_json::to_string_pretty(value).expect("API types always serialize");
    json.push('\n');
    print(&json)
}

/// Writes to stdout, treating a closed pipe (`taskdeck ls | head`) as success.
fn print(text: &str) -> Result<(), CliError> {
    let mut out = std::io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
            Err(CliError::Usage(format!("writing output: {e}")))
        }
        _ => Ok(()),
    }
}
