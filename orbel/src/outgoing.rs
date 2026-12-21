use std::hash::{BuildHasher, RandomState};

use http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_SECURITY_POLICY, COOKIE, HeaderMap, HeaderName, HeaderValue,
    REFERRER_POLICY, SET_COOKIE, VARY, X_CONTENT_TYPE_OPTIONS,
};
use http::{Method, StatusCode};

use crate::path::has_version;
use crate::reply::Response;
use crate::request::Request;

const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");
/// The most characters of a request id that a client gives.
const MAX_ID_LENGTH: usize = 64;

/// The headers of every answer, unless the handler or a middleware set another value.
const DEFAULTS: [(HeaderName, HeaderValue); 3] = [
    (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    (CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'")),
    (REFERRER_POLICY, HeaderValue::from_static("no-referrer")),
];

/// What the answer to a request owes to it, read before the handler takes the request.
#[derive(Debug)]
pub(crate) struct Outgoing {
    id: HeaderValue,
    head: bool,
    /// The request is signed: a shared cache never keeps its answer.
    signed: bool,
    /// The path has no version, so that `Accept-Version` chooses it.
    unversioned: bool,
}

impl Outgoing {
    pub(crate) fn of(request: &Request) -> Self {
        let headers = request.headers();

        Self {
            id: request_id(headers),
            head: request.method() == Method::HEAD,
            signed: headers.contains_key(AUTHORIZATION) || headers.contains_key(COOKIE),
            unversioned: !has_version(request.path()),
        }
    }

    /// The id of the request: that of its `X-Request-Id` header when it is safe to log, a new one otherwise.
    pub(crate) const fn id(&self) -> &HeaderValue {
        &self.id
    }

    pub(crate) fn finish(self, mut response: Response) -> Response {
        let cache = self.cache_control(&response);
        set_defaults(response.headers_mut(), cache);
        response.headers_mut().insert(REQUEST_ID, self.id);

        if self.unversioned {
            response.headers_mut().append(VARY, HeaderValue::from_static("Accept-Version"));
        }

        if self.head { without_body(response) } else { response }
    }

    /// A client may keep an answer but checks its `ETag` before it uses it; a cookie or a `401` is never kept.
    fn cache_control(&self, response: &Response) -> HeaderValue {
        let secret = is_secret(response);

        if secret {
            return HeaderValue::from_static("no-store");
        }

        HeaderValue::from_static(if self.signed { "private, no-cache" } else { "no-cache" })
    }
}

/// Sets the headers of every answer that neither the handler nor a middleware set.
fn set_defaults(headers: &mut HeaderMap, cache: HeaderValue) {
    for (name, value) in DEFAULTS.into_iter().chain([(CACHE_CONTROL, cache)]) {
        headers.entry(name).or_insert(value);
    }
}

/// Tells whether the answer sets a cookie, or refuses the credentials of the client.
fn is_secret(response: &Response) -> bool {
    response.headers().contains_key(SET_COOKIE) || response.status() == StatusCode::UNAUTHORIZED
}

/// The answer to a `HEAD`: the headers of the `GET`, with the length of its body when it has one.
fn without_body(response: Response) -> Response {
    let (mut head, body) = response.into_parts();
    let length = (!body.is_empty()).then(|| (CONTENT_LENGTH, HeaderValue::from(body.len())));
    head.headers.extend(length);

    Response::from_parts(head, bytes::Bytes::new())
}

fn request_id(headers: &HeaderMap) -> HeaderValue {
    let sent = headers.get(REQUEST_ID).filter(|id| is_safe_id(id.as_bytes()));

    sent.cloned().unwrap_or_else(new_id)
}

/// Tells whether an id can go into a log line as it is: up to 64 letters, digits, dots, underscores or dashes.
fn is_safe_id(id: &[u8]) -> bool {
    let length = (1..=MAX_ID_LENGTH).contains(&id.len());

    length && id.iter().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(byte))
}

/// A new id: unique, not secret. The keys of each `RandomState` are random and never the same twice.
fn new_id() -> HeaderValue {
    HeaderValue::from(RandomState::new().hash_one(REQUEST_ID.as_str()))
}
