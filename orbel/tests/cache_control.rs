//! How long a client uses an answer without asking again.

use std::error::Error;
use std::time::Duration;

use orbel::axum::response::{IntoResponse, Response};
use orbel::testing::{Answer, Client};
use orbel::{
    App, Config, NoContent, Problem, Resource, Result, RouteError, Routes, StatusCode, delete, get, header, post,
};

type Outcome<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const HOUR: Duration = Duration::from_hours(1);

async fn show() -> Resource<&'static str> {
    Resource("Ada")
}

async fn miss() -> Result<Resource<&'static str>> {
    Err(Problem::new(StatusCode::NOT_FOUND, "No such user."))
}

async fn sign_in() -> Response {
    ([(header::SET_COOKIE, "session=1")], Resource("Ada")).into_response()
}

async fn choose() -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Resource("Ada")).into_response()
}

fn client() -> std::result::Result<Client, RouteError> {
    let routes = |_: &App| {
        Routes::new([
            get("/kept", show).cache(HOUR),
            get("/asked", show),
            get("/missing", miss).cache(HOUR),
            get("/signed", sign_in).cache(HOUR),
            get("/chosen", choose).cache(HOUR),
        ])
    };

    App::new(Config::default()).routes(routes).build().map(Client::of)
}

async fn send(path: &str, name: header::HeaderName, value: &str) -> Outcome<Answer> {
    client()?.send(http::Request::get(path).header(name, value).body(bytes::Bytes::new())?).await
}

#[tokio::test]
async fn keeps_the_success_of_a_route() -> Outcome<()> {
    let expected = [
        ("/kept", "max-age=3600"),
        ("/asked", "no-cache"),
        ("/missing", "no-cache"),
        ("/signed", "no-store"),
        ("/chosen", "no-store"),
    ];

    for (path, value) in expected {
        assert_eq!(client()?.get(path).await?.header("cache-control"), Some(value), "{path}");
    }

    Ok(())
}

#[tokio::test]
async fn keeps_the_answer_that_a_304_stands_for() -> Outcome<()> {
    let read = client()?.get("/kept").await?;
    let same = send("/kept", header::IF_NONE_MATCH, read.header("etag").ok_or("no tag")?).await?;

    assert_eq!((same.status(), same.header("cache-control")), (StatusCode::NOT_MODIFIED, Some("max-age=3600")));
    Ok(())
}

#[tokio::test]
async fn keeps_the_answer_of_a_signed_request_private() -> Outcome<()> {
    for name in [header::AUTHORIZATION, header::COOKIE] {
        assert_eq!(send("/kept", name, "a=b").await?.header("cache-control"), Some("private, max-age=3600"));
    }

    Ok(())
}

#[test]
fn refuses_to_keep_a_write_or_for_no_time() {
    let routes = [post("/users", show).cache(HOUR), get("/users", show).cache(Duration::from_millis(999))];

    for route in routes {
        let name = route.to_string();
        let refused = App::new(Config::default()).routes(|_| Routes::new([route])).build().err();
        assert!(matches!(refused, Some(RouteError::Cache(refused)) if refused == name), "{name}");
    }
}

/// Only a path without a version depends on `Accept-Version`.
#[tokio::test]
async fn varies_by_version_when_the_path_has_none() -> Outcome<()> {
    let app = App::new(Config::default()).version(1, |_| Routes::new([delete("/rates", async || NoContent)]));
    let client = Client::of(app.build()?).with_header("accept-version".parse()?, "1".parse()?);

    assert_eq!(client.delete("/rates").await?.header("vary"), Some("Accept-Version"));
    assert_eq!(client.delete("/v1/rates").await?.header("vary"), None);
    Ok(())
}
