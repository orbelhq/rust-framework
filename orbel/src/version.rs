use axum::extract::Request;
use http::Uri;
use http::uri::PathAndQuery;

use crate::router::Paths;

/// Puts the request under the version that `Accept-Version` chose, when its path names none and leads to no route as it
/// is.
pub(crate) fn versioned(mut request: Request, paths: &Paths) -> Request {
    let chosen = request.headers().get("accept-version").and_then(|version| version.to_str().ok());
    let number = chosen.and_then(number).filter(|_| is_open(request.uri().path(), paths));

    if let Some(uri) = number.and_then(|number| under(request.uri(), number)) {
        *request.uri_mut() = uri;
    }

    request
}

/// Tells whether `Accept-Version` may choose the version of the path.
fn is_open(path: &str, paths: &Paths) -> bool {
    !has_version(path) && !paths.contain(path)
}

/// Tells whether the path names its version: `/v1` or `/v2/users`.
pub(crate) fn has_version(path: &str) -> bool {
    let first = path.split('/').nth(1).unwrap_or_default();

    first.starts_with('v') && number(first).is_some()
}

/// The digits of `1` or `v1`.
fn number(text: &str) -> Option<&str> {
    let digits = text.strip_prefix('v').unwrap_or(text);
    let number = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());

    number.then_some(digits)
}

fn under(uri: &Uri, number: &str) -> Option<Uri> {
    let target = uri.path_and_query().map_or("/", PathAndQuery::as_str);
    let mut parts = uri.clone().into_parts();
    parts.path_and_query = Some(format!("/v{number}{target}").parse().ok()?);

    Uri::from_parts(parts).ok()
}
