//! Finding the row a person meant: a task from a short id, a list from its
//! name, a project or category from its slug.
//!
//! Task ids are UUIDv7 strings. Their leading characters encode the creation time, so
//! tasks made the same week share a prefix; the trailing characters are
//! random. The CLI therefore shows the **last 8 characters** as the short id,
//! and accepts any unambiguous start *or* end of an id.

use taskdeck_core::api::{Block, CalendarInfo, Category, List, Project, Task};

use crate::error::CliError;

/// How many characters of an id the CLI shows.
pub const SHORT_ID_LEN: usize = 8;

/// Shortest input accepted as a partial id, to avoid accidental matches.
const MIN_PARTIAL_LEN: usize = 4;

/// The short form of an id: its last [`SHORT_ID_LEN`] characters.
pub fn short_id(id: &str) -> &str {
    id.char_indices()
        .rev()
        .nth(SHORT_ID_LEN - 1)
        .map_or(id, |(start, _)| &id[start..])
}

/// Whether `input` is a whole id, which can be used without a lookup.
pub fn is_full_id(input: &str) -> bool {
    input.len() == 36 && input.bytes().filter(|&b| b == b'-').count() == 4
}

/// Finds the one task whose id equals, starts with or ends with `input`.
pub fn task<'a>(tasks: &'a [Task], input: &str) -> Result<&'a Task, CliError> {
    by_id(tasks, input, "task", |t| &t.id, |t| t.title.clone())
}

/// Finds a Google calendar by its id or its name (ignoring case).
pub fn calendar<'a>(calendars: &'a [CalendarInfo], input: &str) -> Result<&'a CalendarInfo, CliError> {
    let wanted = input.trim();
    if let Some(exact) = calendars.iter().find(|c| c.id == wanted) {
        return Ok(exact);
    }
    let named: Vec<&CalendarInfo> = calendars
        .iter()
        .filter(|c| c.name.eq_ignore_ascii_case(wanted))
        .collect();
    match named.as_slice() {
        [one] => Ok(one),
        [] => Err(CliError::Usage(format!(
            "no calendar is called `{wanted}`; see `taskdeck calendar ls`"
        ))),
        _ => Err(CliError::Usage(format!(
            "several calendars are called `{wanted}`; use the id from `taskdeck calendar ls`"
        ))),
    }
}

/// Finds the one time block whose id equals, starts with or ends with `input`.
pub fn block<'a>(blocks: &'a [Block], input: &str) -> Result<&'a Block, CliError> {
    by_id(
        blocks,
        input,
        "block",
        |b| &b.id,
        |b| format!("{} {}", b.date, b.start),
    )
}

fn by_id<'a, T>(
    items: &'a [T],
    input: &str,
    noun: &str,
    id: impl Fn(&T) -> &str,
    label: impl Fn(&T) -> String,
) -> Result<&'a T, CliError> {
    let input = input.trim().to_ascii_lowercase();
    if let Some(exact) = items.iter().find(|t| id(t) == input) {
        return Ok(exact);
    }
    if input.len() < MIN_PARTIAL_LEN {
        return Err(CliError::Usage(format!(
            "`{input}` is too short to be an id: give at least {MIN_PARTIAL_LEN} characters"
        )));
    }
    let matches: Vec<&T> = items
        .iter()
        .filter(|t| id(t).starts_with(&input) || id(t).ends_with(&input))
        .collect();
    match matches.as_slice() {
        [one] => Ok(one),
        [] => Err(CliError::Usage(format!("no {noun} with id `{input}`"))),
        many => Err(CliError::Usage(format!(
            "`{input}` matches {} {noun}s ({}); give more of the id",
            many.len(),
            many.iter()
                .map(|t| format!("{} {}", short_id(id(t)), label(t)))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// Finds a list by id, or by name ignoring case.
pub fn list<'a>(lists: &'a [List], input: &str) -> Result<&'a List, CliError> {
    let wanted = input.trim();
    lists
        .iter()
        .find(|l| l.id == wanted)
        .or_else(|| lists.iter().find(|l| l.name.eq_ignore_ascii_case(wanted)))
        .ok_or_else(|| {
            CliError::Usage(format!(
                "no list named `{wanted}` (lists: {})",
                lists
                    .iter()
                    .map(|l| l.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })
}

/// Finds a project by slug (or id).
pub fn project<'a>(projects: &'a [Project], input: &str) -> Result<&'a Project, CliError> {
    let wanted = input.trim().to_ascii_lowercase();
    projects
        .iter()
        .find(|p| p.slug.as_str() == wanted || p.id == wanted)
        .ok_or_else(|| {
            CliError::Usage(format!(
                "no project `{wanted}` (see `taskdeck projects`; create it in the app first)"
            ))
        })
}

/// Finds a category by slug (or id).
pub fn category<'a>(categories: &'a [Category], input: &str) -> Result<&'a Category, CliError> {
    let wanted = input.trim().to_ascii_lowercase();
    categories
        .iter()
        .find(|c| c.slug.as_str() == wanted || c.id == wanted)
        .ok_or_else(|| {
            CliError::Usage(format!(
                "no category `{wanted}` (see `taskdeck categories`; create it in the app first)"
            ))
        })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use taskdeck_core::Timestamp;
    use taskdeck_core::api::TaskStatus;

    pub fn task_with(id: &str, title: &str) -> Task {
        let now = Timestamp::parse("2026-12-08T00:00:00Z").unwrap();
        Task {
            id: id.into(),
            list_id: "list".into(),
            parent_id: None,
            title: title.into(),
            notes: String::new(),
            status: TaskStatus::Open,
            due_date: None,
            due_time: None,
            remind_at: None,
            remind_before: None,
            recurrence: None,
            next_due_date: None,
            priority: 0,
            minutes: None,
            category_id: None,
            project_id: None,
            tags: Vec::new(),
            routine_id: None,
            position: 0,
            completed_at: None,
            created_by: "test".into(),
            external_id: None,
            created_at: now.clone(),
            updated_at: now,
            deleted_at: None,
            rev: 1,
        }
    }

    const A: &str = "019b0000-aaaa-7000-8000-00000000a1b2";
    const B: &str = "019b0000-aaaa-7000-8000-00000000c3d4";

    #[test]
    fn short_ids_are_the_random_tail() {
        assert_eq!(short_id(A), "0000a1b2");
        assert_eq!(short_id("abc"), "abc");
        assert!(is_full_id(A));
        assert!(!is_full_id("0000a1b2"));
    }

    #[test]
    fn partial_ids_match_either_end_when_unambiguous() {
        let tasks = [task_with(A, "first"), task_with(B, "second")];
        assert_eq!(task(&tasks, "a1b2").unwrap().title, "first");
        assert_eq!(task(&tasks, "0000C3D4").unwrap().title, "second");
        assert_eq!(task(&tasks, A).unwrap().title, "first");
        let ambiguous = task(&tasks, "019b0000").unwrap_err().to_string();
        assert!(ambiguous.contains("matches 2 tasks"), "{ambiguous}");
        assert!(task(&tasks, "ffff").unwrap_err().to_string().contains("no task"));
        assert!(task(&tasks, "a1").unwrap_err().to_string().contains("too short"));
    }
}
