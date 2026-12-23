use http::header::{CONTENT_ENCODING, CONTENT_TYPE, ETAG, HeaderValue, VARY};
use http::{Extensions, HeaderMap, Response, StatusCode, Version};
use tower_http::compression::predicate::{And, SizeAbove};
use tower_http::compression::{CompressionLayer, Predicate};

/// The size from which a body is worth compressing, 1 KB.
const SMALLEST: u64 = 1 << 10;

/// What ends the tag of a compressed body.
pub(crate) const GZIP: &str = "-gzip";

/// Tells whether an answer is of a type that gzip shrinks.
type IsText = fn(StatusCode, Version, &HeaderMap, &Extensions) -> bool;

/// Compresses the JSON and the text of 1 KB or more for a client that takes gzip.
pub(crate) fn compression() -> CompressionLayer<And<SizeAbove, IsText>> {
    let is_text: IsText = |_, _, headers, _| is_text(headers);

    CompressionLayer::new().compress_when(SizeAbove::new(SMALLEST).and(is_text))
}

/// Tells whether the body is JSON, such as `application/problem+json`, or a text. The events of a stream stay as they
/// are, since a client waits for each.
fn is_text(headers: &HeaderMap) -> bool {
    let value = headers.get(CONTENT_TYPE).and_then(|value| value.to_str().ok()).unwrap_or_default();
    let media_type = value.split(';').next().unwrap_or_default().trim_end().to_ascii_lowercase();

    is_json(&media_type) || (media_type.starts_with("text/") && media_type != "text/event-stream")
}

fn is_json(media_type: &str) -> bool {
    media_type == "application/json" || media_type.ends_with("+json")
}

/// What the coding of an answer says in its headers.
pub(crate) fn negotiated<B>(response: Response<B>) -> Response<B> {
    varied(tagged(response))
}

/// Tells a cache that the answer depends on `Accept-Encoding`, however short this one is, and a `304` like its `200`.
fn varied<B>(mut response: Response<B>) -> Response<B> {
    let depends = response.status() == StatusCode::NOT_MODIFIED || is_text(response.headers());
    let coding = HeaderValue::from_static("accept-encoding");

    if depends && !response.headers().get_all(VARY).iter().any(|name| *name == coding) {
        response.headers_mut().append(VARY, coding);
    }

    response
}

/// Gives the compressed body an `ETag` of its own: a strong tag names the bytes that were sent.
fn tagged<B>(mut response: Response<B>) -> Response<B> {
    let zipped = response.headers().get(CONTENT_ENCODING).is_some_and(|coding| coding == "gzip");
    let tag = response.headers().get(ETAG).filter(|_| zipped).and_then(|tag| tag.to_str().ok()).map(gzip_tag);

    if let Some(tag) = tag.and_then(|tag| HeaderValue::try_from(tag).ok()) {
        response.headers_mut().insert(ETAG, tag);
    }

    response
}

/// `"abc"` becomes `"abc-gzip"`.
pub(crate) fn gzip_tag(tag: &str) -> String {
    format!("{}{GZIP}\"", tag.trim_end_matches('"'))
}
