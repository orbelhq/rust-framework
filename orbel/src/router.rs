mod paths;

use std::convert::Infallible;
use std::fmt;

use axum::extract::Request;
use axum::handler::Handler;
use axum::middleware::from_fn;
use axum::response::IntoResponse;
use axum::routing::{self, MethodRouter};
use http::{Method, StatusCode, Uri};
use tower::{Layer, Service};

use crate::conditional;
use crate::extract::no_route;
use crate::handler::DescribeHandler;
use crate::openapi::Operation;
use crate::problem::Problem;
use crate::reply::{NoContent, Result};
use crate::session;

pub(crate) use paths::Paths;
pub use paths::RouteError;

/// The routes of a domain: the handlers of Axum, each with what the `OpenAPI` document and the AI agents read of it.
///
/// A segment `{name}` of a path is a parameter, which the handler reads with [`Path`](crate::Path). A handler reads the
/// state of its router, such as the service of the domain, with [`State`](crate::State).
///
/// ```
/// use orbel::{Path, Resource, Router, State};
///
/// async fn list(State(names): State<Vec<String>>) -> Resource<Vec<String>> {
///     Resource(names)
/// }
///
/// async fn show(State(names): State<Vec<String>>, Path(index): Path<usize>) -> Resource<Option<String>> {
///     Resource(names.get(index).cloned())
/// }
///
/// let names = vec![String::from("Ada")];
/// let router: Router = Router::new().get("/names", list).get("/names/{index}", show).with_state(names);
/// ```
#[derive(Clone)]
pub struct Router<S = ()> {
    routes: Vec<Route<S>>,
}

/// One method of one path.
#[derive(Clone)]
pub(crate) struct Route<S = ()> {
    method: Method,
    path: String,
    service: MethodRouter<S>,
    describe: fn(&mut Operation<'_>),
    /// What the route does, in a few words.
    summary: Option<String>,
    /// Tells whether an agent can call it.
    tool: bool,
    /// Tells whether it answers only a client that has a session.
    private: bool,
}

impl<S: Clone + Send + Sync + 'static> Router<S> {
    /// A router without routes.
    #[must_use]
    pub const fn new() -> Self {
        Self { routes: Vec::new() }
    }

    /// Answers `GET path`, and `HEAD path` without the body. A `200` gets an `ETag`, unless it has one.
    #[must_use]
    pub fn get<T: 'static, D, H: Handler<T, S> + DescribeHandler<D>>(self, path: &str, handler: H) -> Self {
        let service = routing::get(handler).route_layer(from_fn(conditional::answer));

        self.route::<D, H>((Method::GET, path), service)
    }

    /// Answers `POST path`.
    #[must_use]
    pub fn post<T: 'static, D, H: Handler<T, S> + DescribeHandler<D>>(self, path: &str, handler: H) -> Self {
        self.route::<D, H>((Method::POST, path), routing::post(handler))
    }

    /// Answers `PUT path`.
    #[must_use]
    pub fn put<T: 'static, D, H: Handler<T, S> + DescribeHandler<D>>(self, path: &str, handler: H) -> Self {
        self.route::<D, H>((Method::PUT, path), routing::put(handler))
    }

    /// Answers `PATCH path`.
    #[must_use]
    pub fn patch<T: 'static, D, H: Handler<T, S> + DescribeHandler<D>>(self, path: &str, handler: H) -> Self {
        self.route::<D, H>((Method::PATCH, path), routing::patch(handler))
    }

    /// Answers `DELETE path`.
    #[must_use]
    pub fn delete<T: 'static, D, H: Handler<T, S> + DescribeHandler<D>>(self, path: &str, handler: H) -> Self {
        self.route::<D, H>((Method::DELETE, path), routing::delete(handler))
    }

    fn route<D, H: DescribeHandler<D>>(mut self, (method, path): (Method, &str), service: MethodRouter<S>) -> Self {
        let (path, describe) = (path.to_owned(), H::describe);
        self.routes.push(Route { method, path, service, describe, summary: None, tool: false, private: false });
        self
    }

    /// Says what the route declared just before does, for the `OpenAPI` document and the AI agents:
    /// `summary("List the users")`.
    #[must_use]
    pub fn summary(mut self, summary: &str) -> Self {
        self.routes.last_mut().into_iter().for_each(|route| route.summary = Some(summary.to_owned()));
        self
    }

    /// Makes the route declared just before a tool of `POST /mcp`, for AI agents, which read its
    /// [`summary`](Self::summary).
    ///
    /// A call goes through the middlewares, the extractors and the handler of the route, as its HTTP request does, with
    /// the `Authorization` of the agent.
    #[must_use]
    pub fn mcp(mut self) -> Self {
        self.routes.last_mut().into_iter().for_each(|route| route.tool = true);
        self
    }

    /// Answers the route declared just before only to a client that has a session, with `Authorization: Bearer <token>`
    /// or, with `SESSION_COOKIE=true`, the session cookie: `401` otherwise.
    ///
    /// Its handler reads the [`Session`](crate::Session). A request of the cookie that changes something sends the CSRF
    /// token of the session in `X-CSRF-Token`, `403` otherwise. An agent sees the tool only when it has a session.
    #[must_use]
    pub fn require_session(mut self) -> Self {
        self.routes.last_mut().into_iter().for_each(Route::require_session);
        self
    }

    /// Runs a middleware of tower, or one of [`axum::middleware::from_fn`], around the routes declared before it, as
    /// [`axum::Router::route_layer`] does. The last one added runs first.
    #[must_use]
    pub fn layer<L>(self, layer: L) -> Self
    where
        L: Layer<routing::Route> + Clone + Send + Sync + 'static,
        L::Service: Service<Request, Error = Infallible> + Clone + Send + Sync + 'static,
        <L::Service as Service<Request>>::Response: IntoResponse + 'static,
        <L::Service as Service<Request>>::Future: Send + 'static,
    {
        let around = |route: Route<S>| Route { service: route.service.route_layer(layer.clone()), ..route };

        Self { routes: self.routes.into_iter().map(around).collect() }
    }

    /// Runs a middleware around the routes whose path starts with a prefix.
    pub(crate) fn layer_under(self, prefix: &str, layer: &impl Fn(MethodRouter<S>) -> MethodRouter<S>) -> Self {
        let (inside, outside): (Vec<_>, Vec<_>) =
            self.routes.into_iter().partition(|route| route.path.starts_with(prefix));
        let layered = inside.into_iter().map(|route| Route { service: layer(route.service), ..route });

        Self { routes: outside.into_iter().chain(layered).collect() }
    }

    /// Adds the routes of another router.
    #[must_use]
    pub fn merge(mut self, other: Self) -> Self {
        self.routes.extend(other.routes);
        self
    }

    /// Adds the routes of another router under a prefix: `nest("/users", users)` serves its route `/` at `/users`.
    #[must_use]
    pub fn nest(mut self, prefix: &str, other: Self) -> Self {
        self.routes.extend(other.routes.into_iter().map(|route| route.under(prefix)));
        self
    }

    /// Gives the handlers their state, so that the router can join those of other domains.
    #[must_use]
    pub fn with_state<T>(self, state: S) -> Router<T> {
        Router { routes: self.routes.into_iter().map(|route| route.with_state(state.clone())).collect() }
    }
}

impl<S> Router<S> {
    pub(crate) fn routes(&self) -> &[Route<S>] {
        &self.routes
    }
}

impl Router {
    /// The router of Axum, which answers `404` and `405` as problem details.
    pub(crate) fn into_axum(self) -> std::result::Result<axum::Router, RouteError> {
        Paths::new(&self.routes)?;
        let router = self.routes.into_iter().fold(axum::Router::new(), Route::add_to);

        Ok(router.fallback(refuse_path).method_not_allowed_fallback(refuse_method))
    }
}

async fn refuse_path(uri: Uri) -> Problem {
    no_route(uri.path())
}

/// The answer on a path that does not take the method: `204` to `OPTIONS`, `405` to another one. Axum adds `Allow`.
pub(crate) async fn refuse_method(method: Method, uri: Uri) -> Result<NoContent> {
    if method == Method::OPTIONS {
        return Ok(NoContent);
    }

    let detail = format!("Method {method} is not allowed on \"{}\".", uri.path());
    Err(Problem::new(StatusCode::METHOD_NOT_ALLOWED, detail))
}

impl Route {
    fn add_to(router: axum::Router, route: Self) -> axum::Router {
        router.route(&route.path, route.service)
    }
}

impl<S: Clone + Send + Sync + 'static> Route<S> {
    fn under(self, prefix: &str) -> Self {
        let path = if self.path == "/" { prefix.to_owned() } else { format!("{prefix}{}", self.path) };

        Self { path, ..self }
    }

    fn with_state<T>(self, state: S) -> Route<T> {
        let Self { method, path, service, describe, summary, tool, private } = self;

        Route { method, path, service: service.with_state(state), describe, summary, tool, private }
    }

    fn require_session(&mut self) {
        self.private = true;
        self.service = self.service.clone().route_layer(from_fn(session::require));
    }
}

impl<S> Route<S> {
    pub(crate) const fn method(&self) -> &Method {
        &self.method
    }

    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    pub(crate) fn summary(&self) -> Option<&str> {
        self.summary.as_deref()
    }

    pub(crate) const fn is_tool(&self) -> bool {
        self.tool
    }

    pub(crate) const fn is_private(&self) -> bool {
        self.private
    }

    pub(crate) fn describe(&self, operation: &mut Operation<'_>) {
        (self.describe)(operation);

        if self.private {
            operation.secured();
        }
    }
}

impl<S: Clone + Send + Sync + 'static> Default for Router<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S> fmt::Debug for Router<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Router").field("routes", &self.routes).finish_non_exhaustive()
    }
}

impl<S> fmt::Debug for Route<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.method, self.path)
    }
}
