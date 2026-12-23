use schemars::JsonSchema;
use sea_query::{Nullable, Value};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// A moment, such as the start of an event: a text of RFC 3339 in JSON, a `date-time` in the `OpenAPI` document, and a
/// `TIMESTAMP` in a table, which sorts and filters it by its moment.
///
/// ```
/// use orbel::DateTime;
/// use schemars::JsonSchema;
/// use serde::Deserialize;
///
/// #[derive(Debug, Deserialize, JsonSchema)]
/// struct EventParams {
///     starts_at: DateTime,
///     ends_at: Option<DateTime>,
/// }
///
/// let event: EventParams = serde_json::from_str(r#"{ "starts_at": "2026-12-23T09:30:00+01:00" }"#)?;
///
/// assert_eq!(event.starts_at.value().unix_timestamp(), 1_798_014_600);
/// # Ok::<_, serde_json::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub struct DateTime(
    #[serde(with = "time::serde::rfc3339")]
    #[schemars(with = "String", extend("format" = "date-time"))]
    OffsetDateTime,
);

impl DateTime {
    /// The present moment, in UTC.
    #[must_use]
    pub fn now() -> Self {
        Self(OffsetDateTime::now_utc())
    }

    /// The moment as the crate `time` computes with it.
    #[must_use]
    pub const fn value(self) -> OffsetDateTime {
        self.0
    }
}

impl From<OffsetDateTime> for DateTime {
    fn from(moment: OffsetDateTime) -> Self {
        Self(moment)
    }
}

impl From<DateTime> for Value {
    fn from(DateTime(moment): DateTime) -> Self {
        moment.into()
    }
}

/// An `Option<DateTime>` is a value too.
impl Nullable for DateTime {
    fn null() -> Value {
        OffsetDateTime::null()
    }
}
