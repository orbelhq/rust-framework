use http::StatusCode;
use serde_json::{Map, Value, json};

use crate::reply::{Response, Result, json as json_answer};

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
    pub(super) fn parse(mut body: Map<String, Value>) -> std::result::Result<Self, Refusal> {
        let method = body.get("method").and_then(Value::as_str).map(str::to_owned);
        let known = body.get("jsonrpc").is_some_and(|version| version == "2.0");
        let params = body.remove("params").as_mut().and_then(Value::as_object_mut).map(std::mem::take);

        let message = method.map(|method| Self {
            id: body.remove("id"),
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

    pub(super) fn arguments() -> Self {
        refusal(StatusCode::OK, -32602, "Invalid arguments: send a valid value for each parameter of the path")
    }

    pub(super) fn answer(self, id: Option<&Value>) -> Result<Response> {
        let mut response = json_answer(&json!({ "jsonrpc": "2.0", "id": id, "error": self.error }))?;
        *response.status_mut() = self.status;

        Ok(response)
    }
}

/// A JSON-RPC error of this code, sent with this HTTP status.
pub(super) fn refusal(status: StatusCode, code: i32, message: &str) -> Refusal {
    Refusal { status, error: json!({ "code": code, "message": message }) }
}

/// The answer to a request that succeeded.
pub(super) fn result(id: Option<&Value>, result: &Value) -> Result<Response> {
    json_answer(&json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}
