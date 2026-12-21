use axum::response::{IntoResponse, Response};
use http::StatusCode;
use http::header::{CONTENT_TYPE, HeaderValue, LOCATION};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};

use crate::openapi::{Describe, Operation};
use crate::page::{Meta, Page};
use crate::problem::Problem;

/// The result of a handler or a middleware: any error is answered as problem details.
pub type Result<T> = std::result::Result<T, Problem>;

/// A `200` with the value in `{"data": ...}`.
#[derive(Debug, Clone)]
pub struct Resource<T>(pub T);

/// A `201` with a `Location` header and the value in `{"data": ...}`.
#[derive(Debug, Clone)]
pub struct Created<T> {
    location: String,
    resource: T,
}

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
    /// The answer for a resource created at `location`, which [`Target::member`](crate::Target::member) gives.
    #[must_use]
    pub const fn new(location: String, resource: T) -> Self {
        Self { location, resource }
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
        let location = HeaderValue::try_from(self.location).map_err(Problem::internal);
        let answer = location.and_then(|location| {
            let content = json(&Envelope { resource: &self.resource })?;

            Ok((StatusCode::CREATED, [(LOCATION, location)], content))
        });

        answer.into_response()
    }
}

impl<T: JsonSchema> Describe for Created<T> {
    fn describe(operation: &mut Operation<'_>) {
        let schema = envelope(&operation.schema::<T>());

        operation.answer(StatusCode::CREATED, &schema);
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
pub(crate) fn enveloped<T: Serialize>(resource: &T) -> Result<Vec<u8>> {
    encoded(&Envelope { resource })
}

fn encoded<T: Serialize>(body: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(body).map_err(Problem::internal)
}

/// A value as JSON. Unlike that of Axum, a value that cannot be written is a [`Problem`].
pub(crate) fn json<T: Serialize>(body: &T) -> Result<impl IntoResponse + use<T>> {
    encoded(body).map(|content| ([(CONTENT_TYPE, HeaderValue::from_static("application/json"))], content))
}
