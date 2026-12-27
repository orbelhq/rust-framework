//! What an input asks for as a whole, and where its schema is checked.

use std::error::Error;

use http::header::CONTENT_TYPE;
use orbel::testing::Client;
use orbel::{App, Config, Json, Resource, RouteError, Routes, StatusCode, axum, post};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tower::ServiceExt;

type Test = Result<(), Box<dyn Error + Send + Sync>>;

/// Two dates in their order: a rule of the whole input.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, try_from = "Dates")]
struct Period(u32);

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Dates {
    start: u32,
    end: u32,
}

impl TryFrom<Dates> for Period {
    type Error = &'static str;

    fn try_from(dates: Dates) -> Result<Self, Self::Error> {
        dates.end.checked_sub(dates.start).map(Self).ok_or("the end comes before the start")
    }
}

/// An input whose pattern is no regular expression.
#[derive(Debug, Deserialize, JsonSchema)]
struct Broken {
    #[schemars(regex(pattern = "("))]
    word: Option<String>,
}

async fn last(Json(Period(days)): Json<Period>) -> Resource<u32> {
    Resource(days)
}

async fn broken(Json(input): Json<Broken>) -> Resource<Option<String>> {
    Resource(input.word)
}

fn client() -> Result<Client, RouteError> {
    App::new(Config::default()).routes(|_| Routes::new([post("/period", last)])).build().map(Client::of)
}

#[tokio::test]
async fn checks_an_input_as_a_whole() -> Test {
    let client = client()?;
    let reversed = client.post("/period", &json!({ "start": 3, "end": 1 })).await?;
    let unknown = client.post("/period", &json!({ "start": 1, "end": 3, "days": 2 })).await?;

    assert_eq!(client.post("/period", &json!({ "start": 1, "end": 3 })).await?.at("/data")?, 2);
    assert_eq!(reversed.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reversed.at("/detail")?, "The request is invalid: the end comes before the start.");
    assert_eq!(unknown.at("/errors")?, json!({ "days": ["The days field is unknown."] }));
    Ok(())
}

#[tokio::test]
async fn reports_100_errors_at_most() -> Test {
    let unknown: Map<String, Value> = (0..500).map(|index| (index.to_string(), json!(1))).collect();
    let refused = client()?.post("/period", &unknown).await?;

    assert_eq!(refused.at("/errors")?.as_object().map(Map::len), Some(100));
    Ok(())
}

#[test]
fn refuses_an_input_whose_schema_is_not_valid() {
    let refused = App::new(Config::default()).routes(|_| Routes::new([post("/broken", broken)])).build();
    let message = refused.err().map(|error| error.to_string()).unwrap_or_default();

    assert!(
        message.starts_with("the route `POST /broken` reads an input whose JSON Schema is not valid: "),
        "{message}"
    );
}

/// The API checks the contracts when it is built: another router has none.
#[tokio::test]
async fn reads_no_input_in_a_router_of_axum_alone() -> Test {
    let routes = axum::Router::new().route("/period", axum::routing::post(last));
    let request = http::Request::post("/period").header(CONTENT_TYPE, "application/json");
    let answer = routes.oneshot(request.body(axum::body::Body::from(r#"{"start":1,"end":3}"#))?).await?;

    assert_eq!(answer.status(), StatusCode::INTERNAL_SERVER_ERROR);
    Ok(())
}
