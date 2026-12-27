use std::collections::HashMap;

use serde_json::{Map, Value};

use super::entries;

/// The parameters of a query string, or the texts of a form, as the JSON that the schema of the input describes: a text
/// becomes a number, a boolean or a list where the schema asks for one. An empty one, `?name=`, was not sent.
pub(super) fn members(sent: impl Iterator<Item = (String, String)>, schema: &Value) -> Map<String, Value> {
    let mut parameters: HashMap<String, Vec<String>> = HashMap::new();

    for (name, text) in sent.filter(|(_, text)| !text.is_empty()) {
        parameters.entry(name).or_default().push(text);
    }

    let properties = schema.get("properties").unwrap_or(&Value::Null);
    let typed = |(name, texts): (String, Vec<String>)| {
        let value = parameter(texts, properties.get(&name).unwrap_or(&Value::Null));

        (name, value)
    };

    parameters.into_iter().map(typed).collect()
}

/// A list when the schema asks for one, and the last text otherwise.
fn parameter(texts: Vec<String>, schema: &Value) -> Value {
    let list = shapes(schema).into_iter().find(|shape| kinds(shape).contains(&"array"));
    let entry = list.map_or(schema, |shape| shape.get("items").unwrap_or(&Value::Null));
    let mut values = texts.into_iter().map(|text| typed(text, entry));

    if list.is_some() { values.collect() } else { values.next_back().unwrap_or_default() }
}

/// The number or the boolean that the text writes as JSON does, or the text when the schema asks for none. The parser
/// takes the spaces around a value, which are not part of it.
fn typed(text: String, schema: &Value) -> Value {
    let read = (is_scalar(schema) && text.trim() == text).then(|| text.parse::<Value>().ok()).flatten();

    read.unwrap_or(Value::String(text))
}

/// Tells whether the schema asks for a number or a boolean, never for a text.
fn is_scalar(schema: &Value) -> bool {
    let kinds: Vec<&str> = shapes(schema).into_iter().flat_map(kinds).collect();

    !kinds.contains(&"string") && ["integer", "number", "boolean"].iter().any(|scalar| kinds.contains(scalar))
}

/// The schema, or those among which it lets the client choose.
fn shapes(schema: &Value) -> Vec<&Value> {
    let choices = ["anyOf", "oneOf"].into_iter().find_map(|keyword| schema.get(keyword)?.as_array());

    choices.map_or_else(|| vec![schema], |choices| choices.iter().flat_map(shapes).collect())
}

/// The types that a value of the schema may have.
fn kinds(schema: &Value) -> Vec<&str> {
    schema.get("type").map(entries).unwrap_or_default().iter().filter_map(Value::as_str).collect()
}
