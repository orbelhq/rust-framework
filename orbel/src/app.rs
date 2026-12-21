use std::error::Error;
use std::future::ready;
use std::net::IpAddr;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Instant;
use std::{any, fmt};

use bytes::Bytes;
use futures_util::FutureExt;
use http::header::{ALLOW, CACHE_CONTROL, HeaderValue};
use http::{Method, StatusCode};
use http_body_util::BodyExt;
use hyper::body::Body;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
use tracing::Instrument;

use crate::config::Config;
use crate::extract::no_route;
use crate::handler::BoxFuture;
use crate::middleware::{Endpoint, LocalOnly, Middleware, Next, SharedMiddleware};
use crate::openapi::{Info, document};
use crate::outgoing::Outgoing;
use crate::path::RoutedPath;
use crate::problem::Problem;
use crate::proxy;
use crate::reply::{NoContent, Reply, Resource, Response, Result, json};
use crate::request::Request;
use crate::router::{Match, Route, RouteError, Router, Tree};

/// An API being declared: its routes by version, and the middlewares around them.
///
/// ```
/// use orbel::{App, Config, Resource, Result, Router};
///
/// async fn ping((): ()) -> Result<Resource<&'static str>> {
///     Ok(Resource("pong"))
/// }
///
/// let api = App::new(Config::default()).version(1, Router::new(()).get("/ping", ping)).build();
/// assert!(api.is_ok());
/// ```
#[derive(Debug)]
pub struct App {
    config: Config,
    router: Router<()>,
    info: Info,
}

impl App {
    /// An API without routes, but `GET /health`.
    #[must_use]
    pub fn new(config: Config) -> Self {
        let info = Info { title: String::from("API"), version: String::from("0.0.0") };

        Self { config, router: Router::new(()), info }
    }

    /// Names the API in its `OpenAPI` document: `info("Shop API", env!("CARGO_PKG_VERSION"))`.
    #[must_use]
    pub fn info(self, title: impl Into<String>, version: impl Into<String>) -> Self {
        Self { info: Info { title: title.into(), version: version.into() }, ..self }
    }

    /// Runs a middleware around every request, those that no route matches too. The first one added runs first.
    #[must_use]
    pub fn middleware(self, middleware: impl Middleware) -> Self {
        Self { router: self.router.middleware(middleware), ..self }
    }

    /// Serves the routes under `/v{number}`. A path without a version takes that of the `Accept-Version` header.
    #[must_use]
    pub fn version<S>(self, number: u32, router: Router<S>) -> Self {
        Self { router: self.router.nest(&format!("/v{number}"), router), ..self }
    }

    /// Serves the routes without a version.
    #[must_use]
    pub fn routes<S>(self, router: Router<S>) -> Self {
        Self { router: self.router.merge(router), ..self }
    }

    /// Checks the routes, and makes the API ready to answer.
    ///
    /// # Errors
    ///
    /// The first route that can never answer as it is written.
    pub fn build(self) -> std::result::Result<Api, RouteError> {
        let Self { config, router, info } = self;
        let (declared, routes) = router.into_parts();
        let openapi = Arc::new(document(&info, &routes));
        let middlewares = guard(&config).into_iter().chain(declared).collect();
        let shown = config.debug.then(|| documentation(&openapi));
        let tree = Tree::new(routes.into_iter().chain(shown.into_iter().flatten()))?;

        Ok(Api(Arc::new(Core { config, middlewares, tree, openapi })))
    }
}

/// An API ready to answer. Its clones share the same routes and state.
#[derive(Clone)]
pub struct Api(Arc<Core>);

struct Core {
    config: Config,
    middlewares: Vec<SharedMiddleware>,
    tree: Tree,
    openapi: Arc<Value>,
}

/// Refuses, in debug on a loopback address, a request of a web page that is not on localhost.
fn guard(config: &Config) -> Option<SharedMiddleware> {
    if config.debug && config.address.ip().is_loopback() { Some(Arc::new(LocalOnly)) } else { None }
}

/// The route of the document, which the document does not show.
fn documentation(openapi: &Arc<Value>) -> Vec<Route> {
    let (_, routes) = Router::new(Arc::clone(openapi)).get("/openapi.json", show_openapi).into_parts();

    routes
}

async fn show_openapi(openapi: Arc<Value>) -> Result<Response> {
    json(&*openapi)
}

/// Answers `GET /health`.
struct HealthCheck;

/// The body of `GET /health`.
#[derive(Serialize, JsonSchema)]
struct Health {
    status: &'static str,
}

impl Api {
    /// The settings of the API.
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.0.config
    }

    /// The `OpenAPI` 3.1 document of the routes. In debug, `GET /openapi.json` answers it.
    #[must_use]
    pub fn openapi(&self) -> &Value {
        &self.0.openapi
    }

    /// Answers one request of `peer`, the address of the connection. [`run`](Self::run) calls it for each request.
    pub async fn handle<B>(&self, request: http::Request<B>, peer: IpAddr) -> Response
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn Error + Send + Sync>>,
    {
        let client = proxy::client(peer, request.headers(), &self.0.config.trusted_proxies);
        let request = Request::new(request.map(|body| body.map_err(Into::into).boxed_unsync()), client);
        let outgoing = Outgoing::of(&request);
        let span =
            tracing::info_span!("request", id = ?outgoing.id(), method = %request.method(), path = request.path());
        let response = self.0.answer_logged(request).instrument(span).await;

        outgoing.finish(response)
    }
}

impl Core {
    /// Answers the request, and logs its status and duration at the debug level.
    async fn answer_logged(&self, request: Request) -> Response {
        let start = Instant::now();
        let answer = AssertUnwindSafe(self.answer_any(request)).catch_unwind().await;
        let response = answer
            .unwrap_or_else(|panic| Problem::internal(panic_message(panic.as_ref())).into_response(self.config.debug));

        tracing::debug!(status = response.status().as_u16(), duration = ?start.elapsed(), "answered");
        response
    }

    /// Answers `GET /health` before the middlewares, for a load balancer, and any other request through them.
    async fn answer_any(&self, request: Request) -> Response {
        let health = request.path() == "/health" && [Method::GET, Method::HEAD].contains(request.method());
        let way = if health { Next::new(&[], &HealthCheck) } else { Next::new(&self.middlewares, self) };

        way.with_debug(self.config.debug).run(request).await
    }

    async fn dispatch(&self, mut request: Request) -> Result<Response> {
        let path = RoutedPath::of(&request).ok_or_else(|| no_route(request.path()))?;

        match self.tree.find(request.method(), &path.segments) {
            Match::Route(route, parameters) => {
                request.matched(path.text, parameters);
                Ok(Next::new(route.middlewares(), route).with_debug(self.config.debug).run(request).await)
            }
            Match::OtherMethods(allowed) => other_method(&request, &allowed),
            Match::Nothing => Err(no_route(&path.text)),
        }
    }
}

impl Endpoint for Core {
    fn answer(&self, request: Request) -> BoxFuture<'_, Result<Response>> {
        Box::pin(self.dispatch(request))
    }
}

/// The answer on a path that does not take the method: `204` to `OPTIONS`, `405` to another one, with `Allow`.
fn other_method(request: &Request, allowed: &str) -> Result<Response> {
    let allow = HeaderValue::try_from(allowed).map_err(Problem::internal)?;
    let method = request.method();

    if method != Method::OPTIONS {
        let detail = format!("Method {method} is not allowed on \"{}\".", request.path());

        return Err(Problem::new(StatusCode::METHOD_NOT_ALLOWED, detail).with_header(ALLOW, allow));
    }

    let mut response = NoContent.reply()?;
    response.headers_mut().insert(ALLOW, allow);
    Ok(response)
}

impl Endpoint for HealthCheck {
    fn answer(&self, _: Request) -> BoxFuture<'_, Result<Response>> {
        let answer = Resource(Health { status: "ok" }).reply().map(never_stored);

        Box::pin(ready(answer))
    }
}

fn never_stored(mut response: Response) -> Response {
    response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// The message of a panic, for the log.
fn panic_message(panic: &(dyn any::Any + Send)) -> String {
    let text = panic.downcast_ref::<String>().map(String::as_str).or_else(|| panic.downcast_ref::<&str>().copied());

    format!("panic: {}", text.unwrap_or("unknown"))
}

impl fmt::Debug for Api {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Api").field("config", &self.0.config).finish_non_exhaustive()
    }
}
