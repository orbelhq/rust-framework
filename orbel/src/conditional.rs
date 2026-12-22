use std::convert::Infallible;

use axum::body::{Body, HttpBody, to_bytes};
use axum::extract::{FromRequestParts, Request};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use http::header::{CONTENT_TYPE, ETAG, HeaderMap, HeaderName, IF_MATCH, IF_NONE_MATCH};
use http::request::Parts;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::gzip::gzip_tag;
use crate::openapi::{Describe, Operation};
use crate::problem::Problem;
use crate::reply::{Result, enveloped};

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
        let tags = representations(entity_tag(&enveloped(current)?));

        if self.if_match.as_deref().is_some_and(|header| named(header, &tags, Comparison::Strong).is_none()) {
            return Err(failed("If-Match does not name the current version: read the resource again."));
        }

        if self.if_none_match.as_deref().is_some_and(|header| named(header, &tags, Comparison::Weak).is_some()) {
            return Err(failed("If-None-Match names the current version: the resource was not changed."));
        }

        Ok(())
    }
}

impl<S: Sync> FromRequestParts<S> for Precondition {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> std::result::Result<Self, Infallible> {
        let headers = &parts.headers;

        Ok(Self { if_match: list(headers, &IF_MATCH), if_none_match: list(headers, &IF_NONE_MATCH) })
    }
}

impl Describe for Precondition {
    fn describe(operation: &mut Operation<'_>) {
        for name in ["If-Match", "If-None-Match"] {
            operation.parameter(json!({ "name": name, "in": "header", "schema": { "type": "string" } }));
        }

        operation.refusal(StatusCode::PRECONDITION_FAILED);
    }
}

/// Adds its `ETag` to the `200` of a read, or answers `304` without a body when the client has this version. A body
/// that is not whole in memory, such as a stream, has none.
pub(crate) async fn answer(request: Request, next: Next) -> Result<Response> {
    let known = list(request.headers(), &IF_NONE_MATCH);
    let response = next.run(request).await;
    let whole = response.body().size_hint().exact().and_then(|length| usize::try_from(length).ok());

    match whole.filter(|_| response.status() == StatusCode::OK) {
        Some(length) => tagged(response, length, known.as_deref()).await,
        None => Ok(response),
    }
}

async fn tagged(response: Response, length: usize, known: Option<&str>) -> Result<Response> {
    let (mut head, body) = response.into_parts();
    let content = to_bytes(body, length).await.map_err(Problem::internal)?;
    let tags = representations(entity_tag(&content));

    if let Some(tag) = known.and_then(|header| named(header, &tags, Comparison::Weak)) {
        head.headers.remove(CONTENT_TYPE);
        return Ok((StatusCode::NOT_MODIFIED, [(ETAG, tag)], head.headers).into_response());
    }

    let [tag, _] = tags;
    Ok(([(ETAG, tag)], Response::from_parts(head, Body::from(content))).into_response())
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

/// The tag of a body, and that of its gzip: the same state in two representations, so a client may name either.
fn representations(tag: String) -> [String; 2] {
    let zipped = gzip_tag(&tag);

    [tag, zipped]
}

/// The first of the tags that a header names. `*` names any.
fn named<'tag>(header: &str, tags: &'tag [String], comparison: Comparison) -> Option<&'tag String> {
    let listed: Vec<&str> = header.split(',').map(|listed| comparison.opaque(listed.trim())).collect();

    tags.iter().find(|tag| listed.contains(&"*") || listed.contains(&tag.as_str()))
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
