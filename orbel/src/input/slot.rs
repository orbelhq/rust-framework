use serde::{Serialize, Serializer};
use serde_json::{Value, json};

use super::field::{Field, Schema};
use super::fields::Sent;
use super::rule::Rule;

/// A field of an input with its presence: `T` must be sent, [`Option<T>`] may be missing, and [`Patch<T>`] may
/// also be `null`. Implement [`Field`] for your own types, not this trait.
pub trait Slot: Sized {
    /// The type of the value when it is sent.
    type Value: Field;

    /// Whether the client must send the field.
    const REQUIRED: bool;

    /// The JSON Schema of the field, from that of its value.
    #[must_use]
    fn presence(schema: Schema) -> Value {
        schema.into()
    }

    /// Fills the field with what the client sent, if anything.
    ///
    /// # Errors
    ///
    /// What the value must be, one message for each rule it breaks.
    fn fill(sent: Option<Sent>, rules: &[Rule<Self::Value>]) -> Result<Self, Vec<String>>;
}

/// A field of a partial update that the client may leave, clear or change.
///
/// ```
/// use orbel::{Input, Patch};
///
/// #[derive(Debug, Input)]
/// struct UpdateTicket {
///     #[input(max = 10)]
///     seat: Patch<String>,
/// }
///
/// let mut seat = Some(String::from("A1"));
/// Patch::Clear.apply(&mut seat);
/// assert_eq!(seat, None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Patch<T> {
    /// The field was not sent: `{}`.
    Keep,
    /// The field was sent as `null`.
    Clear,
    /// The field was sent with a value.
    Set(T),
}

impl<T> Patch<T> {
    /// Changes `current` as the client asked.
    pub fn apply(self, current: &mut Option<T>) {
        match self {
            Self::Keep => {}
            Self::Clear => *current = None,
            Self::Set(value) => *current = Some(value),
        }
    }
}

impl<T> Patch<T> {
    /// Tells whether the client did not send the field, so that serde leaves it out of the changes of a
    /// [`Table`](crate::Table): `#[serde(skip_serializing_if = "Patch::is_keep")]`.
    #[must_use]
    pub const fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}

/// The value, or `null` for a field to clear, as for one that `skip_serializing_if` did not leave out.
impl<T: Serialize> Serialize for Patch<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Set(value) => serializer.serialize_some(value),
            _ => serializer.serialize_none(),
        }
    }
}

impl<T: Field> Slot for T {
    type Value = T;

    const REQUIRED: bool = true;

    fn fill(sent: Option<Sent>, rules: &[Rule<T>]) -> Result<Self, Vec<String>> {
        sent.map_or_else(|| Err(vec![String::from("is required")]), |sent| checked(sent, rules))
    }
}

impl<T: Field> Slot for Option<T> {
    type Value = T;

    const REQUIRED: bool = false;

    fn fill(sent: Option<Sent>, rules: &[Rule<T>]) -> Result<Self, Vec<String>> {
        sent.map(|sent| checked(sent, rules)).transpose()
    }
}

impl<T: Field> Slot for Patch<T> {
    type Value = T;

    const REQUIRED: bool = false;

    fn presence(schema: Schema) -> Value {
        json!({ "anyOf": [schema, { "type": "null" }] })
    }

    fn fill(sent: Option<Sent>, rules: &[Rule<T>]) -> Result<Self, Vec<String>> {
        match sent {
            None => Ok(Self::Keep),
            Some(Sent::Json(Value::Null)) => Ok(Self::Clear),
            Some(sent) => checked(sent, rules).map(Self::Set),
        }
    }
}

/// The value sent, when it has the type of the field and follows every rule.
fn checked<T: Field>(sent: Sent, rules: &[Rule<T>]) -> Result<T, Vec<String>> {
    let value = sent.read::<T>().ok_or_else(|| vec![T::EXPECTED.to_owned()])?;
    let breaches: Vec<String> = rules.iter().filter_map(|rule| rule.breach(&value)).collect();

    if breaches.is_empty() { Ok(value) } else { Err(breaches) }
}
