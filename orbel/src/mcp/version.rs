use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use http::{HeaderMap, StatusCode};
use serde_json::{Value, json};

use super::message::{Message, Refusal, refusal};

/// The version whose requests each carry their own version.
const CURRENT: &str = "2026-07-28";
/// The header that names the version of a request.
const VERSION: &str = "MCP-Protocol-Version";
/// The version of a client that only knows the handshake of `initialize`, when it asks for one unknown here.
const LAST_HANDSHAKE: &str = "2025-11-25";
/// The versions that the endpoint speaks, the newest first.
pub(super) const SUPPORTED: [&str; 5] = [CURRENT, LAST_HANDSHAKE, "2025-06-18", "2025-03-26", "2024-11-05"];

/// The version that answers `initialize`: the one asked for, or the last one with a handshake.
pub(super) fn agreed(requested: &str) -> &str {
    let handshake = SUPPORTED.contains(&requested) && requested != CURRENT;

    if handshake { requested } else { LAST_HANDSHAKE }
}

/// Checks the version of a message, and that its headers say what its body does: a proxy may have trusted them.
/// A notification has no such headers.
pub(super) fn check(headers: &HeaderMap, message: &Message) -> Result<(), Refusal> {
    if message.is_notification() {
        return Ok(());
    }

    let Some(requested) = message.meta("protocolVersion").and_then(Value::as_str) else {
        return check_handshake_client(headers, message);
    };

    check_header(headers, VERSION, requested)?;
    check_supported(requested)?;
    check_routing_headers(headers, message)?;
    message.meta("clientCapabilities").map(drop).ok_or_else(|| missing("clientCapabilities"))
}

/// A client of an older version sends no version in its body: it may repeat in a header the one that it agreed on, and
/// one that names the current version is then wrong.
fn check_handshake_client(headers: &HeaderMap, message: &Message) -> Result<(), Refusal> {
    let sent = headers.get(VERSION).map(|version| version.to_str().unwrap_or_default());
    sent.map(check_supported).transpose()?;

    if sent == Some(CURRENT) || message.method == "server/discover" {
        return Err(missing("protocolVersion"));
    }

    Ok(())
}

fn check_supported(requested: &str) -> Result<(), Refusal> {
    if SUPPORTED.contains(&requested) {
        return Ok(());
    }

    let unsupported = refusal(StatusCode::BAD_REQUEST, -32022, "Unsupported protocol version");
    Err(unsupported.with(&json!({ "supported": SUPPORTED, "requested": requested })))
}

fn check_routing_headers(headers: &HeaderMap, message: &Message) -> Result<(), Refusal> {
    check_header(headers, "Mcp-Method", &message.method)?;
    check_header(headers, "Mcp-Name", tool_name(message))
}

/// The name that `Mcp-Name` repeats, empty for a message that has none.
fn tool_name(message: &Message) -> &str {
    message.text("name").filter(|_| message.method == "tools/call").unwrap_or_default()
}

/// Compares a header with the value of the body, unless this one is empty.
fn check_header(headers: &HeaderMap, name: &str, expected: &str) -> Result<(), Refusal> {
    let sent = headers.get(name).and_then(|value| value.to_str().ok()).and_then(decoded);

    if expected.is_empty() || sent.as_deref() == Some(expected) {
        return Ok(());
    }

    let text = format!("{name} is missing or does not match the body.");
    Err(refusal(StatusCode::BAD_REQUEST, -32020, &text))
}

/// The text of a header, which `=?base64?...?=` may encode.
fn decoded(header: &str) -> Option<String> {
    let Some(encoded) = header.strip_prefix("=?base64?").and_then(|rest| rest.strip_suffix("?=")) else {
        return Some(header.to_owned());
    };

    BASE64_STANDARD.decode(encoded).ok().and_then(|bytes| String::from_utf8(bytes).ok())
}

fn missing(field: &str) -> Refusal {
    let text = format!("_meta must hold io.modelcontextprotocol/{field}.");

    refusal(StatusCode::BAD_REQUEST, -32602, &text)
}
