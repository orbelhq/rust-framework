//! The refusals that tell the client what to send next: a challenge, or the methods of the path.

use std::error::Error;

use orbel::axum::response::{IntoResponse, Response};
use orbel::testing::Client;
use orbel::{
    App, Changed, Config, HeaderValue, Method, NoContent, Problem, Result, RouteError, Routes, StatusCode, StoreError,
    get, header,
};

type Test = std::result::Result<(), Box<dyn Error + Send + Sync>>;

async fn challenged() -> Result<NoContent> {
    Err(Problem::unauthorized(HeaderValue::from_static("Basic realm=\"reports\"")).with_detail("Sign in first."))
}

async fn unchallenged() -> Response {
    StatusCode::UNAUTHORIZED.into_response()
}

async fn without_methods() -> Result<NoContent> {
    Err(Problem::new(StatusCode::METHOD_NOT_ALLOWED, "Not today."))
}

fn client(debug: bool) -> std::result::Result<Client, RouteError> {
    let forgotten = Routes::new([get("/unchallenged", unchallenged), get("/without-methods", without_methods)]);
    let routes = Routes::new([get("/challenged", challenged)]).group("", forgotten);

    App::new(Config { debug, ..Config::default() }).routes(|_| routes).build().map(Client::of)
}

#[tokio::test]
async fn sends_the_challenge_of_a_401() -> Test {
    let refused = client(false)?.get("/challenged").await?;

    assert_eq!((refused.status(), refused.at("/detail")?), (StatusCode::UNAUTHORIZED, "Sign in first.".into()));
    assert_eq!(refused.header("www-authenticate"), Some("Basic realm=\"reports\""));
    Ok(())
}

#[tokio::test]
async fn refuses_a_401_and_a_405_that_explain_nothing() -> Test {
    for (path, cause) in [
        ("/unchallenged", "a 401 needs the header `www-authenticate`"),
        ("/without-methods", "a 405 needs the header `allow`"),
    ] {
        let refused = client(true)?.get(path).await?;

        assert_eq!((refused.status(), refused.at("/detail")?), (StatusCode::INTERNAL_SERVER_ERROR, cause.into()));
        assert_eq!(client(false)?.get(path).await?.at("/detail")?, serde_json::Value::Null);
    }

    Ok(())
}

#[tokio::test]
async fn names_the_methods_of_a_path() -> Test {
    let refused = client(false)?.request(Method::PUT, "/challenged").header(header::ACCEPT, "*/*").send().await?;

    assert_eq!((refused.status(), refused.header("allow")), (StatusCode::METHOD_NOT_ALLOWED, Some("GET,HEAD,OPTIONS")));
    Ok(())
}

#[test]
fn answers_a_change_as_the_error_that_it_holds() {
    let missing = StoreError::NotFound { resource: String::from("user"), id: String::from("1") };
    let refused = Changed::Refused(StoreError::refused("The user is already deactivated."));

    assert_eq!(Problem::from(refused).status(), StatusCode::CONFLICT);
    assert_eq!(Problem::from(Changed::<StoreError>::Store(missing)).status(), StatusCode::NOT_FOUND);
}
