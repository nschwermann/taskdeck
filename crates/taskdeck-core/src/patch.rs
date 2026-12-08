//! Support for partial updates (`PATCH`) that can clear a field.
//!
//! JSON gives a nullable field three states: absent ("leave it alone"), `null`
//! ("clear it") and a value ("set it"). These map onto `Option<Option<T>>` as
//! `None`, `Some(None)` and `Some(Some(v))`. Serde collapses the first two by
//! default; [`double_option`] keeps them apart.

use serde::{Deserialize, Deserializer};

/// Deserializes a field into `Option<Option<T>>`, keeping "absent" and `null` apart.
///
/// Use it with `#[serde(default, deserialize_with = "double_option")]`: when the
/// field is absent, `default` leaves it `None` and this function never runs.
pub fn double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Applies a three-state patch value to `target`, returning whether it changed.
#[allow(
    clippy::option_option,
    reason = "the three states are the point; see the module docs"
)]
pub fn apply<T: PartialEq>(target: &mut Option<T>, patch: Option<Option<T>>) -> bool {
    match patch {
        Some(value) if *target != value => {
            *target = value;
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    #[allow(clippy::option_option, reason = "exercising the three-state shape")]
    struct Patch {
        #[serde(default, deserialize_with = "double_option")]
        note: Option<Option<String>>,
    }

    #[test]
    fn keeps_absent_null_and_value_apart() {
        let absent: Patch = serde_json::from_str("{}").unwrap();
        let null: Patch = serde_json::from_str(r#"{"note":null}"#).unwrap();
        let value: Patch = serde_json::from_str(r#"{"note":"hi"}"#).unwrap();
        assert_eq!(absent.note, None);
        assert_eq!(null.note, Some(None));
        assert_eq!(value.note, Some(Some("hi".to_owned())));
    }

    #[test]
    fn apply_reports_real_changes_only() {
        let mut field = Some(1);
        assert!(!apply(&mut field, None));
        assert!(!apply(&mut field, Some(Some(1))));
        assert!(apply(&mut field, Some(Some(2))));
        assert_eq!(field, Some(2));
        assert!(apply(&mut field, Some(None)));
        assert_eq!(field, None);
    }
}
