use http::header::{ALLOW, HeaderValue};
use http::uri::Authority;
use http::{Method, StatusCode, Uri};

use crate::problem::Problem;
use crate::reply::Result;
use crate::request::Request;

/// Refuses a message that is not sent with `POST`, or that a page of another site sent: a browser never calls a tool
/// for a site that its user only visits, even when the name of this site was rebound to a local API.
pub(super) fn check(request: &Request) -> Result<()> {
    if request.method() != Method::POST {
        let refusal = Problem::new(StatusCode::METHOD_NOT_ALLOWED, "Send MCP messages with POST.");

        return Err(refusal.with_header(ALLOW, HeaderValue::from_static("POST")));
    }

    if is_foreign(request) {
        return Err(Problem::new(StatusCode::FORBIDDEN, "MCP messages from another origin are refused."));
    }

    Ok(())
}

fn is_foreign(request: &Request) -> bool {
    request.headers().contains_key("origin") && !is_own_page(request)
}

/// Tells whether `Origin` names the host that the request was sent to.
fn is_own_page(request: &Request) -> bool {
    let origin = request.header("origin").and_then(|text| text.parse::<Uri>().ok());
    let host = request.header("host").and_then(|text| text.parse::<Authority>().ok());

    origin.as_ref().and_then(Uri::authority).is_some_and(|authority| host.as_ref() == Some(authority))
}
