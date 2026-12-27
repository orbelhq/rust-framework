mod form;
mod json;
mod query;

use std::time::Duration;

use axum::RequestExt;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Request};
use http::header::{ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_TYPE, HeaderName, HeaderValue};
use http::request::Parts;
use http::{HeaderMap, Method, StatusCode};
use mime::Mime;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use tokio::time::timeout;

use crate::config::Timeouts;
use crate::openapi::{Describe, Operation};
use crate::problem::Problem;
use crate::reply::Result;

pub use form::Form;
pub(crate) use form::read_form;
pub use json::Json;
pub(crate) use json::read_bytes;
#[cfg(feature = "mcp")]
pub(crate) use json::{parsed, read_content};
pub use query::Query;

/// The largest body read, 128 KiB.
const MAX_BODY_BYTES: usize = 128 << 10;
/// The largest form read, 10 MB with its files.
const MAX_FORM_BYTES: usize = 10 << 20;
/// The names of UTF-8, and of US-ASCII, which is UTF-8 too.
const UTF_8: [&str; 3] = ["utf-8", "utf8", "us-ascii"];
/// What a `PATCH` takes (RFC 5789 §3.1).
pub(crate) const ACCEPT_PATCH: HeaderName = HeaderName::from_static("accept-patch");
/// The media type of a form with files.
const FORM: &str = "multipart/form-data";

/// The characters that a segment of a path cannot hold as they are.
const RESERVED: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'/')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

/// The parameters of the path, as [`axum::extract::Path`] reads them: `Path<i64>` for one, `Path<(i64, i64)>` for two
/// in their order, or a struct that has a field for each name.
///
/// The API checks at start that `T` takes the parameters of the path, of their types. A value that `T` cannot read
/// answers `404`, as no such resource exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Path<T>(pub T);

impl<T: DeserializeOwned + Send, S: Send + Sync> FromRequestParts<S> for Path<T> {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        let read = axum::extract::Path::from_request_parts(parts, state).await;

        read.map(|axum::extract::Path(value)| Self(value)).map_err(|_| no_route(parts.uri.path()))
    }
}

impl<T: JsonSchema> Describe for Path<T> {
    fn describe(operation: &mut Operation<'_>) {
        operation.path_parameters::<T>();
        operation.refusal(StatusCode::NOT_FOUND);
    }
}

/// The 404 of a path that no route matches.
pub(crate) fn no_route(path: &str) -> Problem {
    Problem::new(StatusCode::NOT_FOUND, format!("No route matches \"{path}\"."))
}

/// The text as one segment of a path.
pub(crate) fn encoded_segment(text: &str) -> String {
    utf8_percent_encode(text, RESERVED).to_string()
}

/// Gives the request the limit of its body, that of a form or of any other one. A route may set another.
pub(crate) async fn limited(mut request: Request) -> Request {
    DefaultBodyLimit::max(if is_form(request.headers()) { MAX_FORM_BYTES } else { MAX_BODY_BYTES }).apply(&mut request);

    request
}

/// Ends the body at the limit of the route, for a handler that reads it from the [`Request`]: the extractors alone
/// know the limit until then.
pub(crate) async fn bounded(request: Request) -> Request {
    let mut request = request.with_limited_body();
    // A second limit around this one would hide from the extractors that the body is too large.
    DefaultBodyLimit::disable().apply(&mut request);

    request
}

/// Tells whether the client declares a form with files.
pub(crate) fn is_form(headers: &HeaderMap) -> bool {
    media_type(headers).is_some_and(|media| media == FORM)
}

/// The media type that the client declares, without its parameters: `application/json; charset=utf-8` is
/// `application/json`.
fn media_type(headers: &HeaderMap) -> Option<String> {
    let declared = headers.get(CONTENT_TYPE)?.to_str().unwrap_or_default();

    declared.split(';').next().map(|media| media.trim().to_ascii_lowercase())
}

/// How long the client may take to send the body of this request.
fn time_to_read(request: &Request) -> Duration {
    let timeouts: Timeouts = request.extensions().get().copied().unwrap_or_default();

    timeouts.read
}

/// The body, or the `408` of a client that takes too long to send it.
async fn in_time<T>(limit: Duration, body: impl Future<Output = Result<T>>) -> Result<T> {
    let late = |_| Problem::new(StatusCode::REQUEST_TIMEOUT, "The request body took too long to arrive.");

    timeout(limit, body).await.map_err(late)?
}

/// Refuses a body that the API cannot read as it is sent: compressed, or in another charset than UTF-8, which would be
/// read wrong, or refused with a reason that hides the real one.
fn readable(headers: &HeaderMap) -> Result<()> {
    uncompressed(headers)?;

    let media: Option<Mime> = headers.get(CONTENT_TYPE).and_then(|media| media.to_str().ok()?.parse().ok());
    let charset = media.as_ref().and_then(|media| media.get_param(mime::CHARSET));

    if charset.is_none_or(|charset| UTF_8.iter().any(|name| charset == *name)) {
        return Ok(());
    }

    Err(Problem::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Send the body in UTF-8."))
}

/// Refuses a compressed body: a small one could hold a huge one (RFC 9110 §8.4).
fn uncompressed(headers: &HeaderMap) -> Result<()> {
    let coding = headers.get(CONTENT_ENCODING).map(HeaderValue::as_bytes).unwrap_or_default();

    if coding.is_empty() || coding.eq_ignore_ascii_case(b"identity") {
        return Ok(());
    }

    let refusal = Problem::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Send the body without a Content-Encoding.");
    Err(refusal.with_header(ACCEPT_ENCODING, HeaderValue::from_static("identity")))
}

/// The refusal of a body of another type than the one that the route reads. That of a `PATCH` names it in a header too
/// (RFC 5789 §2.2).
fn refused_media(method: &Method, taken: &'static str) -> Problem {
    let refusal = Problem::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, format!("Send the body as {taken}."));

    if method == Method::PATCH { refusal.with_header(ACCEPT_PATCH, HeaderValue::from_static(taken)) } else { refusal }
}

fn too_large() -> Problem {
    Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "The request body is too large.")
}
