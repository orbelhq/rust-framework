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
use crate::mcp::{Call, Received, Toolbox};
use crate::middleware::{Endpoint, Next, SharedMiddleware};
use crate::outgoing::Outgoing;
use crate::path::RoutedPath;
use crate::problem::Problem;
use crate::proxy;
use crate::reply::{NoContent, Reply, Resource, Response, Result};
use crate::request::Request;
use crate::router::{Match, Tree};
use crate::session::SessionGuard;

/// An API ready to answer. Its clones share the same routes and state.
#[derive(Clone)]
pub struct Api(Arc<Core>);

/// What the clones of an API share.
pub(crate) struct Core {
    pub(crate) config: Config,
    pub(crate) middlewares: Vec<SharedMiddleware>,
    pub(crate) tree: Tree,
    pub(crate) toolbox: Toolbox,
    pub(crate) openapi: Arc<Value>,
    pub(crate) guard: SessionGuard,
}

/// Answers `GET /health`.
struct HealthCheck;

/// The body of `GET /health`.
#[derive(Serialize, JsonSchema)]
struct Health {
    status: &'static str,
}

impl Api {
    pub(crate) fn new(core: Core) -> Self {
        Self(Arc::new(core))
    }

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

impl Core {
    /// Answers a message of an AI agent.
    async fn serve_tools(&self, mut request: Request) -> Result<Response> {
        let claim = self.guard.claim(&request);
        let signed_in = self.guard.knows(claim).await?;

        match self.toolbox.receive(&mut request, signed_in).await? {
            Received::Answered(answer) => answer,
            Received::Call(call) => self.call_tool(*call).await,
        }
    }

    /// Sends the request of a tool through the middlewares again, so that one that guards a path sees that of the tool.
    async fn call_tool(&self, call: Call) -> Result<Response> {
        let Call { id, route, request } = call;

        if !self.leads_to(&route, &request) {
            return self.toolbox.finish(id.as_ref(), None);
        }

        let response = Next::new(&self.middlewares, self).with_debug(self.config.debug).run(request).await;
        self.toolbox.finish(id.as_ref(), Some(&response))
    }

    fn leads_to(&self, declared: &str, request: &Request) -> bool {
        let path = RoutedPath::of(request);
        let found = path.as_ref().map(|path| self.tree.find(request.method(), &path.segments));

        matches!(found, Some(Match::Route(route, _)) if route.path() == declared)
    }
}

impl Endpoint for Core {
    fn answer(&self, request: Request) -> BoxFuture<'_, Result<Response>> {
        if self.toolbox.serves(request.path()) {
            return Box::pin(self.serve_tools(request));
        }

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
