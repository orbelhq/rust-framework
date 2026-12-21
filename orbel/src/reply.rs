use bytes::Bytes;
use http::StatusCode;
use http::header::{CONTENT_TYPE, HeaderName, HeaderValue, LOCATION};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};

use crate::openapi::Operation;
use crate::page::{Meta, Page};
use crate::problem::Problem;

/// The answer to a request: its status, its headers and its whole body.
pub type Response = http::Response<Bytes>;

/// The result of a handler or a middleware: any error is answered as problem details.
pub type Result<T> = std::result::Result<T, Problem>;

/// What a handler answers.
pub trait Reply {
    /// The HTTP response of the value.
    ///
    /// # Errors
    ///
    /// A 500 when the value cannot be written as JSON.
    fn reply(self) -> Result<Response>;

    /// Describes the answer for the `OpenAPI` document: a `200` of any body by default.
    fn describe(operation: &mut Operation<'_>) {
        operation.empty_answer(StatusCode::OK);
    }

    /// The same answer with one more header, such as the `Set-Cookie` of a session.
    ///
    /// ```
    /// use orbel::header::RETRY_AFTER;
    /// use orbel::{Reply, Resource, Result};
    ///
    /// async fn progress((): ()) -> Result<impl Reply> {
    ///     Ok(Resource("running").with_header(RETRY_AFTER, "5"))
    /// }
    /// # let router = orbel::Router::new(()).get("/progress", progress);
    /// ```
    fn with_header(self, name: HeaderName, value: impl Into<String>) -> WithHeader<Self>
    where
        Self: Sized,
    {
        WithHeader { reply: self, header: (name, value.into()) }
    }
}

/// An answer with one more header, which [`Reply::with_header`] gives.
#[derive(Debug, Clone)]
pub struct WithHeader<R> {
    reply: R,
    header: (HeaderName, String),
}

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

impl Reply for Response {
    fn reply(self) -> Result<Response> {
        Ok(self)
    }
}

impl<R: Reply> Reply for WithHeader<R> {
    fn reply(self) -> Result<Response> {
        let (name, value) = self.header;
        let mut response = self.reply.reply()?;
        response.headers_mut().append(name, HeaderValue::try_from(value).map_err(Problem::internal)?);

        Ok(response)
    }

    fn describe(operation: &mut Operation<'_>) {
        R::describe(operation);
    }
}

impl Reply for NoContent {
    fn reply(self) -> Result<Response> {
        let mut response = Response::default();
        *response.status_mut() = StatusCode::NO_CONTENT;

        Ok(response)
    }

    fn describe(operation: &mut Operation<'_>) {
        operation.empty_answer(StatusCode::NO_CONTENT);
    }
}

impl<T: Serialize + JsonSchema> Reply for Resource<T> {
    fn reply(self) -> Result<Response> {
        json(&Envelope { resource: &self.0 })
    }

    fn describe(operation: &mut Operation<'_>) {
        let schema = envelope(&operation.schema::<T>());

        operation.answer(StatusCode::OK, &schema);
    }
}

impl<T: Serialize + JsonSchema> Reply for Created<T> {
    fn reply(self) -> Result<Response> {
        let mut response = json(&Envelope { resource: &self.resource })?;
        let location = HeaderValue::try_from(self.location).map_err(Problem::internal)?;
        *response.status_mut() = StatusCode::CREATED;
        response.headers_mut().insert(LOCATION, location);

        Ok(response)
    }

    fn describe(operation: &mut Operation<'_>) {
        let schema = envelope(&operation.schema::<T>());

        operation.answer(StatusCode::CREATED, &schema);
    }
}

impl<T: Serialize + JsonSchema> Reply for Page<T> {
    fn reply(self) -> Result<Response> {
        json(&self)
    }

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
pub(crate) fn enveloped<T: Serialize>(resource: &T) -> Result<Bytes> {
    encoded(&Envelope { resource })
}

fn encoded<T: Serialize>(body: &T) -> Result<Bytes> {
    serde_json::to_vec(body).map(Bytes::from).map_err(Problem::internal)
}

/// A `200` with a value as JSON.
pub(crate) fn json<T: Serialize>(body: &T) -> Result<Response> {
    let mut response = Response::new(encoded(body)?);
    response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

    Ok(response)
}
