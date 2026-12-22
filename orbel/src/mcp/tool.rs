use std::collections::HashSet;

use axum::body::{Body, Bytes};
use axum::extract::Request;
use http::header::{
    ACCEPT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HeaderMap, HeaderValue, IF_MATCH, IF_NONE_MATCH, TRANSFER_ENCODING,
};
use http::{Extensions, Method, StatusCode, Uri};
use serde_json::{Map, Value, json};

use super::message::Message;
use super::sender::Sender;
use crate::client::ClientIp;
use crate::extract::encoded_segment;
use crate::router::{Route, RouteError};

/// The headers of the message that say nothing of the request of its tool.
const OWN_HEADERS: [http::HeaderName; 6] =
    [ACCEPT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, IF_MATCH, IF_NONE_MATCH, TRANSFER_ENCODING];

/// How a schema refers to one that the document keeps in its components.
const DEFINITIONS: &str = "\"#/components/schemas/";

/// A route that an agent can call.
#[derive(Debug)]
pub(super) struct Tool {
    pub(super) name: String,
    /// The tool as `tools/list` shows it.
    pub(super) definition: Value,
    method: Method,
    /// The path of the route, as it was declared.
    pub(super) path: String,
    /// The names of the parameters of the query string.
    query: Vec<String>,
    /// Tells whether its route needs a session.
    private: bool,
}

/// The tools among the routes, with their arguments as the `OpenAPI` document describes them.
pub(super) fn marked(openapi: &Value, routes: &[Route]) -> Result<Vec<Tool>, RouteError> {
    let mut names = HashSet::new();
    let offered = routes.iter().filter(|route| route.is_tool());

    if let Some(route) = offered.clone().find(|route| !names.insert(name(route))) {
        return Err(RouteError::Duplicate(format!("{route:?}")));
    }

    Ok(offered.map(|route| Tool::new(openapi, route)).collect())
}

/// The operation of the route in the document.
fn described<'document>(openapi: &'document Value, route: &Route) -> Option<&'document Value> {
    openapi.get("paths")?.get(route.path())?.get(route.method().as_str().to_ascii_lowercase())
}

/// The name of the tool of a route: `get_v1_users_id` for `GET /v1/users/{id}`, as in every Orbel framework.
fn name(route: &Route) -> String {
    let spelled = format!("{route:?}").to_ascii_lowercase();
    let words = spelled.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());

    words.collect::<Vec<_>>().join("_")
}

impl Tool {
    fn new(openapi: &Value, route: &Route) -> Self {
        let (name, method, path) = (name(route), route.method().clone(), route.path().to_owned());
        let operation = described(openapi, route).unwrap_or(&Value::Null);
        let hints = json!({ "readOnlyHint": method == Method::GET, "destructiveHint": method == Method::DELETE });
        let summary = route.summary().map_or_else(|| format!("{route:?}"), str::to_owned);
        let definition = json!({
            "name": name, "title": summary, "description": summary,
            "inputSchema": arguments(openapi, operation), "annotations": hints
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
        request.extensions_mut().extend(sender.client.map(attached).unwrap_or_default());

        Some(request)
    }

    /// The path and the query string, with the arguments that they take.
    fn target(&self, arguments: &mut Map<String, Value>) -> Option<Uri> {
        let path = self.path.split('/').map(|segment| filled(segment, arguments)).collect::<Option<Vec<_>>>()?;
        let query = self.query.iter().filter_map(|name| arguments.remove_entry(name)).flat_map(pairs);
        let query = form_urlencoded::Serializer::new(String::new()).extend_pairs(query).finish();

        format!("{}?{query}", path.join("/")).parse().ok()
    }
}

/// The body of the arguments that neither the path nor the query string took.
fn content(arguments: Map<String, Value>) -> Body {
    if arguments.is_empty() { Body::empty() } else { Body::from(Value::from(arguments).to_string()) }
}

/// What a request carries of its client.
fn attached(client: ClientIp) -> Extensions {
    let mut extensions = Extensions::new();
    extensions.insert(client);
    extensions
}

/// An argument as the pairs of a query string.
fn pairs((name, value): (String, Value)) -> impl Iterator<Item = (String, String)> {
    texts(&value).into_iter().map(move |text| (name.clone(), text))
}

/// A segment of the path, with the argument of its name when it is a parameter.
fn filled(segment: &str, arguments: &mut Map<String, Value>) -> Option<String> {
    let Some(name) = segment.strip_prefix('{').and_then(|rest| rest.strip_suffix('}')) else {
        return Some(segment.to_owned());
    };
    let value = arguments.remove(name).map(|value| texts(&value).concat())?;

    (!value.is_empty()).then(|| encoded_segment(&value))
}

/// The value as the texts of a parameter: one for each entry of a list, none for `null`.
fn texts(value: &Value) -> Vec<String> {
    match value {
        Value::Null => Vec::new(),
        Value::Array(entries) => entries.iter().flat_map(texts).collect(),
        _ => vec![value.as_str().map_or_else(|| value.to_string(), str::to_owned)],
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

/// The schema of the arguments: the parameters of the path and of the query string, and the fields of the body.
fn arguments(openapi: &Value, operation: &Value) -> Value {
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
