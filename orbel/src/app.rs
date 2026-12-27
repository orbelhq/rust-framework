use std::any::Any;
use std::error::Error;
use std::fmt;
use std::sync::Arc;

use sqlx::migrate::Migrator;
use tower_sessions_core::SessionStore;

use crate::cache::Cache;
use crate::config::Config;
use crate::deprecation::{Deprecation, Deprecations};
use crate::domains::{Versions, under};
use crate::health::{Checks, Fault};
use crate::router::{Middleware, Route, Routes};
use crate::server::log;
use crate::session::{DatabaseSessions, Sessions};
use crate::storage::{Seed, Seeds, Storage, StorageError};
use crate::upload::Uploads;

/// A middleware put around the routes of an API.
pub(crate) type Around = Box<dyn Fn(axum::Router) -> axum::Router + Send + Sync>;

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
/// Every API answers `GET /health`, and `GET /ready`: `503` when its database, or what it [checks](Self::checks), does
/// not answer, or when the table of its [`idempotent`](Route::idempotent) routes is missing. A load balancer sends
/// requests to the instance only while it is ready. `GET /health` never looks at the database: an orchestrator that
/// restarts the API on a failure would restart it in vain. A database that only reads, as during a failover, leaves the
/// API ready for its reads: `GET /ready` then says `"database":"read_only"`, and the writes get `503`. No middleware
/// runs around them: let the proxy keep these paths for the probes. In debug, `GET /docs` shows the routes and
/// `GET /openapi.json` their document.
pub struct App {
    pub(crate) config: Config,
    pub(crate) storage: Storage,
    session_store: Option<Arc<dyn SessionStore>>,
    /// That store, when it is the table of the core, for its expired rows.
    pub(crate) session_table: Option<DatabaseSessions>,
    pub(crate) layers: Vec<Around>,
    pub(crate) routes: Vec<Route>,
    pub(crate) versions: Versions,
    pub(crate) deprecations: Deprecations,
    migrations: Option<Migrator>,
    pub(crate) seeds: Seeds,
    pub(crate) checks: Checks,
}

impl App {
    /// An API without routes yet. The first query opens its database.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            storage: Storage::new(&config),
            config,
            session_store: None,
            session_table: None,
            layers: Vec::new(),
            routes: Vec::new(),
            versions: Versions::default(),
            deprecations: Deprecations::default(),
            migrations: None,
            seeds: Vec::new(),
            checks: Checks::default(),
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
        let session_table = (&store as &dyn Any).downcast_ref::<DatabaseSessions>().cloned();

        Self { session_store: Some(Arc::new(store)), session_table, ..self }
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

    /// Serves routes under `/v{number}`, for an API whose domains have no folder: [`project!`](crate::project) serves
    /// those of a project. A path without a version takes that of the `Accept-Version` header.
    #[must_use]
    pub fn version(mut self, number: u32, routes: impl FnOnce(&Self) -> Routes) -> Self {
        let declared = routes(&self);
        self.routes.extend(under(number, declared));
        self.versions.name(number);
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
        self.deprecations.add(Deprecation { version, since, sunset });
        self
    }

    /// Links the page that explains the end of a deprecated version, in the header `Link` of its answers:
    /// `deprecation_link(1, "https://example.com/changes/v2")`.
    #[must_use]
    pub fn deprecation_link(mut self, version: u32, page: &'static str) -> Self {
        self.deprecations.link(version, page);
        self
    }

    /// The migrations of the project, `sqlx::migrate!("src/database/migrations")`, that `orbel migrate` applies. The
    /// start of the API never does: several instances start at once, and a deployment chooses when its tables change.
    #[must_use]
    pub fn migrations(self, migrations: Migrator) -> Self {
        Self { migrations: Some(migrations), ..self }
    }

    /// Adds the seeds of a domain, `async fn users(seeder: &mut Seeder) -> Result<(), StoreError>`, that
    /// `orbel db seed` runs in order: `orbel make seed` adds each one.
    #[must_use]
    pub fn seeds(mut self, seeds: impl for<'run> Seed<'run> + 'static) -> Self {
        self.seeds.push(Box::new(seeds));
        self
    }

    /// Adds what the API needs besides its database: `checks(ping_queue)`, for an `async fn ping_queue() -> Result<(),
    /// QueueError>`, or a closure that returns such a future.
    ///
    /// The API does not [`run`](Self::run) while one fails, and `GET /ready` answers `503` for as long as it does, or
    /// when they take more than 5 seconds together. A [`Throttle`](crate::Throttle) with a shared counter is one of
    /// them: see [`Throttle::check`](crate::Throttle::check).
    #[must_use]
    pub fn checks<E: Into<Fault> + 'static, Asked>(mut self, check: impl Fn() -> Asked + Send + Sync + 'static) -> Self
    where
        Asked: Future<Output = Result<(), E>> + Send + 'static,
    {
        self.checks.add(check);
        self
    }

    /// The migrations declared, if any.
    #[must_use]
    pub const fn migrator(&self) -> Option<&Migrator> {
        self.migrations.as_ref()
    }

    /// Applies the migrations that the database has not applied yet, as [`Pool::migrate`](crate::Pool::migrate) says.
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
    /// [`Api::run`](crate::Api::run). It writes the log on the standard output, unless the project has set a subscriber
    /// of `tracing`.
    ///
    /// # Errors
    ///
    /// When the API cannot be [built](Self::build), its database or what it [checks](Self::checks) does not answer, the
    /// table for the keys of its idempotent routes is missing, or the address cannot be listened on.
    pub async fn run(self) -> Result<(), Box<dyn Error + Send + Sync>> {
        log(self.config.log_level);
        let api = self.build()?;
        api.readiness.check().await?;

        Ok(api.run().await?)
    }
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
