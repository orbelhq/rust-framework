use bytes::Bytes;
use http::StatusCode;
use http::header::{CONTENT_TYPE, HeaderValue, LOCATION};
use serde::Serialize;

use crate::page::Page;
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

impl Reply for NoContent {
    fn reply(self) -> Result<Response> {
        let mut response = Response::default();
        *response.status_mut() = StatusCode::NO_CONTENT;

        Ok(response)
    }
}

impl<T: Serialize> Reply for Resource<T> {
    fn reply(self) -> Result<Response> {
        enveloped(&self.0).map(json)
    }
}

impl<T: Serialize> Reply for Created<T> {
    fn reply(self) -> Result<Response> {
        let mut response = enveloped(&self.resource).map(json)?;
        let location = HeaderValue::try_from(self.location).map_err(Problem::internal)?;
        *response.status_mut() = StatusCode::CREATED;
        response.headers_mut().insert(LOCATION, location);

        Ok(response)
    }
}

impl<T: Serialize> Reply for Page<T> {
    fn reply(self) -> Result<Response> {
        encoded(&self).map(json)
    }
}

/// The JSON of a resource in its envelope, as a `GET` answers it.
pub(crate) fn enveloped<T: Serialize>(resource: &T) -> Result<Bytes> {
    encoded(&Envelope { resource })
}

fn encoded<T: Serialize>(body: &T) -> Result<Bytes> {
    serde_json::to_vec(body).map(Bytes::from).map_err(Problem::internal)
}

fn json(body: Bytes) -> Response {
    let mut response = Response::new(body);
    response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}
