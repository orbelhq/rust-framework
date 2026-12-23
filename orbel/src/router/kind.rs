use percent_encoding::percent_decode_str;
use serde_json::{Value, json};

/// What a parameter of a path takes, from the type that the handler reads in its [`Path`](crate::Path).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Any text.
    Text,
    /// An integer from 0, written without a zero before it.
    Integer,
    /// A UUID.
    Uuid,
}

impl Kind {
    /// The kind of a type whose JSON Schema is this one.
    pub(crate) fn of(schema: &Value) -> Self {
        let is = |member: &str, value: &str| schema.get(member).is_some_and(|known| known == value);

        match (is("type", "integer"), is("format", "uuid")) {
            (true, _) => Self::Integer,
            (_, true) => Self::Uuid,
            _ => Self::Text,
        }
    }

    /// Tells whether a part of the path of a request, still encoded, is a value of this kind.
    pub(super) fn accepts(self, encoded: &str) -> bool {
        is_encoded(encoded)
            && percent_decode_str(encoded).decode_utf8().is_ok_and(|value| match self {
                Self::Text => is_safe(&value),
                Self::Integer => is_integer(&value),
                Self::Uuid => is_uuid(&value),
            })
    }

    /// The JSON Schema of the parameter, from that of the type that reads it.
    pub(crate) fn schema(self, read: &Value) -> Value {
        match self {
            Self::Integer => json!({ "type": "integer", "minimum": 0 }),
            _ => read.clone(),
        }
    }
}

/// Tells whether two hexadecimal digits follow each `%`: the decoder leaves the others as they are.
fn is_encoded(value: &str) -> bool {
    let is_byte = |text: &str| text.bytes().take(2).filter(u8::is_ascii_hexdigit).count() == 2;

    value.split('%').skip(1).all(is_byte)
}

/// Tells whether a text names one resource: a slash, which some systems also write `\`, or a relative name, once
/// decoded, could lead a file or another API elsewhere, and no storage looks for a control character.
fn is_safe(value: &str) -> bool {
    !value.contains(|letter: char| matches!(letter, '/' | '\\') || letter.is_control()) && value != "." && value != ".."
}

/// Tells whether a text is an integer from 0, in the only way to write it.
fn is_integer(value: &str) -> bool {
    value.parse::<i64>().is_ok_and(|number| number >= 0 && number.to_string() == value)
}

/// The lengths of the groups of digits of a UUID.
const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];

fn is_uuid(value: &str) -> bool {
    let is_hexadecimal = |group: &str| group.bytes().all(|byte| byte.is_ascii_hexdigit());

    value.split('-').map(str::len).eq(GROUPS) && value.split('-').all(is_hexadecimal)
}
