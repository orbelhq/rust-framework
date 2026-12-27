//! What the client receives: envelopes, headers, versions of a resource and problem details.

use std::error::Error;
use std::panic::resume_unwind;

use orbel::axum::response::{IntoResponse, Response};
use orbel::testing::{Answer, Client};
use orbel::{
    App, Config, Created, HeaderValue, NoContent, Page, Paging, Path, Precondition, Problem, Resource, Result, Routes,
    StatusCode, get, header, patch, post,
};
use schemars::JsonSchema;
use serde::{Serialize, Serializer};
use serde_json::{Value, json};

type Test = std::result::Result<(), Box<dyn Error + Send + Sync>>;

/// A value that JSON cannot write.
#[derive(JsonSchema)]
struct Unwritable;

impl Serialize for Unwritable {
    fn serialize<S: Serializer>(&self, _: S) -> std::result::Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("no JSON for it"))
    }
}

async fn show() -> Result<Resource<&'static str>> {
    Ok(Resource("Ada"))
}

async fn create() -> Created<Value> {
    Created::new(json!({ "id": "ada l/1" }))
}

/// Creates a resource, or fails to, by the place that the path names.
async fn place(Path(place): Path<String>) -> Result<Created<Value>> {
    match place.as_str() {
        "elsewhere" => Ok(Created::at("/names/ada", json!("Ada"))),
        "malformed" => Ok(Created::at("\n", json!("Ada"))),
        _ => Ok(Created::new(json!("Ada"))),
    }
}

async fn unwritable_created() -> Created<Unwritable> {
    Created::new(Unwritable)
}

async fn change(precondition: Precondition) -> Result<NoContent> {
    precondition.check(&"Ada").map(|()| NoContent)
}

async fn list() -> Result<Page<String>> {
    Ok(Page::new(vec![1, 2], Paging::default().meta(0)).map(|number| format!("n{number}")))
}

async fn signed_in() -> Response {
    ([(header::SET_COOKIE, "session=1")], Resource("token")).into_response()
}

async fn unwritable() -> Result<Resource<Unwritable>> {
    Ok(Resource(Unwritable))
}

async fn conflict() -> Result<NoContent> {
    let problem = Problem::new(StatusCode::CONFLICT, "Already published.").with_extension("field", "slug");

    Err(problem.with_extension("status", 200).with_header(header::RETRY_AFTER, 60.into()))
}

async fn refused() -> Result<NoContent> {
    Err(Problem::unauthorized(HeaderValue::from_static("Bearer")).with_detail("Sign in first."))
}

async fn odd() -> Result<NoContent> {
    Err(Problem::new(StatusCode::from_u16(599).map_err(Problem::internal)?, "Odd."))
}

/// Unwinds as a bug in a handler does, with a payload of each kind.
async fn panicking(Path(kind): Path<String>) -> Result<NoContent> {
    match kind.as_str() {
        "text" => resume_unwind(Box::new("broken")),
        "string" => resume_unwind(Box::new(kind)),
        _ => resume_unwind(Box::new(1)),
    }
}

fn client(debug: bool) -> std::result::Result<Client, orbel::RouteError> {
    let users = Routes::new([get("/user", show), post("/user", create), patch("/user", change), get("/users", list)]);
    let errors = Routes::new([get("/unwritable", unwritable), get("/conflict", conflict), get("/refused", refused)]);
    let rest = Routes::new([
        get("/session", signed_in),
        post("/places/{place}", place),
        get("/odd", odd),
        post("/unwritable", unwritable_created),
    ]);
    let config = Config { debug, ..Config::default() };
    let routes = users.group("", errors).group("", rest).group("", Routes::new([get("/panics/{kind}", panicking)]));

    App::new(config).version(1, |_| routes).build().map(Client::of)
}

fn with(client: Client, name: &'static str, value: &str) -> std::result::Result<Client, Box<dyn Error + Send + Sync>> {
    Ok(client.with_header(header::HeaderName::from_static(name), value.parse()?))
}

/// What names the occurrence of a problem.
fn instance(answer: &Answer) -> Option<String> {
    Some(format!("urn:orbel:request:{}", answer.header("x-request-id")?))
}

fn detail(answer: &Answer) -> serde_json::Result<Value> {
    answer.at("/detail")
}

#[tokio::test]
async fn wraps_a_resource_and_a_page() -> Test {
    let client = client(false)?;
    let page = json!({ "data": ["n1", "n2"], "meta": { "page": 1, "per_page": 20, "total": 0, "last_page": 1 } });

    assert_eq!(client.get("/v1/user").await?.body(), br#"{"data":"Ada"}"#);
    assert_eq!(client.get("/v1/users").await?.json::<Value>()?, page);
    Ok(())
}

#[tokio::test]
async fn locates_a_created_resource() -> Test {
    let client = client(false)?;
    let created = client.post("/v1/user", &json!({})).await?;
    let versioned = with(client.clone(), "accept-version", "1")?.post("/user", &json!({})).await?;

    assert_eq!(created.status(), StatusCode::CREATED);
    assert_eq!(created.header("location"), Some("/v1/user/ada%20l%2F1"));
    assert_eq!(versioned.header("location"), Some("/v1/user/ada%20l%2F1"));
    assert_eq!(client.post("/v1/places/elsewhere", &json!({})).await?.header("location"), Some("/names/ada"));
    Ok(())
}

#[tokio::test]
async fn needs_the_address_of_a_created_resource() -> Test {
    let client = client(false)?;

    for path in ["/v1/places/malformed", "/v1/places/unknown", "/v1/unwritable"] {
        let answer = client.post(path, &json!({})).await?;

        assert_eq!((answer.status(), answer.header("location")), (StatusCode::INTERNAL_SERVER_ERROR, None), "{path}");
    }

    Ok(())
}

#[tokio::test]
async fn sets_safe_headers_on_every_answer() -> Test {
    let client = client(false)?;
    let answers = [client.get("/v1/user").await?, client.get("/health").await?, client.get("/missing").await?];

    for answer in &answers {
        assert_eq!(answer.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(answer.header("content-security-policy"), Some("default-src 'none'; frame-ancestors 'none'"));
        assert_eq!(answer.header("referrer-policy"), Some("no-referrer"));
        assert_eq!(answer.header("x-request-id").map(str::len), Some(36));
    }

    Ok(())
}

#[tokio::test]
async fn keeps_private_answers_out_of_shared_caches() -> Test {
    let client = client(false)?;
    let signed = with(client.clone(), "authorization", "Bearer 1")?;

    assert_eq!(client.get("/v1/user").await?.header("cache-control"), Some("no-cache"));
    assert_eq!(signed.get("/v1/user").await?.header("cache-control"), Some("private, no-cache"));
    assert_eq!(client.get("/v1/session").await?.header("cache-control"), Some("no-store"));
    assert_eq!(client.get("/v1/refused").await?.header("cache-control"), Some("no-store"));
    assert_eq!(client.get("/health").await?.header("cache-control"), Some("no-store"));
    Ok(())
}

#[tokio::test]
async fn keeps_the_request_id_of_the_client_when_it_is_safe() -> Test {
    let long = "a".repeat(65);
    let given = with(client(false)?, "x-request-id", "req_1.a-b")?.get("/health").await?;
    let unsafe_id = with(client(false)?, "x-request-id", "a b")?.get("/health").await?;
    let long_id = with(client(false)?, "x-request-id", &long)?.get("/health").await?;

    assert_eq!(given.header("x-request-id"), Some("req_1.a-b"));
    assert_ne!(unsafe_id.header("x-request-id"), Some("a b"));
    assert_ne!(long_id.header("x-request-id"), Some(long.as_str()));
    Ok(())
}

/// The tag of the resource, as its `GET` gives it.
async fn tag() -> std::result::Result<String, Box<dyn Error + Send + Sync>> {
    Ok(client(false)?.get("/v1/user").await?.header("etag").unwrap_or_default().to_owned())
}

#[tokio::test]
async fn answers_304_to_a_client_that_has_the_version() -> Test {
    let tag = tag().await?;
    let known = with(client(false)?, "if-none-match", &format!("\"old\", W/{tag}"))?.get("/v1/user").await?;
    let other = with(client(false)?, "if-none-match", "\"old\"")?.get("/v1/user").await?;

    assert_eq!((known.status(), known.body()), (StatusCode::NOT_MODIFIED, &b""[..]));
    assert_eq!((known.header("etag"), known.header("content-type")), (Some(tag.as_str()), None));
    assert_eq!(other.status(), StatusCode::OK);
    Ok(())
}

#[derive(Serialize)]
struct NoFields {}

#[tokio::test]
async fn tags_only_the_200_of_a_read() -> Test {
    assert_eq!(client(false)?.get("/v1/session").await?.header("etag").map(str::len), Some(34));
    assert_eq!(client(false)?.post("/v1/user", &json!({})).await?.header("etag"), None);
    Ok(())
}

/// The status of a write with this precondition.
async fn write(name: &'static str, value: &str) -> std::result::Result<StatusCode, Box<dyn Error + Send + Sync>> {
    let client = with(client(false)?, name, value)?;

    Ok(client.patch("/v1/user", &NoFields {}).await?.status())
}

#[tokio::test]
async fn writes_on_the_version_that_the_client_read() -> Test {
    assert_eq!(write("if-match", &tag().await?).await?, StatusCode::NO_CONTENT);
    assert_eq!(write("if-match", "*").await?, StatusCode::NO_CONTENT);
    assert_eq!(write("if-none-match", "\"old\"").await?, StatusCode::NO_CONTENT);
    assert_eq!(write("x-other", "1").await?, StatusCode::NO_CONTENT);
    Ok(())
}

#[tokio::test]
async fn refuses_a_write_on_another_version() -> Test {
    let weak = format!("W/{}", tag().await?);

    assert_eq!(write("if-match", "\"old\"").await?, StatusCode::PRECONDITION_FAILED);
    assert_eq!(write("if-match", &weak).await?, StatusCode::PRECONDITION_FAILED);
    assert_eq!(write("if-none-match", &weak).await?, StatusCode::PRECONDITION_FAILED);
    assert_eq!(write("if-none-match", "*").await?, StatusCode::PRECONDITION_FAILED);
    Ok(())
}

#[tokio::test]
async fn answers_an_error_as_problem_details() -> Test {
    let conflict = client(false)?.get("/v1/conflict").await?;
    let problem = json!({
        "type": "about:blank", "title": "Conflict", "status": 409, "detail": "Already published.", "field": "slug",
        "instance": instance(&conflict)
    });

    assert_eq!((conflict.status(), conflict.header("retry-after")), (StatusCode::CONFLICT, Some("60")));
    assert_eq!(conflict.json::<Value>()?, problem);
    assert_eq!(client(false)?.get("/v1/odd").await?.at("/title")?, "Error");
    Ok(())
}

#[tokio::test]
async fn shows_the_cause_of_an_internal_error_in_debug_only() -> Test {
    for path in ["/v1/unwritable", "/v1/panics/text"] {
        let hidden = client(false)?.get(path).await?;
        let title = "Internal Server Error";
        let problem = json!({ "type": "about:blank", "title": title, "status": 500, "instance": instance(&hidden) });

        assert_eq!((hidden.status(), hidden.json::<Value>()?), (StatusCode::INTERNAL_SERVER_ERROR, problem));
    }

    assert_eq!(detail(&client(true)?.get("/v1/unwritable").await?)?, "no JSON for it");
    Ok(())
}

#[tokio::test]
async fn answers_a_panic_as_an_internal_error() -> Test {
    assert_eq!(detail(&client(true)?.get("/v1/panics/text").await?)?, "panic: broken");
    assert_eq!(detail(&client(true)?.get("/v1/panics/string").await?)?, "panic: string");
    assert_eq!(detail(&client(true)?.get("/v1/panics/other").await?)?, "panic: unknown");
    Ok(())
}

#[test]
fn reads_as_an_error() {
    let problem = Problem::internal("disk full");

    assert_eq!((problem.status().as_u16(), problem.to_string()), (500, String::from("500 Internal Server Error")));
    assert_eq!(problem.source().map(ToString::to_string), Some(String::from("disk full")));
    assert_eq!(Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "Too big.").to_string(), "413 Content Too Large: Too big.");
}
