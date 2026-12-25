use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::response::IntoResponse;
use axum::routing::get;
use futures_util::TryFutureExt;
use futures_util::future::BoxFuture;
use http::StatusCode;
use http::header::CACHE_CONTROL;
use serde::Serialize;
use tokio::sync::Mutex;
use tokio::time::error::Elapsed;
use tokio::time::{Instant, timeout};

use crate::idempotency::Keys;
use crate::problem::Problem;
use crate::reply::Resource;
use crate::session::DatabaseSessions;
use crate::storage::{Storage, StorageError};

/// What the API needs to answer.
#[derive(Clone)]
pub(crate) struct Readiness {
    pub(crate) storage: Storage,
    /// The first idempotent route, when there is one, and the keys of them all.
    pub(crate) keys: Option<(String, Keys)>,
    /// The table of the sessions, when the core keeps them in one.
    pub(crate) sessions: Option<DatabaseSessions>,
    pub(crate) checks: Checks,
}

impl Readiness {
    /// Refuses when the database, or what the API checks, does not answer.
    pub(crate) async fn check(&self) -> Result<(), Fault> {
        self.stored().await?;

        self.checks.run().await
    }

    /// What the probes tell.
    async fn outcome(&self) -> Outcome {
        let access = self.stored().await.map_err(|fault| ("The storage is not ready.", fault.into()))?;
        self.checks.run().await.map_err(|fault| ("What the API needs does not answer.", fault.into()))?;

        Ok(access)
    }

    /// What the database accepts. Refuses one that does not answer, or that misses the table of the keys when a route
    /// needs it.
    async fn stored(&self) -> Result<Access, Fault> {
        let access = if self.storage.pool()?.writes().await? { Access::ReadWrite } else { Access::ReadOnly };

        if let Some((route, keys)) = &self.keys {
            keys.check().await.map_err(|error| no_keys(route, &error))?;
        }

        Ok(access)
    }
}

/// Why an API with an idempotent route is not ready.
fn no_keys(route: &str, error: &StorageError) -> String {
    format!(
        "the route `{route}` is idempotent and needs the table `idempotency_keys`: cargo orbel make migration \
         idempotency, then cargo orbel migrate ({error})"
    )
}

/// What the database accepts. An API whose database only reads, as during a failover, stays ready: its reads answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    ReadWrite,
    ReadOnly,
}

impl Access {
    /// Tells the log that the database accepts something else than before.
    fn log(self) {
        match self {
            Self::ReadWrite => tracing::info!("the database accepts writes again"),
            Self::ReadOnly => tracing::warn!("the database only reads: every write answers 503"),
        }
    }
}

/// Why something that the API needs does not answer.
pub(crate) type Fault = Box<dyn Error + Send + Sync>;

/// Asks something that the API needs, such as a queue, whether it answers.
type Check = Arc<dyn Fn() -> BoxFuture<'static, Result<(), Fault>> + Send + Sync>;

/// What the API needs besides its database.
#[derive(Clone, Default)]
pub(crate) struct Checks(Vec<Check>);

impl Checks {
    pub(crate) fn add<E: Into<Fault> + 'static, Asked>(&mut self, check: impl Fn() -> Asked + Send + Sync + 'static)
    where
        Asked: Future<Output = Result<(), E>> + Send + 'static,
    {
        self.0.push(Arc::new(move || Box::pin(check().map_err(Into::into))));
    }

    /// Runs the checks, until one fails.
    pub(crate) async fn run(&self) -> Result<(), Fault> {
        for check in &self.0 {
            check().await?;
        }

        Ok(())
    }
}

/// How long what the API needs has to answer `GET /ready`.
const PATIENCE: Duration = Duration::from_secs(5);

/// What the database accepts, or what the API lacks to be ready: the detail for the client, and the error behind it.
type Outcome = Result<Access, (&'static str, Arc<dyn Error + Send + Sync>)>;

/// What `GET /ready` asks: many calls at once ask the database once.
#[derive(Clone)]
struct Probe {
    readiness: Readiness,
    seen: Arc<Mutex<Seen>>,
}

/// What the last checks saw.
struct Seen {
    /// The last outcome, and when its check began.
    last: Option<(Instant, Outcome)>,
    /// What the database accepted the last time that it answered.
    access: Access,
}

impl Seen {
    fn keep(&mut self, began: Instant, outcome: &Outcome) {
        self.last = Some((began, outcome.clone()));

        if let Some(access) = outcome.as_ref().ok().filter(|access| **access != self.access) {
            self.access = *access;
            access.log();
        }
    }
}

impl Probe {
    /// The outcome for a call, that waits at most for a check that had begun and for its own.
    async fn outcome(&self) -> Outcome {
        timeout(PATIENCE * 2, self.shared(Instant::now())).await.unwrap_or_else(late)
    }

    /// The outcome of a check that began after the call, by this call or by one that waited with it.
    async fn shared(&self, called: Instant) -> Outcome {
        let mut seen = self.seen.lock().await;

        if let Some((_, outcome)) = seen.last.as_ref().filter(|(began, _)| *began >= called) {
            return outcome.clone();
        }

        let began = Instant::now();
        let outcome = timeout(PATIENCE, self.readiness.outcome()).await.unwrap_or_else(late);
        seen.keep(began, &outcome);

        outcome
    }
}

fn late(elapsed: Elapsed) -> Outcome {
    Err(("What the API needs does not answer in time.", Arc::new(elapsed)))
}

/// The routes of the probes: `GET /health` tells that the API answers, and `GET /ready` that its database and what it
/// checks do, and whether this database refuses the writes.
pub(crate) fn probes(readiness: Readiness) -> axum::Router {
    let seen = Seen { last: None, access: Access::ReadWrite };
    let probe = Probe { readiness, seen: Arc::new(Mutex::new(seen)) };

    axum::Router::new().route("/health", get(health)).route("/ready", get(ready).with_state(probe))
}

/// The body of `GET /health` and `GET /ready`.
#[derive(Serialize)]
struct Health {
    status: &'static str,
    /// `read_only`, for `GET /ready` alone, while the database refuses the writes.
    #[serde(skip_serializing_if = "Option::is_none")]
    database: Option<&'static str>,
}

async fn health() -> impl IntoResponse {
    alive(None)
}

fn alive(database: Option<&'static str>) -> impl IntoResponse {
    ([(CACHE_CONTROL, "no-store")], Resource(Health { status: "ok", database }))
}

async fn ready(State(probe): State<Probe>) -> Result<impl IntoResponse, Problem> {
    let down = |detail| Problem::new(StatusCode::SERVICE_UNAVAILABLE, detail);
    let access = probe.outcome().await.map_err(|(detail, fault)| down(detail).with_cause(fault))?;

    Ok(alive((access == Access::ReadOnly).then_some("read_only")))
}
