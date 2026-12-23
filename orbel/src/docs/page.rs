use axum::response::{IntoResponse, Response};
use axum::routing::get;
use http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};

/// The page runs its own files only, and calls this API only.
const POLICY: &str =
    "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; frame-ancestors 'none'";

/// The page that reads `/openapi.json` to show the routes and to try them, and its two files.
pub(super) fn routes() -> axum::Router {
    axum::Router::new()
        .route("/docs", get(page))
        .route("/docs/docs.css", get(style))
        .route("/docs/docs.js", get(script))
}

async fn page() -> Response {
    file("text/html; charset=utf-8", include_str!("index.html"))
}

async fn style() -> Response {
    file("text/css; charset=utf-8", include_str!("docs.css"))
}

async fn script() -> Response {
    file("text/javascript; charset=utf-8", include_str!("docs.js"))
}

fn file(media_type: &'static str, content: &'static str) -> Response {
    let headers = [(CONTENT_TYPE, media_type), (CACHE_CONTROL, "no-store"), (CONTENT_SECURITY_POLICY, POLICY)];

    (headers, content).into_response()
}
