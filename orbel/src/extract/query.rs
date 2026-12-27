use std::future::{poll_fn, ready};
use std::task::Poll;

use axum::extract::FromRequestParts;
use http::StatusCode;
use http::request::Parts;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::input::Contracts;
use crate::openapi::{Describe, Operation};
use crate::page::Paging;
use crate::problem::Problem;
use crate::reply::Result;

/// The validated query string, of a type that derives `serde::Deserialize` and
/// `schemars::JsonSchema`. A wrong field answers `422` with every error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Query<T>(pub T);

impl<T: DeserializeOwned + JsonSchema + 'static, S: Sync> FromRequestParts<S> for Query<T> {
    type Rejection = Problem;

    fn from_request_parts(parts: &mut Parts, _: &S) -> impl Future<Output = Result<Self>> {
        // Read when the future runs: a value that it held would have to be `Send`.
        poll_fn(|_| {
            let contract = Contracts::find::<T>(&parts.extensions)?;

            Poll::Ready(contract.read_query(parts.uri.query().unwrap_or_default()).map(Self))
        })
    }
}

impl<T: JsonSchema + 'static> Describe for Query<T> {
    fn describe(operation: &mut Operation<'_>) {
        operation.query::<T>();
        operation.refusal(StatusCode::UNPROCESSABLE_ENTITY);
    }
}

/// Reads `?page=` and `?per_page=`; a page out of range answers `400`.
impl<S: Sync> FromRequestParts<S> for Paging {
    type Rejection = Problem;

    fn from_request_parts(parts: &mut Parts, _: &S) -> impl Future<Output = Result<Self>> {
        ready(paging(parts.uri.query().unwrap_or_default()).ok_or_else(|| {
            let detail =
                format!("Use page between 1 and {} and per_page between 1 and {}.", Self::MAX_NUMBER, Self::MAX_SIZE);

            Problem::new(StatusCode::BAD_REQUEST, detail)
        }))
    }
}

impl Describe for Paging {
    fn describe(operation: &mut Operation<'_>) {
        let number = json!({ "type": "integer", "minimum": 1, "maximum": Self::MAX_NUMBER, "default": 1 });
        let size = json!({ "type": "integer", "minimum": 1, "maximum": Self::MAX_SIZE, "default": Self::DEFAULT_SIZE });

        operation.parameter(in_query("page", &number));
        operation.parameter(in_query("per_page", &size));
        operation.refusal(StatusCode::BAD_REQUEST);
    }
}

fn in_query(name: &str, schema: &Value) -> Value {
    json!({ "name": name, "in": "query", "schema": schema })
}

fn paging(query: &str) -> Option<Paging> {
    Paging::new(parameter(query, "page", 1)?, parameter(query, "per_page", Paging::DEFAULT_SIZE)?)
}

/// The last number of the parameter `name`, `default` when it is missing or empty, `None` when it is no number in the
/// only way to write it: `+1` and `01` are none.
fn parameter(query: &str, name: &str, default: u32) -> Option<u32> {
    let sent = form_urlencoded::parse(query.as_bytes()).filter(|(key, text)| key == name && !text.is_empty()).last();

    sent.map_or(Some(default), |(_, text)| text.parse().ok().filter(|number: &u32| number.to_string() == text))
}
