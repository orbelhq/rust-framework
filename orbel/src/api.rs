use std::fmt;
use std::sync::Arc;

use axum::Extension;
use axum::middleware::{from_fn, map_request, map_response};
use axum::response::Response;
use http::Method;
use serde_json::Value;
use tower::ServiceBuilder;
use tower_http::catch_panic::CatchPanicLayer;

use crate::app::App;
use crate::cache::Cache;
use crate::client::identified;
use crate::config::Config;
use crate::docs::documentation;
use crate::domain::DomainError;
use crate::extract::limited;
use crate::health::{Checks, Fault, probes};
use crate::idempotency::Keys;
use crate::input::Contracts;
use crate::mcp::{Toolbox, input};
use crate::middleware::{Hosts, own_hosts_only};
use crate::openapi::{Document, body_type, document, shows_resource};
use crate::outgoing::{ApiService, finished, panicked};
use crate::problem::with_shown_cause;
use crate::router::{Paths, Route, RouteError, into_axum, refuse_method};
use crate::session::SessionGuard;
use crate::storage::{Seeds, Storage, StorageError, seed};
use crate::version::versioned;

/// A route that an [`Api`] answers, for a list of them such as that of `orbel routes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// Its method.
    pub method: Method,
    /// Its path, such as `/v1/users/{id}`.
    pub path: String,
    /// The function that answers it, such as `app::users::handlers::show`.
    pub handler: &'static str,
    /// What it does, empty when the route does not say.
    pub summary: String,
    /// Whether an AI agent can call it with `POST /mcp`.
    pub is_tool: bool,
    /// The JSON Schema of its input: the parameters of its path and of its query string, and the fields of its body.
    pub input: Value,
}

impl Endpoint {
    pub(crate) fn new(route: &Route, input: Value) -> Self {
        Self {
            method: route.method().clone(),
            path: route.path().to_string(),
            handler: route.handler(),
            summary: route.summary_text().unwrap_or_default().to_owned(),
            is_tool: route.is_tool(),
            input,
        }
    }
}

/// An API ready to answer. Its clones share the same routes and state.
#[derive(Clone)]
pub struct Api {
    pub(crate) service: ApiService,
    pub(crate) config: Arc<Config>,
    pub(crate) openapi: Arc<Value>,
    pub(crate) endpoints: Arc<[Endpoint]>,
    pub(crate) storage: Storage,
    /// The first idempotent route, when there is one, and the keys of them all.
    keys: Option<(String, Keys)>,
    pub(crate) seeds: Arc<Seeds>,
    checks: Checks,
}

impl Api {
    /// The settings of the API.
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// The `OpenAPI` 3.1 document of the routes. In debug, `GET /openapi.json` answers it.
    #[must_use]
    pub fn openapi(&self) -> &Value {
        &self.openapi
    }

    /// The routes, in the order of their declaration.
    #[must_use]
    pub fn endpoints(&self) -> &[Endpoint] {
        &self.endpoints
    }

    /// The tables of the API.
    #[must_use]
    pub const fn storage(&self) -> &Storage {
        &self.storage
    }

    /// Runs the seeds, and gives the number of rows that each one added. When a row is refused, none is stored.
    ///
    /// # Errors
    ///
    /// That of the first row refused, or when the database does not answer.
    pub async fn seed(&self) -> Result<Vec<(String, u32)>, DomainError> {
        seed(&self.storage, &self.seeds).await
    }

    /// Deletes what has expired and that nothing reads again: the entries of the cache, then the answers of the
    /// [`idempotent`](Route::idempotent) routes. [`run`](Self::run) does it every hour, and `orbel cache prune`
    /// for an API that never stays up that long.
    ///
    /// # Errors
    ///
    /// When a file cannot be removed, or the database does not answer.
    pub async fn prune(&self) -> Result<(), DomainError> {
        let pruned = Cache::new(&self.config.cache_path).prune().await;

        if let Some((_, keys)) = &self.keys {
            keys.delete_expired().await?;
        }

        Ok(pruned?)
    }

    /// Tells whether the API can answer: its database does, has the table of the keys when a route needs it, and what
    /// the API checks does too.
    pub(crate) async fn open(&self) -> Result<(), Fault> {
        self.storage.pool()?.ping().await?;
        self.check_keys().await?;

        self.checks.run().await
    }

    async fn check_keys(&self) -> Result<(), Fault> {
        let Some((route, keys)) = &self.keys else { return Ok(()) };

        keys.check().await.map_err(|error| no_keys(route, &error).into())
    }

    /// The API as a service of tower, for a server of your own. The server gives the address of the connection as
    /// [`ConnectInfo<SocketAddr>`](axum::extract::ConnectInfo). [`run`](Self::run) does both.
    #[must_use]
    pub fn into_service(self) -> ApiService {
        self.service
    }
}

/// Why an API with an idempotent route does not start.
fn no_keys(route: &str, error: &StorageError) -> String {
    format!(
        "the route `{route}` is idempotent and needs the table `idempotency_keys`: cargo orbel make migration \
         idempotency, then cargo orbel migrate ({error})"
    )
}

impl App {
    /// Checks the routes, and makes the API ready to answer.
    ///
    /// # Errors
    ///
    /// The first route that can never answer as it is written, or the first version whose deprecation makes no sense.
    pub fn build(mut self) -> Result<Api, RouteError> {
        let mut paths = Paths::new(&self.routes)?;
        self.routes.iter().try_for_each(Route::check)?;
        self.routes = self.deprecations.announce(self.routes)?;
        let Document { openapi, inputs, kinds } = document(&self.config, &self.routes)?;
        self.routes = self.routes.into_iter().map(|route| completed(&openapi, route)).collect();
        let openapi = Arc::new(openapi);
        let endpoints = self.routes.iter().map(|route| Endpoint::new(route, input(&openapi, route))).collect();
        let tools = Toolbox::new(&openapi, &self.routes, &mut paths)?;
        let answered = tools.beside(self.careful(into_axum(&self.routes, &kinds)));

        Ok(Api {
            service: finished(self.served(self.around(answered, Arc::new(inputs)), paths, &openapi), &self.config),
            keys: self.routes.iter().find(|route| route.is_idempotent()).map(|route| (route.to_string(), self.keys())),
            config: Arc::new(self.config),
            openapi,
            endpoints,
            storage: self.storage,
            seeds: self.seeds.into(),
            checks: self.checks,
        })
    }

    fn keys(&self) -> Keys {
        Keys::new(&self.storage, self.config.idempotency_lifetime)
    }

    /// The routes, whose panics are answered, and whose errors show their cause in debug.
    fn careful(&self, routes: axum::Router) -> axum::Router {
        let caught = routes.layer(CatchPanicLayer::custom(panicked));

        if self.config.debug { caught.layer(map_response(show_cause)) } else { caught }
    }

    /// The routes behind the middlewares of the API, and those that every API has.
    fn around(&self, routes: axum::Router, inputs: Arc<Contracts>) -> axum::Router {
        let layered = self.layers.iter().rev().fold(routes, |routes, layer| layer(routes));
        let known = layered
            .layer(from_fn(own_hosts_only))
            .layer(Extension(Hosts::new(&self.config)))
            .layer(map_request(limited))
            .layer(Extension(self.config.timeouts))
            .layer(Extension(SessionGuard::new(self.sessions(), self.config.session_cookie)))
            .layer(Extension(self.keys()))
            .layer(Extension(inputs));

        self.careful(known)
    }

    /// The routes, with those that answer before the middlewares and the check of the host: a load balancer calls the
    /// API by its address.
    fn served(&self, routes: axum::Router, paths: Paths, openapi: &Arc<Value>) -> axum::Router {
        let trusted = self.config.trusted_proxies.clone();
        let versions = ServiceBuilder::new()
            .map_request(move |request| identified(request, &trusted))
            .map_request(move |request| versioned(request, &paths))
            .service(routes);

        axum::Router::new()
            .merge(probes(&self.storage, &self.checks))
            .merge(documentation(&self.config, openapi))
            .method_not_allowed_fallback(refuse_method)
            .fallback_service(versions)
    }
}

/// The route, that knows the type of its body, and whose write answers the `ETag` that a `GET` gives when both show the
/// same resource.
fn completed(openapi: &Value, route: Route) -> Route {
    let body = body_type(openapi, &route);
    let route = route.taking(body);

    if shows_resource(openapi, &route) { route.showing_resource() } else { route }
}

async fn show_cause(response: Response) -> Response {
    with_shown_cause(response)
}

impl fmt::Debug for Api {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Api").field("config", &self.config).finish_non_exhaustive()
    }
}
