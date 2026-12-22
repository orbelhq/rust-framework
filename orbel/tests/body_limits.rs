//! The size and the depth of the JSON bodies.

use std::error::Error;

use orbel::axum::extract::DefaultBodyLimit;
use orbel::testing::Client;
use orbel::{App, Config, Json, Resource, RouteError, Router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

type Test = Result<(), Box<dyn Error>>;

/// The bytes of `{"text":""}`.
const FRAME: usize = 11;

#[derive(Debug, Deserialize, JsonSchema)]
struct Note {
    text: Value,
}

async fn write(Json(note): Json<Note>) -> Resource<bool> {
    Resource(note.text.is_string())
}

fn client() -> Result<Client, RouteError> {
    let long = Router::new().post("/long", write).layer(DefaultBodyLimit::max(1 << 20));
    let routes = Router::new().post("/notes", write).mcp().merge(long);

    App::new(Config::default()).routes(routes).build().map(Client::new)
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
