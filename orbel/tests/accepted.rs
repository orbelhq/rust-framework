//! The `202` of work that ends later.

use std::error::Error;
use std::time::Duration;

use orbel::testing::Client;
use orbel::{Accepted, App, Config, RouteError, Routes, StatusCode, post};
use serde_json::{Value, json};

type Test = Result<(), Box<dyn Error + Send + Sync>>;

async fn export() -> Accepted<&'static str> {
    Accepted::new("waiting").location("/v1/exports/9").retry_after(Duration::from_millis(1500))
}

async fn send() -> Accepted<&'static str> {
    Accepted::new("queued")
}

async fn misplaced() -> Accepted<&'static str> {
    Accepted::new("waiting").location("/exports\n9")
}

fn client() -> Result<Client, RouteError> {
    let routes = |_: &App| Routes::new([post("/exports", export), post("/mails", send), post("/misplaced", misplaced)]);

    App::new(Config::default()).routes(routes).build().map(Client::of)
}

#[tokio::test]
async fn says_where_the_work_is_and_when_to_ask() -> Test {
    let accepted = client()?.post("/exports", &()).await?;
    let queued = client()?.post("/mails", &()).await?;

    assert_eq!((accepted.status(), accepted.json::<Value>()?), (StatusCode::ACCEPTED, json!({ "data": "waiting" })));
    assert_eq!((accepted.header("location"), accepted.header("retry-after")), (Some("/v1/exports/9"), Some("2")));
    assert_eq!((queued.header("location"), queued.header("retry-after")), (None, None));
    Ok(())
}

#[tokio::test]
async fn refuses_a_location_that_no_header_holds() -> Test {
    assert_eq!(client()?.post("/misplaced", &()).await?.status(), StatusCode::INTERNAL_SERVER_ERROR);
    Ok(())
}

#[test]
fn describes_the_answer() -> Test {
    let client = client()?;
    let answer = client.api().openapi().pointer("/paths/~1exports/post/responses/202").ok_or("no answer")?;
    let headers = answer.get("headers").and_then(Value::as_object).ok_or("no headers")?;

    assert_eq!(headers.keys().collect::<Vec<_>>(), ["Location", "Retry-After"]);
    assert!(answer.pointer("/content/application~1json/schema/properties/data").is_some(), "{answer}");
    Ok(())
}
