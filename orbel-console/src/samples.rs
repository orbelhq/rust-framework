use serde_json::{Map, Value, json};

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

/// A longer example would fill the test.
const LONGEST: u64 = 1000;

/// The code of two values that the schema accepts, the same one twice when no other is found.
pub(crate) fn samples(schema: &Value) -> Result<[String; 2], String> {
    let [first, second] = accepted(schema)?;

    Ok([code(&first), code(&second)])
}

fn accepted(schema: &Value) -> Result<[Value; 2], String> {
    let options = jsonschema::options().should_validate_formats(true);
    let validator = options.build(schema).map_err(|error| error.to_string())?;
    let mut valid = candidates(schema)?.into_iter().filter(|value| !value.is_null() && validator.is_valid(value));
    let first = valid.next().ok_or("no example fits its rules")?;
    let second = valid.find(|value| *value != first);

    Ok([first.clone(), second.unwrap_or(first)])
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

    let choices = schema.get("enum").and_then(Value::as_array).into_iter().flatten().cloned();

    [json!(1), json!(2), json!(1.5), json!(2.5), json!(true), json!(false)]
        .into_iter()
        .chain(texts)
        .chain(near(schema))
        .chain(choices)
        .collect()
}

/// The numbers around the bounds of the schema.
fn near(schema: &Value) -> impl Iterator<Item = Value> {
    let names = ["minimum", "exclusiveMinimum", "maximum", "exclusiveMaximum", "multipleOf"];
    let bounds = names.into_iter().filter_map(|name| schema.get(name)).cloned();

    bounds.flat_map(|bound| {
        let whole = bound.as_i64().unwrap_or_default();
        let real = bound.as_f64().unwrap_or_default();

        [bound, json!(whole + 1), json!(whole - 1), json!(real + 0.5), json!(real - 0.5), json!(real * 2.0)]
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

    long.and_then(repeated).unwrap_or_else(|| value.to_string())
}

/// `"a".repeat(80)` for a text of one letter.
fn repeated(text: &str) -> Option<String> {
    let letter = text.get(..1).filter(|letter| letter.repeat(text.len()) == text)?;

    Some(format!("{letter:?}.repeat({})", text.len()))
}
