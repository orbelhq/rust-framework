use bytes::Bytes;
use http::header::TRANSFER_ENCODING;
use http::header::{ACCEPT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HeaderMap, HeaderValue, IF_MATCH, IF_NONE_MATCH};
use http::{Method, Uri};
use http_body_util::{BodyExt, Full};
use serde_json::{Map, Value, json};

use super::message::Message;
use crate::extract::encoded_segment;
use crate::reply::Response;
use crate::request::{Incoming, Request};

/// The headers of the message that say nothing of the request of its tool.
const OWN_HEADERS: [http::HeaderName; 6] =
    [ACCEPT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, IF_MATCH, IF_NONE_MATCH, TRANSFER_ENCODING];

/// A route that an agent can call.
#[derive(Debug)]
pub(super) struct Tool {
    pub(super) name: String,
    /// The tool as `tools/list` shows it.
    pub(super) definition: Value,
    method: Method,
    path: String,
    /// The names of the parameters of the query string.
    query: Vec<String>,
}

/// The request of a tool, ready for its route.
#[derive(Debug)]
pub(crate) struct Call {
    /// The id of the message, which its answer repeats.
    pub(crate) id: Option<Value>,
    /// The path of the route, as it was declared: no argument may lead to another one.
    pub(crate) route: String,
    pub(crate) request: Request,
}

/// An operation of an `OpenAPI` document.
#[derive(Debug, Clone, Copy)]
struct Operation<'document> {
    path: &'document str,
    method: &'document str,
    members: &'document Value,
}

/// The tools of an `OpenAPI` document: its operations with a summary, which a route has once it is a tool.
pub(super) fn marked(openapi: &Value) -> Vec<Tool> {
    let paths = openapi.get("paths").and_then(Value::as_object).into_iter().flatten();

    paths.flat_map(operations).filter_map(|operation| operation.tool(openapi)).collect()
}

fn operations<'document>(
    (path, methods): (&'document String, &'document Value),
) -> impl Iterator<Item = Operation<'document>> {
    let methods = methods.as_object().into_iter().flatten();

    methods.map(move |(method, members)| Operation { path, method, members })
}

impl Operation<'_> {
    fn tool(self, openapi: &Value) -> Option<Tool> {
        let summary = self.members.get("summary")?;
        let name = self.members.get("operationId")?.as_str()?.to_owned();
        let method = self.method.to_ascii_uppercase().parse().ok()?;
        let hints = json!({ "readOnlyHint": method == Method::GET, "destructiveHint": method == Method::DELETE });
        let schema = arguments(openapi, self.members);
        let definition = json!({ "name": name, "description": summary, "inputSchema": schema, "annotations": hints });

        Some(Tool { name, definition, method, path: self.path.to_owned(), query: names(self.members, "query") })
    }
}

impl Tool {
    /// The request that the arguments write; `None` when a parameter of the path has no value.
    pub(super) fn call(&self, message: &Message, request: &Request) -> Option<Call> {
        let mut arguments = message.arguments();
        let target = self.target(&mut arguments)?;
        let mut inner = http::Request::new(content(arguments));
        *inner.uri_mut() = target;
        *inner.method_mut() = self.method.clone();
        *inner.headers_mut() = forwarded(request);

        Some(Call { id: message.id.clone(), route: self.path.clone(), request: Request::new(inner, request.client()) })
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
fn content(arguments: Map<String, Value>) -> Incoming {
    let body = if arguments.is_empty() { Bytes::new() } else { Value::from(arguments).to_string().into() };

    Full::new(body).map_err(Into::into).boxed_unsync()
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
fn forwarded(request: &Request) -> HeaderMap {
    let mut headers = request.headers().clone();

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

    json!({ "type": "object", "properties": properties, "required": required })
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
pub(super) fn outcome(response: &Response) -> Value {
    let content = json!([{ "type": "text", "text": shown(response) }]);
    let failed = Value::from(response.status().as_u16() >= 400);
    let structured = serde_json::from_slice(response.body()).ok().map(|body| ("structuredContent", body));
    let members = [("content", content), ("isError", failed)].into_iter().chain(structured);

    members.map(|(name, value)| (name.to_owned(), value)).collect::<Map<_, _>>().into()
}

/// The body as text, or the status when there is none.
fn shown(response: &Response) -> String {
    if response.body().is_empty() {
        return response.status().to_string();
    }

    String::from_utf8_lossy(response.body()).into_owned()
}
