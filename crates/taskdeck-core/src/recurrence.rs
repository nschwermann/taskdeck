//! Repeat rules for tasks and time blocks, such as `every weekday` or
//! `every month on last fri`.
//!
//! A rule is written as a short phrase. [`Recurrence::parse`] accepts the
//! everyday ways of saying it ("daily", "every other week", "every monday and
//! wednesday") and [`Display`](fmt::Display) gives back one canonical spelling,
//! which is what the server stores and returns:
//!
//! ```text
//! every [N] days|weeks|months|years   the unit, every N of them
//! every weekday                       Monday to Friday
//! … on mon,wed                        weekly: which days
//! … on day 31                         monthly: a day, cut to the month's last
//! … on last day                       monthly: the last day
//! … on 2nd tue / on last fri          monthly: the nth (or last) weekday
//! … on dec 24                         yearly: the date (Feb 29 falls back to Feb 28)
//! … after done                        counted from completion, not the schedule
//! … until YYYY-MM-DD                  no occurrence after this day
//! ```
//!
//! A rule's dates are plain calendar days, so working them out never involves
//! a time zone.

use std::fmt;

use jiff::Span;
use jiff::civil::{Date, Weekday};
use serde::{Deserialize, Serialize};

use crate::{DueDate, ValidationError};

/// The longest rule text accepted.
const MAX_LEN: usize = 120;

/// The most dates [`Recurrence::occurrences`] returns.
pub const MAX_OCCURRENCES: usize = 1000;

const FIELD: &str = "recurrence";

/// A repeat rule. See the [module docs](self) for the phrases it reads.
///
/// On the wire it is its canonical text; API fields describe it as a string.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Recurrence {
    interval: u16,
    freq: Freq,
    after_done: bool,
    until: Option<DueDate>,
}

/// How often, and on which days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Freq {
    Day,
    /// The weekdays as a bitmask, Monday in bit 0; 0 until anchored.
    Week(u8),
    /// Monday to Friday, every week.
    Weekday,
    Month(Option<MonthDay>),
    /// A month (1–12) and day; `None` until anchored.
    Year(Option<(i8, i8)>),
}

/// Which day of a month.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum MonthDay {
    /// The day of the month, 1–31, cut to the month's length.
    Day(i8),
    /// The last day of the month.
    Last,
    /// The nth weekday, 1–4, or -1 for the last.
    Nth(i8, Weekday),
}

const WEEKDAYS: u8 = 0b001_1111;

impl Recurrence {
    /// Reads a rule, accepting the everyday ways of saying one.
    pub fn parse(text: &str) -> Result<Self, ValidationError> {
        if text.len() > MAX_LEN {
            return Err(invalid(format!("must be at most {MAX_LEN} characters")));
        }
        let lowered = text.to_lowercase().replace(',', " ");
        let mut words: Vec<&str> = lowered
            .split_whitespace()
            .filter(|w| !matches!(*w, "and" | "the" | "&"))
            .collect();
        if words.is_empty() {
            return Err(invalid("is empty".to_owned()));
        }

        // `until YYYY-MM-DD` comes last.
        let mut until = None;
        if let Some(at) = words.iter().position(|w| *w == "until") {
            let [date] = words[at + 1..] else {
                return Err(invalid(
                    "`until` takes one YYYY-MM-DD date, at the end".to_owned(),
                ));
            };
            until = Some(
                DueDate::parse(date).map_err(|_| invalid(format!("`{date}` is not a YYYY-MM-DD date")))?,
            );
            words.truncate(at);
        }
        // `after done` comes before it.
        let mut after_done = false;
        if let [rest @ .., "after", last] = words.as_slice()
            && matches!(*last, "done" | "completion" | "completed" | "completing")
        {
            after_done = true;
            words.truncate(rest.len());
        }

        let expanded = expand_alias(&words);
        let (interval, freq) = schedule(expanded.as_deref().unwrap_or(&words))?;

        let anchored = match freq {
            Freq::Week(mask) => mask != 0,
            Freq::Month(day) => day.is_some(),
            Freq::Year(day) => day.is_some(),
            Freq::Day | Freq::Weekday => false,
        };
        if after_done && (anchored || freq == Freq::Weekday) {
            return Err(invalid(
                "`after done` counts from completion, so it can't also name days".to_owned(),
            ));
        }
        Ok(Self {
            interval,
            freq,
            after_done,
            until,
        })
    }

    /// True for a rule counted from completion (`after done`) rather than
    /// a fixed schedule.
    pub fn is_after_done(&self) -> bool {
        self.after_done
    }

    /// The last day an occurrence may fall on, if any.
    pub fn until(&self) -> Option<&DueDate> {
        self.until.as_ref()
    }

    /// The same rule ending on `until` instead.
    #[must_use]
    pub fn with_until(mut self, until: Option<DueDate>) -> Self {
        self.until = until;
        self
    }

    /// Fills in what the rule leaves open from `base`, its first occurrence:
    /// `every week` becomes `every week on <base's weekday>`, `every month`
    /// `every month on day <base's day>`, and `every year` `every year on
    /// <base's month and day>`. Saving the anchored rule keeps a monthly rule
    /// started on the 31st on the last day of short months, instead of
    /// drifting to the 28th.
    #[must_use]
    pub fn anchored(mut self, base: Date) -> Self {
        if self.after_done {
            return self;
        }
        self.freq = match self.freq {
            Freq::Week(0) => Freq::Week(bit(base.weekday())),
            Freq::Month(None) => Freq::Month(Some(MonthDay::Day(base.day()))),
            Freq::Year(None) => Freq::Year(Some((base.month(), base.day()))),
            other => other,
        };
        self
    }

    /// Whether `date` is a day the rule names, ignoring the interval and
    /// `until`: Wednesday for `every week on wed`, any day for `every day`.
    pub fn includes(&self, date: Date) -> bool {
        match self.freq {
            Freq::Day | Freq::Week(0) | Freq::Month(None) | Freq::Year(None) => true,
            Freq::Week(mask) => mask & bit(date.weekday()) != 0,
            Freq::Weekday => WEEKDAYS & bit(date.weekday()) != 0,
            Freq::Month(Some(day)) => resolve_month_day(day, date.year(), date.month()) == Some(date),
            Freq::Year(Some((month, day))) => resolve_year_day(date.year(), month, day) == Some(date),
        }
    }

    /// The first occurrence strictly after `after`, in the series whose first
    /// occurrence is `base`, or `None` once the series has ended (or for an
    /// `after done` rule, which has no schedule).
    pub fn next_after(&self, base: Date, after: Date) -> Option<Date> {
        if self.after_done {
            return None;
        }
        let rule = self.clone().anchored(base);
        let floor = after.max(base);
        let interval = i64::from(rule.interval);
        let found = match rule.freq {
            Freq::Day => {
                let gap = days_between(base, floor)?;
                let k = gap / interval + 1;
                add_days(base, k * interval)
            }
            Freq::Week(_) | Freq::Weekday => {
                let mask = match rule.freq {
                    Freq::Week(mask) => mask,
                    _ => WEEKDAYS,
                };
                let monday = add_days(base, -i64::from(base.weekday().to_monday_zero_offset()))?;
                let weeks = days_between(monday, floor)? / 7;
                let first = weeks / interval;
                (first..first + 3).find_map(|k| {
                    let start = add_days(monday, k * interval * 7)?;
                    (0..7)
                        .filter(|d| mask & (1 << d) != 0)
                        .filter_map(|d| add_days(start, d))
                        .find(|date| *date > floor)
                })
            }
            Freq::Month(Some(day)) => {
                let base_month = month_index(base);
                let first = (month_index(floor) - base_month) / interval;
                (first..first + 3).find_map(|k| {
                    let (year, month) = from_month_index(base_month + k * interval)?;
                    resolve_month_day(day, year, month).filter(|date| *date > floor)
                })
            }
            Freq::Year(Some((month, day))) => {
                let years = i64::from(floor.year() - base.year());
                let first = years / interval;
                (first..first + 3).find_map(|k| {
                    let year = i16::try_from(i64::from(base.year()) + k * interval).ok()?;
                    resolve_year_day(year, month, day).filter(|date| *date > floor)
                })
            }
            Freq::Month(None) | Freq::Year(None) => None,
        }?;
        self.within_until(found)
    }

    /// The next due day for an `after done` rule completed on `today`.
    pub fn next_after_done(&self, today: Date) -> Option<Date> {
        let n = i64::from(self.interval);
        let span = match self.freq {
            Freq::Day => Span::new().try_days(n).ok()?,
            Freq::Week(_) | Freq::Weekday => Span::new().try_weeks(n).ok()?,
            Freq::Month(_) => Span::new().try_months(n).ok()?,
            Freq::Year(_) => Span::new().try_years(n).ok()?,
        };
        self.within_until(today.checked_add(span).ok()?)
    }

    /// The first day on or after `date` the rule names: `date` itself if it
    /// is one, else the next.
    pub fn first_on_or_after(&self, date: Date) -> Option<Date> {
        let anchored = self.clone().anchored(date);
        if anchored.includes(date) {
            self.within_until(date)
        } else {
            // Any day of the right kind is a valid start, so take the next one.
            let start = anchored.next_after(date, date)?;
            self.within_until(start)
        }
    }

    /// Every occurrence from `from` to `to` (both included) of the series
    /// whose first occurrence is `base`, at most [`MAX_OCCURRENCES`].
    pub fn occurrences(&self, base: Date, from: Date, to: Date) -> Vec<Date> {
        let mut out = Vec::new();
        let mut next = if from <= base {
            self.within_until(base)
        } else {
            self.next_after(base, from.yesterday().ok().unwrap_or(from))
        };
        while let Some(date) = next {
            if date > to || out.len() >= MAX_OCCURRENCES {
                break;
            }
            if date >= from {
                out.push(date);
            }
            next = self.next_after(base, date);
        }
        out
    }

    /// The rule as an iCalendar `RRULE` value (RFC 5545), for a series whose
    /// first occurrence is `base`, without `UNTIL`: an `UNTIL` must be an
    /// instant when the series has a start time, so the caller adds it from
    /// [`until`](Self::until). `None` for an `after done` rule, which has no
    /// fixed schedule.
    ///
    /// A day that some months don't have (`on day 31`, `on feb 29`) falls
    /// back to the month's last day, as it does here, through `BYSETPOS=-1`
    /// over the candidate days.
    pub fn rrule(&self, base: Date) -> Option<String> {
        if self.after_done {
            return None;
        }
        let rule = self.clone().anchored(base);
        let interval = if rule.interval == 1 {
            String::new()
        } else {
            format!(";INTERVAL={}", rule.interval)
        };
        let days = |mask: u8| -> String {
            (0..7)
                .filter(|d| mask & (1 << d) != 0)
                .map(|d| ICAL_DAYS[d])
                .collect::<Vec<_>>()
                .join(",")
        };
        let month_day = |day: i8| -> String {
            if day >= 29 {
                let candidates: Vec<String> = (28..=day).map(|d| d.to_string()).collect();
                format!("BYMONTHDAY={};BYSETPOS=-1", candidates.join(","))
            } else {
                format!("BYMONTHDAY={day}")
            }
        };
        Some(match rule.freq {
            Freq::Day => format!("FREQ=DAILY{interval}"),
            Freq::Weekday => format!("FREQ=WEEKLY{interval};WKST=MO;BYDAY={}", days(WEEKDAYS)),
            Freq::Week(mask) => format!("FREQ=WEEKLY{interval};WKST=MO;BYDAY={}", days(mask)),
            Freq::Month(Some(MonthDay::Day(day))) => format!("FREQ=MONTHLY{interval};{}", month_day(day)),
            Freq::Month(Some(MonthDay::Last)) => format!("FREQ=MONTHLY{interval};BYMONTHDAY=-1"),
            Freq::Month(Some(MonthDay::Nth(n, weekday))) => {
                let day = ICAL_DAYS[usize::from(weekday.to_monday_zero_offset().unsigned_abs())];
                format!("FREQ=MONTHLY{interval};BYDAY={n}{day}")
            }
            Freq::Year(Some((month, day))) => {
                format!("FREQ=YEARLY{interval};BYMONTH={month};{}", month_day(day))
            }
            Freq::Month(None) | Freq::Year(None) => return None,
        })
    }

    fn within_until(&self, date: Date) -> Option<Date> {
        match &self.until {
            Some(until) if date > until.date() => None,
            _ => Some(date),
        }
    }
}

impl fmt::Display for Recurrence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let unit = match self.freq {
            Freq::Day => "day",
            Freq::Week(_) => "week",
            Freq::Weekday => "weekday",
            Freq::Month(_) => "month",
            Freq::Year(_) => "year",
        };
        if self.interval == 1 {
            write!(f, "every {unit}")?;
        } else {
            write!(f, "every {} {unit}s", self.interval)?;
        }
        match self.freq {
            Freq::Week(mask) if mask != 0 => {
                let days: Vec<&str> = (0..7)
                    .filter(|d| mask & (1 << d) != 0)
                    .map(|d| DAY_NAMES[d])
                    .collect();
                write!(f, " on {}", days.join(","))?;
            }
            Freq::Month(Some(MonthDay::Day(day))) => write!(f, " on day {day}")?,
            Freq::Month(Some(MonthDay::Last)) => f.write_str(" on last day")?,
            Freq::Month(Some(MonthDay::Nth(n, weekday))) => {
                let nth = match n {
                    1 => "1st",
                    2 => "2nd",
                    3 => "3rd",
                    4 => "4th",
                    _ => "last",
                };
                write!(
                    f,
                    " on {nth} {}",
                    DAY_NAMES[usize::from(weekday.to_monday_zero_offset().unsigned_abs())]
                )?;
            }
            Freq::Year(Some((month, day))) => {
                write!(
                    f,
                    " on {} {day}",
                    MONTH_NAMES[usize::from(month.unsigned_abs()) - 1]
                )?;
            }
            _ => {}
        }
        if self.after_done {
            f.write_str(" after done")?;
        }
        if let Some(until) = &self.until {
            write!(f, " until {until}")?;
        }
        Ok(())
    }
}

impl TryFrom<String> for Recurrence {
    type Error = ValidationError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<Recurrence> for String {
    fn from(value: Recurrence) -> Self {
        value.to_string()
    }
}

const DAY_NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const ICAL_DAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
const MONTH_NAMES: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

fn invalid(message: String) -> ValidationError {
    ValidationError::new(FIELD, message)
}

/// Reads `every [N] <unit> [on …]` into an interval and a frequency.
fn schedule(words: &[&str]) -> Result<(u16, Freq), ValidationError> {
    let ["every" | "each", rest @ ..] = words else {
        return Err(invalid(
            "should start with `every`, as in `every week`".to_owned(),
        ));
    };
    let mut rest = rest;
    let mut interval: u16 = 1;
    match rest {
        ["other", tail @ ..] => {
            interval = 2;
            rest = tail;
        }
        [number, tail @ ..] if number.bytes().all(|b| b.is_ascii_digit()) => {
            interval = number
                .parse()
                .ok()
                .filter(|n| (1..=999).contains(n))
                .ok_or_else(|| invalid("the number must be 1 to 999".to_owned()))?;
            rest = tail;
        }
        _ => {}
    }

    let (unit, tail) = rest
        .split_first()
        .ok_or_else(|| invalid("needs a unit: day, week, month or year".to_owned()))?;
    let freq = match *unit {
        "day" | "days" => {
            if !tail.is_empty() {
                return Err(invalid("a daily rule takes no `on`".to_owned()));
            }
            Freq::Day
        }
        "weekday" | "weekdays" => {
            if interval != 1 || !tail.is_empty() {
                return Err(invalid("say just `every weekday`".to_owned()));
            }
            Freq::Weekday
        }
        "week" | "weeks" => Freq::Week(match on(tail)? {
            None => 0,
            Some(days) => weekday_set(days)?,
        }),
        "month" | "months" => Freq::Month(on(tail)?.map(month_day).transpose()?),
        "year" | "years" => Freq::Year(on(tail)?.map(month_and_day).transpose()?),
        // `every monday and wednesday`: weekly on those days.
        day if weekday(day).is_some() => Freq::Week(weekday_set(rest)?),
        other => {
            return Err(invalid(format!(
                "`{other}` is not a unit: use day, week, month or year"
            )));
        }
    };
    Ok((interval, freq))
}

/// Rewrites one-word rules (`daily`, `weekdays`, `fortnightly`) into the
/// `every …` form.
fn expand_alias(words: &[&str]) -> Option<Vec<&'static str>> {
    let expanded: &[&str] = match words {
        ["daily"] => &["every", "day"],
        ["weekly"] => &["every", "week"],
        ["monthly"] => &["every", "month"],
        ["yearly" | "annually"] => &["every", "year"],
        ["weekdays"] => &["every", "weekday"],
        ["fortnightly" | "biweekly"] => &["every", "2", "weeks"],
        _ => return None,
    };
    Some(expanded.to_vec())
}

/// The words after `on`, if the rule has any.
fn on<'a>(tail: &'a [&'a str]) -> Result<Option<&'a [&'a str]>, ValidationError> {
    match tail {
        [] => Ok(None),
        ["on", rest @ ..] if !rest.is_empty() => Ok(Some(rest)),
        _ => Err(invalid(format!("didn't understand `{}`", tail.join(" ")))),
    }
}

fn bit(day: Weekday) -> u8 {
    1 << day.to_monday_zero_offset()
}

fn weekday(word: &str) -> Option<Weekday> {
    let word = word.strip_suffix('s').filter(|w| w.len() > 2).unwrap_or(word);
    Some(match word {
        "mon" | "monday" => Weekday::Monday,
        "tue" | "tues" | "tuesday" => Weekday::Tuesday,
        "wed" | "weds" | "wednesday" => Weekday::Wednesday,
        "thu" | "thur" | "thurs" | "thursday" => Weekday::Thursday,
        "fri" | "friday" => Weekday::Friday,
        "sat" | "saturday" => Weekday::Saturday,
        "sun" | "sunday" => Weekday::Sunday,
        _ => return None,
    })
}

fn weekday_set(words: &[&str]) -> Result<u8, ValidationError> {
    let mut mask = 0;
    for word in words {
        let day = weekday(word).ok_or_else(|| invalid(format!("`{word}` is not a day of the week")))?;
        mask |= bit(day);
    }
    Ok(mask)
}

fn ordinal(word: &str) -> Option<i8> {
    Some(match word {
        "1st" | "first" => 1,
        "2nd" | "second" => 2,
        "3rd" | "third" => 3,
        "4th" | "fourth" => 4,
        "last" => -1,
        _ => return None,
    })
}

/// A day number such as `15`, `15th` or `1st`.
fn day_number(word: &str) -> Option<i8> {
    let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &word[digits.len()..];
    if !matches!(suffix, "" | "st" | "nd" | "rd" | "th") {
        return None;
    }
    digits.parse().ok().filter(|day| (1..=31).contains(day))
}

fn month_day(words: &[&str]) -> Result<MonthDay, ValidationError> {
    match words {
        ["day", day] | [day] if day_number(day).is_some() => Ok(MonthDay::Day(day_number(day).unwrap_or(1))),
        ["last", "day"] => Ok(MonthDay::Last),
        [nth, day] if ordinal(nth).is_some() && weekday(day).is_some() => Ok(MonthDay::Nth(
            ordinal(nth).unwrap_or(1),
            weekday(day).unwrap_or(Weekday::Monday),
        )),
        _ => Err(invalid(format!(
            "`on {}` is not a day of the month: use `on day 15`, `on last day` or `on 2nd tue`",
            words.join(" ")
        ))),
    }
}

fn month_name(word: &str) -> Option<i8> {
    if word.len() < 3 {
        return None;
    }
    let index = FULL_MONTHS.iter().position(|name| name.starts_with(word))?;
    i8::try_from(index + 1).ok()
}

const FULL_MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

fn month_and_day(words: &[&str]) -> Result<(i8, i8), ValidationError> {
    let (month, day) = match words {
        [month, day] if month_name(month).is_some() => (month_name(month), day_number(day)),
        [day, month] if month_name(month).is_some() => (month_name(month), day_number(day)),
        _ => (None, None),
    };
    match (month, day) {
        (Some(month), Some(day)) if Date::new(2024, month, day).is_ok() => Ok((month, day)),
        _ => Err(invalid(format!(
            "`on {}` is not a date in the year: use `on dec 24`",
            words.join(" ")
        ))),
    }
}

/// The day `day` names in `year`/`month`, or `None` if out of range.
fn resolve_month_day(day: MonthDay, year: i16, month: i8) -> Option<Date> {
    let first = Date::new(year, month, 1).ok()?;
    match day {
        MonthDay::Day(day) => Date::new(year, month, day.min(first.days_in_month())).ok(),
        MonthDay::Last => Some(first.last_of_month()),
        MonthDay::Nth(n, weekday) => first.nth_weekday_of_month(n, weekday).ok(),
    }
}

/// `month`/`day` in `year`, with Feb 29 falling back to Feb 28.
fn resolve_year_day(year: i16, month: i8, day: i8) -> Option<Date> {
    let first = Date::new(year, month, 1).ok()?;
    Date::new(year, month, day.min(first.days_in_month())).ok()
}

fn add_days(date: Date, days: i64) -> Option<Date> {
    date.checked_add(Span::new().try_days(days).ok()?).ok()
}

/// Whole days from `from` to `to`, never negative.
fn days_between(from: Date, to: Date) -> Option<i64> {
    let days = i64::from(to.since(from).ok()?.get_days());
    Some(days.max(0))
}

fn month_index(date: Date) -> i64 {
    i64::from(date.year()) * 12 + i64::from(date.month()) - 1
}

fn from_month_index(index: i64) -> Option<(i16, i8)> {
    let year = i16::try_from(index.div_euclid(12)).ok()?;
    let month = i8::try_from(index.rem_euclid(12) + 1).ok()?;
    Some((year, month))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    /// Shared cases, kept in `api/recurrence-vectors.json` so a client that
    /// ever works rules out itself can be checked against the same answers.
    #[derive(Deserialize)]
    struct Vectors {
        parse: Vec<ParseCase>,
        next: Vec<NextCase>,
        after_done: Vec<AfterDoneCase>,
        occurrences: Vec<OccurrencesCase>,
    }

    #[derive(Deserialize)]
    struct ParseCase {
        input: String,
        canonical: Option<String>,
        anchor: Option<String>,
        anchored: Option<String>,
    }

    #[derive(Deserialize)]
    struct NextCase {
        rule: String,
        base: String,
        after: String,
        next: Option<String>,
    }

    #[derive(Deserialize)]
    struct AfterDoneCase {
        rule: String,
        today: String,
        next: Option<String>,
    }

    #[derive(Deserialize)]
    struct OccurrencesCase {
        rule: String,
        base: String,
        from: String,
        to: String,
        dates: Vec<String>,
    }

    fn vectors() -> Vectors {
        serde_json::from_str(include_str!("../../../api/recurrence-vectors.json")).unwrap()
    }

    fn day(text: &str) -> Date {
        DueDate::parse(text).unwrap().date()
    }

    fn rule(text: &str) -> Recurrence {
        Recurrence::parse(text).unwrap_or_else(|e| panic!("{text:?}: {}", e.message))
    }

    #[test]
    fn parse_vectors() {
        for case in vectors().parse {
            let parsed = Recurrence::parse(&case.input);
            match &case.canonical {
                None => assert!(parsed.is_err(), "{:?} should be rejected", case.input),
                Some(canonical) => {
                    let parsed = parsed.unwrap_or_else(|e| panic!("{:?}: {}", case.input, e.message));
                    assert_eq!(&parsed.to_string(), canonical, "{:?}", case.input);
                    // The canonical form reads back as the same rule.
                    assert_eq!(rule(canonical), parsed, "{canonical:?} round trip");
                    if let (Some(anchor), Some(anchored)) = (&case.anchor, &case.anchored) {
                        assert_eq!(
                            &parsed.anchored(day(anchor)).to_string(),
                            anchored,
                            "{:?}",
                            case.input
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn next_vectors() {
        for case in vectors().next {
            let next = rule(&case.rule).next_after(day(&case.base), day(&case.after));
            assert_eq!(
                next.map(|d| DueDate::from_date(d).to_string()),
                case.next,
                "{} from {} after {}",
                case.rule,
                case.base,
                case.after
            );
        }
    }

    #[test]
    fn after_done_vectors() {
        for case in vectors().after_done {
            let next = rule(&case.rule).next_after_done(day(&case.today));
            assert_eq!(
                next.map(|d| DueDate::from_date(d).to_string()),
                case.next,
                "{} done on {}",
                case.rule,
                case.today
            );
        }
    }

    #[test]
    fn occurrence_vectors() {
        for case in vectors().occurrences {
            let dates: Vec<String> = rule(&case.rule)
                .occurrences(day(&case.base), day(&case.from), day(&case.to))
                .into_iter()
                .map(|d| DueDate::from_date(d).to_string())
                .collect();
            assert_eq!(dates, case.dates, "{} from {}", case.rule, case.base);
        }
    }

    #[test]
    fn first_on_or_after_snaps_to_a_named_day() {
        let wednesday = day("2026-12-09");
        assert_eq!(
            rule("every week on mon").first_on_or_after(wednesday),
            Some(day("2026-12-14"))
        );
        assert_eq!(
            rule("every weekday").first_on_or_after(wednesday),
            Some(wednesday)
        );
        assert_eq!(rule("every week").first_on_or_after(wednesday), Some(wednesday));
        assert_eq!(
            rule("every month on day 15").first_on_or_after(wednesday),
            Some(day("2026-12-15"))
        );
        assert_eq!(
            rule("every week on mon until 2026-12-10").first_on_or_after(wednesday),
            None
        );
    }

    #[test]
    fn far_ranges_are_capped() {
        let dates = rule("every day").occurrences(day("2026-01-01"), day("2026-01-01"), day("2030-01-01"));
        assert_eq!(dates.len(), MAX_OCCURRENCES);
    }

    #[test]
    fn serializes_as_its_canonical_text() {
        let parsed: Recurrence = serde_json::from_str(r#""every Monday and Wednesday""#).unwrap();
        assert_eq!(
            serde_json::to_string(&parsed).unwrap(),
            r#""every week on mon,wed""#
        );
        assert!(serde_json::from_str::<Recurrence>(r#""sometimes""#).is_err());
    }

    #[test]
    fn rules_become_rrules() {
        // Thursday 10 December 2026.
        let base = Date::constant(2026, 12, 10);
        let cases = [
            ("every day", "FREQ=DAILY"),
            ("every 3 days", "FREQ=DAILY;INTERVAL=3"),
            ("every weekday", "FREQ=WEEKLY;WKST=MO;BYDAY=MO,TU,WE,TH,FR"),
            ("every week", "FREQ=WEEKLY;WKST=MO;BYDAY=TH"),
            (
                "every 2 weeks on mon,fri",
                "FREQ=WEEKLY;INTERVAL=2;WKST=MO;BYDAY=MO,FR",
            ),
            ("every month", "FREQ=MONTHLY;BYMONTHDAY=10"),
            (
                "every month on day 31",
                "FREQ=MONTHLY;BYMONTHDAY=28,29,30,31;BYSETPOS=-1",
            ),
            ("every month on last day", "FREQ=MONTHLY;BYMONTHDAY=-1"),
            ("every month on 2nd tue", "FREQ=MONTHLY;BYDAY=2TU"),
            ("every 3 months on last fri", "FREQ=MONTHLY;INTERVAL=3;BYDAY=-1FR"),
            ("every year", "FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=10"),
            (
                "every year on feb 29",
                "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=28,29;BYSETPOS=-1",
            ),
            (
                "every week on tue until 2027-01-31",
                "FREQ=WEEKLY;WKST=MO;BYDAY=TU",
            ),
        ];
        for (text, rrule) in cases {
            let rule = Recurrence::parse(text).unwrap();
            assert_eq!(rule.rrule(base).as_deref(), Some(rrule), "{text}");
        }
        assert_eq!(
            Recurrence::parse("every 3 days after done").unwrap().rrule(base),
            None
        );
    }
}
