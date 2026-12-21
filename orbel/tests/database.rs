//! The errors of the database, as a client reads them.
#![cfg(feature = "sqlx")]

use std::error::Error;

use orbel::testing::{Answer, Client};
use orbel::{App, Config, NoContent, Result, Router, StatusCode};
use serde_json::Value;

type Test = std::result::Result<(), Box<dyn Error>>;

async fn busy((): ()) -> Result<NoContent> {
    Err(sqlx::Error::PoolTimedOut)?
}

async fn broken((): ()) -> Result<NoContent> {
    Err(sqlx::Error::Protocol(String::from("secret detail")))?
}

async fn answer(path: &str) -> std::result::Result<Answer, Box<dyn Error>> {
    let routes = Router::new(()).get("/busy", busy).get("/broken", broken);

    Client::new(App::new(Config::default()).routes(routes).build()?).get(path).await
}

#[tokio::test]
async fn asks_to_retry_when_no_connection_is_free() -> Test {
    let refused = answer("/busy").await?;

    assert_eq!((refused.status(), refused.header("retry-after")), (StatusCode::SERVICE_UNAVAILABLE, Some("1")));
    assert_eq!(refused.at("/detail")?, "The API is busy. Try again in a moment.");
    Ok(())
}

#[tokio::test]
async fn hides_any_other_error() -> Test {
    let failed = answer("/broken").await?;

    assert_eq!(failed.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(failed.json::<Value>()?.get("detail"), None);
    Ok(())
}
