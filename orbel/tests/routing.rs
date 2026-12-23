//! Which route answers a request, and what a request that no route takes receives.

use std::error::Error;

use orbel::testing::{Answer, Client};
use orbel::{
    App, Config, NoContent, Path, Resource, Result, RouteError, Routes, State, StatusCode, delete, get, patch, post,
    put,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

type Test = std::result::Result<(), Box<dyn Error>>;

async fn named(State(name): State<&'static str>) -> Result<Resource<&'static str>> {
    Ok(Resource(name))
}

async fn show(Path(id): Path<u64>) -> Result<Resource<u64>> {
    Ok(Resource(id))
}

async fn comment(Path((post, id)): Path<(String, u8)>) -> Result<Resource<Value>> {
    Ok(Resource(json!([post, id])))
}

/// The parameters of a path, by their names.
#[derive(Deserialize, JsonSchema)]
struct Place {
    seat: u8,
    row: u8,
}

async fn place(Path(place): Path<Place>) -> Resource<Value> {
    Resource(json!([place.row, place.seat]))
}

/// A UUID, as the crate `uuid` describes it.
#[derive(Deserialize, JsonSchema)]
struct Key(#[schemars(extend("format" = "uuid"))] String);

async fn key(Path(Key(key)): Path<Key>) -> Resource<String> {
    Resource(key)
}

async fn remove(Path(_): Path<u64>) -> Result<NoContent> {
    Ok(NoContent)
}

fn client() -> std::result::Result<Client, RouteError> {
    let users = Routes::new([get("/users", named), post("/users", named), put("/users", named)]).with_state("users");
    let user = Routes::new([get("/users/{id}", show), patch("/users/{id}", show), delete("/users/{id}", remove)]);
    let fixed = Routes::new([get("/users/me", named), get("/users/{id}/avatar", show)]).with_state("me");
    let posts =
        Routes::new([get("/{post}/comments/{id}", comment), get("/rows/{row}/{seat}", place), get("/keys/{key}", key)]);
    let first = users.group("", user).group("", fixed).group("/posts", posts);
    let second = Routes::new([get("/users", named), get("/", named)]).with_state("second");
    let app = App::new(Config::default()).version(1, |_| first).version(2, |_| second);

    app.routes(|_| Routes::new([get("/", named)]).with_state("home")).build().map(Client::of)
}

fn shown(answer: &Answer) -> serde_json::Result<Value> {
    answer.at("/data")
}

#[tokio::test]
async fn answers_with_the_route_of_the_path_and_the_method() -> Test {
    let client = client()?;

    assert_eq!(shown(&client.get("/").await?)?, "home");
    assert_eq!(shown(&client.get("/v2").await?)?, "second");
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

    assert_eq!(shown(&client.get("/v1/posts/caf%C3%A9%20noir/comments/3").await?)?, json!(["café noir", 3]));
    assert_eq!(shown(&client.get("/v1/posts/rows/3/4").await?)?, json!([3, 4]));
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
async fn takes_only_the_values_of_the_type_of_a_parameter() -> Test {
    let client = client()?;
    let key = "0f8fad5b-d9cb-469f-a165-70867728950e";

    assert_eq!(shown(&client.get(&format!("/v1/posts/keys/{key}")).await?)?, key);

    for wrong in ["keys/0f8fad5b", "keys/0f8fad5b-d9cb-469f-a165-7086772895zz", "rows/-1/2", "rows/01/2", "rows/a/2"] {
        assert_eq!(client.get(&format!("/v1/posts/{wrong}")).await?.status(), StatusCode::NOT_FOUND, "{wrong}");
    }

    // No method takes the path: it is missing for each of them.
    assert_eq!(client.post("/v1/users/ada", &json!({})).await?.status(), StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn ignores_one_slash_at_the_end() -> Test {
    let client = client()?;

    assert_eq!(shown(&client.get("/v1/users/7/?page=2").await?)?, 7);
    assert_eq!(client.get("/v1/users//").await?.status(), StatusCode::NOT_FOUND);
    Ok(())
}

/// What no route of the version takes, or whose value is not of the type of its parameter.
const MISSING: [&str; 7] = [
    "/v1",
    "/v1/users/ada",
    "/v1/users//avatar",
    "/v1/users/%FF",
    "/v1/posts/a%2Fb/comments/3",
    "/v1/posts/%2E%2E/comments/3",
    "/v1/users/7/avatar/large",
];

#[tokio::test]
async fn refuses_a_path_without_route() -> Test {
    let client = client()?;
    let missing = client.get("/v1/unknown").await?;
    let problem = json!({
        "type": "about:blank", "title": "Not Found", "status": 404, "detail": "No route matches \"/v1/unknown\".",
        "instance": missing.header("x-request-id").map(|id| format!("urn:orbel:request:{id}"))
    });

    assert_eq!(missing.header("content-type"), Some("application/problem+json"));
    assert_eq!(missing.json::<Value>()?, problem);

    for path in MISSING {
        assert_eq!(client.get(path).await?.status(), StatusCode::NOT_FOUND, "{path}");
    }

    Ok(())
}

#[tokio::test]
async fn refuses_a_method_that_the_path_does_not_take() -> Test {
    let refused = client()?.delete("/v1/users").await?;

    assert_eq!(refused.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(refused.header("allow"), Some("GET,HEAD,POST,PUT"));
    assert_eq!(client()?.post("/health", &()).await?.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(refused.at("/detail")?, "Method DELETE is not allowed on \"/v1/users\".");
    Ok(())
}

#[tokio::test]
async fn names_the_methods_of_a_path_to_options() -> Test {
    let options = client()?.send(bare_request("OPTIONS", "/v1/users/7")?).await?;

    assert_eq!(options.status(), StatusCode::NO_CONTENT);
    assert_eq!(options.header("allow"), Some("GET,HEAD,PATCH,DELETE"));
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
    // A path that a route answers as it is keeps its route.
    assert_eq!(shown(&first.get("/").await?)?, "home");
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

/// Why an API refuses these routes.
fn refusal(routes: Routes<&'static str>) -> Option<RouteError> {
    App::new(Config::default()).routes(|_| routes.with_state("")).build().err()
}

#[test]
fn refuses_a_malformed_path() {
    for path in [
        "users",
        "/users/",
        "/users//me",
        "/users/{}",
        "/users/{id",
        "/users/x{id}",
        "/users/{*id}",
        "/users/{user-id}",
        "/{id}/{id}",
    ] {
        let error = RouteError::MalformedPath(format!("GET {path}"));

        assert_eq!(refusal(Routes::new([get(path, named)])), Some(error));
    }
}

#[test]
fn refuses_two_routes_of_the_same_requests() {
    let same = Routes::new([get("/users/{id}", show), get("/users/{id}", show)]);
    let again = Routes::new([post("/users", named), post("/users", named)]);

    assert_eq!(refusal(same), Some(RouteError::Duplicate(String::from("GET /users/{id}"))));
    assert_eq!(refusal(again), Some(RouteError::Duplicate(String::from("POST /users"))));
}

#[test]
fn refuses_two_names_or_two_types_at_the_same_place() {
    let renamed = Routes::new([get("/users/{id}", show), get("/users/{user}/avatar", show)]);
    let retyped = Routes::new([get("/names/{name}", key), post("/names/{name}", show)]);

    assert_eq!(refusal(renamed), Some(RouteError::Conflict(String::from("GET /users/{user}/avatar"))));
    assert_eq!(refusal(retyped), Some(RouteError::Conflict(String::from("POST /names/{name}"))));
}

#[test]
fn refuses_a_handler_that_ignores_a_parameter() {
    let ignoring = Routes::new([get("/users/{id}", named)]);

    assert_eq!(refusal(ignoring), Some(RouteError::Parameters(String::from("GET /users/{id}"))));
}

#[test]
fn says_what_is_wrong_with_a_route() {
    let route = || String::from("GET /users");
    let messages = [RouteError::MalformedPath(route()), RouteError::Parameters(route())].map(|error| error.to_string());

    assert_eq!(messages[0], "the route `GET /users` has a malformed path: write it as `/users/{id}`");
    assert_eq!(
        messages[1],
        "the route `GET /users` has a handler that does not take each parameter of the path in its `Path`"
    );
}

#[test]
fn shows_the_settings_of_an_api() -> Test {
    let api = App::new(Config::default()).build()?;

    assert_eq!(format!("{api:?}"), format!("Api {{ config: {:?}, .. }}", Config::default()));
    Ok(())
}

#[test]
fn shows_its_routes() {
    let routes: Routes<&str> = Routes::new([get("/users", named), delete("/users/{id}", remove)]);

    assert_eq!(format!("{routes:?}"), "[GET /users, DELETE /users/{id}]");
    assert!(format!("{:?}", App::new(Config::default()).routes(|_| Routes::new([]))).starts_with("App {"));
}

fn bare_request(method: &str, path: &str) -> http::Result<http::Request<bytes::Bytes>> {
    http::Request::builder().method(method).uri(path).body(bytes::Bytes::new())
}
