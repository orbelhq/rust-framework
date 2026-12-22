use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::literal::literal;
use crate::samples::{read, validator};
use crate::schema::{kind, rule};

/// A longer text would push the function that gives it over the limit of the project.
const MOST_LINES: usize = 10;

/// The code of the `default` of a JSON Schema, the value of a field that the client leaves out.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct DefaultValue {
    /// The value, as a function returns it: `String::from("draft")`.
    code: String,
    /// Whether clippy asks for a `const` function.
    constant: bool,
    /// The attribute of `schemars` that shows it, where serde does not.
    rule: String,
}

/// The default of the schema. A `null` is none: a field that is left out is empty already.
pub(crate) fn default_value(schema: &Value) -> Result<Option<DefaultValue>, String> {
    let written = schema.get("default").filter(|value| !value.is_null());

    written.map(|value| checked(schema, value)).transpose()
}

fn checked(schema: &Value, value: &Value) -> Result<DefaultValue, String> {
    if !validator(schema)?.is_valid(value) {
        return Err(String::from("its `default` breaks its own rules"));
    }

    if !is_short(value) {
        return Err(String::from("its `default` is too long: a text takes 500 characters, a list or an object 50"));
    }

    let value = read(schema, value.clone()).ok_or("its `default` is not written as a value of its type")?;

    Ok(DefaultValue { code: code(schema, &value), constant: is_constant(&value), rule: rule("default", &value) })
}

/// Whether a text takes few lines, and a list or an object a single one.
fn is_short(value: &Value) -> bool {
    let most = if value.is_string() { MOST_LINES } else { 1 };

    literal(value).lines().count() <= most
}

/// Whether nothing is to allocate: a number, a boolean, an empty text or an empty list.
fn is_constant(value: &Value) -> bool {
    value.is_number() || value.is_boolean() || [json!(""), json!([])].contains(value)
}

/// The value as the code of the type of the field.
fn code(schema: &Value, value: &Value) -> String {
    let elements = value.as_array().zip(schema.get("items"));
    let list = elements.map(|(elements, inner)| list(inner, elements));
    let owned = value.as_str().map(text).or_else(|| value.as_object().map(object));

    list.or(owned).unwrap_or_else(|| literal(value))
}

fn text(text: &str) -> String {
    if text.is_empty() { String::from("String::new()") } else { format!("String::from({})", literal(&text.into())) }
}

fn list(schema: &Value, elements: &[Value]) -> String {
    let elements: Vec<String> = elements.iter().map(|value| element(schema, value)).collect();

    if elements.is_empty() { String::from("Vec::new()") } else { format!("vec![{}]", elements.join(", ")) }
}

/// An element of a list, whose type is an `Option` when the list takes `null`.
fn element(schema: &Value, value: &Value) -> String {
    if value.is_null() {
        return String::from("None");
    }

    let is_option = kind(schema).is_ok_and(|(_, nullable)| nullable);
    let code = code(schema, value);

    if is_option { format!("Some({code})") } else { code }
}

fn object(members: &Map<String, Value>) -> String {
    let members: Vec<String> = members.iter().map(member).collect();

    if members.is_empty() {
        return String::from("serde_json::Map::new()");
    }

    format!("[{}].into_iter().collect()", members.join(", "))
}

fn member((name, value): (&String, &Value)) -> String {
    format!("({}, serde_json::json!({}))", text(name), literal(value))
}
