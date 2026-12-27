use std::time::Duration;

use axum::response::{IntoResponse, Response};
use http::StatusCode;
use http::header::{HeaderValue, LOCATION, RETRY_AFTER};
use schemars::JsonSchema;
use serde::Serialize;

use super::{Envelope, Result, envelope, json};
use crate::openapi::{Describe, Operation};
use crate::problem::Problem;

/// A `202` for work that ends later, with how it goes in `{"data": ...}`.
///
/// ```
/// use std::time::Duration;
///
/// use orbel::Accepted;
///
/// async fn export() -> Accepted<&'static str> {
///     Accepted::new("waiting").location("/v1/exports/9").retry_after(Duration::from_secs(5))
/// }
/// ```
#[derive(Debug, Clone)]
pub struct Accepted<T> {
    location: Option<String>,
    retry_after: Option<Duration>,
    resource: T,
}

impl<T> Accepted<T> {
    /// The answer for work that has started.
    #[must_use]
    pub const fn new(resource: T) -> Self {
        Self { location: None, retry_after: None, resource }
    }

    /// Says where the client reads how the work goes, in `Location`.
    #[must_use]
    pub fn location(self, path: impl Into<String>) -> Self {
        Self { location: Some(path.into()), ..self }
    }

    /// Says how long the client waits before it asks, in `Retry-After`.
    #[must_use]
    pub fn retry_after(self, pause: Duration) -> Self {
        Self { retry_after: Some(pause), ..self }
    }
}

impl<T: Serialize> Accepted<T> {
    fn answer(&self) -> Result<Response> {
        let mut answer = (StatusCode::ACCEPTED, json(&Envelope { resource: &self.resource })?).into_response();
        let pause = self.retry_after.map(|pause| pause.as_millis().div_ceil(1000).to_string());

        for (name, value) in [(LOCATION, &self.location), (RETRY_AFTER, &pause)] {
            if let Some(value) = value {
                answer.headers_mut().insert(name, HeaderValue::try_from(value).map_err(Problem::internal)?);
            }
        }

        Ok(answer)
    }
}

impl<T: Serialize> IntoResponse for Accepted<T> {
    fn into_response(self) -> Response {
        self.answer().into_response()
    }
}

impl<T: JsonSchema> Describe for Accepted<T> {
    fn describe(operation: &mut Operation<'_>) {
        let schema = envelope(&operation.schema::<T>());

        operation.answer(StatusCode::ACCEPTED, &schema);
        operation.header(StatusCode::ACCEPTED, "Location", "The path that tells how the work goes.");
        operation.header(StatusCode::ACCEPTED, "Retry-After", "The seconds to wait before asking.");
    }
}
