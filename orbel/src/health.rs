use std::error::Error;
use std::sync::Arc;

use axum::extract::State;
use axum::response::IntoResponse;
use axum::routing::get;
use futures_util::TryFutureExt;
use futures_util::future::BoxFuture;
use http::StatusCode;
use http::header::CACHE_CONTROL;
use serde::Serialize;

use crate::idempotency::Keys;
use crate::problem::Problem;
use crate::reply::Resource;
use crate::storage::{Storage, StorageError};

/// What the API needs to answer.
#[derive(Clone)]
pub(crate) struct Readiness {
    pub(crate) storage: Storage,
    /// The first idempotent route, when there is one, and the keys of them all.
    pub(crate) keys: Option<(String, Keys)>,
    pub(crate) checks: Checks,
}

impl Readiness {
    /// Refuses when the database, or what the API checks, does not answer.
    pub(crate) async fn check(&self) -> Result<(), Fault> {
        self.stored().await?;

        self.checks.run().await
    }

    /// Refuses a database that does not answer, or that misses the table of the keys when a route needs it.
    async fn stored(&self) -> Result<(), Fault> {
        self.storage.pool()?.ping().await?;

        let Some((route, keys)) = &self.keys else { return Ok(()) };

        keys.check().await.map_err(|error| no_keys(route, &error).into())
    }
}

/// Why an API with an idempotent route is not ready.
fn no_keys(route: &str, error: &StorageError) -> String {
    format!(
        "the route `{route}` is idempotent and needs the table `idempotency_keys`: cargo orbel make migration \
         idempotency, then cargo orbel migrate ({error})"
    )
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

/// The routes of the probes: `GET /health` tells that the API answers, and `GET /ready` that its database and what it
/// checks do.
pub(crate) fn probes(readiness: Readiness) -> axum::Router {
    axum::Router::new().route("/health", get(health)).route("/ready", get(ready).with_state(readiness))
}

/// The body of `GET /health` and `GET /ready`.
#[derive(Serialize)]
struct Health {
    status: &'static str,
}

async fn health() -> impl IntoResponse {
    ([(CACHE_CONTROL, "no-store")], Resource(Health { status: "ok" }))
}

async fn ready(State(readiness): State<Readiness>) -> Result<impl IntoResponse, Problem> {
    let down = |detail| Problem::new(StatusCode::SERVICE_UNAVAILABLE, detail);
    readiness.stored().await.map_err(|fault| down("The storage is not ready.").with_cause(fault))?;
    readiness.checks.run().await.map_err(|fault| down("What the API needs does not answer.").with_cause(fault))?;

    Ok(health().await)
}
