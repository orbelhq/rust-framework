use std::str::FromStr;

use http::StatusCode;

use super::FromRequest;
use crate::input::{Fields, Input};
use crate::page::Paging;
use crate::problem::Problem;
use crate::reply::Result;
use crate::request::Request;

/// The validated query string. A wrong field answers `422` with every error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Query<T>(pub T);

impl<T: Input + Send> FromRequest for Query<T> {
    async fn from_request(request: &mut Request) -> Result<Self> {
        Fields::from_query(request.query()).read().map(Self)
    }
}

/// Reads `?page=` and `?per_page=`; a page out of range answers `400`.
impl FromRequest for Paging {
    async fn from_request(request: &mut Request) -> Result<Self> {
        paging(request.query()).ok_or_else(|| {
            let detail = format!("Send page from 1, and per_page from 1 to {}.", Self::MAX_SIZE);

            Problem::new(StatusCode::BAD_REQUEST, detail)
        })
    }
}

fn paging(query: &str) -> Option<Paging> {
    let first = Paging::default();

    Paging::new(parameter(query, "page", 1)?, parameter(query, "per_page", first.limit())?)
}

/// The number of the parameter `name`, `default` when it is missing, `None` when it is no number.
fn parameter<T: FromStr>(query: &str, name: &str, default: T) -> Option<T> {
    let sent = form_urlencoded::parse(query.as_bytes()).find(|(key, _)| key == name);

    sent.map_or(Some(default), |(_, text)| text.parse().ok())
}
