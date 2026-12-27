use std::time::Duration;

use http::HeaderName;
use http::header::{ETAG, LINK, LOCATION, RETRY_AFTER};
use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};

/// The headers that a script of an allowed origin may read.
const EXPOSED: [HeaderName; 10] = [
    LOCATION,
    ETAG,
    RETRY_AFTER,
    LINK,
    HeaderName::from_static("deprecation"),
    HeaderName::from_static("sunset"),
    HeaderName::from_static("ratelimit"),
    HeaderName::from_static("ratelimit-policy"),
    HeaderName::from_static("x-request-id"),
    HeaderName::from_static("idempotent-replayed"),
];
/// How long a browser keeps the answer to a preflight request.
const MAX_AGE: Duration = Duration::from_mins(10);

/// Lets the browsers call the API from these origins, with any method and header: the [`CorsLayer`] of tower-http,
/// whose methods change the rest.
///
/// ```
/// use orbel::header::HeaderValue;
/// use tower_http::cors::Any;
///
/// let public = orbel::cors(Any);
/// // Name only sites that you trust to send cookies.
/// let site = orbel::cors([HeaderValue::from_static("https://app.example.com")]).allow_credentials(true);
/// ```
pub fn cors(origins: impl Into<AllowOrigin>) -> CorsLayer {
    CorsLayer::new()
        .allow_origin(origins)
        .allow_methods(AllowMethods::mirror_request())
        .allow_headers(AllowHeaders::mirror_request())
        .expose_headers(EXPOSED)
        .max_age(MAX_AGE)
}
