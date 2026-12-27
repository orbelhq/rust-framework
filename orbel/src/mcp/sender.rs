use axum::extract::Request;
use http::header::{HeaderMap, ORIGIN};
use http::{Extensions, StatusCode, Uri};

use crate::middleware::{Hosts, called};
use crate::problem::Problem;
use crate::reply::Result;

/// Who sent a message, as the request of a tool repeats it.
#[derive(Debug)]
pub(super) struct Sender {
    pub(super) headers: HeaderMap,
    /// What the middlewares know of its request, such as the address of the client.
    pub(super) known: Extensions,
}

impl Sender {
    /// The sender of the message, unless it is a page of another site: a browser never calls a tool for a site that its
    /// user only visits, even when the name of this site was rebound to the address of the API.
    pub(super) fn of(request: &Request, hosts: &Hosts) -> Result<Self> {
        if request.headers().contains_key(ORIGIN) && !is_own_page(request, hosts) {
            return Err(Problem::new(StatusCode::FORBIDDEN, "MCP messages from another origin are refused."));
        }

        Ok(Self { headers: request.headers().clone(), known: request.extensions().clone() })
    }
}

/// Tells whether `Origin` names one of the hosts of the API, the one that the request was sent to.
fn is_own_page(request: &Request, hosts: &Hosts) -> bool {
    let origin = request.headers().get(ORIGIN).and_then(|origin| origin.to_str().ok()?.parse::<Uri>().ok());
    let page = origin.as_ref().and_then(Uri::authority);

    page.is_some_and(|page| hosts.include(page) && called(request).as_ref() == Some(page))
}
