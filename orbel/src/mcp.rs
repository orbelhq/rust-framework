//! The routes as tools of an AI agent: `POST /mcp` answers the Model Context Protocol, as a JSON answer to each
//! message. It keeps no session: every message stands alone.

mod message;
mod sender;
mod tool;
mod version;

use serde_json::{Map, Value, json};

use crate::extract::read_object;
use crate::reply::{NoContent, Reply, Response, Result};
use crate::request::Request;
use crate::router::{Route, RouteError};
use message::{Message, Refusal};
use tool::Tool;

pub(crate) use tool::Call;

/// The path of the endpoint.
const PATH: &str = "/mcp";
/// How long a client may keep the list of tools, in milliseconds: it only changes with a new version of the API.
const FRESHNESS: u32 = 300_000;

/// The answer to a method of the protocol.
type Method = fn(&Toolbox, &Message) -> Value;

/// The methods that need no route. `initialize` and `ping` are those of the clients before 2026-07-28.
const METHODS: [(&str, Method); 4] = [
    ("server/discover", |_, _| discovery()),
    ("tools/list", Toolbox::list),
    ("initialize", |toolbox, message| toolbox.handshake(message)),
    ("ping", |_, _| json!({})),
];

/// The tools of the API, and its name with its version.
#[derive(Debug)]
pub(crate) struct Toolbox {
    identity: Value,
    tools: Vec<Tool>,
}

/// What a message leads to.
#[derive(Debug)]
pub(crate) enum Received {
    Answered(Result<Response>),
    Call(Box<Call>),
}

impl Toolbox {
    /// The routes marked as tools, for the API that the document describes.
    pub(crate) fn new(openapi: &Value, routes: &[Route]) -> std::result::Result<Self, RouteError> {
        let identity = json!({ "name": openapi.pointer("/info/title"), "version": openapi.pointer("/info/version") });

        Ok(Self { identity, tools: tool::marked(openapi, routes)? })
    }

    /// Tells whether the request is a message to the tools.
    pub(crate) fn serves(&self, path: &str) -> bool {
        !self.tools.is_empty() && path == PATH
    }

    /// Reads a message, and answers it unless it calls a tool. A tool that needs a session exists only for a sender
    /// that is signed in.
    pub(crate) async fn receive(&self, request: &mut Request, signed_in: bool) -> Result<Received> {
        sender::check(request)?;
        let body = read_object(request).await?;

        Ok(match checked(body, request) {
            Ok(message) => self.answer(&message.signed(signed_in), request),
            Err(answer) => Received::Answered(answer),
        })
    }

    fn answer(&self, message: &Message, request: &Request) -> Received {
        if message.is_notification() {
            return Received::Answered(accepted());
        }

        if message.method == "tools/call" { self.call(message, request) } else { self.run(message) }
    }

    /// Answers a method that needs no route.
    fn run(&self, message: &Message) -> Received {
        let method = METHODS.iter().find(|(name, _)| *name == message.method).map(|(_, method)| method);
        let answer = method.map_or_else(
            || Refusal::unknown_method(&message.method).answer(message.id.as_ref()),
            |method| message::result(message.id.as_ref(), &self.signed(method(self, message))),
        );

        Received::Answered(answer)
    }

    fn call(&self, message: &Message, request: &Request) -> Received {
        let name = message.text("name").unwrap_or_default();
        let tool = self.tools.iter().find(|tool| tool.name == name && tool.is_open(message));
        let call = tool.and_then(|tool| tool.call(message, request));

        call.map_or_else(
            || Received::Answered(unusable(tool, name).answer(message.id.as_ref())),
            |call| Received::Call(Box::new(call)),
        )
    }

    /// The answer to a call, from that of its route; `None` when its arguments lead to another route.
    pub(crate) fn finish(&self, id: Option<&Value>, response: Option<&Response>) -> Result<Response> {
        response.map_or_else(
            || Refusal::arguments().answer(id),
            |response| message::result(id, &self.signed(tool::outcome(response))),
        )
    }

    fn list(&self, message: &Message) -> Value {
        let tools: Vec<&Value> =
            self.tools.iter().filter(|tool| tool.is_open(message)).map(|tool| &tool.definition).collect();

        json!({ "tools": tools, "ttlMs": FRESHNESS, "cacheScope": "private" })
    }

    fn handshake(&self, message: &Message) -> Value {
        let version = version::agreed(message.text("protocolVersion").unwrap_or_default());

        json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": self.identity })
    }

    /// The result with what every one carries: that it is complete, and who answers.
    fn signed(&self, mut result: Value) -> Value {
        let identity = json!({ "io.modelcontextprotocol/serverInfo": self.identity });

        result.as_object_mut().into_iter().for_each(|members| {
            members
                .extend([(String::from("resultType"), "complete".into()), (String::from("_meta"), identity.clone())]);
        });
        result
    }
}

/// The answer to `server/discover`.
fn discovery() -> Value {
    json!({
        "supportedVersions": version::SUPPORTED,
        "capabilities": { "tools": {} },
        "ttlMs": FRESHNESS,
        "cacheScope": "private"
    })
}

/// The message of a body, or the answer to one that does not follow the protocol.
fn checked(body: Map<String, Value>, request: &Request) -> std::result::Result<Message, Result<Response>> {
    let message = Message::parse(body).map_err(|refusal| refusal.answer(None))?;

    match version::check(request.headers(), &message) {
        Ok(()) => Ok(message),
        Err(refusal) => Err(refusal.answer(message.id.as_ref())),
    }
}

/// Why a tool cannot be called: it does not exist, or its path has a parameter without a value.
fn unusable(tool: Option<&Tool>, name: &str) -> Refusal {
    if tool.is_some() { Refusal::arguments() } else { Refusal::unknown_tool(name) }
}

/// The `202` of a notification, which has no answer.
fn accepted() -> Result<Response> {
    let mut response = NoContent.reply()?;
    *response.status_mut() = http::StatusCode::ACCEPTED;

    Ok(response)
}
