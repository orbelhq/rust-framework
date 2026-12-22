use axum::extract::Request;
use http::header::{HOST, HeaderMap, HeaderName, ORIGIN};
use http::uri::Authority;
use http::{Extensions, StatusCode, Uri};

use crate::client::ClientIp;
use crate::middleware::Counted;
use crate::problem::Problem;
use crate::reply::Result;

/// Who sent a message, as the request of a tool repeats it.
#[derive(Debug)]
pub(super) struct Sender {
    pub(super) headers: HeaderMap,
    /// The address of the client, and the limits that counted its message.
    pub(super) known: Extensions,
}

impl Sender {
    /// The sender of the message, unless it is a page of another site: a browser never calls a tool for a site that its
    /// user only visits, even when the name of this site was rebound to a local API.
    pub(super) fn of(request: &Request) -> Result<Self> {
        if is_foreign(request.headers()) {
            return Err(Problem::new(StatusCode::FORBIDDEN, "MCP messages from another origin are refused."));
        }

        let mut known = Extensions::new();
        keep::<ClientIp>(request, &mut known);
        keep::<Counted>(request, &mut known);

        Ok(Self { headers: request.headers().clone(), known })
    }
}

/// Copies what the request knows of this type, if anything.
fn keep<T: Clone + Send + Sync + 'static>(request: &Request, known: &mut Extensions) {
    if let Some(value) = request.extensions().get::<T>() {
        known.insert(value.clone());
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
