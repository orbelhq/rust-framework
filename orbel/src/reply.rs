mod accepted;

use std::fmt::Display;

use axum::Extension;
use axum::extract::Request;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use http::header::{CONTENT_TYPE, ETAG, HeaderValue, LOCATION};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};

use crate::conditional::{TAG_ROLE, version_tag};
use crate::extract::encoded_segment;
use crate::openapi::{Describe, Operation};
use crate::page::{Meta, Page};
use crate::problem::Problem;
pub use accepted::Accepted;

/// The result of a handler or a middleware: any error is answered as problem details.
pub type Result<T> = std::result::Result<T, Problem>;

/// A `200` with the value in `{"data": ...}`.
#[derive(Debug, Clone)]
pub struct Resource<T>(pub T);

/// A `201` with the value in `{"data": ...}`, and its address in the header `Location`.
///
/// ```
/// use orbel::{Created, Resource, Routes, post};
/// use schemars::JsonSchema;
/// use serde::Serialize;
///
/// #[derive(Serialize, JsonSchema)]
/// struct Order {
///     id: i64,
/// }
///
/// // Location: /v1/orders/7
/// async fn create() -> Created<Order> {
///     Created::new(Order { id: 7 })
/// }
///
/// let routes: Routes = Routes::new([post("/orders", create)]);
/// ```
#[derive(Debug, Clone)]
pub struct Created<T> {
    location: Option<String>,
    resource: T,
}

/// The `id` of a resource that has just been created, on its way to [`located`].
#[derive(Debug, Clone)]
struct CreatedId(Value);

/// A `204`, without a body.
#[derive(Debug, Clone, Copy)]
pub struct NoContent;

/// The body of every successful answer that shows one resource.
#[derive(Serialize)]
struct Envelope<'value, T> {
    #[serde(rename = "data")]
    resource: &'value T,
}

impl<T> Created<T> {
    /// The answer for a resource created under the path of its `POST` route, by its `id`: `/v1/orders/7`.
    #[must_use]
    pub const fn new(resource: T) -> Self {
        Self { location: None, resource }
    }

    /// The answer for a resource created at another address, or that has no `id`.
    #[must_use]
    pub fn at(location: impl Into<String>, resource: T) -> Self {
        Self { location: Some(location.into()), resource }
    }
}

/// An answer that shows a resource with a version of its own, such as an aggregate.
///
/// Its `ETag` is this version, `"3"`, and not the hash of its JSON.
/// [`Precondition::version`](crate::Precondition::version) checks it.
///
/// ```
/// use orbel::{Resource, Versioned};
///
/// async fn show() -> Versioned<Resource<&'static str>> {
///     Versioned { version: 3, answer: Resource("Ada") }
/// }
/// ```
#[derive(Debug, Clone)]
pub struct Versioned<A, V = i64> {
    /// The version of the resource: a number, or a text of visible ASCII without a quote that does not end
    /// with `-gzip`.
    pub version: V,
    /// What shows the resource, such as [`Resource`] or [`Created`].
    pub answer: A,
}

impl<A: IntoResponse, V: Display> IntoResponse for Versioned<A, V> {
    fn into_response(self) -> Response {
        let tag = version_tag(&self.version).ok_or_else(|| {
            Problem::internal(format!(
                "the version `{}` is not visible ASCII without a quote, or ends with -gzip",
                self.version
            ))
        });

        tag.map(|tag| ([(ETAG, tag)], self.answer)).into_response()
    }
}

impl<A: Describe, V> Describe for Versioned<A, V> {
    fn describe(operation: &mut Operation<'_>) {
        A::describe(operation);

        for status in [StatusCode::OK, StatusCode::CREATED] {
            operation.header(status, "ETag", TAG_ROLE);
        }
    }
}

impl IntoResponse for NoContent {
    fn into_response(self) -> Response {
        StatusCode::NO_CONTENT.into_response()
    }
}

impl Describe for NoContent {
    fn describe(operation: &mut Operation<'_>) {
        operation.empty_answer(StatusCode::NO_CONTENT);
    }
}

impl<T: Serialize> IntoResponse for Resource<T> {
    fn into_response(self) -> Response {
        json(&Envelope { resource: &self.0 }).into_response()
    }
}

impl<T: JsonSchema> Describe for Resource<T> {
    fn describe(operation: &mut Operation<'_>) {
        let schema = envelope(&operation.schema::<T>());

        operation.answer(StatusCode::OK, &schema);
    }
}

impl<T: Serialize> IntoResponse for Created<T> {
    fn into_response(self) -> Response {
        let created = match self.location {
            Some(location) => created_at(&location, &self.resource),
            None => created(&self.resource),
        };

        created.into_response()
    }
}

/// The answer whose `Location` the resource itself gives.
fn created_at<T: Serialize>(location: &str, resource: &T) -> Result<Response> {
    let location = HeaderValue::try_from(location).map_err(Problem::internal)?;

    Ok((StatusCode::CREATED, [(LOCATION, location)], json(&Envelope { resource })?).into_response())
}

/// The answer that waits for its `Location`, which only the route knows.
fn created<T: Serialize>(resource: &T) -> Result<Response> {
    let shown = serde_json::to_value(resource).map_err(Problem::internal)?;
    let id = shown.get("id").cloned();
    let id = id.ok_or_else(|| Problem::internal("a resource without an `id` needs `Created::at`"))?;

    Ok((StatusCode::CREATED, Extension(CreatedId(id)), json(&Envelope { resource })?).into_response())
}

/// Adds to the answer of a `POST` route the address of the resource that it created, under the path of the request.
pub(crate) async fn located(request: Request, next: Next) -> Result<Response> {
    let path = request.uri().path().to_owned();
    let mut response = next.run(request).await;

    if let Some(CreatedId(id)) = response.extensions_mut().remove() {
        let location = format!("{path}/{}", encoded_segment(&text(&id)));
        response.headers_mut().insert(LOCATION, HeaderValue::try_from(location).map_err(Problem::internal)?);
    }

    Ok(response)
}

/// The value as the segment of a path: a text without its quotes.
pub(crate) fn text(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

impl<T: JsonSchema> Describe for Created<T> {
    fn describe(operation: &mut Operation<'_>) {
        let schema = envelope(&operation.schema::<T>());

        operation.answer(StatusCode::CREATED, &schema);
        operation.header(StatusCode::CREATED, "Location", "The path of what was created.");
    }
}

impl<T: Serialize> IntoResponse for Page<T> {
    fn into_response(self) -> Response {
        json(&self).into_response()
    }
}

impl<T: JsonSchema> Describe for Page<T> {
    fn describe(operation: &mut Operation<'_>) {
        let (records, meta) = (operation.schema::<Vec<T>>(), operation.schema::<Meta>());
        let properties = json!({ "data": records, "meta": meta });

        operation.answer(
            StatusCode::OK,
            &json!({ "type": "object", "properties": properties, "required": ["data", "meta"] }),
        );
    }
}

/// The schema of `{"data": ...}`.
fn envelope(resource: &Value) -> Value {
    json!({ "type": "object", "properties": { "data": resource }, "required": ["data"] })
}

/// The JSON of a resource in its envelope, as a `GET` answers it.
pub(crate) fn enveloped<T: Serialize>(resource: &T) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec(&Envelope { resource })
}

/// A value as JSON. Unlike that of Axum, a value that cannot be written is a [`Problem`].
pub(crate) fn json<T: Serialize>(body: &T) -> Result<impl IntoResponse + use<T>> {
    let encoded = serde_json::to_vec(body).map_err(Problem::internal);

    encoded.map(|content| ([(CONTENT_TYPE, HeaderValue::from_static("application/json"))], content))
}
