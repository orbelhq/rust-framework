use axum::extract::Request;
use http::Uri;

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
    path.split('/').nth(1).is_some_and(is_version)
}

/// Tells whether a part of a path is a version, such as `v1`.
pub(crate) fn is_version(segment: &str) -> bool {
    segment.starts_with('v') && number(segment).is_some()
}

/// The digits of `1` or `v1`.
fn number(text: &str) -> Option<&str> {
    let digits = text.strip_prefix('v').unwrap_or(text);
    let number = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());

    number.then_some(digits)
}

/// The request without the slash that ends its path: `/users/` is `/users`.
pub(crate) fn without_last_slash(mut request: Request) -> Request {
    let path = request.uri().path().strip_suffix('/').filter(|path| !path.is_empty());

    if let Some(uri) = path.and_then(|path| with_path(request.uri(), path)) {
        *request.uri_mut() = uri;
    }

    request
}

fn under(uri: &Uri, number: &str) -> Option<Uri> {
    with_path(uri, &format!("/v{number}{}", uri.path()))
}

/// The same address with another path.
fn with_path(uri: &Uri, path: &str) -> Option<Uri> {
    let query = uri.query().map(|query| format!("?{query}")).unwrap_or_default();
    let mut parts = uri.clone().into_parts();
    parts.path_and_query = Some(format!("{path}{query}").parse().ok()?);

    Uri::from_parts(parts).ok()
}

#[cfg(test)]
mod tests {
    use super::is_version;

    #[test]
    fn a_version_is_a_v_and_a_number() {
        assert_eq!(["v1", "v12", "1", "v", "vault", ""].map(is_version), [true, true, false, false, false, false]);
    }
}
