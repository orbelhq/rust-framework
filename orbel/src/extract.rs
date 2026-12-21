mod json;
mod query;
mod target;

use axum::extract::FromRequestParts;
use http::StatusCode;
use http::request::Parts;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;

use crate::openapi::{Describe, Operation};
use crate::problem::Problem;

pub use json::Json;
pub(crate) use json::read_object;
pub use query::Query;
pub use target::Target;
pub(crate) use target::encoded_segment;

/// The parameters of the path, as [`axum::extract::Path`] reads them: `Path<i64>` for one, `Path<(i64, i64)>` for two
/// in their order, or a struct that has a field for each name.
///
/// A parameter that `T` cannot read answers `404`, as no such resource exists. The API checks at start that `T` has the
/// parameters of the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Path<T>(pub T);

impl<T: DeserializeOwned + Send, S: Send + Sync> FromRequestParts<S> for Path<T> {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Problem> {
        let read = axum::extract::Path::from_request_parts(parts, state).await;

        read.map(|axum::extract::Path(value)| Self(value)).map_err(|_| no_route(parts.uri.path()))
    }
}

impl<T: JsonSchema> Describe for Path<T> {
    fn describe(operation: &mut Operation<'_>) {
        operation.path_parameters::<T>();
    }
}

/// The 404 of a path that no route matches.
pub(crate) fn no_route(path: &str) -> Problem {
    Problem::new(StatusCode::NOT_FOUND, format!("No route matches \"{path}\"."))
}
