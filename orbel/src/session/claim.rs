use axum::extract::Request;
use http::Method;
use http::header::{AUTHORIZATION, COOKIE as COOKIES, HeaderMap, HeaderName};

use super::Session;
use crate::token::sha256;

/// The session cookie. The `__Host-` prefix binds it to this host, over HTTPS and on every path: no subdomain can set
/// it.
pub(super) const COOKIE: &str = "__Host-orbel_session";

const CSRF_TOKEN: HeaderName = HeaderName::from_static("x-csrf-token");

/// The methods that change nothing: a request of the cookie needs no CSRF token.
const SAFE: [Method; 3] = [Method::GET, Method::HEAD, Method::OPTIONS];

/// The session that a request says to have.
#[derive(Debug)]
pub(crate) struct Claim {
    pub(super) token: String,
    /// The CSRF token that came with a cookie on a request that changes something, empty when there is none. A browser
    /// never sends a bearer token on its own, so that it needs none.
    csrf: Option<String>,
}

impl Claim {
    /// The bearer token of the request.
    pub(super) fn bearer(request: &Request) -> Option<Self> {
        let token = header(request, &AUTHORIZATION).and_then(bearer_token)?;

        Some(Self { token: token.to_owned(), csrf: None })
    }

    /// The session cookie of the request.
    pub(super) fn cookie(request: &Request) -> Option<Self> {
        let token = cookie_token(request.headers())?;
        let sent = header(request, &CSRF_TOKEN).unwrap_or_default();
        let changes = !SAFE.contains(request.method());

        Some(Self { token: token.to_owned(), csrf: changes.then(|| sent.to_owned()) })
    }

    /// Tells whether the request has the CSRF token of the session, when it needs one. The time to compare two hashes
    /// says nothing of the token.
    pub(super) fn is_proven<T>(&self, session: &Session<T>) -> bool {
        self.csrf.as_deref().is_none_or(|sent| sha256(sent) == sha256(&session.csrf_token()))
    }
}

/// The first value of a header, when it is visible ASCII.
fn header<'request>(request: &'request Request, name: &HeaderName) -> Option<&'request str> {
    request.headers().get(name)?.to_str().ok()
}

/// The token after the scheme, whose case does not matter (RFC 9110).
fn bearer_token(header: &str) -> Option<&str> {
    let (scheme, token) = header.split_once(' ')?;
    let token = token.trim_matches(' ');
    let one_word = !token.is_empty() && !token.contains(' ');

    (scheme.eq_ignore_ascii_case("bearer") && one_word).then_some(token)
}

/// The value of the session cookie, among those of the browser.
fn cookie_token(headers: &HeaderMap) -> Option<&str> {
    let sent = headers.get_all(COOKIES).iter().filter_map(|header| header.to_str().ok());
    let mut pairs = sent.flat_map(|header| header.split(';')).filter_map(|pair| pair.trim().split_once('='));

    pairs.find(|(name, token)| *name == COOKIE && !token.is_empty()).map(|(_, token)| token)
}
