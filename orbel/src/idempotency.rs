//! The routes that run once for each `Idempotency-Key`.

mod kept;
mod keys;
mod lease;
mod received;

use axum::Extension;
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use http::header::{AUTHORIZATION, HeaderMap, HeaderName, HeaderValue};
use serde_json::{Value, json};

use crate::problem::Problem;
use crate::reply::Result;
use crate::session::Session;
use crate::token::{random, sha256};
use keys::Attempt;
pub(crate) use keys::Keys;
pub(crate) use lease::Lease;
use received::received;

const KEY: HeaderName = HeaderName::from_static("idempotency-key");
/// Tells that the answer is the one that the key already got.
const REPLAYED: HeaderName = HeaderName::from_static("idempotent-replayed");
/// The most characters of a key.
const MAX_KEY_LENGTH: usize = 255;
/// The digits of the mark of an attempt: 128 random bits.
const OWNER_DIGITS: usize = 32;

/// Who sends a request, for a middleware that signs clients in without the [`Sessions`](crate::Sessions) of Orbel, so
/// that the `Idempotency-Key` of a client is never that of another one.
///
/// ```
/// use orbel::Actor;
/// use orbel::axum::extract::Request;
/// use orbel::axum::middleware::Next;
/// use orbel::axum::response::Response;
///
/// async fn signed(mut request: Request, next: Next) -> Response {
///     request.extensions_mut().insert(Actor::new("tenant-1/user-7"));
///
///     next.run(request).await
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor(String);

impl Actor {
    /// The actor of this name, which no other one has.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }
}

/// Answers a request with the answer that its key already got, or else runs it and keeps its answer.
pub(crate) async fn once(
    (State(lease), Extension(keys)): (State<Lease>, Extension<Keys>),
    request: Request,
    next: Next,
) -> Result<Response> {
    let id = id(&request).ok_or_else(|| {
        Problem::new(
            StatusCode::BAD_REQUEST,
            "Send an Idempotency-Key, such as a new UUID, and the same one to try again.",
        )
    })?;
    let (request, body) = received(request).await?;
    let attempt = Attempt { id, fingerprint: fingerprint(&request, &body), owner: owner()?, lease };

    match keys.claim(&attempt).await? {
        Some(kept) => Ok(([(REPLAYED, "true")], kept).into_response()),
        None => keys.keep(attempt, next.run(request)).await,
    }
}

/// The row of the key: a client, a method, a path and a key.
fn id(request: &Request) -> Option<String> {
    let key = key(request.headers())?;

    Some(digest(&json!([actor(request), request.method().as_str(), request.uri().path(), key])))
}

/// The key that the client sent: the text of the draft, `"8e03978e-..."`, or the same without its quotes, as most
/// clients send it.
fn key(headers: &HeaderMap) -> Option<&str> {
    let mut sent = headers.get_all(KEY).iter();
    let text = sent.next()?.to_str().ok().filter(|_| sent.next().is_none())?;
    let key = text.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')).unwrap_or(text);
    let is_key = (1..=MAX_KEY_LENGTH).contains(&key.len())
        && key.bytes().all(|byte| byte.is_ascii_graphic() && !b"\"\\".contains(&byte));

    is_key.then_some(key)
}

/// Whose key it is: the account of the session, the [`Actor`] that a middleware named, or else the `Authorization`.
/// Without any, every client shares the keys, which only a random one tells apart.
fn actor(request: &Request) -> String {
    let account = request.extensions().get::<Session<Value>>().map(Session::account);
    let named = || request.extensions().get::<Actor>().map(|Actor(name)| name.as_str());

    account.or_else(named).map_or_else(
        || {
            let sent = request.headers().get(AUTHORIZATION).map(HeaderValue::as_bytes).unwrap_or_default();
            format!("header {}", String::from_utf8_lossy(sent))
        },
        |name| format!("actor {name}"),
    )
}

/// What the request asks for, beside its path.
fn fingerprint(request: &Request, body: &str) -> String {
    let version = request.headers().get("accept-version").map(|version| String::from_utf8_lossy(version.as_bytes()));

    digest(&json!([request.uri().query(), version, body]))
}

/// The digest of a list of texts, that JSON keeps apart.
fn digest(texts: &Value) -> String {
    sha256(texts.to_string())
}

/// The mark of an attempt, which tells it from another request with the same key.
fn owner() -> Result<String> {
    Ok(random()?.chars().take(OWNER_DIGITS).collect())
}
