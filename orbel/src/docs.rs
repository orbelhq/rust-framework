use axum::response::{IntoResponse, Response};
use http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};

use crate::router::Router;

/// The page runs its own files only, and calls this API only.
const POLICY: &str =
    "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; frame-ancestors 'none'";

/// The page that reads `/openapi.json` to show the routes and to try them, and its two files.
pub(crate) fn docs() -> Router {
    Router::new().get("/docs", page).get("/docs/docs.css", style).get("/docs/docs.js", script)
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
