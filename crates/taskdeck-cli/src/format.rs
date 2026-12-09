//! Plain-text output for people. (`--json` prints the API's objects instead.)
//!
//! A task line reads: short id, checkbox, priority, due, title, then
//! `+project @category #tag`. Subtasks are indented under their parent.

use std::fmt::Write as _;

use taskdeck_core::Slug;
use taskdeck_core::api::{Category, List, Project, Task, TaskStatus};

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
    if let Some(remind) = &task.remind_at {
        field("remind", &clock.local(remind));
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

/// Lists, one per line, with their ids.
pub fn list_table(lists: &[List]) -> String {
    let width = lists.iter().map(|l| l.name.chars().count()).max().unwrap_or(0);
    lists.iter().fold(String::new(), |mut out, l| {
        let _ = writeln!(out, "{:<width$}  {}", l.name, l.id);
        out
    })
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
}
