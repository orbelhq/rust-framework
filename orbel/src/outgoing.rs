//! What every request goes through before the routes, and every answer after them.

use std::any::Any;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::middleware::{Next, from_fn, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use http::header::{
    ALLOW, AUTHORIZATION, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_SECURITY_POLICY, COOKIE, HeaderMap, HeaderName,
    HeaderValue, REFERRER_POLICY, SET_COOKIE, VARY, X_CONTENT_TYPE_OPTIONS,
};
use http::{Method, StatusCode};
use tokio::time::timeout;
use tower::util::BoxCloneSyncService;
use tower::{ServiceBuilder, ServiceExt};
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::trace::TraceLayer;
use tracing::{Level, Span};

use crate::config::Config;
use crate::gzip::{compression, negotiated};
use crate::problem::{self, Problem};
use crate::reply::{NoContent, Result};
use crate::version::{has_version, without_last_slash};

/// A whole API as one service of tower.
pub(crate) type ApiService = BoxCloneSyncService<Request, Response, std::convert::Infallible>;

const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");
/// What a browser may do of an answer, unless its handler says it.
const SECURITY: [(HeaderName, HeaderValue); 3] = [
    (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    (CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'")),
    (REFERRER_POLICY, HeaderValue::from_static("no-referrer")),
];
/// The most characters of a request id that a client gives.
const MAX_ID_LENGTH: usize = 64;

/// Gives each request an id and a span in the log, and each answer its default headers, unless a handler set others.
pub(crate) fn finished(routes: axum::Router, config: &Config) -> ApiService {
    let line = on_response(config.access_log_level);
    let trace =
        TraceLayer::new_for_http().make_span_with(span).on_request(()).on_failure(()).on_response(line).on_eos(());
    let service = ServiceBuilder::new()
        .map_request(without_unsafe_id)
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(trace)
        .layer(from_fn(finish))
        .map_response(negotiated)
        .layer(compression())
        .layer(from_fn_with_state(config.debug, reported))
        .map_response(|response| with_options(without_false_length(response)))
        .layer(from_fn_with_state(config.timeouts.write, in_time))
        .map_request(without_last_slash)
        .service(routes.layer(from_fn(ping)));

    BoxCloneSyncService::new(service.map_response(IntoResponse::into_response))
}

/// The span of a request. Its query string stays out of the log, as it may hold a secret.
fn span(request: &Request) -> Span {
    let id = request.headers().get(REQUEST_ID).map(tracing::field::debug);
    let trace_id = trace_id(request.headers());

    // At the highest level: whatever `LOG_LEVEL` leaves out, a line that it keeps says its request.
    tracing::error_span!("request", id, trace_id, method = %request.method(), path = request.uri().path())
}

/// The trace that a request belongs to, which a valid `traceparent` names (W3C Trace Context): a version, a trace of 16
/// bytes, a parent of 8 and the flags.
fn trace_id(headers: &HeaderMap) -> Option<&str> {
    let mut sent = headers.get_all("traceparent").iter();
    let parent = sent.next()?.to_str().ok().filter(|_| sent.next().is_none())?;
    let parts: Vec<&str> = parent.split('-').collect();
    let [version, trace, span, flags, more @ ..] = parts.as_slice() else { return None };
    let is_whole = [(version, 2), (trace, 32), (span, 16), (flags, 2)].iter().all(|(id, length)| is_id(id, *length));
    let is_set = [trace, span].iter().all(|id| id.contains(|digit| digit != '0'));

    (is_whole && is_set && is_known(version, more)).then_some(*trace)
}

/// Tells whether the version is one that this reads: only one after the first may add something at the end.
fn is_known(version: &str, more: &[&str]) -> bool {
    version != "ff" && (version != "00" || more.is_empty())
}

/// Tells whether the text has this many digits, in hexadecimal and in lower case.
fn is_id(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'))
}

/// What writes the line of each request.
fn on_response(level: Level) -> impl Fn(&Response, Duration, &Span) + Clone {
    move |response, duration, _| log(level, response.status(), duration)
}

/// Writes the line of a request. The macros of `tracing` take a level that is known when they are compiled.
fn log(level: Level, status: StatusCode, duration: Duration) {
    let status = status.as_u16();

    match level {
        Level::ERROR => tracing::error!(status, ?duration, "answered"),
        Level::WARN => tracing::warn!(status, ?duration, "answered"),
        Level::INFO => tracing::info!(status, ?duration, "answered"),
        Level::DEBUG => tracing::debug!(status, ?duration, "answered"),
        Level::TRACE => tracing::trace!(status, ?duration, "answered"),
    }
}

/// The answer to a panic of a handler: that of an internal error.
pub(crate) fn panicked(panic: Box<dyn Any + Send>) -> Response<Body> {
    let formatted = panic.downcast::<String>().map(|text| *text);
    let text = formatted.or_else(literal_message).unwrap_or_else(|_| String::from("unknown"));

    Problem::internal(format!("panic: {text}")).into_response()
}

/// The message of a panic without arguments.
fn literal_message(panic: Box<dyn Any + Send>) -> std::result::Result<String, Box<dyn Any + Send>> {
    panic.downcast::<&str>().map(|text| (*text).to_owned())
}

/// Removes a request id that is not safe in a log line: it is up to 64 letters, digits, dots, underscores or dashes.
fn without_unsafe_id(mut request: Request) -> Request {
    if request.headers().get(REQUEST_ID).is_some_and(|id| !is_safe_id(id.as_bytes())) {
        request.headers_mut().remove(REQUEST_ID);
    }

    request
}

fn is_safe_id(id: &[u8]) -> bool {
    let length = (1..=MAX_ID_LENGTH).contains(&id.len());

    length && id.iter().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(byte))
}

/// Finishes the answer to a problem, with the id of its request, that the log has too.
pub(crate) async fn reported(State(debug): State<bool>, request: Request, next: Next) -> Response {
    let id = request.headers().get(REQUEST_ID).cloned();

    problem::reported(next.run(request).await, id.as_ref(), debug)
}

/// Stops a handler that takes too long: its transactions are rolled back, and its client may try again.
async fn in_time(State(limit): State<Duration>, request: Request, next: Next) -> Result<Response> {
    let late = |_| Problem::new(StatusCode::SERVICE_UNAVAILABLE, "The API took too long to answer.");

    timeout(limit, next.run(request)).await.map_err(late)
}

/// Lets the client use the `200` of a route, or the one that a `304` stands for, without asking again, unless the
/// handler says it itself.
pub(crate) async fn kept(State(max_age): State<Duration>, request: Request, next: Next) -> Result<Response> {
    let scope = if is_signed(request.headers()) { "private, " } else { "" };
    let mut response = next.run(request).await;
    let is_shown = [StatusCode::OK, StatusCode::NOT_MODIFIED].contains(&response.status());

    if is_shown && !is_secret(&response) {
        let value = HeaderValue::try_from(format!("{scope}max-age={}", max_age.as_secs()));
        response.headers_mut().entry(CACHE_CONTROL).or_insert(value.map_err(Problem::internal)?);
    }

    Ok(response)
}

/// Tells whether the request says who sends it.
fn is_signed(headers: &HeaderMap) -> bool {
    [AUTHORIZATION, COOKIE].iter().any(|name| headers.contains_key(name))
}

/// Sets the headers that every answer has, unless its handler set them.
async fn finish(request: Request, next: Next) -> Response {
    let signed = is_signed(request.headers());
    let unversioned = !has_version(request.uri().path());
    let mut response = next.run(request).await;
    let cache = cache_control(&response, signed);

    for (name, value) in SECURITY.into_iter().chain([(CACHE_CONTROL, cache)]) {
        response.headers_mut().entry(name).or_insert(value);
    }

    if unversioned {
        response.headers_mut().append(VARY, HeaderValue::from_static("Accept-Version"));
    }

    response
}

/// Answers `OPTIONS *`, which asks about the server and not about one of its paths (RFC 9110 §9.3.7).
async fn ping(request: Request, next: Next) -> Response {
    let is_ping = request.method() == Method::OPTIONS && request.uri().path() == "*";

    if is_ping { NoContent.into_response() } else { next.run(request).await }
}

/// Adds `OPTIONS` to the methods of a path: Axum names those that have a handler, and the API answers it on each path.
fn with_options(mut response: Response) -> Response {
    let methods = response.headers().get(ALLOW).and_then(|methods| methods.to_str().ok()).unwrap_or("OPTIONS");

    if !methods.contains("OPTIONS")
        && let Ok(methods) = HeaderValue::try_from(format!("{methods},OPTIONS"))
    {
        response.headers_mut().insert(ALLOW, methods);
    }

    response
}

/// Removes the `Content-Length: 0` that Axum gives to a `204` and a `304`, which RFC 9110 (8.6) forbids.
fn without_false_length(mut response: Response) -> Response {
    if [StatusCode::NO_CONTENT, StatusCode::NOT_MODIFIED].contains(&response.status()) {
        response.headers_mut().remove(CONTENT_LENGTH);
    }

    response
}

/// Tells whether the answer sets a cookie, or refuses the credentials of the client.
fn is_secret(response: &Response) -> bool {
    response.headers().contains_key(SET_COOKIE) || response.status() == StatusCode::UNAUTHORIZED
}

/// A client may keep an answer but checks its `ETag` before it uses it; a cookie or a `401` is never kept, and a shared
/// cache never keeps the answer to a `signed` request.
fn cache_control(response: &Response, signed: bool) -> HeaderValue {
    if is_secret(response) {
        return HeaderValue::from_static("no-store");
    }

    HeaderValue::from_static(if signed { "private, no-cache" } else { "no-cache" })
}
