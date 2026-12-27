#[cfg(feature = "docs")]
mod page;

use std::sync::Arc;

use axum::Extension;
use axum::extract::State;
use axum::middleware::from_fn;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::Value;

use crate::config::Config;
use crate::middleware::{Hosts, own_hosts_only};
use crate::reply::json;

/// The document and its page, in debug only, and only for the hosts of the API.
pub(crate) fn documentation(config: &Config, openapi: &Arc<Value>) -> axum::Router {
    if !config.debug {
        return axum::Router::new();
    }

    let shown = axum::Router::new().route("/openapi.json", get(show_openapi).with_state(Arc::clone(openapi)));
    #[cfg(feature = "docs")]
    let shown = shown.merge(page::routes());

    shown.layer(from_fn(own_hosts_only)).layer(Extension(Hosts::new(config)))
}

async fn show_openapi(State(openapi): State<Arc<Value>>) -> Response {
    json(&*openapi).into_response()
}
