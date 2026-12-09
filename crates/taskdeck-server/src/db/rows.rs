//! Decoding stored columns back into validated domain types.
//!
//! Everything was validated on the way in, so a failure here means the file
//! was changed outside the server. It is reported as [`AppError::Corrupt`]
//! instead of a panic.

use rusqlite::Row;
use rusqlite::types::FromSql;
use taskdeck_core::{Color, DueDate, DueTime, Recurrence, Slug, Timestamp};

use crate::error::{AppError, AppResult};

/// Reads a column, turning SQLite errors into [`AppError`].
pub fn col<T: FromSql>(row: &Row<'_>, name: &str) -> AppResult<T> {
    Ok(row.get(name)?)
}

fn decode<T, E: std::fmt::Display>(name: &str, parsed: Result<T, E>) -> AppResult<T> {
    parsed.map_err(|e| AppError::Corrupt(format!("column {name}: {e}")))
}

pub fn timestamp(row: &Row<'_>, name: &str) -> AppResult<Timestamp> {
    decode(name, Timestamp::parse(&col::<String>(row, name)?))
}

pub fn opt_timestamp(row: &Row<'_>, name: &str) -> AppResult<Option<Timestamp>> {
    col::<Option<String>>(row, name)?
        .map(|s| decode(name, Timestamp::parse(&s)))
        .transpose()
}

pub fn opt_due_date(row: &Row<'_>, name: &str) -> AppResult<Option<DueDate>> {
    col::<Option<String>>(row, name)?
        .map(|s| decode(name, DueDate::parse(&s)))
        .transpose()
}

pub fn opt_due_time(row: &Row<'_>, name: &str) -> AppResult<Option<DueTime>> {
    col::<Option<String>>(row, name)?
        .map(|s| decode(name, DueTime::parse(&s)))
        .transpose()
}

pub fn due_date(row: &Row<'_>, name: &str) -> AppResult<DueDate> {
    decode(name, DueDate::parse(&col::<String>(row, name)?))
}

pub fn due_time(row: &Row<'_>, name: &str) -> AppResult<DueTime> {
    decode(name, DueTime::parse(&col::<String>(row, name)?))
}

pub fn opt_recurrence(row: &Row<'_>, name: &str) -> AppResult<Option<Recurrence>> {
    col::<Option<String>>(row, name)?
        .map(|s| decode(name, Recurrence::parse(&s)))
        .transpose()
}

pub fn slug(row: &Row<'_>, name: &str) -> AppResult<Slug> {
    decode(name, Slug::parse(col::<String>(row, name)?))
}

pub fn color(row: &Row<'_>, name: &str) -> AppResult<Color> {
    decode(name, col::<String>(row, name)?.parse::<Color>())
}

pub fn json<T: serde::de::DeserializeOwned>(row: &Row<'_>, name: &str) -> AppResult<T> {
    decode(name, serde_json::from_str(&col::<String>(row, name)?))
}

/// Collects a query's rows through a fallible mapper.
///
/// rusqlite's own mappers must return `rusqlite::Error`; ours return
/// [`AppError`] so decoding failures keep their meaning.
pub fn collect<T>(mut rows: rusqlite::Rows<'_>, map: impl Fn(&Row<'_>) -> AppResult<T>) -> AppResult<Vec<T>> {
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(map(row)?);
    }
    Ok(out)
}

/// Returns the first row through `map`, or `None` if there are no rows.
pub fn first<T>(
    mut rows: rusqlite::Rows<'_>,
    map: impl Fn(&Row<'_>) -> AppResult<T>,
) -> AppResult<Option<T>> {
    rows.next()?.map(map).transpose()
}
