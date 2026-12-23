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
use crate::openapi::{input, query_names};
use crate::reply::text;
use crate::router::{Route, RouteError, Segment, Template};

/// The headers of the message that say nothing of the request of its tool.
const OWN_HEADERS: [http::HeaderName; 7] =
    [ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, IF_MATCH, IF_NONE_MATCH, TRANSFER_ENCODING];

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

impl Tool {
    fn new(openapi: &Value, route: &Route) -> Self {
        let (name, method, path) = (route.name(), route.method().clone(), route.path().clone());
        let hints = json!({ "readOnlyHint": method == Method::GET, "destructiveHint": method != Method::GET });
        let summary = route.summary_text().map_or_else(|| route.to_string(), str::to_owned);
        let definition = json!({
            "name": name, "title": summary, "description": summary,
            "inputSchema": input(openapi, route), "annotations": hints
        });

        Self { name, definition, method, path, query: query_names(openapi, route), private: route.is_private() }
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

/// The answer of a route as the result of its tool. An error is a result too, so that the agent can correct itself.
pub(super) fn outcome(status: StatusCode, body: &Bytes) -> Value {
    let text = if body.is_empty() { status.to_string() } else { String::from_utf8_lossy(body).into_owned() };
    let content = json!([{ "type": "text", "text": text }]);
    let failed = Value::from(status.as_u16() >= 400);
    let structured = serde_json::from_slice(body).ok().map(|body| ("structuredContent", body));
    let members = [("content", content), ("isError", failed)].into_iter().chain(structured);

    members.map(|(name, value)| (name.to_owned(), value)).collect::<Map<_, _>>().into()
}
