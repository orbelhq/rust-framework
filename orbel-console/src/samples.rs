use jsonschema::Validator;
use serde_json::{Map, Value, json};

use crate::literal::literal;
use crate::schema::kind;

/// A text worth a try for each format.
const TEXTS: [&str; 14] = [
    "First",
    "Second",
    "first@example.com",
    "second@example.com",
    "https://example.com/first",
    "https://example.com/second",
    "2026-01-01",
    "2026-01-02",
    "2026-01-01T00:00:00Z",
    "2026-01-02T00:00:00Z",
    "0b0e7c1e-52b1-4a50-9d0e-0c5d5c9f0a01",
    "0b0e7c1e-52b1-4a50-9d0e-0c5d5c9f0a02",
    "127.0.0.1",
    "127.0.0.2",
];

/// A longer example would fill the memory.
const LONGEST: u64 = 100_000;

/// A wider code would push the lines of the test past the limit of the project.
const WIDEST: usize = 50;

/// The code of two values that the schema accepts, the same one twice when no other is found.
pub(crate) fn samples(schema: &Value) -> Result<[String; 2], String> {
    let [first, second] = accepted(schema)?;

    Ok([first, second].map(|value| code(&value)))
}

fn accepted(schema: &Value) -> Result<[Value; 2], String> {
    let validator = validator(schema)?;
    let mut valid = given(schema)
        .cloned()
        .chain(candidates(schema)?)
        .filter(|value| !value.is_null() && validator.is_valid(value))
        .filter_map(|value| read(schema, value))
        .filter(fits);
    let first = valid.next();
    let first = first
        .ok_or("no value tried fits both its rules and a line of the test, 50 characters: give it such an `example`")?;
    let second = valid.find(|value| *value != first);

    Ok([first.clone(), second.unwrap_or(first)])
}

pub(crate) fn validator(schema: &Value) -> Result<Validator, String> {
    let options = jsonschema::options().should_validate_formats(true);

    options.build(schema).map_err(|error| error.to_string())
}

/// The value as the type of the field gives it back: `2.0` for the `2` of a number, none for the `2.0` of an integer.
pub(crate) fn read(schema: &Value, value: Value) -> Option<Value> {
    let (kind, _) = kind(schema).ok()?;

    if kind == "array" { elements(schema.get("items")?, value) } else { alone(kind, value) }
}

fn alone(kind: &str, value: Value) -> Option<Value> {
    match kind {
        "integer" => value.as_i64().map(Value::from),
        "number" => value.as_f64().map(Value::from),
        _ => Some(value),
    }
}

fn elements(schema: &Value, list: Value) -> Option<Value> {
    let elements: Vec<Value> = serde_json::from_value(list).ok()?;

    elements.into_iter().map(|value| element(schema, value)).collect()
}

fn element(schema: &Value, value: Value) -> Option<Value> {
    if value.is_null() { Some(value) } else { read(schema, value) }
}

fn fits(value: &Value) -> bool {
    code(value).len() <= WIDEST
}

/// The values that the document itself gives.
fn given(schema: &Value) -> impl Iterator<Item = &Value> {
    let alone = ["example", "default", "const"].into_iter().filter_map(|name| schema.get(name));
    let lists = ["examples", "enum"].into_iter().filter_map(|name| schema.get(name)?.as_array());

    alone.chain(lists.flatten())
}

fn candidates(schema: &Value) -> Result<Vec<Value>, String> {
    match kind(schema)?.0 {
        "array" => lists(schema),
        "object" => objects(schema),
        _ => Ok(plain(schema)),
    }
}

/// Candidates for the other types: the schema refuses those of another type than its own.
fn plain(schema: &Value) -> Vec<Value> {
    let length = ["minLength", "maxLength"].iter().find_map(|name| schema.get(*name)?.as_u64()).unwrap_or(1);
    let length = usize::try_from(length.min(LONGEST)).unwrap_or_default();
    let texts = TEXTS.iter().map(|text| json!(text)).chain(["a", "b"].map(|letter| json!(letter.repeat(length))));

    [json!(1), json!(2), json!(1.5), json!(2.5), json!(true), json!(false)]
        .into_iter()
        .chain(texts)
        .chain(near(schema))
        .collect()
}

/// The numbers around the bounds of the schema.
fn near(schema: &Value) -> impl Iterator<Item = Value> {
    let names = ["minimum", "exclusiveMinimum", "maximum", "exclusiveMaximum", "multipleOf"];
    let bounds = names.into_iter().filter_map(|name| schema.get(name)).cloned();

    bounds.flat_map(|bound| {
        let whole = bound.as_i64().unwrap_or_default();
        let real = bound.as_f64().unwrap_or_default();

        [
            bound,
            json!(whole.checked_add(1)),
            json!(whole.checked_sub(1)),
            json!(real + 0.5),
            json!(real - 0.5),
            json!(real * 2.0),
        ]
    })
}

fn lists(schema: &Value) -> Result<Vec<Value>, String> {
    let length = schema.get("minItems").and_then(Value::as_u64).unwrap_or(1).clamp(1, 10);
    let length = usize::try_from(length).unwrap_or(1);
    let elements = accepted(schema.get("items").unwrap_or(&Value::Null))?;
    let both = Value::from(elements.to_vec());

    Ok(elements.map(|element| Value::from(vec![element; length])).into_iter().chain([both]).collect())
}

fn objects(schema: &Value) -> Result<Vec<Value>, String> {
    let properties = schema.get("properties").and_then(Value::as_object).into_iter().flatten();
    let (mut first, mut second) = (Map::new(), Map::new());

    for (name, schema) in properties {
        let [one, other] = accepted(schema)?;
        first.insert(name.clone(), one);
        second.insert(name.clone(), other);
    }

    Ok(vec![first.into(), second.into(), json!({ "first": 1 }), json!({ "second": 2 })])
}

/// The value as the code of a test writes it in `json!`.
fn code(value: &Value) -> String {
    let long = value.as_str().filter(|text| text.len() > 40);

    long.and_then(repeated).unwrap_or_else(|| literal(value))
}

/// `"a".repeat(80)` for a text of one letter.
fn repeated(text: &str) -> Option<String> {
    let letter = text.get(..1).filter(|letter| letter.repeat(text.len()) == text)?;

    Some(format!("{letter:?}.repeat({})", text.len()))
}
