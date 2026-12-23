//! Whose key it is: two clients may send the same one.

use orbel::axum::extract::Request;
use orbel::axum::middleware::{Next, from_fn};
use orbel::axum::response::Response;
use orbel::testing::Client;
use orbel::{Actor, App, Resource, Routes, Sessions, State, StatusCode, post};
use serde_json::{Value, json};

use crate::api::{Bank, Outcome, Payments, with, with_key};

async fn count(State(payments): State<Payments>) -> Resource<usize> {
    Resource(payments.ran())
}

/// The number of the run that answers a client.
async fn counted(client: &Client) -> Outcome<Value> {
    let client = with_key(client, "a")?;

    Ok(client.post("/runs", &()).await?.at("/data")?)
}

#[tokio::test]
async fn keeps_the_keys_of_each_authorization() -> Outcome<()> {
    let bank = Bank::with(|_, payments| Routes::new([post("/runs", count).idempotent()]).with_state(payments)).await?;
    let (ada, alan) =
        (with(&bank.client, "authorization", "Bearer 1")?, with(&bank.client, "authorization", "Bearer 2")?);

    assert_eq!([counted(&ada).await?, counted(&alan).await?, counted(&bank.client).await?], [1, 2, 3]);
    assert_eq!([counted(&ada).await?, counted(&alan).await?, counted(&bank.client).await?], [1, 2, 3]);
    Ok(())
}

/// Signs in the client that its header names, whatever its token.
async fn named(mut request: Request, next: Next) -> Response {
    let name = request.headers().get("x-user").and_then(|name| name.to_str().ok()).unwrap_or_default().to_owned();
    request.extensions_mut().insert(Actor::new(name));

    next.run(request).await
}

#[tokio::test]
async fn keeps_the_keys_of_each_actor() -> Outcome<()> {
    let bank = Bank::with(|_, payments| {
        Routes::new([post("/runs", count).idempotent().layer(from_fn(named))]).with_state(payments)
    });
    let bank = bank.await?;
    let (ada, alan) = (with(&bank.client, "x-user", "ada")?, with(&bank.client, "x-user", "alan")?);

    assert_eq!([counted(&ada).await?, counted(&alan).await?], [1, 2]);
    assert_eq!(counted(&with(&ada, "authorization", "Bearer 2")?).await?, 1);
    Ok(())
}

async fn sign_in(State((sessions, payments)): State<(Sessions, Payments)>) -> orbel::Result<Resource<Value>> {
    let session = sessions.start("ada", ()).await.map_err(orbel::Problem::internal)?;

    Ok(Resource(json!([session.token(), payments.ran()])))
}

fn signed(app: &App, payments: Payments) -> Routes {
    let sign_in = Routes::new([post("/sessions", sign_in).idempotent()]).with_state((app.sessions(), payments.clone()));

    Routes::new([post("/runs", count).idempotent().require_session()]).with_state(payments).group("", sign_in)
}

/// The client, signed in by the request of this key.
async fn signed_in(client: &Client, key: &str) -> Outcome<Client> {
    let keyed = with_key(client, key)?;
    let token = keyed.post("/sessions", &()).await?.at("/data/0")?;

    with(client, "authorization", &format!("Bearer {}", token.as_str().unwrap_or_default()))
}

/// The two sessions of an account share its keys, and a request without a session never reaches them.
#[tokio::test]
async fn keeps_the_keys_of_each_account() -> Outcome<()> {
    let bank = Bank::with(signed).await?;
    let (first, second) = (signed_in(&bank.client, "b").await?, signed_in(&bank.client, "c").await?);

    assert_eq!([counted(&first).await?, counted(&second).await?], [3, 3]);
    assert_eq!(with_key(&bank.client, "a")?.post("/runs", &()).await?.status(), StatusCode::UNAUTHORIZED);
    Ok(())
}
