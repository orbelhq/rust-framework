//! What a handler of Axum may take and answer.

use std::error::Error;
use std::io;

use orbel::axum::body::{Body, Bytes, HttpBody};
use orbel::axum::extract::{DefaultBodyLimit, Request};
use orbel::axum::response::Response;
use orbel::testing::Client;
use orbel::{App, ClientIp, Config, HeaderMap, Json, Path, Resource, RouteError, Router, State, StatusCode};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use tower::ServiceExt;

type Test = Result<(), Box<dyn Error>>;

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

fn client() -> Result<Client, RouteError> {
    let four = Router::new().post("/words/{id}", write).with_state("state");
    let short = Router::new().post("/short", word).layer(DefaultBodyLimit::max(20));
    let bodies = Router::new().post("/length", length).get("/client", client_ip).get("/stream", stream).merge(short);

    App::new(Config::default()).routes(four.merge(bodies)).build().map(Client::new)
}

#[tokio::test]
async fn takes_up_to_four_arguments() -> Test {
    let written = client()?.post("/words/4", &json!({ "word": "a" })).await?;

    assert_eq!(written.at("/data")?, json!(["state", 4, true, "a"]));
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
    let routes = Router::new().get("/rows/{row}", seat);
    let error = App::new(Config::default()).routes(routes).build().err();

    assert_eq!(error, Some(RouteError::Parameters(String::from("GET /rows/{row}"))));
}

#[tokio::test]
async fn needs_the_address_of_the_client() -> Test {
    let service = App::new(Config::default()).routes(Router::new().get("/client", client_ip)).build()?.into_service();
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
