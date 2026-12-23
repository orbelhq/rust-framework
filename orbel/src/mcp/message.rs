use axum::Json;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use serde_json::{Map, Value, json};

/// A JSON-RPC message of a client.
#[derive(Debug)]
pub(super) struct Message {
    pub(super) id: Option<Value>,
    pub(super) method: String,
    params: Map<String, Value>,
    /// Tells whether its sender has a session.
    pub(super) signed_in: bool,
}

/// A JSON-RPC error: the protocol was not followed. An error of a tool is a result instead, which the agent reads.
#[derive(Debug)]
pub(super) struct Refusal {
    status: StatusCode,
    error: Value,
}

impl Message {
    pub(super) fn parse(mut body: Value) -> Result<Self, Refusal> {
        let method = body.get("method").and_then(Value::as_str).map(str::to_owned);
        let known = body.get("jsonrpc").is_some_and(|version| version == "2.0") && body.get("id").is_none_or(is_id);
        let params = body.get_mut("params").and_then(Value::as_object_mut).map(std::mem::take);

        let message = method.map(|method| Self {
            id: body.get("id").cloned(),
            method,
            params: params.unwrap_or_default(),
            signed_in: false,
        });
        message.filter(|_| known).ok_or_else(|| refusal(StatusCode::BAD_REQUEST, -32600, "Invalid request"))
    }

    /// The message of a sender that has a session, or not.
    pub(super) fn signed(self, signed_in: bool) -> Self {
        Self { signed_in, ..self }
    }

    pub(super) const fn is_notification(&self) -> bool {
        self.id.is_none()
    }

    /// A parameter that is a text.
    pub(super) fn text(&self, name: &str) -> Option<&str> {
        self.params.get(name)?.as_str()
    }

    /// The arguments of the tool.
    pub(super) fn arguments(&self) -> Map<String, Value> {
        self.params.get("arguments").and_then(Value::as_object).cloned().unwrap_or_default()
    }

    /// A field that the protocol defines in `_meta`.
    pub(super) fn meta(&self, name: &str) -> Option<&Value> {
        self.params.get("_meta")?.get(format!("io.modelcontextprotocol/{name}"))
    }
}

impl Refusal {
    /// The error with more for the client to act on.
    pub(super) fn with(mut self, details: &Value) -> Self {
        self.error.as_object_mut().into_iter().for_each(|error| {
            error.insert(String::from("data"), details.clone());
        });
        self
    }

    pub(super) fn unknown_method(name: &str) -> Self {
        refusal(StatusCode::NOT_FOUND, -32601, &format!("Method not found: {name}"))
    }

    pub(super) fn unknown_tool(name: &str) -> Self {
        refusal(StatusCode::OK, -32602, &format!("Unknown tool: {name}"))
    }

    pub(super) fn unreadable() -> Self {
        refusal(StatusCode::BAD_REQUEST, -32700, "Parse error")
    }

    pub(super) fn answer(self, id: Option<&Value>) -> Response {
        (self.status, Json(json!({ "jsonrpc": "2.0", "id": id, "error": self.error }))).into_response()
    }
}

/// Tells whether the id of a message is one of the protocol, a text or an integer.
fn is_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}

/// A JSON-RPC error of this code, sent with this HTTP status.
pub(super) fn refusal(status: StatusCode, code: i32, message: &str) -> Refusal {
    Refusal { status, error: json!({ "code": code, "message": message }) }
}

/// The answer to a request that succeeded.
pub(super) fn result(id: Option<&Value>, result: &Value) -> Response {
    Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
}
