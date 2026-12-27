mod tag;

use std::convert::Infallible;
use std::fmt::Display;
use std::future::ready;
use std::io;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::body::{Body, HttpBody, to_bytes};
use axum::extract::{FromRequestParts, Request};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use http::header::{CONTENT_LENGTH, CONTENT_TYPE, ETAG, HeaderMap, HeaderName, IF_MATCH, IF_NONE_MATCH, LOCATION};
use http::request::Parts;
use http::{Method, StatusCode};
use serde::Serialize;
use serde_json::json;

use crate::domain::StoreError;
use crate::openapi::{Describe, Operation};
use crate::problem::Problem;
use crate::reply::{Result, enveloped};
use crate::storage::Check;
pub(crate) use tag::version_tag;
use tag::{Comparison, entity_tag, listed, named, representations, version_of};

/// What an `ETag` is for, in the `OpenAPI` document.
pub(crate) const TAG_ROLE: &str = "The version, for If-Match and If-None-Match.";

/// Why a request is refused when its `If-Match` names another version.
const OUTDATED: &str = "If-Match does not name the current version: read the resource again.";

/// The `If-Match` and `If-None-Match` of a write, so that a client never overwrites a change it has not seen.
///
/// A write whose handler does not take it answers `412` to an `If-Match`, before it runs: the client would believe that
/// it was checked. [`Route::require_precondition`](crate::Route::require_precondition) refuses a request without one.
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
#[must_use = "a precondition that is never compared answers a 500 in place of a success"]
pub struct Precondition {
    if_match: Option<String>,
    if_none_match: Option<String>,
    compared: Compared,
}

/// Whether a handler has compared the `If-Match` of its request.
#[derive(Debug, Clone, Default)]
struct Compared(Arc<AtomicBool>);

impl Precondition {
    /// Compares the request with `current`, the resource exactly as its `GET` shows it.
    ///
    /// # Errors
    ///
    /// A `412` when `If-Match` names another version, or `If-None-Match` this one.
    pub fn check<T: Serialize>(&self, current: &T) -> Result<()> {
        let shown = enveloped(current).map_err(Problem::internal)?;

        Ok(self.compare(entity_tag(&shown))?)
    }

    /// The same check of the stored row, seen as its `GET` shows it, for [`Table::delete`](crate::Table::delete) or
    /// the rule of a [`Table::change`](crate::Table::change): no other change comes between the check and the write.
    ///
    /// ```
    /// # use orbel::{Check, StoreError, Precondition};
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
            let shown = enveloped(&view(stored.clone())).map_err(io::Error::from)?;

            self.compare(entity_tag(&shown))
        })
    }

    /// The check of a model that has a version of its own, such as an aggregate, whose answers are
    /// [`Versioned`](crate::Versioned): a use case passes it the version that it read, before it changes the model.
    ///
    /// ```
    /// # use orbel::{Check, StoreError, Precondition};
    /// fn unchanged(precondition: Precondition) -> Check<i64> {
    ///     precondition.version()
    /// }
    /// ```
    ///
    /// The write that follows still has to refuse a version that changed in the meantime, as an `UPDATE ... WHERE
    /// version = ?` does.
    #[must_use]
    pub fn version<V: Display>(self) -> Check<V> {
        Check::new(move |version: &V| self.compare(format!("\"{version}\"")))
    }

    /// The version that `If-Match` names, for a use case that compares it itself and refuses with an error of its own
    /// domain: none without `If-Match`, and for `*`, which any version matches.
    ///
    /// ```
    /// # use orbel::{Precondition, Result};
    /// fn expected(precondition: &Precondition) -> Result<Option<i64>> {
    ///     precondition.expected()
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// A `412` for a tag that no version has, and a `400` for several ones.
    pub fn expected<V: FromStr + Display>(&self) -> Result<Option<V>> {
        self.compared.0.store(true, Ordering::Relaxed);
        let listed = self.if_match.as_deref().map(listed).unwrap_or_default();

        match listed.as_slice() {
            [] | ["*"] => Ok(None),
            [tag] => version_of(tag).map(Some).ok_or_else(|| StoreError::Outdated(OUTDATED).into()),
            _ => {
                let detail = "Send one ETag in If-Match: this route compares one version.";
                Err(Problem::new(StatusCode::BAD_REQUEST, detail))
            }
        }
    }

    /// Refuses the request when the resource is not the one it names.
    fn compare(&self, tag: String) -> std::result::Result<(), StoreError> {
        self.compared.0.store(true, Ordering::Relaxed);
        let tags = representations(tag);

        if self.if_match.as_deref().is_some_and(|header| named(header, &tags, Comparison::Strong).is_none()) {
            return Err(StoreError::Outdated(OUTDATED));
        }

        let is_known = |header: &str| named(header, &tags, Comparison::Weak).is_some();

        if self.if_none_match.as_deref().is_some_and(is_known) {
            return Err(StoreError::Outdated("If-None-Match names the current version: the resource was not changed."));
        }

        Ok(())
    }
}

impl<S: Sync> FromRequestParts<S> for Precondition {
    type Rejection = Infallible;

    fn from_request_parts(parts: &mut Parts, _: &S) -> impl Future<Output = std::result::Result<Self, Infallible>> {
        let headers = &parts.headers;
        let compared = parts.extensions.get().cloned().unwrap_or_default();

        ready(Ok(Self { if_match: list(headers, &IF_MATCH), if_none_match: list(headers, &IF_NONE_MATCH), compared }))
    }
}

impl Describe for Precondition {
    const CHECKS_VERSION: bool = true;

    fn describe(operation: &mut Operation<'_>) {
        for name in ["If-Match", "If-None-Match"] {
            operation.parameter(json!({ "name": name, "in": "header", "schema": { "type": "string" } }));
        }

        operation.refusal(StatusCode::PRECONDITION_FAILED);
    }
}

/// Refuses the success of a write whose handler never compared the `If-Match` that came: its client would believe that
/// nobody changed the resource.
pub(crate) async fn compared(mut request: Request, next: Next) -> Result<Response> {
    let compared = Compared::default();
    let is_sent = request.headers().contains_key(IF_MATCH);
    request.extensions_mut().insert(compared.clone());
    let response = next.run(request).await;

    if is_sent && response.status().is_success() && !compared.0.load(Ordering::Relaxed) {
        return Err(Problem::internal("the route takes a `Precondition`, but its handler never compared If-Match"));
    }

    Ok(response)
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

/// Adds to a write the `ETag` of the resource that it answers, for the next one: that of a change, and that of a
/// creation whose `Location` is under the path of the request.
pub(crate) async fn tagged_write(request: Request, next: Next) -> Result<Response> {
    let (path, is_change) = (request.uri().path().to_owned(), is_change(request.method()));
    let response = next.run(request).await;

    if shows_resource(&response, &path, is_change) { tagged(response, false).await } else { Ok(response) }
}

/// Tells whether the method writes the resource that a `GET` of the same path shows.
pub(crate) fn is_change(method: &Method) -> bool {
    [Method::PUT, Method::PATCH].contains(method)
}

fn shows_resource(response: &Response, path: &str, is_change: bool) -> bool {
    let location = response.headers().get(LOCATION).and_then(|location| location.to_str().ok()?.rsplit_once('/'));

    match response.status() {
        StatusCode::OK => is_change,
        StatusCode::CREATED => location.is_some_and(|(folder, _)| folder == path),
        _ => false,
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

/// Every line of a header that holds a list, as one list. A byte that is no text stays in it, and matches no tag.
fn list(headers: &HeaderMap, name: &HeaderName) -> Option<String> {
    let lines: Vec<_> = headers.get_all(name).iter().map(|line| String::from_utf8_lossy(line.as_bytes())).collect();

    (!lines.is_empty()).then(|| lines.join(","))
}
