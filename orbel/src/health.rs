use axum::extract::State;
use axum::response::IntoResponse;
use axum::routing::get;
use http::StatusCode;
use http::header::CACHE_CONTROL;
use serde::Serialize;

use crate::problem::Problem;
use crate::reply::Resource;
use crate::storage::Storage;

/// The routes of the probes: `GET /health` tells that the API answers, and `GET /ready` that its database does.
pub(crate) fn probes(storage: &Storage) -> axum::Router {
    axum::Router::new().route("/health", get(health)).route("/ready", get(ready).with_state(storage.clone()))
}

/// The body of `GET /health` and `GET /ready`.
#[derive(Serialize)]
struct Health {
    status: &'static str,
}

async fn health() -> impl IntoResponse {
    ([(CACHE_CONTROL, "no-store")], Resource(Health { status: "ok" }))
}

async fn ready(State(storage): State<Storage>) -> Result<impl IntoResponse, Problem> {
    let down = |error| Problem::new(StatusCode::SERVICE_UNAVAILABLE, "The storage does not answer.").with_cause(error);
    storage.pool()?.ping().await.map_err(down)?;

    Ok(health().await)
}
