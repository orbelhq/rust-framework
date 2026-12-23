use axum::Extension;
use axum::extract::{Request, State};
use axum::response::{AppendHeaders, Response};
use http::{HeaderMap, StatusCode};

use super::Operation;

/// What an argument or an answer of a handler adds to the description of its route: nothing by default.
///
/// Implement it for your own extractors and answers, next to the traits of Axum:
///
/// ```
/// use axum::extract::FromRequestParts;
/// use axum::http::request::Parts;
/// use orbel::openapi::{Describe, Operation};
/// use orbel::{Problem, axum};
/// use serde_json::json;
///
/// struct Language(Option<String>);
///
/// impl<S: Sync> FromRequestParts<S> for Language {
///     type Rejection = Problem;
///
///     async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Problem> {
///         let header = parts.headers.get("accept-language").and_then(|value| value.to_str().ok());
///
///         Ok(Self(header.map(str::to_owned)))
///     }
/// }
///
/// impl Describe for Language {
///     fn describe(operation: &mut Operation<'_>) {
///         operation.parameter(json!({ "name": "Accept-Language", "in": "header", "schema": { "type": "string" } }));
///     }
/// }
/// ```
pub trait Describe {
    /// Tells whether it checks the `If-Match` of the request, as [`Precondition`](crate::Precondition) does. A write
    /// whose arguments do not refuses the header.
    const CHECKS_VERSION: bool = false;

    /// Describes the value in the operation of its route.
    fn describe(_: &mut Operation<'_>) {}
}

impl<S> Describe for State<S> {}

impl<T> Describe for Extension<T> {}

impl Describe for HeaderMap {}

impl Describe for Request {}

/// A `200` of any body.
impl Describe for Response {
    fn describe(operation: &mut Operation<'_>) {
        operation.empty_answer(StatusCode::OK);
    }
}

/// An error is in the description of every route.
impl<T: Describe, E> Describe for Result<T, E> {
    fn describe(operation: &mut Operation<'_>) {
        T::describe(operation);
    }
}

/// Two extractors as one argument, `(Path(id), precondition): (Path<i64>, Precondition)`, for a handler that needs more
/// than three; or an answer with more headers.
impl<A: Describe, B: Describe> Describe for (A, B) {
    const CHECKS_VERSION: bool = A::CHECKS_VERSION || B::CHECKS_VERSION;

    fn describe(operation: &mut Operation<'_>) {
        A::describe(operation);
        B::describe(operation);
    }
}

/// The headers of an answer.
impl<K, V, const N: usize> Describe for [(K, V); N] {}

impl<I> Describe for AppendHeaders<I> {}
