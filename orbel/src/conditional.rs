use bytes::Bytes;
use http::header::{CONTENT_TYPE, ETAG, HeaderMap, HeaderName, HeaderValue, IF_MATCH, IF_NONE_MATCH};
use http::{Method, StatusCode};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::extract::FromRequest;
use crate::openapi::Operation;
use crate::problem::Problem;
use crate::reply::{Response, Result, enveloped};
use crate::request::Request;

/// The bytes of a digest that an `ETag` keeps: 128 bits.
const TAG_BYTES: usize = 16;

/// The `If-Match` and `If-None-Match` of a write, so that a client never overwrites a change it has not seen.
///
/// ```
/// use orbel::{NoContent, Precondition, Result};
///
/// async fn delete(stock: u32, precondition: Precondition) -> Result<NoContent> {
///     precondition.check(&stock)?;
///
///     Ok(NoContent)
/// }
/// ```
#[derive(Debug, Clone)]
pub struct Precondition {
    if_match: Option<String>,
    if_none_match: Option<String>,
}

impl Precondition {
    /// Compares the request with `current`, the resource exactly as its `GET` shows it.
    ///
    /// # Errors
    ///
    /// A `412` when `If-Match` names another version, or `If-None-Match` this one.
    pub fn check<T: Serialize>(&self, current: &T) -> Result<()> {
        let tag = entity_tag(&enveloped(current)?);

        if self.if_match.as_deref().is_some_and(|header| !names(header, &tag, Comparison::Strong)) {
            return Err(failed("If-Match does not name the current version: read the resource again."));
        }

        if self.if_none_match.as_deref().is_some_and(|header| names(header, &tag, Comparison::Weak)) {
            return Err(failed("If-None-Match names the current version: the resource was not changed."));
        }

        Ok(())
    }
}

impl FromRequest for Precondition {
    async fn from_request(request: &mut Request) -> Result<Self> {
        let headers = request.headers();

        Ok(Self { if_match: list(headers, &IF_MATCH), if_none_match: list(headers, &IF_NONE_MATCH) })
    }

    fn describe(operation: &mut Operation<'_>) {
        for name in ["If-Match", "If-None-Match"] {
            operation.parameter(json!({ "name": name, "in": "header", "schema": { "type": "string" } }));
        }

        operation.refusal(StatusCode::PRECONDITION_FAILED);
    }
}

/// The part of a `GET` or a `HEAD` that says which version the client already has.
#[derive(Debug)]
pub(crate) struct Validator {
    if_none_match: Option<String>,
}

impl Validator {
    /// `None` for a request that is no read.
    pub(crate) fn of(request: &Request) -> Option<Self> {
        let read = [Method::GET, Method::HEAD].contains(request.method());

        read.then(|| Self { if_none_match: list(request.headers(), &IF_NONE_MATCH) })
    }

    /// Adds its `ETag` to a `200`, or answers `304` without a body when the client has this version.
    pub(crate) fn answer(self, mut response: Response) -> Response {
        if response.status() != StatusCode::OK {
            return response;
        }

        let tag = entity_tag(response.body());
        response.headers_mut().extend(HeaderValue::try_from(&tag).ok().map(|value| (ETAG, value)));

        if self.has(&tag) { not_modified(response) } else { response }
    }

    fn has(&self, tag: &str) -> bool {
        self.if_none_match.as_deref().is_some_and(|header| names(header, tag, Comparison::Weak))
    }
}

fn not_modified(mut response: Response) -> Response {
    *response.status_mut() = StatusCode::NOT_MODIFIED;
    *response.body_mut() = Bytes::new();
    response.headers_mut().remove(CONTENT_TYPE);
    response
}

/// How two tags compare (RFC 9110 §8.8.3.2): a strong comparison never matches a weak tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Comparison {
    Strong,
    Weak,
}

impl Comparison {
    /// The tag to compare: a weak comparison ignores that a tag is weak.
    fn opaque(self, listed: &str) -> &str {
        match self {
            Self::Strong => listed,
            Self::Weak => listed.trim_start_matches("W/"),
        }
    }
}

/// Tells whether a list of tags names `tag`, or is `*`.
fn names(header: &str, tag: &str, comparison: Comparison) -> bool {
    header.split(',').map(|listed| comparison.opaque(listed.trim())).any(|listed| ["*", tag].contains(&listed))
}

/// Every line of a header that holds a list, as one list. A byte that is no text stays in it, and matches no tag.
fn list(headers: &HeaderMap, name: &HeaderName) -> Option<String> {
    let lines: Vec<_> = headers.get_all(name).iter().map(|line| String::from_utf8_lossy(line.as_bytes())).collect();

    (!lines.is_empty()).then(|| lines.join(","))
}

/// The strong tag of a body: the first 128 bits of its SHA-256, so that it changes with every change of the JSON.
fn entity_tag(body: &[u8]) -> String {
    let mut tag = String::from("\"");

    for byte in Sha256::digest(body).iter().take(TAG_BYTES) {
        tag.extend(char::from_digit(u32::from(byte >> 4), 16));
        tag.extend(char::from_digit(u32::from(byte & 15), 16));
    }

    tag.push('"');
    tag
}

fn failed(detail: &str) -> Problem {
    Problem::new(StatusCode::PRECONDITION_FAILED, detail)
}
