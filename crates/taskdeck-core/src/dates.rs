//! Calendar dates, wall-clock times and instants, each validated on the way in.
//!
//! All three travel as strings so every client can read them without a date
//! library, and each has exactly one canonical spelling so that comparing two
//! of them as text gives the same answer as comparing them as times.

use std::fmt;

use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;
use time::macros::format_description;
use time::{Date, OffsetDateTime, Time, UtcOffset};
use utoipa::ToSchema;

use crate::ValidationError;

const DATE_FORMAT: &[time::format_description::BorrowedFormatItem<'static>] =
    format_description!("[year]-[month]-[day]");
const TIME_FORMAT: &[time::format_description::BorrowedFormatItem<'static>] =
    format_description!("[hour]:[minute]");
const TIMESTAMP_FORMAT: &[time::format_description::BorrowedFormatItem<'static>] =
    format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z");

/// The day a task is due, as `YYYY-MM-DD`.
///
/// A due date has no time zone: "due on the 24th" means the 24th wherever the
/// person is. An optional [`DueTime`] narrows it to a time of day.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ToSchema)]
#[serde(try_from = "String", into = "String")]
#[schema(value_type = String, format = Date, example = "2026-12-24")]
pub struct DueDate(String);

impl DueDate {
    /// Parses `YYYY-MM-DD`, rejecting dates that don't exist (such as Feb 30).
    pub fn parse(value: &str) -> Result<Self, ValidationError> {
        let date = Date::parse(value, DATE_FORMAT)
            .map_err(|_| ValidationError::new("due_date", format!("`{value}` is not a YYYY-MM-DD date")))?;
        Ok(Self::from_date(date))
    }

    /// Builds a due date from a calendar date.
    pub fn from_date(date: Date) -> Self {
        Self(date.format(DATE_FORMAT).expect("a Date always formats"))
    }

    /// The date as `YYYY-MM-DD`.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The local wall-clock time a task is due, as 24-hour `HH:MM`.
///
/// Only meaningful together with a [`DueDate`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ToSchema)]
#[serde(try_from = "String", into = "String")]
#[schema(value_type = String, pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$", example = "09:30")]
pub struct DueTime(String);

impl DueTime {
    /// Parses 24-hour `HH:MM`.
    pub fn parse(value: &str) -> Result<Self, ValidationError> {
        let parsed = Time::parse(value, TIME_FORMAT).map_err(|_| {
            ValidationError::new("due_time", format!("`{value}` is not a 24-hour HH:MM time"))
        })?;
        Ok(Self(parsed.format(TIME_FORMAT).expect("a Time always formats")))
    }

    /// The time as `HH:MM`.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An instant, as RFC 3339 in UTC with millisecond precision
/// (`2026-12-08T17:30:00.000Z`).
///
/// Any RFC 3339 offset is accepted on input and normalised to UTC, so stored
/// timestamps sort correctly as plain text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ToSchema)]
#[serde(try_from = "String", into = "String")]
#[schema(value_type = String, format = DateTime, example = "2026-12-08T17:30:00.000Z")]
pub struct Timestamp(String);

impl Timestamp {
    /// Parses any RFC 3339 timestamp and normalises it to UTC.
    pub fn parse(value: &str) -> Result<Self, ValidationError> {
        let instant = OffsetDateTime::parse(value, &Rfc3339).map_err(|_| {
            ValidationError::new("timestamp", format!("`{value}` is not an RFC 3339 timestamp"))
        })?;
        Ok(Self::from_datetime(instant))
    }

    /// Builds a timestamp from an instant, truncating to milliseconds.
    pub fn from_datetime(instant: OffsetDateTime) -> Self {
        let utc = instant.to_offset(UtcOffset::UTC);
        Self(
            utc.format(TIMESTAMP_FORMAT)
                .expect("a UTC datetime always formats"),
        )
    }

    /// The current instant, read from the system clock.
    pub fn now() -> Self {
        Self::from_datetime(OffsetDateTime::now_utc())
    }

    /// The timestamp as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

macro_rules! string_conversions {
    ($($ty:ident),*) => {$(
        impl TryFrom<String> for $ty {
            type Error = ValidationError;
            fn try_from(value: String) -> Result<Self, Self::Error> {
                Self::parse(&value)
            }
        }

        impl From<$ty> for String {
            fn from(value: $ty) -> Self {
                value.0
            }
        }

        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    )*};
}

string_conversions!(DueDate, DueTime, Timestamp);

/// Checks the rules that tie a task's date fields together.
///
/// A due time without a due date has nothing to attach to, so it is rejected.
pub fn check_due(due_date: Option<&DueDate>, due_time: Option<&DueTime>) -> Result<(), ValidationError> {
    if due_time.is_some() && due_date.is_none() {
        return Err(ValidationError::new("due_time", "needs a due_date"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_date_accepts_real_dates_only() {
        assert_eq!(DueDate::parse("2026-12-24").unwrap().as_str(), "2026-12-24");
        assert_eq!(DueDate::parse("2028-02-29").unwrap().as_str(), "2028-02-29");
        for bad in ["2026-02-30", "2026-13-01", "26-12-24", "2026-12-24T00:00", ""] {
            assert!(DueDate::parse(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn due_time_is_24_hour_hh_mm() {
        assert_eq!(DueTime::parse("09:30").unwrap().as_str(), "09:30");
        assert_eq!(DueTime::parse("23:59").unwrap().as_str(), "23:59");
        for bad in ["24:00", "9:30", "09:60", "09:30:00", "noon"] {
            assert!(DueTime::parse(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn timestamps_normalise_to_utc_millis() {
        let ts = Timestamp::parse("2026-12-08T11:30:00-06:00").unwrap();
        assert_eq!(ts.as_str(), "2026-12-08T17:30:00.000Z");
        let ts = Timestamp::parse("2026-12-08T17:30:00.123456Z").unwrap();
        assert_eq!(ts.as_str(), "2026-12-08T17:30:00.123Z");
        assert!(Timestamp::parse("2026-12-08 17:30").is_err());
    }

    #[test]
    fn canonical_timestamps_sort_as_text() {
        let earlier = Timestamp::parse("2026-12-08T23:00:00-06:00").unwrap(); // 05:00Z on the 9th
        let later = Timestamp::parse("2026-12-09T06:00:00Z").unwrap();
        assert!(earlier < later);
    }

    #[test]
    fn due_time_needs_due_date() {
        let date = DueDate::parse("2026-12-24").unwrap();
        let time = DueTime::parse("09:00").unwrap();
        assert!(check_due(Some(&date), Some(&time)).is_ok());
        assert!(check_due(Some(&date), None).is_ok());
        assert!(check_due(None, None).is_ok());
        assert_eq!(check_due(None, Some(&time)).unwrap_err().field, "due_time");
    }
}
