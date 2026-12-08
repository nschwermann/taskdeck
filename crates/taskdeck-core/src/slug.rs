//! Lowercase kebab-case identifiers for projects, categories and tags.

use std::fmt;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::ValidationError;

/// The longest slug accepted, in bytes.
pub const MAX_LEN: usize = 64;

/// A lowercase kebab-case identifier such as `side-project` or `q3`.
///
/// Slugs name projects, categories and free tags. They are what people type in
/// quick add (`#proj/side-project`) and what agents pass on the command line,
/// so they are restricted to `a-z`, `0-9` and single inner hyphens.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ToSchema)]
#[serde(try_from = "String", into = "String")]
#[schema(value_type = String, pattern = "^[a-z0-9]+(-[a-z0-9]+)*$", example = "side-project")]
pub struct Slug(String);

impl Slug {
    /// Validates `value` as a slug, without changing it.
    pub fn parse(value: impl Into<String>) -> Result<Self, ValidationError> {
        Self::parse_field("slug", value)
    }

    /// Like [`Slug::parse`], but reports errors against `field`.
    pub fn parse_field(field: &'static str, value: impl Into<String>) -> Result<Self, ValidationError> {
        let value = value.into();
        if value.is_empty() || value.len() > MAX_LEN {
            return Err(ValidationError::new(
                field,
                format!("must be 1 to {MAX_LEN} characters"),
            ));
        }
        let well_formed = value.split('-').all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        });
        if !well_formed {
            return Err(ValidationError::new(
                field,
                format!("`{value}` must be lowercase kebab-case (a-z, 0-9, single hyphens)"),
            ));
        }
        Ok(Self(value))
    }

    /// The slug as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Slug {
    type Error = ValidationError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(value)
    }
}

impl From<Slug> for String {
    fn from(slug: Slug) -> Self {
        slug.0
    }
}

impl fmt::Display for Slug {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Removes duplicate tags, keeping the first occurrence of each.
pub fn dedupe(tags: Vec<Slug>) -> Vec<Slug> {
    let mut seen = std::collections::HashSet::new();
    tags.into_iter().filter(|tag| seen.insert(tag.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_kebab_case() {
        for ok in ["a", "q3", "side-project", "a-b-c", "2026"] {
            assert_eq!(Slug::parse(ok).unwrap().as_str(), ok);
        }
    }

    #[test]
    fn rejects_anything_else() {
        for bad in ["", "-a", "a-", "a--b", "Side", "a b", "a_b", "é", &"a".repeat(65)] {
            assert!(Slug::parse(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn deserializing_validates() {
        assert!(serde_json::from_str::<Slug>("\"Bad Slug\"").is_err());
        assert_eq!(serde_json::from_str::<Slug>("\"ok\"").unwrap().as_str(), "ok");
    }

    #[test]
    fn dedupe_keeps_first_occurrence_order() {
        let tags = ["b", "a", "b", "c", "a"]
            .map(|t| Slug::parse(t).unwrap())
            .to_vec();
        let out: Vec<_> = dedupe(tags).iter().map(|t| t.as_str().to_owned()).collect();
        assert_eq!(out, ["b", "a", "c"]);
    }
}
