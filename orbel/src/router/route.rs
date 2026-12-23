use std::any::type_name;
use std::convert::Infallible;
use std::fmt;
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Request, State};
use axum::handler::Handler;
use axum::middleware::{Next, from_fn, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{self, MethodRouter};
use http::Method;
use tower::{Layer, Service};

use super::kind::Kind;
use super::refuse_method;
use super::template::Template;
use crate::conditional;
use crate::extract::no_route;
use crate::handler::DescribeHandler;
use crate::openapi::Operation;
use crate::reply::{Result, located};
use crate::session;

/// What runs around routes: every layer that Axum takes.
///
/// It is a layer of tower, one of [`axum::middleware::from_fn`], [`Throttle`](crate::Throttle) or
/// [`cors`](crate::cors): there is nothing to implement.
pub trait Middleware: Layer<routing::Route, Service: Around> + Clone + Send + Sync + 'static {}

impl<L: Layer<routing::Route, Service: Around> + Clone + Send + Sync + 'static> Middleware for L {}

/// The service that a middleware makes of a route.
pub trait Around:
    Service<Request, Response: IntoResponse + 'static, Error = Infallible, Future: Send + 'static>
    + Clone
    + Send
    + Sync
    + 'static
{
}

impl<T> Around for T where
    T: Service<Request, Response: IntoResponse + 'static, Error = Infallible, Future: Send + 'static>
        + Clone
        + Send
        + Sync
        + 'static
{
}

/// A middleware put around the service of a route.
pub(super) type Wrap = Arc<dyn Fn(MethodRouter) -> MethodRouter + Send + Sync>;

/// One method of one path, and the handler that answers it: `get("/users", handlers::list)`.
///
/// It is a value, that the list of a domain holds: see [`Routes`](crate::Routes).
#[derive(Clone)]
pub struct Route<S = ()> {
    method: Method,
    path: Template,
    service: MethodRouter<S>,
    describe: fn(&mut Operation<'_>),
    /// The middlewares, the first one outermost.
    layers: Vec<Wrap>,
    /// What the route does, in a few words.
    summary: Option<String>,
    /// The name of the function that answers it.
    handler: &'static str,
    /// Tells whether an agent can call it.
    is_tool: bool,
    /// Tells whether it answers only a client that has a session.
    is_private: bool,
}

/// Answers `GET path`, and `HEAD path` without the body. A `200` gets an `ETag`, unless it has one.
///
/// The handler reads the parameters of the path, `{id}`, with [`Path`](crate::Path), whose type says what they are: an
/// integer from 0 for `Path<i64>`, a UUID, or a text. Another value answers `404`.
#[must_use]
pub fn get<S, T, D, H>(path: &str, handler: H) -> Route<S>
where
    S: Clone + Send + Sync + 'static,
    T: 'static,
    H: Handler<T, S> + DescribeHandler<D>,
{
    Route::new::<D, H>((Method::GET, path), routing::get(handler).route_layer(from_fn(conditional::answer)))
}

/// Answers `POST path`. The [`Created`](crate::Created) that it answers is under this path.
#[must_use]
pub fn post<S, T, D, H>(path: &str, handler: H) -> Route<S>
where
    S: Clone + Send + Sync + 'static,
    T: 'static,
    H: Handler<T, S> + DescribeHandler<D>,
{
    Route::new::<D, H>((Method::POST, path), routing::post(handler).route_layer(from_fn(located)))
}

/// Answers `PUT path`.
#[must_use]
pub fn put<S, T, D, H>(path: &str, handler: H) -> Route<S>
where
    S: Clone + Send + Sync + 'static,
    T: 'static,
    H: Handler<T, S> + DescribeHandler<D>,
{
    Route::new::<D, H>((Method::PUT, path), routing::put(handler))
}

/// Answers `PATCH path`.
#[must_use]
pub fn patch<S, T, D, H>(path: &str, handler: H) -> Route<S>
where
    S: Clone + Send + Sync + 'static,
    T: 'static,
    H: Handler<T, S> + DescribeHandler<D>,
{
    Route::new::<D, H>((Method::PATCH, path), routing::patch(handler))
}

/// Answers `DELETE path`.
#[must_use]
pub fn delete<S, T, D, H>(path: &str, handler: H) -> Route<S>
where
    S: Clone + Send + Sync + 'static,
    T: 'static,
    H: Handler<T, S> + DescribeHandler<D>,
{
    Route::new::<D, H>((Method::DELETE, path), routing::delete(handler))
}

impl<S: Clone + Send + Sync + 'static> Route<S> {
    fn new<D, H: DescribeHandler<D>>((method, path): (Method, &str), service: MethodRouter<S>) -> Self {
        Self {
            method,
            path: Template::new(path),
            service,
            describe: H::describe,
            layers: Vec::new(),
            summary: None,
            handler: type_name::<H>(),
            is_tool: false,
            is_private: false,
        }
    }

    /// Says what the route does, for the `OpenAPI` document and the AI agents: `summary("List the users")`.
    #[must_use]
    pub fn summary(self, summary: &str) -> Self {
        Self { summary: Some(summary.to_owned()), ..self }
    }

    /// Makes the route a tool of `POST /mcp`, for AI agents, which read its [`summary`](Self::summary): expose only
    /// what an agent should be able to do.
    ///
    /// A call goes through the middlewares, the extractors and the handler of the route, as its HTTP request does, with
    /// the `Authorization` of the agent. Those of the application have run around the message.
    #[must_use]
    pub fn mcp(self) -> Self {
        Self { is_tool: true, ..self }
    }

    /// Answers only a client that has a session, with `Authorization: Bearer <token>` or, with `SESSION_COOKIE=true`,
    /// the session cookie: `401` otherwise.
    ///
    /// The handler reads the [`Session`](crate::Session). A request of the cookie that changes something sends the CSRF
    /// token of the session in `X-CSRF-Token`, `403` otherwise. An agent sees the tool only when it has a session.
    #[must_use]
    pub fn require_session(self) -> Self {
        Self { is_private: true, ..self }
    }

    /// Runs a middleware around the route, inside those of its groups. The first one declared is the outermost.
    #[must_use]
    pub fn layer(mut self, layer: impl Middleware) -> Self {
        self.layers.push(wrap(layer));
        self
    }

    /// Takes a body of this many bytes at most, where a JSON body has 128 KiB and a form 10 MB: `max_body(1 << 20)` for
    /// 1 MiB.
    #[must_use]
    pub fn max_body(self, bytes: usize) -> Self {
        self.layer(DefaultBodyLimit::max(bytes))
    }

    /// The route inside the guards of its list.
    pub(super) fn guarded(self, layers: &[Wrap], is_private: bool) -> Self {
        let layers = layers.iter().chain(&self.layers).cloned().collect();

        Self { layers, is_private: is_private || self.is_private, ..self }
    }

    /// Runs a middleware around the route, outside all the others.
    pub(crate) fn inside(mut self, layer: impl Middleware) -> Self {
        self.layers.insert(0, wrap(layer));
        self
    }

    pub(crate) fn under(self, prefix: &str) -> Self {
        Self { path: self.path.under(prefix), ..self }
    }

    pub(super) fn with_state<T>(self, state: S) -> Route<T> {
        let Self { method, path, service, describe, layers, summary, handler, is_tool, is_private } = self;
        let service = service.with_state(state);

        Route { method, path, service, describe, layers, summary, handler, is_tool, is_private }
    }
}

pub(super) fn wrap(layer: impl Middleware) -> Wrap {
    Arc::new(move |service: MethodRouter| service.route_layer(layer.clone()))
}

impl Route {
    /// The handler behind its session and its middlewares.
    pub(super) fn service(&self) -> MethodRouter {
        let service = self.service.clone();
        let guarded = if self.is_private { service.route_layer(from_fn(session::require)) } else { service };

        self.layers.iter().rev().fold(guarded, |service, layer| layer(service))
    }
}

/// All the methods of one path, which answers `404` first when a value of the path is not of its kind.
pub(super) fn checked(path: Template, kinds: Vec<Kind>, service: MethodRouter) -> MethodRouter {
    service.fallback(refuse_method).layer(from_fn_with_state(Arc::new((path, kinds)), check_values))
}

async fn check_values(
    State(declared): State<Arc<(Template, Vec<Kind>)>>,
    request: Request,
    next: Next,
) -> Result<Response> {
    let ((path, kinds), asked) = (&*declared, request.uri().path());
    let accepted = path.values(asked).zip(kinds).all(|(value, kind)| kind.accepts(value));

    if accepted { Ok(next.run(request).await) } else { Err(no_route(asked)) }
}

impl<S> Route<S> {
    pub(crate) const fn method(&self) -> &Method {
        &self.method
    }

    pub(crate) const fn path(&self) -> &Template {
        &self.path
    }

    pub(crate) const fn handler(&self) -> &'static str {
        self.handler
    }

    pub(crate) fn summary_text(&self) -> Option<&str> {
        self.summary.as_deref()
    }

    pub(crate) const fn is_tool(&self) -> bool {
        self.is_tool
    }

    pub(crate) const fn is_private(&self) -> bool {
        self.is_private
    }

    /// The name of the operation and of its tool, which no other route has: `get_v1_users_id` for
    /// `GET /v1/users/{id}`.
    pub(crate) fn name(&self) -> String {
        let spelled = format!("{}{}", self.method, self.path).to_ascii_lowercase();
        let words = spelled.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());

        words.collect::<Vec<_>>().join("_")
    }

    pub(crate) fn describe(&self, operation: &mut Operation<'_>) {
        (self.describe)(operation);

        if self.is_private {
            operation.secured();
        }
    }
}

/// `GET /v1/users/{id}`.
impl<S> fmt::Display for Route<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.method, self.path)
    }
}

impl<S> fmt::Debug for Route<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}
