//! The tags of `ETag`, `If-Match` and `If-None-Match`.

use std::fmt::Display;
use std::str::FromStr;

use http::header::HeaderValue;
use sha2::{Digest, Sha256};

use crate::gzip::{GZIP, gzip_tag};

/// The bytes of a digest that an `ETag` keeps: 128 bits.
const TAG_BYTES: usize = 16;

/// How two tags compare (RFC 9110 §8.8.3.2): a strong comparison never matches a weak tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Comparison {
    Strong,
    Weak,
}

impl Comparison {
    /// The tag to compare: a weak comparison ignores that a tag is weak.
    fn opaque(self, listed: &str) -> &str {
        match self {
            Self::Strong => listed,
            Self::Weak => listed.trim_start_matches("W/"),
        }
    }
}

/// The `ETag` of a version, which holds what a tag may: visible ASCII without a quote. The end `-gzip` is that of the
/// tag of a compressed body.
pub(crate) fn version_tag(version: &impl Display) -> Option<HeaderValue> {
    let version = version.to_string();
    let is_plain = version.bytes().all(|byte| byte.is_ascii_graphic() && byte != b'"');

    (is_plain && !version.ends_with(GZIP)).then(|| HeaderValue::try_from(format!("\"{version}\"")).ok()).flatten()
}

/// The tag of a body, and that of its gzip: the same state in two representations, so a client may name either.
pub(super) fn representations(tag: String) -> [String; 2] {
    let zipped = gzip_tag(&tag);

    [tag, zipped]
}

/// The first of the tags that a header names. `*` names any.
pub(super) fn named<'tag>(header: &str, tags: &'tag [String], comparison: Comparison) -> Option<&'tag String> {
    let listed: Vec<&str> = listed(header).into_iter().map(|listed| comparison.opaque(listed)).collect();

    tags.iter().find(|tag| listed.contains(&"*") || listed.contains(&comparison.opaque(tag)))
}

/// The tags of a header. A comma between the quotes of one is part of it.
pub(super) fn listed(header: &str) -> Vec<&str> {
    let mut quoted = false;
    let entries = header.split(|letter| {
        quoted ^= letter == '"';
        letter == ',' && !quoted
    });

    entries.map(str::trim).collect()
}

/// The version that a strong tag holds: `03` is none that the API gave.
pub(super) fn version_of<V: FromStr + Display>(tag: &str) -> Option<V> {
    let text = tag.strip_prefix('"')?.strip_suffix('"')?;
    let text = text.strip_suffix(GZIP).unwrap_or(text);

    text.parse().ok().filter(|version: &V| version.to_string() == text)
}

/// The strong tag of a body: the first 128 bits of its SHA-256, so that it changes with every change of the JSON.
pub(super) fn entity_tag(body: &[u8]) -> String {
    let mut tag = String::from("\"");

    for byte in Sha256::digest(body).iter().take(TAG_BYTES) {
        tag.extend(char::from_digit(u32::from(byte >> 4), 16));
        tag.extend(char::from_digit(u32::from(byte & 15), 16));
    }

    tag.push('"');
    tag
}
