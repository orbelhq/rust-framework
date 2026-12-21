use percent_encoding::percent_decode_str;

use crate::request::Request;

/// The path that the router matches: the one of the request, under the version that `Accept-Version` chose.
#[derive(Debug)]
pub(crate) struct RoutedPath {
    /// The path as text, still encoded, without the `/` that may end it.
    pub(crate) text: String,
    /// Its segments, decoded.
    pub(crate) segments: Vec<String>,
}

impl RoutedPath {
    /// `None` when a segment is not UTF-8 once decoded.
    pub(crate) fn of(request: &Request) -> Option<Self> {
        let path = request.path();
        let version = request.header("accept-version").filter(|_| !has_version(path)).and_then(version_number);
        let prefix = version.map(|number| format!("/v{number}")).unwrap_or_default();
        let text = prefix + path.strip_suffix('/').unwrap_or(path);
        let segments = text.split('/').skip(1).map(decode).collect::<Option<_>>()?;

        Some(Self { text, segments })
    }
}

/// Tells whether the path names its version: `/v1` or `/v2/users`.
pub(crate) fn has_version(path: &str) -> bool {
    let first = path.split('/').nth(1).unwrap_or_default();

    first.starts_with('v') && version_number(first).is_some()
}

/// The digits of `1` or `v1`.
fn version_number(text: &str) -> Option<&str> {
    let digits = text.strip_prefix('v').unwrap_or(text);
    let number = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());

    number.then_some(digits)
}

fn decode(segment: &str) -> Option<String> {
    percent_decode_str(segment).decode_utf8().ok().map(Into::into)
}
