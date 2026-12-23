use std::convert::Infallible;
use std::io;

use axum::body::{Body, HttpBody, to_bytes};
use axum::extract::{FromRequestParts, Request};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use http::header::{CONTENT_LENGTH, CONTENT_TYPE, ETAG, HeaderMap, HeaderName, IF_MATCH, IF_NONE_MATCH};
use http::request::Parts;
use http::{Method, StatusCode};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::domain::DomainError;
use crate::gzip::gzip_tag;
use crate::openapi::{Describe, Operation};
use crate::problem::Problem;
use crate::reply::{Result, enveloped};
use crate::storage::Check;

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
        let refusal = self.refusal(current).map_err(Problem::internal)?;

        refusal.map_or(Ok(()), |reason| Err(Problem::new(StatusCode::PRECONDITION_FAILED, reason)))
    }

    /// The same check of the stored row, seen as its `GET` shows it, for [`Table::delete`](crate::Table::delete) or
    /// the rule of a [`Table::change`](crate::Table::change): no other change comes between the check and the write.
    ///
    /// ```
    /// # use orbel::{Check, DomainError, Precondition};
    /// # #[derive(Clone)] struct User { name: String }
    /// # #[derive(serde::Serialize)] struct UserResponse { name: String }
    /// # impl From<User> for UserResponse { fn from(user: User) -> Self { Self { name: user.name } } }
    /// fn unchanged(precondition: Precondition) -> Check<User> {
    ///     precondition.on(UserResponse::from)
    /// }
    /// ```
    #[must_use]
    pub fn on<T: Clone, R: Serialize>(self, view: impl FnOnce(T) -> R + Send + 'static) -> Check<T> {
        Check::new(move |stored: &T| {
            let refusal = self.refusal(&view(stored.clone())).map_err(io::Error::from)?;

            refusal.map_or(Ok(()), |reason| Err(DomainError::Outdated(reason)))
        })
    }

    /// Why the request does not go on, when the resource is not the one it names.
    fn refusal<T: Serialize>(&self, current: &T) -> serde_json::Result<Option<&'static str>> {
        let tags = representations(entity_tag(&enveloped(current)?));

        if self.if_match.as_deref().is_some_and(|header| named(header, &tags, Comparison::Strong).is_none()) {
            return Ok(Some("If-Match does not name the current version: read the resource again."));
        }

        let is_known = |header: &str| named(header, &tags, Comparison::Weak).is_some();
        let refusal = "If-None-Match names the current version: the resource was not changed.";
        Ok(self.if_none_match.as_deref().is_some_and(is_known).then_some(refusal))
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

/// Adds its `ETag` to the `200` of a read, or answers `304` without a body when the client has this version.
///
/// A handler that sets an `ETag` keeps it, such as that of a file that the disk gives. A body that is not whole in
/// memory, such as a stream, has none.
pub(crate) async fn answer(request: Request, next: Next) -> Result<Response> {
    let known = list(request.headers(), &IF_NONE_MATCH);
    let is_head = request.method() == Method::HEAD;
    let response = next.run(request).await;

    if response.status() != StatusCode::OK {
        return Ok(response);
    }

    let response = tagged(response, is_head).await?;

    match known.and_then(|known| known_tag(&response, &known)) {
        Some(tag) => Ok(not_modified(response, &tag)),
        None => Ok(response),
    }
}

/// Gives a response the tag of its body, unless it has one.
async fn tagged(response: Response, is_head: bool) -> Result<Response> {
    if response.headers().contains_key(ETAG) {
        return Ok(response);
    }

    let Some(length) = whole(response.body(), is_head) else {
        return Ok(response);
    };

    let (head, body) = response.into_parts();
    let content = to_bytes(body, length).await.map_err(Problem::internal)?;
    let tag = [(ETAG, entity_tag(&content))];

    Ok((tag, Response::from_parts(head, Body::from(content))).into_response())
}

/// The length of a body that is whole in memory. The empty one of a `HEAD` is not: that of the `GET` may be another.
fn whole(body: &Body, is_head: bool) -> Option<usize> {
    let length = body.size_hint().exact().and_then(|length| usize::try_from(length).ok())?;

    if is_head && length == 0 { None } else { Some(length) }
}

/// The tag of the response, when the header names it.
fn known_tag(response: &Response, known: &str) -> Option<String> {
    let tag = response.headers().get(ETAG)?.to_str().ok()?;
    let tags = representations(tag.to_owned());

    named(known, &tags, Comparison::Weak).cloned()
}

fn not_modified(response: Response, tag: &str) -> Response {
    let mut headers = response.into_parts().0.headers;
    headers.remove(CONTENT_TYPE);
    headers.remove(CONTENT_LENGTH);

    (StatusCode::NOT_MODIFIED, headers, [(ETAG, tag)], ()).into_response()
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

    tags.iter().find(|tag| listed.contains(&"*") || listed.contains(&comparison.opaque(tag)))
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
