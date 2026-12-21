//! Which route answers a request, and what a request that no route takes receives.

use std::error::Error;

use orbel::testing::{Answer, Client};
use orbel::{App, Config, NoContent, Path, Resource, Result, RouteError, Router, StatusCode, Target};
use serde_json::{Value, json};

type Test = std::result::Result<(), Box<dyn Error>>;

async fn named(name: &'static str) -> Result<Resource<&'static str>> {
    Ok(Resource(name))
}

async fn show(_: &'static str, Path(id): Path<u64>) -> Result<Resource<u64>> {
    Ok(Resource(id))
}

async fn comment(_: &'static str, Path(post): Path<String>, Path(id): Path<u8>) -> Result<Resource<Value>> {
    Ok(Resource(json!([post, id])))
}

async fn place(_: &'static str, Path(row): Path<u8>, Path(seat): Path<u8>, target: Target) -> Result<Resource<Value>> {
    Ok(Resource(json!([row, seat, target.member(1)])))
}

async fn remove(_: &'static str, Path(_): Path<u64>) -> Result<NoContent> {
    Ok(NoContent)
}

fn client() -> std::result::Result<Client, RouteError> {
    let users = Router::new("users").get("/users", named).post("/users", named).put("/users", named);
    let user = Router::new("user").get("/users/{id}", show).patch("/users/{id}", show).delete("/users/{id}", remove);
    let fixed = Router::new("me").get("/users/me", named).get("/users/{id}/avatar", show);
    let posts = Router::new("posts").get("/{post}/comments/{id}", comment).get("/rows/{row}/{seat}", place);
    let first = users.merge(user).merge(fixed).nest("/posts", posts);
    let app = App::new(Config::default()).version(1, first).version(2, Router::new("second").get("/users", named));

    app.routes(Router::new("home").get("/", named)).build().map(Client::new)
}

fn shown(answer: &Answer) -> serde_json::Result<Value> {
    answer.at("/data")
}

#[tokio::test]
async fn answers_with_the_route_of_the_path_and_the_method() -> Test {
    let client = client()?;

    assert_eq!(shown(&client.get("/").await?)?, "home");
    assert_eq!(shown(&client.get("/v1/users").await?)?, "users");
    assert_eq!(shown(&client.post("/v1/users", &json!({})).await?)?, "users");
    assert_eq!(shown(&client.put("/v1/users/", &json!({})).await?)?, "users");
    assert_eq!(shown(&client.patch("/v1/users/7", &json!({})).await?)?, 7);
    assert_eq!(client.delete("/v1/users/7").await?.status(), StatusCode::NO_CONTENT);
    Ok(())
}

#[tokio::test]
async fn reads_the_parameters_in_the_order_of_the_path() -> Test {
    let client = client()?;

    assert_eq!(shown(&client.get("/v1/posts/caf%C3%A9%2Fbar/comments/3").await?)?, json!(["café/bar", 3]));
    assert_eq!(shown(&client.get("/v1/posts/rows/3/4").await?)?, json!([3, 4, "/v1/posts/rows/3/4/1"]));
    assert_eq!(client.get("/v1/posts/first/comments/300").await?.status(), StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn prefers_a_fixed_segment_to_a_parameter() -> Test {
    let client = client()?;

    assert_eq!(shown(&client.get("/v1/users/me").await?)?, "me");
    assert_eq!(shown(&client.get("/v1/users/7/avatar").await?)?, 7);
    // The fixed segment `me` leads no further: the parameter takes it, and it is no number.
    assert_eq!(client.get("/v1/users/me/avatar").await?.status(), StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn refuses_a_path_without_route() -> Test {
    let client = client()?;
    let missing = client.get("/v1/unknown").await?;
    let problem = json!({
        "type": "about:blank", "title": "Not Found", "status": 404, "detail": "No route matches \"/v1/unknown\"."
    });

    assert_eq!(missing.header("content-type"), Some("application/problem+json"));
    assert_eq!(missing.json::<Value>()?, problem);

    for path in ["/v1", "/v1/users/ada", "/v1/users//avatar", "/v1/users/%FF", "/v1/users/7/avatar/large"] {
        assert_eq!(client.get(path).await?.status(), StatusCode::NOT_FOUND, "{path}");
    }

    Ok(())
}

#[tokio::test]
async fn refuses_a_method_that_the_path_does_not_take() -> Test {
    let refused = client()?.delete("/v1/users").await?;

    assert_eq!(refused.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(refused.header("allow"), Some("GET, POST, PUT, HEAD, OPTIONS"));
    assert_eq!(refused.at("/detail")?, "Method DELETE is not allowed on \"/v1/users\".");
    Ok(())
}

#[tokio::test]
async fn names_the_methods_of_a_path_to_options() -> Test {
    let options = client()?.send(bare_request("OPTIONS", "/v1/users/7")?).await?;

    assert_eq!(options.status(), StatusCode::NO_CONTENT);
    assert_eq!(options.header("allow"), Some("DELETE, GET, PATCH, HEAD, OPTIONS"));
    Ok(())
}

#[tokio::test]
async fn answers_head_as_get_without_its_body() -> Test {
    let head = client()?.send(bare_request("HEAD", "/v1/users")?).await?;

    assert_eq!(head.status(), StatusCode::OK);
    assert_eq!(head.header("content-length"), Some("16"));
    assert!(head.header("etag").is_some());
    assert_eq!(head.body(), b"");
    Ok(())
}

#[tokio::test]
async fn gives_no_length_to_a_head_that_has_not_changed() -> Test {
    let client = client()?.with_header("if-none-match".parse()?, "*".parse()?);
    let head = client.send(bare_request("HEAD", "/v1/users")?).await?;

    assert_eq!(head.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(head.header("content-length"), None);
    Ok(())
}

#[tokio::test]
async fn takes_the_version_from_a_header() -> Test {
    let first = client()?.with_header("accept-version".parse()?, "v1".parse()?);
    let second = client()?.with_header("accept-version".parse()?, "2".parse()?);

    assert_eq!(shown(&first.get("/users/7").await?)?, 7);
    assert_eq!(shown(&second.get("/users").await?)?, "second");
    // The version of the path wins.
    assert_eq!(shown(&first.get("/v2/users").await?)?, "second");
    Ok(())
}

#[tokio::test]
async fn varies_by_version_when_the_path_has_none() -> Test {
    assert_eq!(client()?.get("/users").await?.header("vary"), Some("Accept-Version"));
    assert_eq!(client()?.get("/v1/users").await?.header("vary"), None);
    Ok(())
}

#[test]
fn refuses_a_route_that_can_never_answer() {
    let built = |router: Router<&'static str>| App::new(Config::default()).routes(router).build().err();
    let malformed = |path: &str| built(Router::new("").get(path, named));
    let error = |route: &str| Some(RouteError::MalformedPath(format!("GET {route}")));

    for path in ["users", "/users/", "/users//me", "/users/{}", "/users/{id", "/users/x{id}"] {
        assert_eq!(malformed(path), error(path));
    }

    let twice = Router::new("").get("/users/{id}", show).get("/users/{user_id}", show);
    assert_eq!(built(twice), Some(RouteError::Duplicate(String::from("GET /users/{user_id}"))));
    assert_eq!(malformed("/users/{id}"), Some(RouteError::Parameters(String::from("GET /users/{id}"))));
}

#[test]
fn says_what_is_wrong_with_a_route() {
    let route = || String::from("GET /users");
    let messages =
        [RouteError::MalformedPath(route()), RouteError::Duplicate(route()), RouteError::Parameters(route())]
            .map(|error| error.to_string());

    assert_eq!(messages[0], "the path of the route `GET /users` is malformed");
    assert_eq!(messages[1], "the route `GET /users` answers the same paths, or has the same tool name, as another one");
    assert_eq!(messages[2], "the handler of `GET /users` does not take one `Path` for each parameter of the path");
}

#[test]
fn shows_the_settings_of_an_api() -> Test {
    let api = App::new(Config::default()).build()?;

    assert_eq!(format!("{api:?}"), format!("Api {{ config: {:?}, .. }}", Config::default()));
    Ok(())
}

#[test]
fn shows_the_routes_of_a_router() {
    let router = Router::new("").get("/users", named).delete("/users/{id}", remove);

    assert_eq!(format!("{router:?}"), "Router { routes: [GET /users, DELETE /users/{id}], .. }");
}

fn bare_request(method: &str, path: &str) -> http::Result<http::Request<bytes::Bytes>> {
    http::Request::builder().method(method).uri(path).body(bytes::Bytes::new())
}
