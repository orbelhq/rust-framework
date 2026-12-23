//! The version that `If-Match` names, for a use case that compares it itself.

use std::error::Error;

use orbel::testing::{Answer, Client};
use orbel::{App, Config, Precondition, Resource, Result, RouteError, Routes, StatusCode, header, patch};
use serde_json::{Value, json};

type Outcome<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

async fn change(precondition: Precondition) -> Result<Resource<Option<i64>>> {
    precondition.expected().map(Resource)
}

/// Takes the precondition and forgets it.
async fn forget(_: Precondition) -> Resource<&'static str> {
    Resource("changed")
}

fn client() -> std::result::Result<Client, RouteError> {
    let routes = |_: &App| Routes::new([patch("/orders", change), patch("/forgotten", forget)]);
    let config = Config { debug: true, ..Config::default() };

    App::new(config).routes(routes).build().map(Client::of)
}

async fn send(path: &str, if_match: &str) -> Outcome<Answer> {
    let request = http::Request::patch(path).header(header::IF_MATCH, if_match);

    client()?.send(request.body(bytes::Bytes::new())?).await
}

async fn expected(if_match: &str) -> Outcome<(StatusCode, Option<Value>)> {
    let answer = send("/orders", if_match).await?;

    Ok((answer.status(), answer.at("/data").ok()))
}

#[tokio::test]
async fn reads_the_version_of_the_client() -> Outcome<()> {
    assert_eq!(expected("\"7\"").await?, (StatusCode::OK, Some(json!(7))));
    assert_eq!(expected("\"7-gzip\"").await?, (StatusCode::OK, Some(json!(7))));
    assert_eq!(expected("*").await?, (StatusCode::OK, Some(json!(null))));
    assert_eq!(client()?.patch("/orders", &()).await?.at("/data")?, json!(null));
    Ok(())
}

#[tokio::test]
async fn refuses_a_tag_that_no_version_has() -> Outcome<()> {
    for tag in ["\"03\"", "W/\"7\"", "7", "\"seven\"", ""] {
        assert_eq!(expected(tag).await?.0, StatusCode::PRECONDITION_FAILED, "{tag}");
    }

    Ok(())
}

#[tokio::test]
async fn refuses_several_versions() -> Outcome<()> {
    let refused = send("/orders", "\"7\", \"8\"").await?;

    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    assert_eq!(refused.at("/detail")?, "Send one ETag in If-Match: this route compares one version.");
    Ok(())
}

#[tokio::test]
async fn tells_a_handler_that_forgets_to_compare() -> Outcome<()> {
    let forgotten = send("/forgotten", "\"7\"").await?;
    let detail = "the route takes a `Precondition`, but its handler never compared If-Match";

    assert_eq!((forgotten.status(), forgotten.at("/detail")?), (StatusCode::INTERNAL_SERVER_ERROR, json!(detail)));
    assert_eq!(client()?.patch("/forgotten", &()).await?.status(), StatusCode::OK);
    Ok(())
}
