//! Turning what people type ("today", "2026-12-24 09:00") into the API's
//! dates and instants, and instants back into local time.
//!
//! Everything that depends on the current day or the local time zone goes
//! through [`Clock`], so the rules are tested with a fixed day and offset.

use jiff::civil::{Date, DateTime};
use jiff::tz::{Offset, TimeZone};
use taskdeck_core::{DueDate, Timestamp};

use crate::error::CliError;

/// Today's date and the local time zone.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    /// The local calendar day.
    pub today: Date,
    /// `None` means the system time zone, so a reminder across a
    /// daylight-saving change gets the right hour; tests pin an offset.
    fixed_offset: Option<Offset>,
}

impl Clock {
    /// The system clock and time zone (UTC if the zone can't be found).
    pub fn system() -> Self {
        let today = jiff::Timestamp::now().to_zoned(Self::system_zone()).date();
        Self {
            today,
            fixed_offset: None,
        }
    }

    /// A clock pinned to `today` in a fixed offset, for tests.
    #[cfg(test)]
    pub fn fixed(today: Date, offset: Offset) -> Self {
        Self {
            today,
            fixed_offset: Some(offset),
        }
    }

    fn system_zone() -> TimeZone {
        TimeZone::try_system().unwrap_or(TimeZone::UTC)
    }

    fn zone(self) -> TimeZone {
        self.fixed_offset.map_or_else(Self::system_zone, TimeZone::fixed)
    }

    /// Parses a due date: `today`, `tomorrow`, or `YYYY-MM-DD`.
    pub fn due_date(self, value: &str) -> Result<DueDate, CliError> {
        match value.trim().to_ascii_lowercase().as_str() {
            "today" => Ok(DueDate::from_date(self.today)),
            "tomorrow" => Ok(DueDate::from_date(next_day(self.today))),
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
        if let Ok(instant) = value.parse::<jiff::Timestamp>() {
            return Ok(Timestamp::from_instant(instant));
        }
        let local = value.replacen('T', " ", 1);
        let wall = DateTime::strptime("%Y-%m-%d %H:%M", &local).map_err(|_| {
            usage(format!(
                "`{value}` is not a reminder time: use `YYYY-MM-DD HH:MM` (local) or RFC 3339"
            ))
        })?;
        // A wall time a daylight-saving change skips or repeats resolves the
        // way calendars do: forward over a gap, the earlier of a repeat.
        let instant = self
            .zone()
            .to_ambiguous_zoned(wall)
            .compatible()
            .map_err(|e| usage(format!("`{value}` is not a reminder time: {e}")))?;
        Ok(Timestamp::from_instant(instant.timestamp()))
    }

    /// Shows an instant as local `YYYY-MM-DD HH:MM`.
    pub fn local(self, timestamp: &Timestamp) -> String {
        timestamp
            .instant()
            .to_zoned(self.zone())
            .strftime("%Y-%m-%d %H:%M")
            .to_string()
    }
}

fn next_day(date: Date) -> Date {
    date.tomorrow()
        .expect("today is not the last day jiff can represent")
}

fn previous_day(date: Date) -> Date {
    date.yesterday()
        .expect("today is not the first day jiff can represent")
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
            Self::Overdue => Some(DueDate::from_date(previous_day(clock.today))),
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

/// Parses a length such as `90m`, `1h30m`, `1h 30m`, `3h` or `45` (minutes).
pub fn length(value: &str) -> Result<u16, CliError> {
    let text: String = value.trim().to_ascii_lowercase().split_whitespace().collect();
    let bad = || {
        usage(format!(
            "`{value}` is not a length: use minutes and hours such as 45m, 1h30m or 3h"
        ))
    };
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        return text.parse().map_err(|_| bad());
    }
    let mut minutes: u32 = 0;
    let mut number = String::new();
    let mut seen = false;
    for c in text.chars() {
        match c {
            '0'..='9' => number.push(c),
            'h' | 'm' if !number.is_empty() => {
                let n: u32 = number.parse().map_err(|_| bad())?;
                minutes += if c == 'h' { n * 60 } else { n };
                number.clear();
                seen = true;
            }
            _ => return Err(bad()),
        }
    }
    if !seen || !number.is_empty() {
        return Err(bad());
    }
    u16::try_from(minutes).map_err(|_| bad())
}

fn usage(message: String) -> CliError {
    CliError::Usage(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use jiff::tz::offset;

    fn clock() -> Clock {
        Clock::fixed(date(2026, 12, 8), offset(-6))
    }

    #[test]
    fn lengths_read_hours_and_minutes() {
        assert_eq!(length("90m").unwrap(), 90);
        assert_eq!(length("1h30m").unwrap(), 90);
        assert_eq!(length("1h 30m").unwrap(), 90);
        assert_eq!(length("3h").unwrap(), 180);
        assert_eq!(length("45").unwrap(), 45);
        for bad in ["", "h", "1.5h", "3 hours", "1h30"] {
            assert!(length(bad).is_err(), "{bad:?}");
        }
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
