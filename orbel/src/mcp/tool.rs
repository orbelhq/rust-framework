use std::collections::HashSet;

use axum::body::{Body, Bytes};
use axum::extract::Request;
use http::header::{
    ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HeaderMap, HeaderValue, IF_MATCH, IF_NONE_MATCH,
    TRANSFER_ENCODING,
};
use http::{Method, StatusCode, Uri};
use serde_json::{Map, Value, json};

use super::message::Message;
use super::sender::Sender;
use crate::extract::encoded_segment;
use crate::reply::text;
use crate::router::{Route, RouteError, Segment, Template};

/// The headers of the message that say nothing of the request of its tool.
const OWN_HEADERS: [http::HeaderName; 7] =
    [ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, IF_MATCH, IF_NONE_MATCH, TRANSFER_ENCODING];

/// How a schema refers to one that the document keeps in its components.
const DEFINITIONS: &str = "\"#/components/schemas/";

/// A route that an agent can call.
#[derive(Debug)]
pub(super) struct Tool {
    pub(super) name: String,
    /// The tool as `tools/list` shows it.
    pub(super) definition: Value,
    method: Method,
    /// The path of the route.
    pub(super) path: Template,
    /// The names of the parameters of the query string.
    query: Vec<String>,
    /// Tells whether its route needs a session.
    private: bool,
}

/// The tools among the routes, with their arguments as the `OpenAPI` document describes them.
pub(super) fn marked(openapi: &Value, routes: &[Route]) -> Result<Vec<Tool>, RouteError> {
    let mut names = HashSet::new();
    let offered = routes.iter().filter(|route| route.is_tool());

    if let Some(route) = offered.clone().find(|route| !names.insert(route.name())) {
        return Err(RouteError::Duplicate(route.to_string()));
    }

    Ok(offered.map(|route| Tool::new(openapi, route)).collect())
}

/// The operation of the route in the document.
fn described<'document>(openapi: &'document Value, route: &Route) -> Option<&'document Value> {
    openapi.get("paths")?.get(route.path().to_string())?.get(route.method().as_str().to_ascii_lowercase())
}

impl Tool {
    fn new(openapi: &Value, route: &Route) -> Self {
        let (name, method, path) = (route.name(), route.method().clone(), route.path().clone());
        let operation = described(openapi, route).unwrap_or(&Value::Null);
        let hints = json!({ "readOnlyHint": method == Method::GET, "destructiveHint": method != Method::GET });
        let summary = route.summary_text().map_or_else(|| route.to_string(), str::to_owned);
        let definition = json!({
            "name": name, "title": summary, "description": summary,
            "inputSchema": input(openapi, route), "annotations": hints
        });

        Self { name, definition, method, path, query: names(operation, "query"), private: route.is_private() }
    }

    /// Tells whether the sender of the message may know the tool.
    pub(super) const fn is_open(&self, message: &Message) -> bool {
        message.signed_in || !self.private
    }

    /// The request that the arguments write; `None` when a parameter of the path has no value.
    pub(super) fn call(&self, message: &Message, sender: &Sender) -> Option<Request> {
        let mut arguments = message.arguments();
        let target = self.target(&mut arguments)?;
        let mut request = Request::new(content(arguments));
        *request.uri_mut() = target;
        *request.method_mut() = self.method.clone();
        *request.headers_mut() = forwarded(&sender.headers);
        request.extensions_mut().extend(sender.known.clone());

        Some(request)
    }

    /// The path and the query string, with the arguments that they take.
    fn target(&self, arguments: &mut Map<String, Value>) -> Option<Uri> {
        let path = self.path.segments().map(|segment| filled(segment, arguments)).collect::<Option<String>>()?;
        let query = self.query.iter().filter_map(|name| arguments.remove_entry(name)).flat_map(pairs);
        let query = form_urlencoded::Serializer::new(String::new()).extend_pairs(query).finish();

        format!("{path}?{query}").parse().ok()
    }
}

/// The body of the arguments that neither the path nor the query string took.
fn content(arguments: Map<String, Value>) -> Body {
    if arguments.is_empty() { Body::empty() } else { Body::from(Value::from(arguments).to_string()) }
}

/// An argument as the pairs of a query string.
fn pairs((name, value): (String, Value)) -> impl Iterator<Item = (String, String)> {
    texts(&value).into_iter().map(move |text| (name.clone(), text))
}

/// A part of the path after its slash, with the argument of its name when it is a parameter.
fn filled(segment: Segment<'_>, arguments: &mut Map<String, Value>) -> Option<String> {
    let Some(name) = segment.parameter() else {
        return Some(format!("/{segment}"));
    };
    let value = arguments.shift_remove(name).map(|value| texts(&value).concat())?;

    (!value.is_empty()).then(|| format!("/{}", encoded_segment(&value)))
}

/// The value as the texts of a parameter: one for each entry of a list, none for `null`.
fn texts(value: &Value) -> Vec<String> {
    match value {
        Value::Null => Vec::new(),
        Value::Array(entries) => entries.iter().flat_map(texts).collect(),
        _ => vec![text(value)],
    }
}

/// The headers of the message that its request keeps, such as `Authorization`.
fn forwarded(sent: &HeaderMap) -> HeaderMap {
    let mut headers = sent.clone();

    for name in OWN_HEADERS {
        headers.remove(name);
    }

    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers
}

/// The schema of the input of a route: the parameters of the path and of the query string, and the fields of the body.
pub(crate) fn input(openapi: &Value, route: &Route) -> Value {
    let operation = described(openapi, route).unwrap_or(&Value::Null);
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

/// The names of the parameters at a place, such as `query`.
fn names(operation: &Value, wanted: &str) -> Vec<String> {
    let found = parameters(operation).filter(|parameter| place(parameter) == wanted);

    found.filter_map(|parameter| parameter.get("name")?.as_str().map(str::to_owned)).collect()
}

/// The schema itself, in place of a reference to a component that the list of tools does not hold.
fn resolved(openapi: &Value, schema: &Value) -> Value {
    let reference = schema.get("$ref").and_then(Value::as_str).and_then(|text| text.strip_prefix('#'));

    reference.and_then(|pointer| openapi.pointer(pointer)).unwrap_or(schema).clone()
}

/// The answer of a route as the result of its tool. An error is a result too, so that the agent can correct itself.
pub(super) fn outcome(status: StatusCode, body: &Bytes) -> Value {
    let text = if body.is_empty() { status.to_string() } else { String::from_utf8_lossy(body).into_owned() };
    let content = json!([{ "type": "text", "text": text }]);
    let failed = Value::from(status.as_u16() >= 400);
    let structured = serde_json::from_slice(body).ok().map(|body| ("structuredContent", body));
    let members = [("content", content), ("isError", failed)].into_iter().chain(structured);

    members.map(|(name, value)| (name.to_owned(), value)).collect::<Map<_, _>>().into()
}
