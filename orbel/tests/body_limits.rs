//! The size and the depth of the JSON bodies.

use std::error::Error;

use orbel::axum::body::to_bytes;
use orbel::axum::extract::Request;
use orbel::testing::Client;
use orbel::{App, Config, Json, Resource, RouteError, Routes, post};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

type Test = Result<(), Box<dyn Error + Send + Sync>>;

/// The bytes of `{"text":""}`.
const FRAME: usize = 11;

#[derive(Debug, Deserialize, JsonSchema)]
struct Note {
    text: Value,
}

async fn write(Json(note): Json<Note>) -> Resource<bool> {
    Resource(note.text.is_string())
}

/// A handler that reads the body itself, without a limit of its own.
async fn sign(request: Request) -> Resource<Option<usize>> {
    Resource(to_bytes(request.into_body(), usize::MAX).await.ok().map(|content| content.len()))
}

fn client() -> Result<Client, RouteError> {
    let long = Routes::new([post("/long", write).max_body(1 << 20), post("/signed", sign).max_body(200)]);
    let routes = Routes::new([post("/notes", write).mcp(), post("/raw", sign)]).group("", long);

    App::new(Config::default()).routes(|_| routes).build().map(Client::of)
}

/// A note whose body has this many bytes.
fn sized(bytes: usize) -> Value {
    json!({ "text": "a".repeat(bytes - FRAME) })
}

/// A value inside this many arrays.
fn nested(arrays: usize) -> Value {
    (0..arrays).fold(json!(1), |inside, _| json!([inside]))
}

#[tokio::test]
async fn takes_a_body_of_128_kib_unless_the_route_takes_more() -> Test {
    for (path, bytes, status) in [("/notes", 128 << 10, 200), ("/notes", (128 << 10) + 1, 413), ("/long", 1 << 20, 200)]
    {
        assert_eq!(client()?.post(path, &sized(bytes)).await?.status(), status, "{path} with {bytes} bytes");
    }

    Ok(())
}

#[tokio::test]
async fn ends_the_body_that_a_handler_reads_itself_at_the_limit_of_the_route() -> Test {
    for (path, most) in [("/raw", 128 << 10), ("/signed", 200)] {
        assert_eq!(client()?.post(path, &sized(most)).await?.at("/data")?, most);
        assert_eq!(client()?.post(path, &sized(most + 1)).await?.at("/data")?, Value::Null, "{path}");
    }

    Ok(())
}

#[tokio::test]
async fn takes_a_body_of_32_levels() -> Test {
    let deepest = json!({ "text": { "list": nested(30) } });
    let objects = json!({ "text": { "list": nested(31) } });
    let arrays = json!({ "text": nested(32) });

    assert_eq!(client()?.post("/notes", &deepest).await?.status(), 200);
    assert_eq!(client()?.post("/notes", &objects).await?.status(), 400);
    assert_eq!(client()?.post("/notes", &arrays).await?.at("/detail")?, "The request body is nested too deeply.");
    Ok(())
}

#[tokio::test]
async fn takes_a_message_of_an_agent_of_32_levels() -> Test {
    for (arrays, status) in [(30, 200), (31, 400)] {
        let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping", "params": { "deep": nested(arrays) } });

        assert_eq!(client()?.post("/mcp", &message).await?.status(), status, "{arrays} arrays in two objects");
    }

    Ok(())
}
