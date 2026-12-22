use std::borrow::Cow;

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Deserializer};

use super::optional::NULLABLE;

/// A field that the client may leave, clear with `null` or change. An `Option<T>` is a field that it may only leave or
/// change: a `null` answers `422`.
///
/// With `#[serde(default)]`, a field that is not sent is [`Keep`](Self::Keep). Without it, the client must send the
/// field, with a value or `null`.
///
/// ```
/// use orbel::Patch;
/// use schemars::JsonSchema;
/// use serde::Deserialize;
///
/// #[derive(Debug, Deserialize, JsonSchema)]
/// struct UpdateTicket {
///     #[serde(default)]
///     #[schemars(length(max = 10))]
///     seat: Patch<String>,
/// }
///
/// let mut seat = Some(String::from("A1"));
/// Patch::Clear.apply(&mut seat);
/// assert_eq!(seat, None);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Patch<T> {
    /// The field was not sent: `{}`.
    #[default]
    Keep,
    /// The field was sent as `null`.
    Clear,
    /// The field was sent with a value.
    Set(T),
}

impl<T> Patch<T> {
    /// Changes `current` as the client asked.
    pub fn apply(self, current: &mut Option<T>) {
        *current = self.or(current.take());
    }

    /// The value once changed as the client asked: `current` when the field was not sent.
    #[must_use]
    pub fn or(self, current: Option<T>) -> Option<T> {
        match self {
            Self::Keep => current,
            Self::Clear => None,
            Self::Set(value) => Some(value),
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Patch<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::deserialize(deserializer).map(|sent| sent.map_or(Self::Clear, Self::Set))
    }
}

/// The schema of `T`, or `null`, with the mark that keeps it.
impl<T: JsonSchema> JsonSchema for Patch<T> {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        Option::<T>::schema_name()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let mut schema = Option::<T>::json_schema(generator);
        schema.insert(NULLABLE.into(), true.into());
        schema
    }
}
