use std::convert::Infallible;
use std::fmt;
use std::sync::Arc;

use axum::Extension;
use axum::extract::{Request, State};
use axum::middleware::{from_fn, map_request, map_response};
use axum::response::IntoResponse;
use axum::routing::{self, Route};
use http::StatusCode;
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
use crate::extract::limited;
use crate::input::Contracts;
use crate::mcp::Toolbox;
use crate::middleware::{Hosts, own_hosts_only};
use crate::openapi::document;
use crate::outgoing::{ApiService, finished, panicked};
use crate::problem::{Problem, with_shown_cause};
use crate::reply::{Resource, json};
use crate::router::{Paths, RouteError, Router, refuse_method};
use crate::session::SessionGuard;
use crate::storage::Storage;
use crate::version::versioned;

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
    /// What must answer for the API to be ready.
    storage: Option<Storage>,
}

/// The body of `GET /health` and `GET /ready`.
#[derive(Serialize, JsonSchema)]
struct Health {
    status: &'static str,
}

impl App {
    /// An API without routes, but `GET /health`.
    #[must_use]
    pub const fn new(config: Config) -> Self {
        Self { config, router: Router::new(), layers: Vec::new(), deprecations: Vec::new(), storage: None }
    }

    /// Answers `GET /ready` too, before the middlewares: `200` when the storage answers, `503` when its database is
    /// down, or when the folder of its JSON files takes no file.
    ///
    /// A load balancer sends requests to the instance only while it is ready. `GET /health` never looks at the
    /// database: an orchestrator that restarts the API on a failure would restart it in vain. Each call takes a
    /// connection, or creates a file and deletes it, and no `Throttle` counts it: let the proxy keep the path for the
    /// probes.
    #[must_use]
    pub fn ready(mut self, storage: &Storage) -> Self {
        self.storage = Some(storage.clone());
        self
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
        let service = app.service(shown.merge(tools), inputs)?;

        Ok(Api { service, config: Arc::new(app.config), openapi })
    }

    /// All the routes, behind what every request goes through.
    fn service(&self, router: Router, inputs: Arc<Contracts>) -> Result<ApiService, RouteError> {
        let paths = Paths::new(router.routes())?;
        let layered = self.around(router.into_axum()?).layer(Extension(inputs));

        Ok(finished(served(layered, paths, &self.config, self.storage.clone())))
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
        let answered = layered
            .layer(from_fn(own_hosts_only))
            .layer(Extension(Hosts::new(&self.config)))
            .layer(map_request(limited))
            .layer(Extension(SessionGuard::new(&self.config)))
            .layer(CatchPanicLayer::custom(panicked));

        if self.config.debug { answered.layer(map_response(show_cause)) } else { answered }
    }
}

async fn show_cause(response: axum::response::Response) -> axum::response::Response {
    with_shown_cause(response)
}

/// The routes, with `GET /health` and `GET /ready` before the middlewares and the check of the host: a load balancer
/// calls the API by its address.
fn served(routes: axum::Router, paths: Paths, config: &Config, storage: Option<Storage>) -> axum::Router {
    let trusted = config.trusted_proxies.clone();
    let versions = ServiceBuilder::new()
        .map_request(move |request| identified(request, &trusted))
        .map_request(move |request| versioned(request, &paths))
        .layer(NormalizePathLayer::trim_trailing_slash())
        .service(routes);

    axum::Router::new()
        .route("/health", routing::get(health))
        .merge(storage.map(readiness).unwrap_or_default())
        .method_not_allowed_fallback(refuse_method)
        .fallback_service(versions)
}

/// The route `GET /ready` of an API that needs this storage.
fn readiness(storage: Storage) -> axum::Router {
    axum::Router::new().route("/ready", routing::get(ready)).with_state(storage)
}

async fn health() -> impl IntoResponse {
    ([(CACHE_CONTROL, "no-store")], Resource(Health { status: "ok" }))
}

async fn ready(State(storage): State<Storage>) -> Result<impl IntoResponse, Problem> {
    let down = |error| Problem::new(StatusCode::SERVICE_UNAVAILABLE, "The storage does not answer.").with_cause(error);
    storage.ping().await.map_err(down)?;

    Ok(health().await)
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
