//! What the document says of the input of a route, for a list of the routes and for the tools of an AI agent.

use serde_json::{Map, Value, json};

use crate::router::Route;

/// How a schema refers to one that the document keeps in its components.
const DEFINITIONS: &str = "\"#/components/schemas/";

/// The schema of the input of a route: the parameters of the path and of the query string, and the fields of the body.
pub(crate) fn input(openapi: &Value, route: &Route) -> Value {
    let operation = described(openapi, route);
    let body = operation.pointer("/requestBody/content/application~1json/schema").cloned().unwrap_or_default();
    let sent: Vec<&Value> = parameters(operation).filter(|parameter| place(parameter) != "header").collect();
    let described = sent.iter().filter_map(|parameter| property(openapi, parameter));
    let properties: Map<String, Value> = members(&body, "properties").into_iter().chain(described).collect();
    let fields = body.get("required").and_then(Value::as_array).into_iter().flatten();
    let named = sent.iter().filter(|parameter| is_required(parameter)).filter_map(|parameter| parameter.get("name"));
    let required: Vec<&Value> = fields.chain(named).collect();

    self_contained(openapi, json!({ "type": "object", "properties": properties, "required": required }))
}

/// The schema, with those of the document when it refers to one of them.
fn self_contained(openapi: &Value, mut schema: Value) -> Value {
    let refers = schema.to_string().contains(DEFINITIONS);
    let definitions = openapi.pointer("/components/schemas").filter(|_| refers);
    let components = definitions.map(|schemas| (String::from("components"), json!({ "schemas": schemas })));

    schema.as_object_mut().into_iter().for_each(|members| members.extend(components.clone()));
    schema
}

/// A parameter as a member of the arguments.
fn property(openapi: &Value, parameter: &Value) -> Option<(String, Value)> {
    let name = parameter.get("name")?.as_str()?.to_owned();

    Some((name, resolved(openapi, parameter.get("schema")?)))
}

fn members(schema: &Value, name: &str) -> Map<String, Value> {
    schema.get(name).and_then(Value::as_object).cloned().unwrap_or_default()
}

fn parameters(operation: &Value) -> impl Iterator<Item = &Value> {
    operation.get("parameters").and_then(Value::as_array).into_iter().flatten()
}

fn place(parameter: &Value) -> &str {
    parameter.get("in").and_then(Value::as_str).unwrap_or_default()
}

fn is_required(parameter: &Value) -> bool {
    parameter.get("required") == Some(&Value::Bool(true))
}

/// The names of the parameters of the query string of a route.
#[cfg(feature = "mcp")]
pub(crate) fn query_names(openapi: &Value, route: &Route) -> Vec<String> {
    let found = parameters(described(openapi, route)).filter(|parameter| place(parameter) == "query");

    found.filter_map(|parameter| parameter.get("name")?.as_str().map(str::to_owned)).collect()
}

/// The schema itself, in place of a reference to a component that the list of tools does not hold.
fn resolved(openapi: &Value, schema: &Value) -> Value {
    let reference = schema.get("$ref").and_then(Value::as_str).and_then(|text| text.strip_prefix('#'));

    reference.and_then(|pointer| openapi.pointer(pointer)).unwrap_or(schema).clone()
}

/// The operation of the route in the document.
fn described<'document>(openapi: &'document Value, route: &Route) -> &'document Value {
    let method = route.method().as_str().to_ascii_lowercase();
    let operation = openapi.get("paths").and_then(|paths| paths.get(route.path().to_string())?.get(method));

    operation.unwrap_or(&Value::Null)
}
