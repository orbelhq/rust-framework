use axum::extract::Request;
use http::header::{HOST, HeaderMap, HeaderName, ORIGIN};
use http::uri::Authority;
use http::{StatusCode, Uri};

use crate::client::ClientIp;
use crate::problem::Problem;
use crate::reply::Result;

/// Who sent a message: its headers and its address, which the request of a tool repeats.
#[derive(Debug)]
pub(super) struct Sender {
    pub(super) headers: HeaderMap,
    pub(super) client: Option<ClientIp>,
}

impl Sender {
    /// The sender of the message, unless it is a page of another site: a browser never calls a tool for a site that its
    /// user only visits, even when the name of this site was rebound to a local API.
    pub(super) fn of(request: &Request) -> Result<Self> {
        if is_foreign(request.headers()) {
            return Err(Problem::new(StatusCode::FORBIDDEN, "MCP messages from another origin are refused."));
        }

        Ok(Self { headers: request.headers().clone(), client: request.extensions().get().copied() })
    }
}

fn is_foreign(headers: &HeaderMap) -> bool {
    headers.contains_key(ORIGIN) && !is_own_page(headers)
}

/// Tells whether `Origin` names the host that the request was sent to.
fn is_own_page(headers: &HeaderMap) -> bool {
    let origin = text(headers, &ORIGIN).and_then(|text| text.parse::<Uri>().ok());
    let host = text(headers, &HOST).and_then(|text| text.parse::<Authority>().ok());

    origin.as_ref().and_then(Uri::authority).is_some_and(|authority| host.as_ref() == Some(authority))
}

fn text<'sender>(headers: &'sender HeaderMap, name: &HeaderName) -> Option<&'sender str> {
    headers.get(name)?.to_str().ok()
}
