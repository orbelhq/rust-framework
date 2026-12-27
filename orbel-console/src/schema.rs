use serde::Serialize;
use serde_json::{Map, Value};

use crate::literal::literal;

/// What a JSON Schema says that is no rule, or that the type of the field or an attribute with a name says already.
const SAID: [&str; 18] = [
    "$comment",
    "default",
    "deprecated",
    "description",
    "example",
    "examples",
    "externalDocs",
    "maxItems",
    "maxLength",
    "maximum",
    "minItems",
    "minLength",
    "minimum",
    "nullable",
    "readOnly",
    "title",
    "type",
    "writeOnly",
];

/// The code of a field that holds the values of a JSON Schema.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Shape {
    /// Its type, such as `Vec<String>`.
    rust: String,
    pub(crate) nullable: bool,
    /// The type of its column, `None` for a moment.
    pub(crate) column: Option<String>,
    /// Whether a database keeps it as JSON.
    json: bool,
    /// Whether its type is `Copy`.
    copy: bool,
    /// The attributes of `schemars` that check it.
    rules: Vec<String>,
}

pub(crate) fn shape(schema: &Value) -> Result<Shape, String> {
    let (kind, nullable) = kind(schema)?;
    let members = schema.as_object().cloned().unwrap_or_default();

    Ok(Shape {
        rust: rust(schema)?,
        nullable,
        column: column(schema, kind),
        json: ["array", "object"].contains(&kind),
        copy: ["integer", "number", "boolean"].contains(&kind) || is_moment(schema),
        rules: rules(&members, kind),
    })
}

/// The type of the schema, and whether it also takes `null`.
pub(crate) fn kind(schema: &Value) -> Result<(&str, bool), String> {
    let written = schema.get("type").map(std::slice::from_ref).unwrap_or_default();
    let several = schema.get("type").and_then(Value::as_array).map_or(written, Vec::as_slice);
    let kinds: Vec<&str> = several.iter().filter_map(Value::as_str).filter(|kind| *kind != "null").collect();
    let nullable = kinds.len() < several.len() || schema.get("nullable") == Some(&Value::Bool(true));

    match kinds.as_slice() {
        [kind] => Ok((kind, nullable)),
        _ => Err(String::from("its schema must have one type")),
    }
}

/// Whether the schema is that of a date with its hour.
fn is_moment(schema: &Value) -> bool {
    schema.get("format").and_then(Value::as_str) == Some("date-time")
}

/// The type of a column that keeps the values, `None` for a moment.
fn column(schema: &Value, kind: &str) -> Option<String> {
    let plain = [
        ("integer", "BIGINT"),
        ("number", "DOUBLE PRECISION"),
        ("boolean", "BOOLEAN"),
        ("array", "JSON"),
        ("object", "JSON"),
    ];
    let plain = plain.iter().find_map(|(known, column)| (*known == kind).then(|| String::from(*column)));

    plain.or_else(|| (!is_moment(schema)).then(|| text_column(schema)))
}

/// `VARCHAR` for a text that `MySQL` can index whole, `TEXT` for a longer one or one without a limit.
fn text_column(schema: &Value) -> String {
    let format = schema.get("format").and_then(Value::as_str);
    let known =
        [("date", 10), ("uuid", 36)].into_iter().find_map(|(name, length)| (format == Some(name)).then_some(length));
    let listed = schema.get("enum").map(|_| 255);
    let most = known.or(listed).or_else(|| schema.get("maxLength")?.as_u64()).filter(|most| *most <= 255);

    most.map_or_else(|| String::from("TEXT"), |most| format!("VARCHAR({most})"))
}

/// The type in Rust of the values of the schema.
fn rust(schema: &Value) -> Result<String, String> {
    if is_moment(schema) {
        return Ok(String::from("orbel::DateTime"));
    }

    let (kind, _) = kind(schema)?;
    let plain = [
        ("string", "String"),
        ("integer", "i64"),
        ("number", "f64"),
        ("boolean", "bool"),
        ("object", "serde_json::Map<String, serde_json::Value>"),
    ];

    if kind == "array" {
        return element(schema.get("items").ok_or("its list has no `items`")?);
    }

    let found = plain.iter().find_map(|(known, rust)| (*known == kind).then_some(*rust));

    found.map(str::to_owned).ok_or_else(|| format!("the type {kind:?} is not known"))
}

fn element(schema: &Value) -> Result<String, String> {
    let (rust, (_, nullable)) = (rust(schema)?, kind(schema)?);

    Ok(if nullable { format!("Vec<Option<{rust}>>") } else { format!("Vec<{rust}>") })
}

fn rules(members: &Map<String, Value>, kind: &str) -> Vec<String> {
    let bounds = [
        bound(members, "length", ["minLength", "maxLength"]),
        bound(members, "length", ["minItems", "maxItems"]),
        bound(members, "range", ["minimum", "maximum"]),
    ];
    let others = members.iter().filter(|(name, _)| !SAID.contains(&name.as_str()) && !name.starts_with("x-"));
    let others = others.filter(|(name, value)| !is_in_type(name, value, kind));

    bounds.into_iter().flatten().chain(others.map(|(name, value)| rule(name, value))).collect()
}

/// `length(min = 1, max = 80)`, `None` when the schema sets neither.
fn bound(members: &Map<String, Value>, rule: &str, [min, max]: [&str; 2]) -> Option<String> {
    let bounds = [("min", min), ("max", max)];
    let set = bounds.into_iter().filter_map(|(side, name)| Some(format!("{side} = {}", literal(members.get(name)?))));
    let set: Vec<String> = set.collect();

    (!set.is_empty()).then(|| format!("{rule}({})", set.join(", ")))
}

/// Whether the type of the field says it: the format of a number, such as `int64`, or the plain type of a list.
fn is_in_type(name: &str, value: &Value, kind: &str) -> bool {
    match name {
        "format" => kind != "string" || value == "date-time",
        "items" => is_plain(value),
        _ => false,
    }
}

/// Whether the schema has a type and no rule.
fn is_plain(schema: &Value) -> bool {
    schema.as_object().is_some_and(|members| members.keys().eq(["type"]))
}

/// The attribute of any other rule: `extend` writes it in the schema as it is.
pub(crate) fn rule(name: &str, value: &Value) -> String {
    match (name, value.as_str()) {
        ("format", Some("email")) => String::from("email"),
        ("format", Some("uri")) => String::from("url"),
        // The lines of a long value are in an attribute of a field.
        _ => format!("extend({name:?} = {})", literal(value).replace('\n', "\n    ")),
    }
}
