use std::cmp::Ordering;

use serde_json::{Number, Value};

/// A type that a field of an input can have.
///
/// ```
/// use orbel::input::Field;
///
/// struct Currency([u8; 3]);
///
/// impl Field for Currency {
///     const EXPECTED: &'static str = "must be a currency code such as EUR";
///
///     fn from_text(text: &str) -> Option<Self> {
///         let code = text.as_bytes().try_into().ok()?;
///
///         text.bytes().all(|letter| letter.is_ascii_uppercase()).then_some(Self(code))
///     }
/// }
///
/// assert!(Currency::from_text("EUR").is_some());
/// assert!(Currency::from_text("euro").is_none());
/// ```
pub trait Field: Sized {
    /// What the client must send, as the error says it: `must be an integer`.
    const EXPECTED: &'static str;

    /// Reads the text of a query string, or of a JSON string.
    fn from_text(text: &str) -> Option<Self>;

    /// Reads a JSON value: a string by default.
    #[must_use]
    fn from_json(value: Value) -> Option<Self> {
        value.as_str().and_then(Self::from_text)
    }

    /// Reads every value of a parameter of the query string: the last one by default.
    #[must_use]
    fn from_texts(texts: &[String]) -> Option<Self> {
        texts.last().and_then(|text| Self::from_text(text))
    }
}

/// A field whose text has a format, such as an email address.
pub trait Textual: Field {
    /// The text to check.
    fn text(&self) -> &str;
}

/// A field with a size: the characters of a text, the value of a number, the entries of a list.
pub trait Measured: Field {
    /// What the size counts, after the number: ` characters`. Empty for a number.
    const UNIT: &'static str;

    /// Compares the size with a bound; `None` when they have no order.
    fn compare(&self, bound: i64) -> Option<Ordering>;
}

impl Field for String {
    const EXPECTED: &'static str = "must be a non-empty string";

    fn from_text(text: &str) -> Option<Self> {
        (!text.trim().is_empty()).then(|| text.to_owned())
    }
}

impl Textual for String {
    fn text(&self) -> &str {
        self
    }
}

impl Measured for String {
    const UNIT: &'static str = " characters";

    fn compare(&self, bound: i64) -> Option<Ordering> {
        compare_count(self.chars().count(), bound)
    }
}

impl Field for bool {
    const EXPECTED: &'static str = "must be a boolean";

    fn from_text(text: &str) -> Option<Self> {
        text.parse().ok()
    }

    fn from_json(value: Value) -> Option<Self> {
        value.as_bool()
    }
}

impl Field for i32 {
    const EXPECTED: &'static str = "must be an integer";

    fn from_text(text: &str) -> Option<Self> {
        text.parse().ok()
    }

    fn from_json(value: Value) -> Option<Self> {
        value.as_i64()?.try_into().ok()
    }
}

impl Measured for i32 {
    const UNIT: &'static str = "";

    fn compare(&self, bound: i64) -> Option<Ordering> {
        i64::from(*self).partial_cmp(&bound)
    }
}

impl Field for i64 {
    const EXPECTED: &'static str = "must be an integer";

    fn from_text(text: &str) -> Option<Self> {
        text.parse().ok()
    }

    fn from_json(value: Value) -> Option<Self> {
        value.as_i64()
    }
}

impl Measured for i64 {
    const UNIT: &'static str = "";

    fn compare(&self, bound: i64) -> Option<Ordering> {
        self.partial_cmp(&bound)
    }
}

impl Field for u32 {
    const EXPECTED: &'static str = "must be a positive integer or zero";

    fn from_text(text: &str) -> Option<Self> {
        text.parse().ok()
    }

    fn from_json(value: Value) -> Option<Self> {
        value.as_u64()?.try_into().ok()
    }
}

impl Measured for u32 {
    const UNIT: &'static str = "";

    fn compare(&self, bound: i64) -> Option<Ordering> {
        i64::from(*self).partial_cmp(&bound)
    }
}

impl Field for u64 {
    const EXPECTED: &'static str = "must be a positive integer or zero";

    fn from_text(text: &str) -> Option<Self> {
        text.parse().ok()
    }

    fn from_json(value: Value) -> Option<Self> {
        value.as_u64()
    }
}

impl Measured for u64 {
    const UNIT: &'static str = "";

    fn compare(&self, bound: i64) -> Option<Ordering> {
        i128::from(*self).partial_cmp(&i128::from(bound))
    }
}

impl Field for f64 {
    const EXPECTED: &'static str = "must be a number";

    fn from_text(text: &str) -> Option<Self> {
        text.parse().ok().filter(|number: &Self| number.is_finite())
    }

    fn from_json(value: Value) -> Option<Self> {
        value.as_f64()
    }
}

impl Measured for f64 {
    const UNIT: &'static str = "";

    fn compare(&self, bound: i64) -> Option<Ordering> {
        self.partial_cmp(&Number::from(bound).as_f64()?)
    }
}

/// A list: a JSON array, or a parameter that the query string repeats.
impl<T: Field> Field for Vec<T> {
    const EXPECTED: &'static str = "must be a list of valid values";

    fn from_text(text: &str) -> Option<Self> {
        T::from_text(text).map(|entry| vec![entry])
    }

    fn from_json(value: Value) -> Option<Self> {
        match value {
            Value::Array(entries) => entries.into_iter().map(T::from_json).collect(),
            _ => None,
        }
    }

    fn from_texts(texts: &[String]) -> Option<Self> {
        texts.iter().map(|text| T::from_text(text)).collect()
    }
}

impl<T: Field> Measured for Vec<T> {
    const UNIT: &'static str = " entries";

    fn compare(&self, bound: i64) -> Option<Ordering> {
        compare_count(self.len(), bound)
    }
}

/// A JSON value of any shape.
impl Field for Value {
    const EXPECTED: &'static str = "must be a JSON value";

    fn from_text(text: &str) -> Option<Self> {
        Some(Self::from(text))
    }

    fn from_json(value: Value) -> Option<Self> {
        Some(value)
    }
}

/// Compares a count with a bound. A count beyond `i64` cannot be in memory.
fn compare_count(count: usize, bound: i64) -> Option<Ordering> {
    i64::try_from(count).ok()?.partial_cmp(&bound)
}
