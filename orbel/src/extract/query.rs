use std::str::FromStr;

use axum::extract::FromRequestParts;
use http::StatusCode;
use http::request::Parts;
use serde_json::{Value, json};

use crate::input::{Fields, Input, Shape};
use crate::openapi::{Describe, Operation};
use crate::page::Paging;
use crate::problem::Problem;
use crate::reply::Result;

/// The validated query string. A wrong field answers `422` with every error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Query<T>(pub T);

impl<T: Input, S: Sync> FromRequestParts<S> for Query<T> {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        Fields::from_query(parts.uri.query().unwrap_or_default()).read().map(Self)
    }
}

impl<T: Input> Describe for Query<T> {
    fn describe(operation: &mut Operation<'_>) {
        Shape::of::<T>().into_query().for_each(|parameter| operation.parameter(parameter));
        operation.refusal(StatusCode::UNPROCESSABLE_ENTITY);
    }
}

/// Reads `?page=` and `?per_page=`; a page out of range answers `400`.
impl<S: Sync> FromRequestParts<S> for Paging {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        paging(parts.uri.query().unwrap_or_default()).ok_or_else(|| {
            let detail = format!("Send page from 1, and per_page from 1 to {}.", Self::MAX_SIZE);

            Problem::new(StatusCode::BAD_REQUEST, detail)
        })
    }
}

impl Describe for Paging {
    fn describe(operation: &mut Operation<'_>) {
        let size = json!({ "type": "integer", "minimum": 1, "maximum": Self::MAX_SIZE, "default": Self::DEFAULT_SIZE });

        operation.parameter(in_query("page", &json!({ "type": "integer", "minimum": 1, "default": 1 })));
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

/// The number of the parameter `name`, `default` when it is missing, `None` when it is no number.
fn parameter<T: FromStr>(query: &str, name: &str, default: T) -> Option<T> {
    let sent = form_urlencoded::parse(query.as_bytes()).find(|(key, _)| key == name);

    sent.map_or(Some(default), |(_, text)| text.parse().ok())
}
