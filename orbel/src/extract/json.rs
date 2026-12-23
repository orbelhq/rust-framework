use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{FromRequest, Request};
use futures_util::TryFutureExt;
use http::{Method, StatusCode};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::{in_time, media_type, readable, refused_media, time_to_read, too_large};
use crate::input::Contracts;
use crate::openapi::{Describe, Operation};
use crate::problem::Problem;
use crate::reply::Result;

/// The media types of a list of changes, not of an object: RFC 6902, and RFC 7396 where a `null` removes a field.
const PATCHES: [&str; 2] = ["application/json-patch+json", "application/merge-patch+json"];
/// The most arrays and objects inside each other that a body may hold.
const MAX_DEPTH: usize = 32;

/// The validated JSON body, of a type that derives `serde::Deserialize` and
/// `schemars::JsonSchema`: the last argument of a handler, as Axum asks of what reads the body.
///
/// An unreadable body, or one that nests more than 32 arrays or objects, answers `400`, one that is not JSON, or is
/// compressed, `415`, one over 128 KiB `413`, one that takes longer than `READ_TIMEOUT` `408`, and a wrong field
/// `422` with every error, up to 100. A text with a NUL character is wrong too. A request without a body is an empty
/// object. The layer [`Route::max_body`](crate::Route::max_body) gives a route another limit than 128 KiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Json<T>(pub T);

impl<T: DeserializeOwned + JsonSchema + 'static, S: Send + Sync> FromRequest<S> for Json<T> {
    type Rejection = Problem;

    async fn from_request(request: Request, _: &S) -> Result<Self> {
        let contract = Contracts::find::<T>(request.extensions())?;

        contract.read(object(&read_content(request).await?)?).map(Self)
    }
}

impl<T: JsonSchema + 'static> Describe for Json<T> {
    fn describe(operation: &mut Operation<'_>) {
        operation.body::<T>();
        operation.refusal(StatusCode::BAD_REQUEST);
        operation.refusal(StatusCode::UNPROCESSABLE_ENTITY);
    }
}

/// The JSON body, not parsed yet, empty without a body.
pub(crate) async fn read_content(request: Request) -> Result<Bytes> {
    readable(request.headers())?;
    let (declared, method) = (media_type(request.headers()), request.method().clone());

    // A declared type that is not JSON is refused even without a body: a form of another site always declares one.
    if declared.as_deref().is_some_and(|media| !is_json(media)) {
        return Err(unsupported_media(&method));
    }

    let content = read_bytes(request).await?;

    if declared.is_none() && !content.trim_ascii().is_empty() {
        return Err(unsupported_media(&method));
    }

    Ok(content)
}

/// The bytes of the body.
pub(crate) async fn read_bytes(request: Request) -> Result<Bytes> {
    in_time(time_to_read(&request), Bytes::from_request(request, &()).map_err(unreadable)).await
}

fn unreadable(rejection: BytesRejection) -> Problem {
    if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
        return too_large();
    }

    Problem::new(StatusCode::BAD_REQUEST, "The request body could not be read.").with_cause(rejection)
}

/// The object of a JSON body, empty without a body.
fn object(content: &[u8]) -> Result<Map<String, Value>> {
    if content.trim_ascii().is_empty() {
        return Ok(Map::new());
    }

    match parsed(content)? {
        Value::Object(members) => Ok(members),
        _ => Err(refusal("The request body must be a JSON object.")),
    }
}

/// The value of a JSON body.
pub(crate) fn parsed(content: &[u8]) -> Result<Value> {
    let value = serde_json::from_slice(content).map_err(|_| refusal("The request body is not valid JSON."))?;

    if depth(&value) > MAX_DEPTH {
        return Err(refusal("The request body is nested too deeply."));
    }

    Ok(value)
}

fn refusal(detail: &str) -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, detail)
}

/// The most arrays and objects inside each other in the value. The parser stops at 128, which bounds the recursion.
fn depth(value: &Value) -> usize {
    match value {
        Value::Array(entries) => 1 + deepest(entries.iter()),
        Value::Object(members) => 1 + deepest(members.values()),
        _ => 0,
    }
}

fn deepest<'value>(inside: impl Iterator<Item = &'value Value>) -> usize {
    inside.map(depth).max().unwrap_or_default()
}

/// `application/json`, or a type with the `+json` suffix of RFC 6839, but a list of changes.
fn is_json(media: &str) -> bool {
    !PATCHES.contains(&media) && is_named_json(media)
}

fn is_named_json(media: &str) -> bool {
    media == "application/json" || (media.starts_with("application/") && media.ends_with("+json"))
}

fn unsupported_media(method: &Method) -> Problem {
    refused_media(method, "application/json")
}
