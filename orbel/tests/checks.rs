//! What the API needs besides its database.

use std::error::Error;

use orbel::testing::Client;
use orbel::{App, Config, StatusCode};
use serde_json::json;

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

async fn ping_cache() -> Result<(), std::io::Error> {
    Ok(())
}

async fn ping_queue() -> Result<(), &'static str> {
    Err("the queue of ada is down")
}

/// An API that asks whether its cache answers.
fn app() -> Outcome<App> {
    let config = Config { database_url: "sqlite::memory:".parse()?, ..Config::default() };

    Ok(App::new(config).checks(ping_cache))
}

#[tokio::test]
async fn is_ready_while_what_it_checks_answers() -> Outcome<()> {
    let ready = Client::of(app()?.build()?).get("/ready").await?;

    assert_eq!((ready.status(), ready.at("/data/status")?), (StatusCode::OK, json!("ok")));
    Ok(())
}

#[tokio::test]
async fn is_alive_but_not_ready_while_a_check_fails() -> Outcome<()> {
    let client = Client::of(app()?.checks(ping_queue).build()?);

    let down = client.get("/ready").await?;
    assert_eq!(
        (down.status(), down.at("/detail")?),
        (StatusCode::SERVICE_UNAVAILABLE, json!("What the API needs does not answer."))
    );
    assert_eq!(client.get("/health").await?.status(), StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn does_not_start_while_a_check_fails() -> Outcome<()> {
    let refused = app()?.checks(ping_queue).run().await;

    assert_eq!(refused.err().map(|error| error.to_string()), Some(String::from("the queue of ada is down")));
    Ok(())
}
