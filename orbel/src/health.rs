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

use crate::problem::Problem;
use crate::reply::Resource;
use crate::storage::Storage;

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
pub(crate) fn probes(storage: &Storage, checks: &Checks) -> axum::Router {
    let needs = (storage.clone(), checks.clone());

    axum::Router::new().route("/health", get(health)).route("/ready", get(ready).with_state(needs))
}

/// The body of `GET /health` and `GET /ready`.
#[derive(Serialize)]
struct Health {
    status: &'static str,
}

async fn health() -> impl IntoResponse {
    ([(CACHE_CONTROL, "no-store")], Resource(Health { status: "ok" }))
}

async fn ready(State((storage, checks)): State<(Storage, Checks)>) -> Result<impl IntoResponse, Problem> {
    let down = |detail| Problem::new(StatusCode::SERVICE_UNAVAILABLE, detail);
    storage.pool()?.ping().await.map_err(|error| down("The storage does not answer.").with_cause(error))?;
    checks.run().await.map_err(|fault| down("What the API needs does not answer.").with_cause(fault))?;

    Ok(health().await)
}
