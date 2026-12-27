//! The problems that a domain names, for a client that tells them apart.

use std::error::Error;

use orbel::header::{HeaderName, HeaderValue};
use orbel::testing::Client;
use orbel::{App, Config, NoContent, Problem, Result, Routes, StatusCode, get, post};
use serde_json::{Value, json};

type Test = std::result::Result<(), Box<dyn Error + Send + Sync>>;

/// The errors of a domain, which knows nothing of HTTP.
#[derive(Debug, thiserror::Error)]
enum OrderError {
    #[error("The order {0} is closed.")]
    Closed(i64),
}

impl From<OrderError> for Problem {
    fn from(error: OrderError) -> Self {
        let OrderError::Closed(order) = error;

        Self::new(StatusCode::CONFLICT, error.to_string())
            .with_type("https://example.com/problems/order-closed", "Order closed")
            .with_extension("order", order)
            .with_extension("instance", format!("/orders/{order}"))
            .with_extension("type", "never replaced")
    }
}

async fn pay() -> Result<NoContent> {
    Err(OrderError::Closed(7).into())
}

#[tokio::test]
async fn names_the_problem_of_a_domain() -> Test {
    let api = App::new(Config::default()).routes(|_| Routes::new([post("/payments", pay)])).build()?;
    let refused = Client::of(api).post("/payments", &json!({})).await?;
    let problem = json!({
        "type": "https://example.com/problems/order-closed", "title": "Order closed", "status": 409,
        "detail": "The order 7 is closed.", "order": 7, "instance": "/orders/7"
    });

    assert_eq!(
        (refused.status(), refused.header("content-type")),
        (StatusCode::CONFLICT, Some("application/problem+json"))
    );
    assert_eq!(refused.json::<Value>()?, problem);
    Ok(())
}

async fn broken() -> Result<NoContent> {
    Err(Problem::internal("the disk is full"))
}

fn client(debug: bool) -> std::result::Result<Client, orbel::RouteError> {
    let config = Config { debug, ..Config::default() };
    let api = App::new(config).routes(|_| Routes::new([get("/broken", broken)])).build()?;

    Ok(Client::of(api).with_header(HeaderName::from_static("x-request-id"), HeaderValue::from_static("req-1")))
}

#[tokio::test]
async fn names_the_request_of_a_problem() -> Test {
    let shown = client(true)?.get("/broken").await?;

    assert_eq!(client(false)?.get("/broken").await?.at("/instance")?, "urn:orbel:request:req-1");
    assert_eq!(client(false)?.get("/nowhere").await?.at("/instance")?, "urn:orbel:request:req-1");
    assert_eq!(
        (shown.at("/instance")?, shown.at("/detail")?),
        (json!("urn:orbel:request:req-1"), json!("the disk is full"))
    );
    Ok(())
}

/// The answer to a HEAD has the length of that of the GET, and no body.
#[tokio::test]
async fn gives_a_head_the_length_of_the_problem() -> Test {
    let client = client(false)?;
    let read = client.get("/broken").await?;
    let head = client.send(http::Request::head("/broken").body(bytes::Bytes::new())?).await?;

    assert_eq!((head.body().len(), head.header("content-length")), (0, read.header("content-length")));
    assert_eq!(read.header("content-length"), Some(read.body().len().to_string().as_str()));
    Ok(())
}
