//! Plain-text output for people. (`--json` prints the API's objects instead.)
//!
//! A task line reads: short id, checkbox, priority, due, title, then
//! `+project @category #tag`. Subtasks are indented under their parent.

use std::collections::HashMap;
use std::fmt::Write as _;

use taskdeck_core::api::{
    Agenda, Applied, Block, CalendarInfo, CalendarStatus, Category, DayPlan, List, Project, Task, TaskStatus,
};
use taskdeck_core::{DueDate, Slug};

use crate::clock::Clock;
use crate::resolve::short_id;

/// The rows a task refers to by id, for showing names instead.
#[derive(Default)]
pub struct Names {
    /// Every list.
    pub lists: Vec<List>,
    /// Every project.
    pub projects: Vec<Project>,
    /// Every category.
    pub categories: Vec<Category>,
}

impl Names {
    fn list<'a>(&'a self, id: &'a str) -> &'a str {
        self.lists.iter().find(|l| l.id == id).map_or(id, |l| &l.name)
    }

    fn project<'a>(&'a self, id: &'a str) -> &'a str {
        self.projects
            .iter()
            .find(|p| p.id == id)
            .map_or(id, |p| p.slug.as_str())
    }

    fn category<'a>(&'a self, id: &'a str) -> &'a str {
        self.categories
            .iter()
            .find(|c| c.id == id)
            .map_or(id, |c| c.slug.as_str())
    }
}

/// `!`, `!!` or `!!!` for priorities 1 to 3.
pub fn priority_marker(priority: u8) -> &'static str {
    match priority {
        0 => "",
        1 => "!",
        2 => "!!",
        _ => "!!!",
    }
}

/// The due date, with the time if there is one.
pub fn due(task: &Task) -> String {
    match (&task.due_date, &task.due_time) {
        (Some(date), Some(time)) => format!("{date} {time}"),
        (Some(date), None) => date.to_string(),
        _ => String::new(),
    }
}

/// `+project @category #tag …`, skipping what's unset.
pub fn labels(task: &Task, names: &Names) -> String {
    let mut parts = Vec::new();
    if let Some(project) = &task.project_id {
        parts.push(format!("+{}", names.project(project)));
    }
    if let Some(category) = &task.category_id {
        parts.push(format!("@{}", names.category(category)));
    }
    parts.extend(task.tags.iter().map(|tag| format!("#{tag}")));
    parts.join(" ")
}

/// The task table, grouped under list headings in the server's order.
pub fn task_table(tasks: &[Task], names: &Names) -> String {
    if tasks.is_empty() {
        return "No tasks.\n".to_owned();
    }
    let due_width = tasks.iter().map(|t| due(t).len()).max().unwrap_or(0);
    let mut out = String::new();
    let mut current_list: Option<&str> = None;
    for task in tasks {
        if current_list != Some(task.list_id.as_str()) {
            if current_list.is_some() {
                out.push('\n');
            }
            let _ = writeln!(out, "{}", names.list(&task.list_id));
            current_list = Some(&task.list_id);
        }
        let indent = if task.parent_id.is_some() { "    " } else { "  " };
        let check = if task.status == TaskStatus::Done {
            "[x]"
        } else {
            "[ ]"
        };
        let mut line = format!(
            "{indent}{id:<8}  {check} {priority:<3} {due:<due_width$}  {title}",
            id = short_id(&task.id),
            priority = priority_marker(task.priority),
            due = due(task),
            title = task.title,
        );
        let labels = labels(task, names);
        if !labels.is_empty() {
            line.push_str("  ");
            line.push_str(&labels);
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// One line confirming what a command did: `Added 0000a1b2  Buy milk`.
pub fn confirmation(verb: &str, task: &Task) -> String {
    format!("{verb} {}  {}\n", short_id(&task.id), task.title)
}

/// Confirms that a repeating task moved on: `Done 0000a1b2  Water plants (next due 2026-12-20)`.
pub fn moved(verb: &str, task: &Task, next: &DueDate) -> String {
    format!(
        "{verb} {}  {} (next due {next})\n",
        short_id(&task.id),
        task.title
    )
}

/// `09:00-12:00`, or `-24:00` for a block that runs to midnight.
fn span(start: &taskdeck_core::DueTime, minutes: u16) -> String {
    let time = start.time();
    let end =
        u16::try_from(time.hour()).unwrap_or(0) * 60 + u16::try_from(time.minute()).unwrap_or(0) + minutes;
    format!("{start}-{:02}:{:02}", end / 60, end % 60)
}

/// One line confirming what a block command did.
pub fn block_confirmation(verb: &str, block: &Block) -> String {
    let title = if block.title.is_empty() {
        String::new()
    } else {
        format!("  {}", block.title)
    };
    format!(
        "{verb} {}  {} {}{title}\n",
        short_id(&block.id),
        block.date,
        span(&block.start, block.minutes)
    )
}

/// Blocks: short id, first day, time, what for, and how they repeat.
/// `titles` maps task ids to titles.
pub fn block_table(blocks: &[Block], titles: &[(String, String)]) -> String {
    if blocks.is_empty() {
        return "No blocks.\n".to_owned();
    }
    let mut out = String::new();
    for block in blocks {
        let task_title = block
            .task_id
            .as_ref()
            .and_then(|id| titles.iter().find(|(t, _)| t == id))
            .map(|(_, title)| title.as_str());
        let title = match (block.title.as_str(), task_title) {
            ("", Some(task)) => task.to_owned(),
            (own, _) => own.to_owned(),
        };
        let mut line = format!(
            "  {:<8}  {}  {:<11}  {title}",
            short_id(&block.id),
            block.date,
            span(&block.start, block.minutes)
        );
        let mut notes = Vec::new();
        if block.is_protected {
            notes.push("protected".to_owned());
        }
        if let Some(rule) = &block.recurrence {
            notes.push(rule.to_string());
        }
        if let Some(id) = &block.task_id {
            notes.push(format!("task {}", short_id(id)));
        }
        if !notes.is_empty() {
            let _ = write!(line, "  ({})", notes.join(", "));
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// The agenda: overdue tasks, then each day's blocks by time and the tasks
/// due that day.
pub fn agenda(agenda: &Agenda) -> String {
    let mut out = String::new();
    let task_line = |out: &mut String, task: &Task, show_date: bool| {
        let when = match (show_date, &task.due_date, &task.due_time) {
            (true, Some(date), _) => format!("{date}  "),
            (false, _, Some(time)) => format!("{time}  "),
            _ => String::new(),
        };
        let marker = priority_marker(task.priority);
        let marker = if marker.is_empty() {
            String::new()
        } else {
            format!("{marker} ")
        };
        let repeats = if task.recurrence.is_some() {
            "  (repeats)"
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "  {:<8}  {when}{marker}{}{repeats}",
            short_id(&task.id),
            task.title
        );
    };
    if let Some(error) = &agenda.calendar_error {
        let _ = writeln!(out, "Calendar events are missing: {error}\n");
    }
    if !agenda.overdue.is_empty() {
        out.push_str("Overdue\n");
        for task in &agenda.overdue {
            task_line(&mut out, task, true);
        }
        out.push('\n');
    }
    let mut day = agenda.from.date();
    let last = agenda.to.date();
    loop {
        let date = DueDate::from_date(day);
        let today = if date == agenda.today { "  (today)" } else { "" };
        let _ = writeln!(out, "{} {date}{today}", day.strftime("%a"));
        let timed = timeline(agenda, &date);
        let due: Vec<_> = agenda
            .due
            .iter()
            .filter(|t| t.due_date.as_ref() == Some(&date))
            .collect();
        if timed.is_empty() && due.is_empty() {
            out.push_str("  Nothing planned.\n");
        }
        for line in timed {
            out.push_str(&line);
            out.push('\n');
        }
        if !due.is_empty() {
            out.push_str("  due\n");
            for task in due {
                out.push_str("  ");
                task_line(&mut out, task, false);
            }
        }
        match day.tomorrow() {
            Ok(next) if next <= last => {
                out.push('\n');
                day = next;
            }
            _ => break,
        }
    }
    out
}

/// A proposed plan for `date`: its summary, each block by time, then the
/// tasks to move. `titles` maps open task ids to titles.
pub fn plan(date: &DueDate, plan: &DayPlan, titles: &HashMap<String, String>) -> String {
    let mut out = format!("Proposed plan for {} {date}\n", date.date().strftime("%a"));
    if !plan.summary.is_empty() {
        let _ = writeln!(out, "{}", plan.summary);
    }
    out.push('\n');
    if plan.blocks.is_empty() {
        out.push_str("  No blocks proposed.\n");
    }
    let task = |id: &str| {
        let title = titles.get(id).map_or("(a task)", String::as_str);
        format!("{title}  ({})", short_id(id))
    };
    for block in &plan.blocks {
        let start = block.start_time.time();
        let end = start
            .checked_add(jiff::Span::new().minutes(i64::from(block.minutes)))
            .ok()
            .filter(|end| *end > start)
            .map_or_else(|| "24:00".to_owned(), |end| end.strftime("%H:%M").to_string());
        let what = match (&block.task_id, &block.title) {
            (Some(id), _) => task(id),
            (None, Some(title)) => title.clone(),
            (None, None) => String::new(),
        };
        let why = if block.reason.is_empty() {
            String::new()
        } else {
            format!("  — {}", block.reason)
        };
        let _ = writeln!(out, "  {}-{end}  {what}{why}", block.start_time);
    }
    if !plan.defer.is_empty() {
        out.push_str("\nMove to a later day\n");
        for deferral in &plan.defer {
            let why = if deferral.reason.is_empty() {
                String::new()
            } else {
                format!("  — {}", deferral.reason)
            };
            let _ = writeln!(out, "  {}  → {}{why}", task(&deferral.task_id), deferral.to_date);
        }
    }
    out.push_str("\nNothing has changed. Add the blocks you want with `taskdeck block add`.\n");
    out
}

/// One day's blocks and calendar events, by start time, all-day events first.
fn timeline(agenda: &Agenda, date: &DueDate) -> Vec<String> {
    let event_title = |id: &str| {
        agenda
            .events
            .iter()
            .find(|e| e.id == id)
            .map_or_else(|| id.to_owned(), |e| e.title.clone())
    };
    let mut timed: Vec<(String, String)> = Vec::new();
    for event in agenda.events.iter().filter(|e| {
        if e.all_day {
            e.start_date <= *date && *date <= e.end_date
        } else {
            e.start_date == *date
        }
    }) {
        let free = if event.busy { "" } else { ", free" };
        let line = match (&event.start_time, &event.end_time) {
            (Some(start), Some(end)) => format!(
                "  {start}-{end}  {}  [{}{free}]",
                event.title, event.calendar_name
            ),
            _ => format!("  all day      {}  [{}{free}]", event.title, event.calendar_name),
        };
        let line = match &event.join_url {
            Some(url) => format!("{line}  {url}"),
            None => line,
        };
        let key = event
            .start_time
            .as_ref()
            .map_or_else(String::new, ToString::to_string);
        timed.push((key, line));
    }
    for block in agenda.blocks.iter().filter(|b| b.date == *date) {
        let mut notes = vec!["block".to_owned()];
        if block.is_protected {
            notes.push("protected".to_owned());
        }
        if block.repeats {
            notes.push("repeats".to_owned());
        }
        if block.done {
            notes.push("done".to_owned());
        }
        for clash in &block.clashes {
            notes.push(format!("clashes with {}", event_title(clash)));
        }
        timed.push((
            block.start.to_string(),
            format!(
                "  {}-{}  {}  ({})",
                block.start,
                block.end,
                block.title,
                notes.join(", ")
            ),
        ));
    }
    timed.sort_by(|a, b| a.0.cmp(&b.0));
    timed.into_iter().map(|(_, line)| line).collect()
}

/// Whether Google Calendar is connected, and how syncing went.
pub fn calendar_status(status: &CalendarStatus) -> String {
    if !status.connected {
        return "Google Calendar isn't connected. Run `taskdeck calendar connect`.\n".to_owned();
    }
    let mut out = format!(
        "Google Calendar connected as {}\n",
        status.email.as_deref().unwrap_or("?")
    );
    let _ = writeln!(
        out,
        "  reading   {} calendar{}",
        status.read_calendar_ids.len(),
        if status.read_calendar_ids.len() == 1 {
            ""
        } else {
            "s"
        }
    );
    match &status.last_sync_at {
        Some(at) => {
            let _ = writeln!(out, "  blocks    last written {at}");
        }
        None => out.push_str("  blocks    not written yet\n"),
    }
    if let Some(error) = &status.last_error {
        if error == "reconnect needed" {
            out.push_str(
                "  problem   Google no longer accepts the connection: run `taskdeck calendar connect`\n",
            );
        } else {
            let _ = writeln!(out, "  problem   {error}");
        }
    }
    out
}

/// The person's Google calendars: `*` for read ones, and which one blocks go to.
pub fn calendar_table(calendars: &[CalendarInfo]) -> String {
    let mut out = String::new();
    for calendar in calendars {
        let mark = if calendar.read { "*" } else { " " };
        let role = if calendar.taskdeck {
            "  (time blocks are written here)"
        } else if calendar.primary {
            "  (primary)"
        } else {
            ""
        };
        let _ = writeln!(out, "{mark} {}{role}\n    {}", calendar.name, calendar.id);
    }
    if calendars.is_empty() {
        out.push_str("No calendars.\n");
    }
    out
}

/// Everything about one task, its subtasks and notes included.
pub fn task_detail(task: &Task, subtasks: &[Task], names: &Names, clock: Clock) -> String {
    let mut out = format!("{}\n", task.title);
    let mut field = |label: &str, value: &str| {
        if !value.is_empty() {
            let _ = writeln!(out, "  {label:<9} {value}");
        }
    };
    field("id", &task.id);
    field("status", task.status.as_str());
    field("list", names.list(&task.list_id));
    field("due", &due(task));
    if let Some(rule) = &task.recurrence {
        let next = task
            .next_due_date
            .as_ref()
            .map_or(String::new(), |next| format!(" (next {next})"));
        field("repeats", &format!("{rule}{next}"));
    }
    if let Some(remind) = &task.remind_at {
        let before = match task.remind_before {
            Some(0) => " (at the due time)".to_owned(),
            Some(minutes) => format!(" ({} before)", minutes_text(minutes)),
            None => String::new(),
        };
        field("remind", &format!("{}{before}", clock.local(remind)));
    }
    if let Some(minutes) = task.minutes {
        field("length", &minutes_text(u32::from(minutes)));
    }
    if task.priority > 0 {
        field(
            "priority",
            &format!("{} ({})", task.priority, priority_marker(task.priority)),
        );
    }
    field(
        "project",
        task.project_id.as_deref().map_or("", |p| names.project(p)),
    );
    field(
        "category",
        task.category_id.as_deref().map_or("", |c| names.category(c)),
    );
    field(
        "tags",
        &task.tags.iter().map(Slug::as_str).collect::<Vec<_>>().join(", "),
    );
    field("parent", task.parent_id.as_deref().map_or("", short_id));
    field(
        "created",
        &format!("{} by {}", clock.local(&task.created_at), task.created_by),
    );
    if let Some(completed) = &task.completed_at {
        field("completed", &clock.local(completed));
    }
    if !subtasks.is_empty() {
        out.push_str("\n  subtasks\n");
        for sub in subtasks {
            let check = if sub.status == TaskStatus::Done {
                "[x]"
            } else {
                "[ ]"
            };
            let _ = writeln!(out, "    {:<8}  {check} {}", short_id(&sub.id), sub.title);
        }
    }
    if !task.notes.trim().is_empty() {
        out.push_str("\n  notes\n");
        for line in task.notes.trim_end().lines() {
            if line.trim().is_empty() {
                out.push('\n');
            } else {
                let _ = writeln!(out, "    {line}");
            }
        }
    }
    out
}

/// Lists, one per line, with their ids; templates say so.
pub fn list_table(lists: &[List]) -> String {
    let width = lists.iter().map(|l| l.name.chars().count()).max().unwrap_or(0);
    lists.iter().fold(String::new(), |mut out, l| {
        let template = if l.template { "  (template)" } else { "" };
        let _ = writeln!(out, "{:<width$}  {}{template}", l.name, l.id);
        out
    })
}

/// How a template runs: `every weekday at 07:00, next 2026-12-16`, or
/// `applied by hand`.
pub fn routine(list: &List) -> String {
    let Some(rule) = &list.recurrence else {
        return "applied by hand".to_owned();
    };
    let at = list
        .start_time
        .as_ref()
        .map_or(String::new(), |time| format!(" at {time}"));
    let next = list
        .next_run
        .as_ref()
        .map_or_else(|| ", ended".to_owned(), |next| format!(", next {next}"));
    format!("{rule}{at}{next}")
}

/// Template lists: name, id and how each runs.
pub fn template_table(lists: &[List]) -> String {
    let templates: Vec<&List> = lists.iter().filter(|l| l.template).collect();
    if templates.is_empty() {
        return "No templates. Make one with `taskdeck list add <name> --template`.\n".to_owned();
    }
    let width = templates
        .iter()
        .map(|l| l.name.chars().count())
        .max()
        .unwrap_or(0);
    templates.iter().fold(String::new(), |mut out, l| {
        let _ = writeln!(out, "{:<width$}  {}  {}", l.name, l.id, routine(l));
        out
    })
}

/// One line confirming a list command: `Added list Morning (template, every weekday, next …)`.
pub fn list_confirmation(verb: &str, list: &List) -> String {
    if list.template {
        format!("{verb} list {} (template, {})\n", list.name, routine(list))
    } else {
        format!("{verb} list {}\n", list.name)
    }
}

/// What applying a template made: a line per task copied, then the blocks.
pub fn applied(template: &str, date: &DueDate, applied: &Applied) -> String {
    let mut out = format!(
        "Applied {template} to {date}: {} task{}, {} block{}\n",
        applied.tasks.len(),
        if applied.tasks.len() == 1 { "" } else { "s" },
        applied.blocks.len(),
        if applied.blocks.len() == 1 { "" } else { "s" },
    );
    for task in &applied.tasks {
        let indent = if task.parent_id.is_some() { "  " } else { "" };
        let block = applied
            .blocks
            .iter()
            .find(|b| b.task_id.as_deref() == Some(task.id.as_str()))
            .map_or(String::new(), |b| format!("  {}", span(&b.start, b.minutes)));
        let _ = writeln!(out, "  {indent}{:<8}  {}{block}", short_id(&task.id), task.title);
    }
    out
}

/// Projects: slug, name, and whether archived.
pub fn project_table(projects: &[Project]) -> String {
    if projects.is_empty() {
        return "No projects.\n".to_owned();
    }
    let width = projects.iter().map(|p| p.slug.as_str().len()).max().unwrap_or(0);
    projects.iter().fold(String::new(), |mut out, p| {
        let archived = if p.archived { "  (archived)" } else { "" };
        let _ = writeln!(out, "{:<width$}  {}{archived}", p.slug.as_str(), p.name);
        out
    })
}

/// Categories: slug and name.
pub fn category_table(categories: &[Category]) -> String {
    if categories.is_empty() {
        return "No categories.\n".to_owned();
    }
    let width = categories
        .iter()
        .map(|c| c.slug.as_str().len())
        .max()
        .unwrap_or(0);
    categories.iter().fold(String::new(), |mut out, c| {
        let _ = writeln!(out, "{:<width$}  {}", c.slug.as_str(), c.name);
        out
    })
}

/// `90` minutes as `1h 30m`, `1440` as `1d`.
fn minutes_text(minutes: u32) -> String {
    let (days, hours, mins) = (minutes / 1440, minutes % 1440 / 60, minutes % 60);
    [(days, "d"), (hours, "h"), (mins, "m")]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, unit)| format!("{n}{unit}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resolve::tests::task_with;
    use jiff::civil::date;
    use jiff::tz::offset;
    use taskdeck_core::{DueDate, DueTime, Slug, Timestamp};

    fn names() -> Names {
        let now = Timestamp::parse("2026-12-08T00:00:00Z").unwrap();
        Names {
            lists: vec![List {
                id: "list".into(),
                name: "Inbox".into(),
                position: 0,
                template: false,
                recurrence: None,
                start_time: None,
                next_run: None,
                created_at: now.clone(),
                updated_at: now.clone(),
                deleted_at: None,
                rev: 1,
            }],
            projects: vec![Project {
                id: "p1".into(),
                slug: Slug::parse("home").unwrap(),
                name: "Home".into(),
                color: taskdeck_core::Color::Gray,
                archived: false,
                created_at: now.clone(),
                updated_at: now,
                deleted_at: None,
                rev: 1,
            }],
            categories: Vec::new(),
        }
    }

    #[test]
    fn task_lines_align_and_carry_labels() {
        let mut milk = task_with("019b0000-aaaa-7000-8000-00000000a1b2", "Buy milk");
        milk.priority = 2;
        milk.due_date = Some(DueDate::parse("2026-12-24").unwrap());
        milk.due_time = Some(DueTime::parse("09:30").unwrap());
        milk.project_id = Some("p1".into());
        milk.tags = vec![Slug::parse("errand").unwrap()];
        let mut sub = task_with("019b0000-aaaa-7000-8000-00000000c3d4", "Oat milk");
        sub.parent_id = Some(milk.id.clone());
        sub.status = TaskStatus::Done;
        let table = task_table(&[milk, sub], &names());
        assert_eq!(
            table,
            "Inbox\n  0000a1b2  [ ] !!  2026-12-24 09:30  Buy milk  +home #errand\n    \
             0000c3d4  [x]                       Oat milk\n"
        );
        assert_eq!(task_table(&[], &names()), "No tasks.\n");
    }

    #[test]
    fn detail_shows_set_fields_only() {
        let mut task = task_with("019b0000-aaaa-7000-8000-00000000a1b2", "Call the bank");
        task.notes = "About the wire fee.\n\nAsk for Dana.".into();
        task.remind_at = Some(Timestamp::parse("2026-12-09T15:00:00Z").unwrap());
        let clock = Clock::fixed(date(2026, 12, 8), offset(-6));
        let text = task_detail(&task, &[], &names(), clock);
        assert!(text.starts_with("Call the bank\n  id        019b0000"), "{text}");
        assert!(text.contains("  remind    2026-12-09 09:00\n"), "{text}");
        assert!(text.contains("  list      Inbox\n"));
        assert!(!text.contains("priority"));
        assert!(
            text.ends_with("  notes\n    About the wire fee.\n\n    Ask for Dana.\n"),
            "{text}"
        );
    }

    #[test]
    fn a_plan_lists_blocks_with_their_end_and_the_tasks_to_move() {
        let proposal: DayPlan = serde_json::from_value(serde_json::json!({
            "summary": "Report first.",
            "blocks": [
                { "task_id": "019baaaa1111", "title": null, "start_time": "09:00", "minutes": 90, "reason": "overdue" },
                { "task_id": null, "title": "Lunch", "start_time": "23:30", "minutes": 30, "reason": "" },
            ],
            "defer": [{ "task_id": "019bbbbb2222", "to_date": "2026-12-20", "reason": "no room" }],
        }))
        .unwrap();
        let titles = HashMap::from([("019baaaa1111".to_owned(), "Write report".to_owned())]);
        let text = plan(&DueDate::parse("2026-12-17").unwrap(), &proposal, &titles);
        assert!(
            text.starts_with("Proposed plan for Thu 2026-12-17\nReport first.\n\n"),
            "{text}"
        );
        assert!(
            text.contains("  09:00-10:30  Write report  (aaaa1111)  — overdue\n"),
            "{text}"
        );
        assert!(text.contains("  23:30-24:00  Lunch\n"), "{text}");
        assert!(
            text.contains("  (a task)  (bbbb2222)  → 2026-12-20  — no room\n"),
            "{text}"
        );
    }

    #[test]
    fn the_agenda_mixes_events_with_blocks_and_marks_clashes() {
        use taskdeck_core::api::{AgendaBlock, CalendarEvent};
        let day = DueDate::parse("2026-12-10").unwrap();
        let time = |t: &str| DueTime::parse(t).unwrap();
        let event = |id: &str, title: &str, start: Option<&str>, end: Option<&str>| CalendarEvent {
            id: id.into(),
            calendar_id: "me".into(),
            calendar_name: "Me".into(),
            color: None,
            title: title.into(),
            all_day: start.is_none(),
            start_date: day.clone(),
            start_time: start.map(time),
            end_date: day.clone(),
            end_time: end.map(time),
            busy: true,
            html_link: None,
            join_url: None,
            location: None,
            description: None,
            attendees: Vec::new(),
        };
        let agenda = Agenda {
            from: day.clone(),
            to: day.clone(),
            today: day.clone(),
            blocks: vec![AgendaBlock {
                block_id: "b".into(),
                date: day.clone(),
                start: time("09:00"),
                end: "11:00".into(),
                minutes: 120,
                title: "Focus".into(),
                task_id: None,
                priority: 0,
                done: false,
                is_protected: false,
                repeats: false,
                clashes: vec!["standup".into()],
            }],
            due: Vec::new(),
            overdue: Vec::new(),
            events: vec![
                event("holiday", "Holiday", None, None),
                event("standup", "Standup", Some("10:00"), Some("10:15")),
            ],
            calendar_error: None,
        };
        assert_eq!(
            agenda_text(&agenda),
            "Thu 2026-12-10  (today)\n  all day      Holiday  [Me]\n  \
             09:00-11:00  Focus  (block, clashes with Standup)\n  10:00-10:15  Standup  [Me]\n"
        );
    }

    fn agenda_text(value: &Agenda) -> String {
        agenda(value)
    }
}
