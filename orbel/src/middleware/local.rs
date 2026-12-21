use std::net::IpAddr;

use http::StatusCode;
use http::uri::Authority;

use super::{Middleware, Next};
use crate::problem::Problem;
use crate::reply::{Response, Result};
use crate::request::Request;

/// Answers `421` to a request whose `Host` is not this computer. In debug on a loopback address, a page of another
/// site whose name was rebound to 127.0.0.1 can then never read the API nor the causes of its errors.
#[derive(Debug)]
pub(crate) struct LocalOnly;

impl Middleware for LocalOnly {
    async fn handle(&self, request: Request, next: Next<'_>) -> Result<Response> {
        if !request.header("host").is_some_and(is_local) {
            return Err(Problem::new(StatusCode::MISDIRECTED_REQUEST, "This API only answers on localhost."));
        }

        Ok(next.run(request).await)
    }
}

fn is_local(host: &str) -> bool {
    host.parse::<Authority>().is_ok_and(|authority| is_loopback(authority.host().trim_matches(['[', ']'])))
}

fn is_loopback(name: &str) -> bool {
    name.eq_ignore_ascii_case("localhost") || name.parse::<IpAddr>().is_ok_and(|address| address.is_loopback())
}
