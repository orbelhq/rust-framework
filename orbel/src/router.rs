mod tree;

use std::fmt;
use std::sync::Arc;

use http::Method;

use crate::conditional::Validator;
use crate::handler::{BoxFuture, Handler};
use crate::middleware::{Endpoint, Middleware, SharedMiddleware};
use crate::openapi::Operation;
use crate::reply::{Response, Result};
use crate::request::Request;
use crate::session::SessionGuard;

pub use tree::RouteError;
pub(crate) use tree::{Match, Tree};

/// A handler with its state, its arguments read from the request.
type Answer = Arc<dyn Fn(Request) -> BoxFuture<'static, Result<Response>> + Send + Sync>;

/// The routes of a domain, whose handlers all receive the same state first, such as the service of the domain.
///
/// A segment `{name}` of a path is a parameter, which the handler reads with [`Path`](crate::Path).
///
/// ```
/// use orbel::{Path, Resource, Result, Router};
///
/// async fn list(names: Vec<String>) -> Result<Resource<Vec<String>>> {
///     Ok(Resource(names))
/// }
///
/// async fn show(names: Vec<String>, Path(index): Path<usize>) -> Result<Resource<Option<String>>> {
///     Ok(Resource(names.get(index).cloned()))
/// }
///
/// let router = Router::new(vec![String::from("Ada")]).get("/names", list).get("/names/{index}", show);
/// ```
pub struct Router<S> {
    state: S,
    routes: Vec<Route>,
    middlewares: Vec<SharedMiddleware>,
}

/// One method of one path.
pub(crate) struct Route {
    method: Method,
    path: String,
    /// The parameters that the handler takes.
    taken: usize,
    answer: Answer,
    describe: fn(&mut Operation<'_>),
    /// What the route does, in a few words.
    summary: Option<String>,
    /// Tells whether an agent can call it.
    tool: bool,
    /// Tells whether it answers only a client that has a session.
    private: bool,
    middlewares: Vec<SharedMiddleware>,
}

impl<S: Clone + Send + Sync + 'static> Router<S> {
    /// A router without routes, whose handlers receive a clone of `state`.
    #[must_use]
    pub const fn new(state: S) -> Self {
        Self { state, routes: Vec::new(), middlewares: Vec::new() }
    }

    /// Answers `GET path`, and `HEAD path` without the body.
    #[must_use]
    pub fn get<A>(self, path: &str, handler: impl Handler<S, A>) -> Self {
        self.route(Method::GET, path, handler)
    }

    /// Answers `POST path`.
    #[must_use]
    pub fn post<A>(self, path: &str, handler: impl Handler<S, A>) -> Self {
        self.route(Method::POST, path, handler)
    }

    /// Answers `PUT path`.
    #[must_use]
    pub fn put<A>(self, path: &str, handler: impl Handler<S, A>) -> Self {
        self.route(Method::PUT, path, handler)
    }

    /// Answers `PATCH path`.
    #[must_use]
    pub fn patch<A>(self, path: &str, handler: impl Handler<S, A>) -> Self {
        self.route(Method::PATCH, path, handler)
    }

    /// Answers `DELETE path`.
    #[must_use]
    pub fn delete<A>(self, path: &str, handler: impl Handler<S, A>) -> Self {
        self.route(Method::DELETE, path, handler)
    }

    fn route<A, H: Handler<S, A>>(mut self, method: Method, path: &str, handler: H) -> Self {
        let state = self.state.clone();
        let answer: Answer = Arc::new(move |request| handler.call(state.clone(), request));
        let (path, taken, describe) = (path.to_owned(), H::PARAMETERS, H::describe);
        self.routes.push(Route {
            method,
            path,
            taken,
            answer,
            describe,
            summary: None,
            tool: false,
            private: false,
            middlewares: Vec::new(),
        });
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
        self.routes.last_mut().into_iter().for_each(|route| route.private = true);
        self
    }

    /// Runs a middleware around every route of this router, those added later too. The first one added runs first.
    #[must_use]
    pub fn middleware(mut self, middleware: impl Middleware) -> Self {
        self.middlewares.push(Arc::new(middleware));
        self
    }

    /// Adds the routes of another router, which keep their own state and middlewares.
    #[must_use]
    pub fn merge<T>(self, other: Router<T>) -> Self {
        self.nest("", other)
    }

    /// Adds the routes of another router under a prefix: `nest("/admin", stats)`.
    #[must_use]
    pub fn nest<T>(mut self, prefix: &str, other: Router<T>) -> Self {
        self.routes.extend(other.into_routes().map(|route| route.under(prefix)));
        self
    }
}

impl<S> Router<S> {
    /// The middlewares of the router and its routes, each with its own middlewares only.
    pub(crate) fn into_parts(self) -> (Vec<SharedMiddleware>, Vec<Route>) {
        (self.middlewares, self.routes)
    }

    /// The routes, each with the middlewares of its router around its own.
    fn into_routes(self) -> impl Iterator<Item = Route> {
        let outer = self.middlewares;

        self.routes.into_iter().map(move |route| route.within(&outer))
    }
}

impl Route {
    fn under(mut self, prefix: &str) -> Self {
        self.path.insert_str(0, prefix);
        self
    }

    fn within(mut self, outer: &[SharedMiddleware]) -> Self {
        self.middlewares.splice(0..0, outer.iter().cloned());
        self
    }

    /// The route behind the guard when it needs a session, after its own middlewares.
    pub(crate) fn guarded(mut self, guard: &SessionGuard) -> Self {
        self.middlewares.extend(self.private.then(|| -> SharedMiddleware { Arc::new(guard.clone()) }));
        self
    }

    pub(crate) fn middlewares(&self) -> &[SharedMiddleware] {
        &self.middlewares
    }
}

impl Route {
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

    async fn respond(&self, request: Request) -> Result<Response> {
        let validator = Validator::of(&request);
        let response = (self.answer)(request).await?;

        match validator {
            Some(validator) => Ok(validator.answer(response)),
            None => Ok(response),
        }
    }
}

impl Endpoint for Route {
    fn answer(&self, request: Request) -> BoxFuture<'_, Result<Response>> {
        Box::pin(self.respond(request))
    }
}

impl<S> fmt::Debug for Router<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Router").field("routes", &self.routes).finish_non_exhaustive()
    }
}

impl fmt::Debug for Route {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.method, self.path)
    }
}
