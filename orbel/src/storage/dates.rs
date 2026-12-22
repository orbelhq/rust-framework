//! The dates where only their text is compared: in `SQLite`, and in the JSON files.

use sea_query::Value;
use time::format_description::BorrowedFormatItem;
use time::macros::format_description;
use time::{OffsetDateTime, UtcOffset};

/// RFC 3339 with the nine digits of a fraction: every date has the same width, so that the texts sort as the dates.
const FORMAT: &[BorrowedFormatItem<'_>] =
    format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:9]Z");

/// The same value, a date with its offset as a text in UTC, or as a missing value after the year 9999.
pub(super) fn sortable(value: Value) -> Value {
    match value {
        Value::TimeDateTimeWithTimeZone(Some(date)) => text(date).into(),
        other => other,
    }
}

fn text(date: OffsetDateTime) -> Option<String> {
    date.checked_to_offset(UtcOffset::UTC)?.format(FORMAT).ok()
}
