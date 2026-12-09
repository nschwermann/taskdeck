//! Turning what people type ("today", "2026-12-24 09:00") into the API's
//! dates and instants, and instants back into local time.
//!
//! Everything that depends on the current day or the local time zone goes
//! through [`Clock`], so the rules are tested with a fixed day and offset.

use taskdeck_core::{DueDate, Timestamp};
use time::format_description::well_known::Rfc3339;
use time::macros::format_description;
use time::{Date, Duration, OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::error::CliError;

/// Today's date and the local time zone.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    /// The local calendar day.
    pub today: Date,
    /// `None` means "ask the system for the offset at each instant" (so a
    /// reminder across a daylight-saving change gets the right hour); tests
    /// pin it.
    fixed_offset: Option<UtcOffset>,
}

impl Clock {
    /// The system clock and time zone. Falls back to UTC if the local offset
    /// can't be determined.
    pub fn system() -> Self {
        let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
        Self {
            today: now.date(),
            fixed_offset: None,
        }
    }

    /// A clock pinned to `today` in a fixed offset, for tests.
    #[cfg(test)]
    pub fn fixed(today: Date, offset: UtcOffset) -> Self {
        Self {
            today,
            fixed_offset: Some(offset),
        }
    }

    /// The local offset in effect at `instant`.
    fn offset_at(self, instant: OffsetDateTime) -> UtcOffset {
        self.fixed_offset
            .or_else(|| UtcOffset::local_offset_at(instant).ok())
            .unwrap_or(UtcOffset::UTC)
    }

    /// Parses a due date: `today`, `tomorrow`, or `YYYY-MM-DD`.
    pub fn due_date(self, value: &str) -> Result<DueDate, CliError> {
        match value.trim().to_ascii_lowercase().as_str() {
            "today" => Ok(DueDate::from_date(self.today)),
            "tomorrow" => Ok(DueDate::from_date(self.today + Duration::days(1))),
            other => DueDate::parse(other).map_err(|_| {
                usage(format!(
                    "`{value}` is not a date: use YYYY-MM-DD, today or tomorrow"
                ))
            }),
        }
    }

    /// Parses a reminder: an RFC 3339 instant, or a local `YYYY-MM-DD HH:MM`
    /// (a `T` between the two also works).
    pub fn remind_at(self, value: &str) -> Result<Timestamp, CliError> {
        let value = value.trim();
        if let Ok(instant) = OffsetDateTime::parse(value, &Rfc3339) {
            return Ok(Timestamp::from_datetime(instant));
        }
        let local = value.replacen('T', " ", 1);
        let parsed = PrimitiveDateTime::parse(
            &local,
            format_description!("[year]-[month]-[day] [hour]:[minute]"),
        )
        .map_err(|_| {
            usage(format!(
                "`{value}` is not a reminder time: use `YYYY-MM-DD HH:MM` (local) or RFC 3339"
            ))
        })?;
        // Guess with the offset at that wall time read as UTC, then correct
        // once: exact except within the hour a daylight-saving change skips.
        let guess = parsed.assume_offset(self.offset_at(parsed.assume_utc()));
        let instant = parsed.assume_offset(self.offset_at(guess));
        Ok(Timestamp::from_datetime(instant))
    }

    /// Shows an instant as local `YYYY-MM-DD HH:MM`.
    pub fn local(self, timestamp: &Timestamp) -> String {
        let Ok(instant) = OffsetDateTime::parse(timestamp.as_str(), &Rfc3339) else {
            return timestamp.to_string();
        };
        let local = instant.to_offset(self.offset_at(instant));
        local
            .format(format_description!("[year]-[month]-[day] [hour]:[minute]"))
            .unwrap_or_else(|_| timestamp.to_string())
    }
}

/// Which due dates `taskdeck ls --due` keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DueFilter {
    /// Due before today.
    Overdue,
    /// Due today or earlier (what's on the plate now).
    Today,
    /// Due after today.
    Upcoming,
    /// Due on or before this date.
    By(DueDate),
}

impl DueFilter {
    /// Parses `overdue`, `today`, `upcoming`, `tomorrow` or a date.
    pub fn parse(value: &str, clock: Clock) -> Result<Self, CliError> {
        Ok(match value.trim().to_ascii_lowercase().as_str() {
            "overdue" => Self::Overdue,
            "today" => Self::Today,
            "upcoming" => Self::Upcoming,
            _ => Self::By(clock.due_date(value).map_err(|_| {
                usage(format!(
                    "`{value}` is not a due filter: use today, overdue, upcoming, tomorrow or YYYY-MM-DD"
                ))
            })?),
        })
    }

    /// The `due_by` the server can filter on, if any.
    pub fn due_by(&self, clock: Clock) -> Option<DueDate> {
        match self {
            Self::Overdue => Some(DueDate::from_date(clock.today - Duration::days(1))),
            Self::Today => Some(DueDate::from_date(clock.today)),
            Self::Upcoming => None,
            Self::By(date) => Some(date.clone()),
        }
    }

    /// Whether a task due on `due` passes; the server's `due_by` already did
    /// most of the work, this handles `upcoming`.
    pub fn keeps(&self, due: Option<&DueDate>, clock: Clock) -> bool {
        let today = DueDate::from_date(clock.today);
        match (self, due) {
            (_, None) => false,
            (Self::Upcoming, Some(due)) => *due > today,
            (filter, Some(due)) => filter.due_by(clock).is_none_or(|by| *due <= by),
        }
    }
}

fn usage(message: String) -> CliError {
    CliError::Usage(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::{date, offset};

    fn clock() -> Clock {
        Clock::fixed(date!(2026 - 12 - 08), offset!(-6))
    }

    #[test]
    fn due_dates_accept_words_and_dates() {
        assert_eq!(clock().due_date("today").unwrap().as_str(), "2026-12-08");
        assert_eq!(clock().due_date("Tomorrow").unwrap().as_str(), "2026-12-09");
        assert_eq!(clock().due_date("2026-12-24").unwrap().as_str(), "2026-12-24");
        assert!(clock().due_date("next week").is_err());
    }

    #[test]
    fn reminders_read_local_time_or_rfc3339() {
        let local = clock().remind_at("2026-12-24 09:00").unwrap();
        assert_eq!(local.as_str(), "2026-12-24T15:00:00.000Z");
        assert_eq!(clock().remind_at("2026-12-24T09:00").unwrap(), local);
        let exact = clock().remind_at("2026-12-24T09:00:00Z").unwrap();
        assert_eq!(exact.as_str(), "2026-12-24T09:00:00.000Z");
        assert!(clock().remind_at("9am").is_err());
    }

    #[test]
    fn instants_show_in_local_time() {
        let ts = Timestamp::parse("2026-12-24T15:00:00Z").unwrap();
        assert_eq!(clock().local(&ts), "2026-12-24 09:00");
    }

    #[test]
    fn due_filters_map_to_due_by() {
        let c = clock();
        let parse = |v| DueFilter::parse(v, c).unwrap();
        assert_eq!(parse("overdue").due_by(c).unwrap().as_str(), "2026-12-07");
        assert_eq!(parse("today").due_by(c).unwrap().as_str(), "2026-12-08");
        assert_eq!(
            parse("tomorrow"),
            DueFilter::By(DueDate::parse("2026-12-09").unwrap())
        );
        assert_eq!(parse("upcoming").due_by(c), None);
        assert!(DueFilter::parse("someday", c).is_err());
    }

    #[test]
    fn upcoming_keeps_only_future_due_dates() {
        let c = clock();
        let upcoming = DueFilter::Upcoming;
        let date = |v| DueDate::parse(v).unwrap();
        assert!(upcoming.keeps(Some(&date("2026-12-09")), c));
        assert!(!upcoming.keeps(Some(&date("2026-12-08")), c));
        assert!(!upcoming.keeps(None, c));
        assert!(DueFilter::Today.keeps(Some(&date("2026-12-01")), c));
    }
}
