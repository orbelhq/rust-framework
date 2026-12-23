use std::sync::Arc;

use axum::Extension;
use axum::extract::State;
use axum::middleware::from_fn;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use serde_json::Value;

use crate::config::Config;
use crate::middleware::{Hosts, own_hosts_only};
use crate::reply::json;

/// The page runs its own files only, and calls this API only.
const POLICY: &str =
    "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; frame-ancestors 'none'";

/// The document and its page, in debug only, and only for the hosts of the API.
pub(crate) fn documentation(config: &Config, openapi: &Arc<Value>) -> axum::Router {
    if !config.debug {
        return axum::Router::new();
    }

    page_routes()
        .route("/openapi.json", get(show_openapi).with_state(Arc::clone(openapi)))
        .layer(from_fn(own_hosts_only))
        .layer(Extension(Hosts::new(config)))
}

async fn show_openapi(State(openapi): State<Arc<Value>>) -> Response {
    json(&*openapi).into_response()
}

/// The page that reads `/openapi.json` to show the routes and to try them, and its two files.
fn page_routes() -> axum::Router {
    axum::Router::new()
        .route("/docs", get(page))
        .route("/docs/docs.css", get(style))
        .route("/docs/docs.js", get(script))
}

async fn page() -> Response {
    file("text/html; charset=utf-8", include_str!("docs/index.html"))
}

async fn style() -> Response {
    file("text/css; charset=utf-8", include_str!("docs/docs.css"))
}

async fn script() -> Response {
    file("text/javascript; charset=utf-8", include_str!("docs/docs.js"))
}

fn file(media_type: &'static str, content: &'static str) -> Response {
    let headers = [(CONTENT_TYPE, media_type), (CACHE_CONTROL, "no-store"), (CONTENT_SECURITY_POLICY, POLICY)];

    (headers, content).into_response()
}
