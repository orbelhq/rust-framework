use std::fmt;
use std::sync::Arc;

use axum::Extension;
use axum::middleware::{from_fn, map_request};
use futures_util::future::OptionFuture;
use http::Method;
use serde_json::Value;
use tower::ServiceBuilder;
use tower_http::catch_panic::CatchPanicLayer;

use crate::app::App;
use crate::cache::Cache;
use crate::client::identified;
use crate::config::Config;
use crate::docs::documentation;
use crate::domain::StoreError;
use crate::extract::limited;
use crate::health::{Readiness, probes};
use crate::idempotency::Keys;
use crate::input::Contracts;
#[cfg(feature = "mcp")]
use crate::mcp::Toolbox;
use crate::middleware::{Hosts, own_hosts_only};
use crate::openapi::{Document, body_type, document, input, shows_resource};
use crate::outgoing::{ApiService, finished, panicked};
use crate::problem::explained;
use crate::router::{Paths, Route, RouteError, into_axum, refuse_method};
use crate::session::{DatabaseSessions, SessionGuard};
use crate::storage::{Seeds, Storage, seed};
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
    pub(crate) pending: Arc<[String]>,
    pub(crate) readiness: Readiness,
    pub(crate) seeds: Arc<Seeds>,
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

    /// The entries of the domains that answer nobody, such as `users::routes_v2`: [`App::versions`] does not open their
    /// version yet.
    #[must_use]
    pub fn pending(&self) -> &[String] {
        &self.pending
    }

    /// The tables of the API.
    #[must_use]
    pub const fn storage(&self) -> &Storage {
        &self.readiness.storage
    }

    /// Runs the seeds, and gives the number of rows that each one added. When a row is refused, none is stored.
    ///
    /// # Errors
    ///
    /// That of the first row refused, or when the database does not answer.
    pub async fn seed(&self) -> Result<Vec<(String, u32)>, StoreError> {
        seed(self.storage(), &self.seeds).await
    }

    /// Deletes what has expired and that nothing reads again: the entries of the cache, the sessions of
    /// [`DatabaseSessions`](crate::DatabaseSessions), then the answers of the [`idempotent`](Route::idempotent)
    /// routes. [`run`](Self::run) does it every hour, and `orbel cache prune` for an API that never stays up that long.
    ///
    /// # Errors
    ///
    /// When a file cannot be removed, or the database does not answer.
    pub async fn prune(&self) -> Result<(), StoreError> {
        let pruned = Cache::new(&self.config.cache_path).prune().await;

        let sessions = OptionFuture::from(self.readiness.sessions.as_ref().map(DatabaseSessions::purge)).await;
        let keys = OptionFuture::from(self.readiness.keys.as_ref().map(|(_, keys)| keys.delete_expired())).await;
        sessions.transpose()?;
        keys.transpose()?;

        Ok(pruned?)
    }

    /// The API as a service of tower, for a server of your own. The server gives the address of the connection as
    /// [`ConnectInfo<SocketAddr>`](axum::extract::ConnectInfo). [`run`](Self::run) does both.
    #[must_use]
    pub fn into_service(self) -> ApiService {
        self.service
    }
}

impl App {
    /// Checks the routes, and makes the API ready to answer.
    ///
    /// # Errors
    ///
    /// The first route that can never answer as it is written, or the first version whose deprecation makes no sense.
    pub fn build(mut self) -> Result<Api, RouteError> {
        let paths = self.checked()?;
        self.routes = self.deprecations.announce(self.routes)?;
        let Document { openapi, inputs, kinds } = document(&self.config, &self.routes)?;
        self.routes = self.routes.into_iter().map(|route| completed(&openapi, route)).collect();
        let endpoints = self.routes.iter().map(|route| Endpoint::new(route, input(&openapi, route))).collect();
        let answered = careful(into_axum(&self.routes, &kinds));
        #[cfg(feature = "mcp")]
        let (answered, paths) = Toolbox::new(&openapi, &self.routes, paths)?.beside(answered, self.config.debug);
        let (readiness, openapi) = (self.readiness(), Arc::new(openapi));
        let served = self.served(self.around(answered, Arc::new(inputs)), paths, &openapi);

        Ok(Api {
            service: finished(served, &self.config),
            config: Arc::new(self.config),
            openapi,
            endpoints,
            pending: self.versions.pending.into(),
            readiness,
            seeds: self.seeds.into(),
        })
    }

    /// The paths of the routes, once each of them can answer as it is written.
    fn checked(&self) -> Result<Paths, RouteError> {
        self.versions.check()?;
        let paths = Paths::new(&self.routes)?;
        self.routes.iter().try_for_each(Route::check)?;

        Ok(paths)
    }

    fn readiness(&self) -> Readiness {
        let first = self.routes.iter().find(|route| route.is_idempotent());
        let keys = first.map(|route| (route.to_string(), self.keys()));

        Readiness {
            storage: self.storage.clone(),
            keys,
            sessions: self.session_table.clone(),
            checks: self.checks.clone(),
        }
    }

    fn keys(&self) -> Keys {
        Keys::new(&self.storage, self.config.idempotency_lifetime)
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

        careful(known)
    }

    /// The routes, with those that answer before the middlewares and the check of the host: a load balancer calls the
    /// API by its address.
    fn served(&self, routes: axum::Router, paths: Paths, openapi: &Arc<Value>) -> axum::Router {
        let trusted = self.config.trusted_proxies.clone();
        let versions = ServiceBuilder::new()
            .map_request(move |request| identified(request, &trusted))
            .map_request(move |request| versioned(request, &paths))
            .map_response(explained)
            .service(routes);

        axum::Router::new()
            .merge(probes(self.readiness()))
            .merge(documentation(&self.config, openapi))
            .method_not_allowed_fallback(refuse_method)
            .fallback_service(versions)
    }
}

/// The routes, whose panics are answered.
fn careful(routes: axum::Router) -> axum::Router {
    routes.layer(CatchPanicLayer::custom(panicked))
}

/// The route, that knows the type of its body, and whose write answers the `ETag` that a `GET` gives when both show the
/// same resource.
fn completed(openapi: &Value, route: Route) -> Route {
    let body = body_type(openapi, &route);
    let route = route.taking(body);

    if shows_resource(openapi, &route) { route.showing_resource() } else { route }
}

impl fmt::Debug for Api {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Api").field("config", &self.config).finish_non_exhaustive()
    }
}
