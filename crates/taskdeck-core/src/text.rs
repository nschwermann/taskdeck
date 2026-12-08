//! Rules for free text: titles, names and notes.

use crate::ValidationError;

/// The longest task title, list name or label name, in characters.
pub const MAX_TITLE_CHARS: usize = 500;
/// The longest task notes, in characters.
pub const MAX_NOTES_CHARS: usize = 20_000;

/// Trims a title or name and checks it is non-empty and not too long.
pub fn title(field: &'static str, value: &str) -> Result<String, ValidationError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ValidationError::new(field, "must not be empty"));
    }
    if trimmed.chars().count() > MAX_TITLE_CHARS {
        return Err(ValidationError::new(
            field,
            format!("must be at most {MAX_TITLE_CHARS} characters"),
        ));
    }
    Ok(trimmed.to_owned())
}

/// Checks notes are not too long. Notes keep their whitespace except at the end.
pub fn notes(value: &str) -> Result<String, ValidationError> {
    let trimmed = value.trim_end();
    if trimmed.chars().count() > MAX_NOTES_CHARS {
        return Err(ValidationError::new(
            "notes",
            format!("must be at most {MAX_NOTES_CHARS} characters"),
        ));
    }
    Ok(trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_trimmed_and_required() {
        assert_eq!(title("title", "  Buy milk \n").unwrap(), "Buy milk");
        assert!(title("title", "   ").is_err());
        assert!(title("title", &"x".repeat(MAX_TITLE_CHARS + 1)).is_err());
    }

    #[test]
    fn notes_keep_leading_whitespace() {
        assert_eq!(notes("  - step one\n\n").unwrap(), "  - step one");
        assert_eq!(notes("").unwrap(), "");
    }
}
