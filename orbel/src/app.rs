use std::error::Error;
use std::fmt;
use std::sync::Arc;

use axum::Extension;
use axum::middleware::{from_fn, map_request, map_response};
use axum::response::Response;
use serde_json::Value;
use sqlx::migrate::Migrator;
use tower::ServiceBuilder;
use tower_http::catch_panic::CatchPanicLayer;
use tower_sessions_core::SessionStore;

use crate::api::{Api, Endpoint};
use crate::cache::Cache;
use crate::client::identified;
use crate::config::Config;
use crate::deprecation::Deprecation;
use crate::docs::documentation;
use crate::domain::DomainError;
use crate::extract::limited;
use crate::health::probes;
use crate::input::Contracts;
use crate::mcp::{Toolbox, input};
use crate::middleware::{Hosts, own_hosts_only};
use crate::openapi::{Document, document};
use crate::outgoing::{finished, panicked};
use crate::problem::with_shown_cause;
use crate::router::{Middleware, Paths, Route, RouteError, Routes, into_axum, refuse_method};
use crate::server::log;
use crate::session::{SessionGuard, Sessions};
use crate::storage::{Seed, Seeds, Storage, StorageError, seed};
use crate::upload::Uploads;
use crate::version::versioned;

/// A middleware put around the routes of an API.
type Around = Box<dyn Fn(axum::Router) -> axum::Router + Send + Sync>;

/// An API being declared: everything that it serves is read from here.
///
/// ```
/// use std::time::Duration;
///
/// use orbel::{App, Config, Resource, Routes, Throttle, get};
///
/// async fn ping() -> Resource<&'static str> {
///     Resource("pong")
/// }
///
/// fn pings(_: &App) -> Routes {
///     Routes::new([get("/ping", ping).summary("Tell that the API answers")])
/// }
///
/// pub fn api(config: Config) -> App {
///     App::new(config)
///         .layer(Throttle::new(60, Duration::from_mins(1)))
///         .version(1, pings)
/// }
/// # assert!(api(Config::default()).build().is_ok());
/// ```
///
/// Every API answers `GET /health`, and `GET /ready`: `503` when its database does not answer. A load balancer sends
/// requests to the instance only while it is ready. `GET /health` never looks at the database: an orchestrator that
/// restarts the API on a failure would restart it in vain. No middleware runs around them: let the proxy keep these
/// paths for the probes. In debug, `GET /docs` shows the routes and `GET /openapi.json` their document.
pub struct App {
    config: Config,
    storage: Storage,
    session_store: Option<Arc<dyn SessionStore>>,
    layers: Vec<Around>,
    routes: Vec<Route>,
    deprecations: Vec<Deprecation>,
    migrations: Option<Migrator>,
    seeds: Seeds,
}

impl App {
    /// An API without routes yet. The first query opens its database.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            storage: Storage::new(&config),
            config,
            session_store: None,
            layers: Vec::new(),
            routes: Vec::new(),
            deprecations: Vec::new(),
            migrations: None,
            seeds: Vec::new(),
        }
    }

    /// The settings of the API.
    #[must_use]
    pub const fn config(&self) -> &Config {
        &self.config
    }

    /// The tables of the API, for the service of a domain: `UserService::new(app.storage())`.
    #[must_use]
    pub const fn storage(&self) -> &Storage {
        &self.storage
    }

    /// The cache of the API.
    #[must_use]
    pub fn cache(&self) -> Cache {
        Cache::new(&self.config.cache_path)
    }

    /// The files that the clients send.
    #[must_use]
    pub fn uploads(&self) -> Uploads {
        Uploads::new(&self.config.upload_path)
    }

    /// The sessions of the clients, in the cache unless [`session_store`](Self::session_store) keeps them.
    #[must_use]
    pub fn sessions(&self) -> Sessions {
        Sessions::new(&self.config, self.session_store.clone())
    }

    /// Keeps the sessions in a store that several servers share, see [`Sessions`]: declare it before the versions.
    #[must_use]
    pub fn session_store(self, store: impl SessionStore) -> Self {
        Self { session_store: Some(Arc::new(store)), ..self }
    }

    /// Runs a middleware around every request, those that no route matches too. The first one declared is the
    /// outermost.
    ///
    /// The call of a tool passes them as a request to `/mcp`: guard some of the routes with a
    /// [`group`](Routes::group), never by their path here.
    #[must_use]
    pub fn layer(mut self, layer: impl Middleware) -> Self {
        self.layers.push(Box::new(move |routes| routes.layer(layer.clone())));
        self
    }

    /// Serves the routes of a domain under `/v{number}`: `version(1, users::routes)`, with a line for each domain.
    /// A path without a version takes that of the `Accept-Version` header.
    #[must_use]
    pub fn version(mut self, number: u32, routes: impl FnOnce(&Self) -> Routes) -> Self {
        let prefix = format!("/v{number}");
        let declared: Vec<_> = routes(&self).guarded().map(|route| route.under(&prefix)).collect();
        self.routes.extend(declared);
        self
    }

    /// Serves routes out of every version, such as the webhook of a provider.
    #[must_use]
    pub fn routes(mut self, routes: impl FnOnce(&Self) -> Routes) -> Self {
        let declared = routes(&self);
        self.routes.extend(declared.guarded());
        self
    }

    /// Announces that a version is deprecated since a day, and the day when it stops answering, if it is decided:
    /// `deprecate(1, "2026-12-20", Some("2027-07-01"))`. Each day starts at midnight UTC.
    ///
    /// Every answer of its routes then carries the header `Deprecation` (RFC 9745), and `Sunset` (RFC 8594). The
    /// version goes on answering after this day, until you remove it.
    #[must_use]
    pub fn deprecate(mut self, version: u32, since: &'static str, sunset: Option<&'static str>) -> Self {
        self.deprecations.push(Deprecation { version, since, sunset });
        self
    }

    /// The migrations of the project, `sqlx::migrate!("database/migrations")`, that `orbel migrate` applies. The start
    /// of the API never does: several instances start at once, and a deployment chooses when its tables change.
    #[must_use]
    pub fn migrations(self, migrations: Migrator) -> Self {
        Self { migrations: Some(migrations), ..self }
    }

    /// Adds the seeds of a domain, `async fn users(seeder: &mut Seeder) -> Result<(), DomainError>`, that
    /// `orbel db seed` runs in order.
    #[must_use]
    pub fn seeds(mut self, seeds: impl for<'run> Seed<'run> + 'static) -> Self {
        self.seeds.push(Box::new(seeds));
        self
    }

    /// Runs the seeds, and gives the number of rows that each one added. When a row is refused, none is stored.
    ///
    /// # Errors
    ///
    /// That of the first row refused, or when the database does not answer.
    pub async fn seed(&self) -> Result<Vec<(String, u32)>, DomainError> {
        seed(&self.storage, &self.seeds).await
    }

    /// The migrations declared, if any.
    #[must_use]
    pub const fn migrator(&self) -> Option<&Migrator> {
        self.migrations.as_ref()
    }

    /// Applies the migrations that the database has not applied yet.
    ///
    /// # Errors
    ///
    /// When a migration fails, or one that was applied has changed since.
    pub async fn migrate(&self) -> Result<(), StorageError> {
        match &self.migrations {
            Some(migrations) => self.storage.pool()?.migrate(migrations).await,
            None => Ok(()),
        }
    }

    /// Serves the API on the address of its configuration until an interrupt or, on Unix, a `SIGTERM`: see
    /// [`Api::run`]. It writes the log on the standard output, unless the project has set a subscriber of `tracing`.
    ///
    /// # Errors
    ///
    /// When the API cannot be [built](Self::build), its database does not answer, or the address cannot be listened on.
    pub async fn run(self) -> Result<(), Box<dyn Error + Send + Sync>> {
        log(self.config.log_level);
        let api = self.build()?;
        api.storage.pool()?.ping().await?;

        Ok(api.run().await?)
    }

    /// Checks the routes, and makes the API ready to answer.
    ///
    /// # Errors
    ///
    /// The first route that can never answer as it is written, or the first version whose deprecation makes no sense.
    pub fn build(mut self) -> Result<Api, RouteError> {
        let mut paths = Paths::new(&self.routes)?;
        self.routes = self.deprecations.iter().try_fold(self.routes, |routes, policy| policy.announce(routes))?;
        let Document { openapi, inputs, kinds } = document(&self.config, &self.routes)?;
        let openapi = Arc::new(openapi);
        let endpoints = self.routes.iter().map(|route| Endpoint::new(route, input(&openapi, route))).collect();
        let toolbox = Toolbox::new(&openapi, &self.routes, &mut paths)?;
        let answered = toolbox.beside(self.careful(into_axum(&self.routes, &kinds)));
        let service = finished(self.served(self.around(answered, Arc::new(inputs)), paths, &openapi));

        Ok(Api { service, config: Arc::new(self.config), openapi, endpoints, storage: self.storage })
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
            .layer(Extension(SessionGuard::new(self.sessions(), self.config.session_cookie)))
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
            .merge(probes(&self.storage))
            .merge(documentation(&self.config, openapi))
            .method_not_allowed_fallback(refuse_method)
            .fallback_service(versions)
    }
}

async fn show_cause(response: Response) -> Response {
    with_shown_cause(response)
}

impl fmt::Debug for App {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("App")
            .field("config", &self.config)
            .field("routes", &self.routes)
            .finish_non_exhaustive()
    }
}
