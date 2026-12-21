mod body;
mod query;
mod target;

use std::str::FromStr;

use http::StatusCode;
use schemars::JsonSchema;

use crate::openapi::Operation;
use crate::problem::Problem;
use crate::reply::Result;
use crate::request::Request;

pub use body::Body;
pub(crate) use body::read_object;
pub use query::Query;
pub use target::Target;
pub(crate) use target::encoded_segment;

/// An argument that a handler reads from the request.
///
/// ```
/// use orbel::{FromRequest, Problem, Request, Result, StatusCode};
///
/// struct Language(String);
///
/// impl FromRequest for Language {
///     async fn from_request(request: &mut Request) -> Result<Self> {
///         let language = request.header("accept-language").map(|header| Self(header.to_owned()));
///
///         language.ok_or_else(|| Problem::new(StatusCode::BAD_REQUEST, "Send Accept-Language."))
///     }
/// }
/// ```
pub trait FromRequest: Sized {
    /// The parameters of the path that it takes. The router checks at start that a route has as many.
    const PARAMETERS: usize = 0;

    /// Reads the argument, or the problem to answer.
    fn from_request(request: &mut Request) -> impl Future<Output = Result<Self>> + Send;

    /// Describes what the argument reads for the `OpenAPI` document: nothing by default.
    fn describe(_: &mut Operation<'_>) {}
}

/// The next parameter of the path, in order: a handler of `/users/{user_id}/posts/{id}` takes two.
///
/// A parameter that `T` cannot read answers `404`, as no such resource exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Path<T>(pub T);

impl<T: FromStr + JsonSchema + Send> FromRequest for Path<T> {
    const PARAMETERS: usize = 1;

    async fn from_request(request: &mut Request) -> Result<Self> {
        let value = request.next_parameter().and_then(|parameter| parameter.parse().ok());

        value.map(Self).ok_or_else(|| no_route(request.path()))
    }

    fn describe(operation: &mut Operation<'_>) {
        let schema = operation.schema::<T>();

        operation.path_parameter(schema);
    }
}

/// The 404 of a path that no route matches.
pub(crate) fn no_route(path: &str) -> Problem {
    Problem::new(StatusCode::NOT_FOUND, format!("No route matches \"{path}\"."))
}
