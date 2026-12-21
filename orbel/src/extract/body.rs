use std::time::Duration;

use bytes::Bytes;
use http::StatusCode;
use http::header::CONTENT_TYPE;
use http_body_util::{BodyExt, Collected, LengthLimitError, Limited};
use serde_json::{Map, Value};
use tokio::time::timeout;

use super::FromRequest;
use crate::handler::BoxFuture;
use crate::input::{Fields, Input, Shape};
use crate::openapi::Operation;
use crate::problem::Problem;
use crate::reply::Result;
use crate::request::{BoxError, Incoming, Request};

/// The largest body read, 1 MB.
const MAX_BYTES: usize = 1 << 20;
/// How long a client may take to send its body.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// The validated JSON body.
///
/// An unreadable body answers `400`, one that is not JSON `415`, one over 1 MB `413`, one
/// that takes more than 30 seconds `408`, and a wrong field `422` with every error. A request without a body is an
/// empty object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Body<T>(pub T);

impl<T: Input + Send> FromRequest for Body<T> {
    async fn from_request(request: &mut Request) -> Result<Self> {
        Fields::from_json(read_object(request).await?).read().map(Self)
    }

    fn describe(operation: &mut Operation<'_>) {
        operation.body(&Shape::of::<T>().into_body());
        operation.refusal(StatusCode::UNPROCESSABLE_ENTITY);
    }
}

/// The object of the JSON body, empty without a body.
pub(crate) async fn read_object(request: &mut Request) -> Result<Map<String, Value>> {
    let media = request.header(CONTENT_TYPE.as_str()).map(essence);

    // A declared type that is not JSON is refused even without a body: a form of another site always declares one.
    if media.as_deref().is_some_and(|media| !is_json(media)) {
        return Err(unsupported_media());
    }

    let content = read(request.take_body()).await?;

    object(&content, media.is_some())
}

async fn read(body: Incoming) -> Result<Bytes> {
    let late = |_| Problem::new(StatusCode::REQUEST_TIMEOUT, "The request body took too long to arrive.");

    timeout(READ_TIMEOUT, limited(body)).await.map_err(late)?.map(Collected::to_bytes).map_err(unreadable)
}

/// The body, or an error beyond the most bytes read.
fn limited(body: Incoming) -> BoxFuture<'static, std::result::Result<Collected<Bytes>, BoxError>> {
    Box::pin(Limited::new(body, MAX_BYTES).collect())
}

fn unreadable(error: BoxError) -> Problem {
    if error.is::<LengthLimitError>() {
        return Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "The request body is larger than 1 MB.");
    }

    Problem::new(StatusCode::BAD_REQUEST, "The request body could not be read.").with_cause(error)
}

/// The object of a JSON body, empty without a body. `declared` tells whether the client said that it is JSON.
fn object(content: &[u8], declared: bool) -> Result<Map<String, Value>> {
    if content.trim_ascii().is_empty() {
        return Ok(Map::new());
    }

    if !declared {
        return Err(unsupported_media());
    }

    parsed(content)
}

fn parsed(content: &[u8]) -> Result<Map<String, Value>> {
    let refusal = |detail| Problem::new(StatusCode::BAD_REQUEST, detail);
    let value = serde_json::from_slice(content).map_err(|_| refusal("The request body is not valid JSON."))?;

    match value {
        Value::Object(members) => Ok(members),
        _ => Err(refusal("The request body must be a JSON object.")),
    }
}

/// The media type without its parameters: `application/json; charset=utf-8` is `application/json`.
fn essence(content_type: &str) -> String {
    content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase()
}

/// `application/json`, or a type with the `+json` suffix of RFC 6839.
fn is_json(media: &str) -> bool {
    media == "application/json" || (media.starts_with("application/") && media.ends_with("+json"))
}

fn unsupported_media() -> Problem {
    Problem::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Send the body as application/json.")
}
