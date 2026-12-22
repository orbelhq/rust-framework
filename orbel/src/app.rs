use std::convert::Infallible;
use std::fmt;
use std::sync::Arc;

use axum::Extension;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::middleware::{from_fn, map_response};
use axum::response::IntoResponse;
use axum::routing::{self, Route};
use http::header::CACHE_CONTROL;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
use time::Date;
use tower::{Layer, Service, ServiceBuilder};
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::normalize_path::NormalizePathLayer;

use crate::api::Api;
use crate::client::identified;
use crate::config::Config;
use crate::deprecation::Deprecation;
use crate::docs::docs;
use crate::mcp::Toolbox;
use crate::middleware::local_only;
use crate::openapi::document;
use crate::outgoing::{finished, panicked};
use crate::problem::with_shown_cause;
use crate::reply::{Resource, json};
use crate::router::{Paths, RouteError, Router, refuse_method};
use crate::session::SessionGuard;
use crate::version::versioned;

/// The largest body read, 1 MB.
const MAX_BODY_BYTES: usize = 1 << 20;

/// A step that puts something around the routes of an API.
type Around = Arc<dyn Fn(axum::Router) -> axum::Router + Send + Sync>;

/// An API being declared: its routes by version, and the middlewares around them.
///
/// ```
/// use orbel::{App, Config, Resource, Router};
///
/// async fn ping() -> Resource<&'static str> {
///     Resource("pong")
/// }
///
/// let api = App::new(Config::default()).version(1, Router::new().get("/ping", ping)).build();
/// assert!(api.is_ok());
/// ```
pub struct App {
    config: Config,
    router: Router,
    layers: Vec<Around>,
    deprecations: Vec<Deprecation>,
}

/// The body of `GET /health`.
#[derive(Serialize, JsonSchema)]
struct Health {
    status: &'static str,
}

impl App {
    /// An API without routes, but `GET /health`.
    #[must_use]
    pub const fn new(config: Config) -> Self {
        Self { config, router: Router::new(), layers: Vec::new(), deprecations: Vec::new() }
    }

    /// Runs a middleware of tower, or one of [`axum::middleware::from_fn`], around every request, those that no route
    /// matches too. As with [`axum::Router::layer`], the last one added runs first.
    #[must_use]
    pub fn layer<L>(mut self, layer: L) -> Self
    where
        L: Layer<Route> + Clone + Send + Sync + 'static,
        L::Service: Service<Request> + Clone + Send + Sync + 'static,
        <L::Service as Service<Request>>::Response: IntoResponse + 'static,
        <L::Service as Service<Request>>::Error: Into<Infallible> + 'static,
        <L::Service as Service<Request>>::Future: Send + 'static,
    {
        self.layers.push(Arc::new(move |routes| routes.layer(layer.clone())));
        self
    }

    /// Serves the routes under `/v{number}`. A path without a version takes that of the `Accept-Version` header.
    #[must_use]
    pub fn version(self, number: u32, router: Router) -> Self {
        Self { router: self.router.nest(&format!("/v{number}"), router), ..self }
    }

    /// Announces that a version is deprecated since a day, and the day when it stops answering, if it is decided:
    /// `deprecate(1, date!(2026-12-20), Some(date!(2027-07-01)))`, with [`time::macros::date`]. Each day starts at
    /// midnight UTC.
    ///
    /// Every answer of its routes then carries the header `Deprecation` (RFC 9745), and `Sunset` (RFC 8594). The
    /// version goes on answering after this day, until you remove it.
    #[must_use]
    pub fn deprecate(mut self, version: u32, since: Date, sunset: Option<Date>) -> Self {
        self.deprecations.push(Deprecation { version, since, sunset });
        self
    }

    /// Serves the routes without a version.
    #[must_use]
    pub fn routes(self, router: Router) -> Self {
        Self { router: self.router.merge(router), ..self }
    }

    /// Checks the routes, and makes the API ready to answer.
    ///
    /// # Errors
    ///
    /// The first route that can never answer as it is written, or the first version whose deprecation makes no sense.
    pub fn build(self) -> Result<Api, RouteError> {
        let app = self.checked()?;
        let (openapi, inputs) = document(&app.config, app.router.routes())?;
        let shown = app.router.clone().merge(documentation(&app.config, &openapi));
        let toolbox = Toolbox::new(&openapi, shown.routes())?;
        let tools = toolbox.into_router(app.around(shown.clone().into_axum()?).layer(Extension(Arc::clone(&inputs))));
        let routes = app.around(shown.merge(tools).into_axum()?).layer(Extension(inputs));
        let service = finished(served(routes, &app.config));

        Ok(Api { service, config: Arc::new(app.config), openapi })
    }

    /// The API with well-formed routes, whose old versions announce their end.
    fn checked(mut self) -> Result<Self, RouteError> {
        Paths::new(self.router.routes())?;
        self.router = self.deprecations.iter().try_fold(self.router, |router, policy| policy.announce(router))?;

        Ok(self)
    }

    /// The routes behind the middlewares of the API, and those that every API has.
    fn around(&self, routes: axum::Router) -> axum::Router {
        let layered = self.layers.iter().fold(routes, |routes, layer| layer(routes));
        let guarded = if is_local(&self.config) { layered.layer(from_fn(local_only)) } else { layered };
        let answered = guarded
            .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
            .layer(Extension(SessionGuard::new(&self.config)))
            .layer(CatchPanicLayer::custom(panicked));

        if self.config.debug { answered.layer(map_response(show_cause)) } else { answered }
    }
}

async fn show_cause(response: axum::response::Response) -> axum::response::Response {
    with_shown_cause(response)
}

/// Tells whether only this computer may call the API: in debug, on a loopback address.
const fn is_local(config: &Config) -> bool {
    config.debug && config.address.ip().is_loopback()
}

/// The routes, with `GET /health` before the middlewares, for a load balancer.
fn served(routes: axum::Router, config: &Config) -> axum::Router {
    let trusted = config.trusted_proxies.clone();
    let versions = ServiceBuilder::new()
        .map_request(move |request| identified(request, &trusted))
        .map_request(versioned)
        .layer(NormalizePathLayer::trim_trailing_slash())
        .service(routes);

    axum::Router::new()
        .route("/health", routing::get(health))
        .method_not_allowed_fallback(refuse_method)
        .fallback_service(versions)
}

async fn health() -> impl IntoResponse {
    ([(CACHE_CONTROL, "no-store")], Resource(Health { status: "ok" }))
}

/// The routes of the document and of its page in debug, which the document does not show.
fn documentation(config: &Config, openapi: &Arc<Value>) -> Router {
    let shown = Router::new().get("/openapi.json", show_openapi).with_state(Arc::clone(openapi)).merge(docs());

    if config.debug { shown } else { Router::new() }
}

async fn show_openapi(State(openapi): State<Arc<Value>>) -> axum::response::Response {
    json(&*openapi).into_response()
}

impl fmt::Debug for App {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("App")
            .field("config", &self.config)
            .field("router", &self.router)
            .finish_non_exhaustive()
    }
}
