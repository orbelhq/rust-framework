//! What a handler of Axum may take and answer.

use std::error::Error;
use std::io;

use orbel::axum::body::{Body, Bytes, HttpBody};
use orbel::axum::extract::Request;
use orbel::axum::response::{IntoResponse, Response};
use orbel::header::{ETAG, IF_MATCH};
use orbel::testing::Client;
use orbel::{
    App, ClientIp, Config, HeaderMap, HeaderName, Json, Method, Path, Precondition, Query, Resource, RouteError,
    Routes, State, StatusCode, get, post, put,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use tower::ServiceExt;
use tower_http::services::ServeFile;

type Test = Result<(), Box<dyn Error + Send + Sync>>;

#[derive(Debug, Deserialize, JsonSchema)]
struct Search {
    word: String,
}

/// The parameters of a path of which the route has one only.
#[derive(Debug, Deserialize, JsonSchema)]
struct Seat {
    row: u8,
    place: u8,
}

async fn write(
    State(state): State<&'static str>,
    Path(id): Path<u8>,
    headers: HeaderMap,
    Json(sent): Json<Search>,
) -> Resource<Value> {
    Resource(json!([state, id, headers.contains_key("host"), sent.word]))
}

/// The version that the client read, among what else a handler takes.
async fn rewrite(
    State(state): State<&'static str>,
    Path(id): Path<u8>,
    Query(asked): Query<Search>,
    precondition: Precondition,
    Json(sent): Json<Search>,
) -> orbel::Result<Resource<Value>> {
    Ok(Resource(json!([state, id, asked.word, precondition.expected::<u64>()?, sent.word])))
}

async fn length(content: Request) -> Resource<Option<u64>> {
    Resource(content.body().size_hint().exact())
}

async fn word(Json(sent): Json<Search>) -> Resource<usize> {
    Resource(sent.word.len())
}

async fn stream() -> Response {
    Response::new(Body::from_stream(futures_util::stream::iter([
        Ok::<_, io::Error>(Bytes::from("a")),
        Ok(Bytes::from("b")),
    ])))
}

async fn seat(Path(seat): Path<Seat>) -> Resource<Value> {
    Resource(json!([seat.row, seat.place]))
}

async fn client_ip(ClientIp(client): ClientIp) -> Resource<String> {
    Resource(client.to_string())
}

/// A file, which `tower-http` sends with its own tag.
async fn file(request: Request) -> Response {
    ServeFile::new(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).oneshot(request).await.into_response()
}

/// An answer with a tag of its own, which is weak.
async fn weakly_tagged() -> Response {
    ([(ETAG, "W/\"1\"")], "text").into_response()
}

/// An answer that is empty for a `HEAD` only.
async fn empty_for_head(request: Request) -> Response {
    if request.method() == Method::HEAD { "" } else { "text" }.into_response()
}

fn client() -> Result<Client, RouteError> {
    let long = Routes::new([post("/words/{id}", write), put("/words/{id}", rewrite).require_precondition()])
        .with_state("state");
    let short = Routes::new([post("/short", word).max_body(20)]);
    let bodies =
        Routes::new([post("/length", length), get("/client", client_ip), get("/stream", stream)]).group("", short);
    let files = Routes::new([get("/file", file), get("/text", empty_for_head), get("/weak", weakly_tagged)]);

    App::new(Config::default()).routes(|_| long.group("", bodies).group("", files)).build().map(Client::of)
}

#[tokio::test]
async fn takes_up_to_five_arguments() -> Test {
    let written = client()?.post("/words/4", &json!({ "word": "a" })).await?;

    assert_eq!(written.at("/data")?, json!(["state", 4, true, "a"]));

    let client = client()?;
    let request = client.request(Method::PUT, "/words/4?word=b").header(IF_MATCH, "\"7\"");
    let rewritten = request.json(&json!({ "word": "a" })).send().await?;

    assert_eq!(rewritten.at("/data")?, json!(["state", 4, "b", 7, "a"]));
    Ok(())
}

#[tokio::test]
async fn reads_the_request_as_axum_gives_it() -> Test {
    assert_eq!(client()?.post("/length", &json!([1])).await?.at("/data")?, 3);
    Ok(())
}

#[tokio::test]
async fn takes_the_limit_that_a_layer_gives_to_a_body() -> Test {
    let long = client()?.post("/short", &json!({ "word": "far too long for this route" })).await?;
    let short = client()?.post("/short", &json!({ "word": "short" })).await?;

    assert_eq!((long.status(), short.status()), (StatusCode::PAYLOAD_TOO_LARGE, StatusCode::OK));
    Ok(())
}

#[test]
fn refuses_a_path_without_every_parameter_of_its_handler() {
    let routes = Routes::new([get("/rows/{row}", seat)]);
    let error = App::new(Config::default()).routes(|_| routes).build().err();

    assert_eq!(error, Some(RouteError::Parameters(String::from("GET /rows/{row}"))));
}

#[tokio::test]
async fn needs_the_address_of_the_client() -> Test {
    let service =
        App::new(Config::default()).routes(|_| Routes::new([get("/client", client_ip)])).build()?.into_service();
    let answer = service.oneshot(Request::get("/client").body(Body::empty())?).await?;

    assert_eq!(client()?.get("/client").await?.at("/data")?, "127.0.0.1");
    assert_eq!(answer.status(), StatusCode::INTERNAL_SERVER_ERROR);
    Ok(())
}

#[tokio::test]
async fn sends_a_stream_without_an_etag() -> Test {
    let streamed = client()?.get("/stream").await?;

    assert_eq!((streamed.body(), streamed.header("etag")), (&b"ab"[..], None));
    Ok(())
}

fn head(path: &str) -> Result<Request<Bytes>, Box<dyn Error + Send + Sync>> {
    Ok(Request::head(path).body(Bytes::new())?)
}

/// What a client that has this version receives: the status and the tag.
async fn known(path: &str, tag: &str) -> Result<(StatusCode, Option<String>), Box<dyn Error + Send + Sync>> {
    let client = client()?.with_header(HeaderName::from_static("if-none-match"), tag.parse()?);
    let answer = client.get(path).await?;

    Ok((answer.status(), answer.header("etag").map(str::to_owned)))
}

#[tokio::test]
async fn keeps_the_tag_of_a_file() -> Test {
    let sent = client()?.get("/file").await?;
    let tag = sent.header("etag").ok_or("no tag")?;
    let zipped = format!("{}-gzip\"", tag.trim_end_matches('"'));

    assert_eq!(client()?.send(head("/file")?).await?.header("etag"), Some(tag));
    assert_eq!(known("/file", &zipped).await?, (StatusCode::NOT_MODIFIED, Some(zipped)));
    Ok(())
}

#[tokio::test]
async fn compares_the_tag_of_a_handler() -> Test {
    let weak = || Some(String::from("W/\"1\""));

    assert_eq!(known("/weak", "\"1\"").await?, (StatusCode::NOT_MODIFIED, weak()));
    assert_eq!(known("/weak", "\"2\"").await?, (StatusCode::OK, weak()));
    Ok(())
}

#[tokio::test]
async fn gives_no_tag_to_the_empty_body_of_a_head() -> Test {
    assert!(client()?.get("/text").await?.header("etag").is_some());
    assert_eq!(client()?.send(head("/text")?).await?.header("etag"), None);
    Ok(())
}
