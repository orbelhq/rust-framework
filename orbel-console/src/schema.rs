use proc_macro2::TokenStream;
use serde::Serialize;
use serde_json::{Map, Value};

/// What a JSON Schema says that is no rule, or that the type of the field or an attribute with a name says already.
const SAID: [&str; 17] = [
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
    #[serde(skip)]
    pub(crate) nullable: bool,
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
        json: ["array", "object"].contains(&kind),
        copy: ["integer", "number", "boolean"].contains(&kind),
        rules: rules(&members, kind)?,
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

/// The type in Rust of the values of the schema.
fn rust(schema: &Value) -> Result<String, String> {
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

fn rules(members: &Map<String, Value>, kind: &str) -> Result<Vec<String>, String> {
    let bounds = [
        bound(members, "length", ["minLength", "maxLength"]),
        bound(members, "length", ["minItems", "maxItems"]),
        bound(members, "range", ["minimum", "maximum"]),
    ];
    let others = members.iter().filter(|(name, _)| !SAID.contains(&name.as_str()) && !name.starts_with("x-"));
    let others = others.filter(|(name, value)| !is_in_type(name, value, kind));
    let others = others.map(|(name, value)| rule(name, value)).collect::<Result<Vec<_>, _>>()?;

    Ok(bounds.into_iter().flatten().chain(others).collect())
}

/// `length(min = 1, max = 80)`, `None` when the schema sets neither.
fn bound(members: &Map<String, Value>, rule: &str, [min, max]: [&str; 2]) -> Option<String> {
    let bounds = [("min", min), ("max", max)];
    let set = bounds.into_iter().filter_map(|(side, name)| Some(format!("{side} = {}", members.get(name)?)));
    let set: Vec<String> = set.collect();

    (!set.is_empty()).then(|| format!("{rule}({})", set.join(", ")))
}

/// Whether the type of the field says it: the format of a number, such as `int64`, or the plain type of a list.
fn is_in_type(name: &str, value: &Value, kind: &str) -> bool {
    match name {
        "format" => kind != "string",
        "items" => is_plain(value),
        _ => false,
    }
}

/// Whether the schema has a type and no rule.
fn is_plain(schema: &Value) -> bool {
    schema.as_object().is_some_and(|members| members.keys().eq(["type"]))
}

/// The attribute of any other rule: `extend` writes it in the schema as it is.
fn rule(name: &str, value: &Value) -> Result<String, String> {
    let code = value.to_string();
    // A control character is written in JSON in a way that Rust does not read.
    syn::parse_str::<TokenStream>(&code).map_err(|_| format!("its `{name}` cannot be written in Rust"))?;

    Ok(match (name, code.as_str()) {
        ("format", "\"email\"") => String::from("email"),
        ("format", "\"uri\"") => String::from("url"),
        _ => format!("extend({name:?} = {code})"),
    })
}
