use std::time::Duration;

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{FromRequest, Request};
use http::StatusCode;
use http::header::CONTENT_TYPE;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use tokio::time::timeout;

use crate::input::Contracts;
use crate::openapi::{Describe, Operation};
use crate::problem::Problem;
use crate::reply::Result;

/// How long a client may take to send its body.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// The validated JSON body, of a type that derives `serde::Deserialize` and
/// `schemars::JsonSchema`: the last argument of a handler, as Axum asks of what reads the body.
///
/// An unreadable body answers `400`, one that is not JSON `415`, one over 1 MB `413`, one that takes more than 30
/// seconds `408`, and a wrong field `422` with every error. A request without a body is an empty object. The layer
/// [`DefaultBodyLimit`](axum::extract::DefaultBodyLimit) of Axum gives a route another limit than 1 MB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Json<T>(pub T);

impl<T: DeserializeOwned + JsonSchema + 'static, S: Send + Sync> FromRequest<S> for Json<T> {
    type Rejection = Problem;

    async fn from_request(request: Request, _: &S) -> Result<Self> {
        let contract = Contracts::find::<T>(request.extensions())?;

        contract.read(read_object(request).await?).map(Self)
    }
}

impl<T: JsonSchema + 'static> Describe for Json<T> {
    fn describe(operation: &mut Operation<'_>) {
        operation.body::<T>();
        operation.refusal(StatusCode::UNPROCESSABLE_ENTITY);
    }
}

/// The object of the JSON body, empty without a body.
pub(crate) async fn read_object(request: Request) -> Result<Map<String, Value>> {
    let declared = request.headers().get(CONTENT_TYPE).map(|media| essence(media.to_str().unwrap_or_default()));

    // A declared type that is not JSON is refused even without a body: a form of another site always declares one.
    if declared.as_deref().is_some_and(|media| !is_json(media)) {
        return Err(unsupported_media());
    }

    object(&read(request).await?, declared.is_some())
}

async fn read(request: Request) -> Result<Bytes> {
    let late = |_| Problem::new(StatusCode::REQUEST_TIMEOUT, "The request body took too long to arrive.");

    timeout(READ_TIMEOUT, Bytes::from_request(request, &())).await.map_err(late)?.map_err(unreadable)
}

fn unreadable(rejection: BytesRejection) -> Problem {
    if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
        return Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "The request body is too large.");
    }

    Problem::new(StatusCode::BAD_REQUEST, "The request body could not be read.").with_cause(rejection)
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
