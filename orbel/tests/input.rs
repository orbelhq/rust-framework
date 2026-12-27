//! How the body and the query string of a request become the input of a handler.

use std::error::Error;

use http::header::CONTENT_TYPE;
use orbel::testing::{Answer, Client};
use orbel::{App, Config, Json, Patch, Query, Resource, Result, Routes, StatusCode, get, patch, post};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

type Test = std::result::Result<(), Box<dyn Error + Send + Sync>>;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Sort {
    #[serde(rename = "-id")]
    NewestFirst,
    Name,
}

/// Choices with a word on each, which their schema keeps.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Kind {
    /// With a number.
    Seated,
    /// Without one.
    Standing,
}

/// A code that checks itself.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String")]
struct Currency(String);

impl TryFrom<String> for Currency {
    type Error = &'static str;

    fn try_from(code: String) -> std::result::Result<Self, Self::Error> {
        if code.len() == 3 { Ok(Self(code)) } else { Err("a currency is a code such as EUR") }
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
struct Address {
    #[schemars(length(min = 2))]
    city: String,
    zip: u32,
}

/// A price, or a word in its place.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Price {
    Amount(u32),
    Named(Address),
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
struct Everything {
    #[schemars(email, length(max = 20))]
    email: String,
    #[schemars(url)]
    site: Option<String>,
    #[schemars(range(min = 13, max = 130))]
    age: Option<u32>,
    #[schemars(range(min = -5))]
    offset: Option<i32>,
    #[schemars(range(min = 0, max = 5))]
    rating: Option<f64>,
    active: Option<bool>,
    #[schemars(length(min = 1, max = 2), inner(length(max = 3)))]
    tags: Option<Vec<String>>,
    seats: Option<Vec<u32>>,
    sort: Option<Sort>,
    #[serde(rename = "type")]
    kind: Option<Kind>,
    address: Option<Address>,
    currency: Option<Currency>,
    price: Option<Price>,
    extra: Option<Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct UpdateTicket {
    #[serde(default)]
    #[schemars(length(max = 3))]
    seat: Patch<String>,
}

async fn from_body(Json(input): Json<Everything>) -> Result<Resource<Everything>> {
    Ok(Resource(input))
}

async fn from_query(Query(input): Query<Everything>) -> Result<Resource<Everything>> {
    Ok(Resource(input))
}

/// Updates a ticket whose seat is A1.
async fn update(Json(input): Json<UpdateTicket>) -> Result<Resource<Option<String>>> {
    let mut seat = Some(String::from("A1"));
    input.seat.apply(&mut seat);

    Ok(Resource(seat))
}

fn client() -> std::result::Result<Client, orbel::RouteError> {
    let router = Routes::new([post("/", from_body), get("/", from_query), patch("/ticket", update)]);

    App::new(Config::default()).routes(|_| router).build().map(Client::of)
}

/// What the handler answered: the input that it received.
fn received(answer: &Answer) -> serde_json::Result<Value> {
    answer.at("/data")
}

fn errors(answer: &Answer) -> serde_json::Result<Value> {
    answer.at("/errors")
}

async fn send(
    media: Option<&str>,
    body: &'static [u8],
) -> std::result::Result<StatusCode, Box<dyn Error + Send + Sync>> {
    let mut request = http::Request::post("/").body(bytes::Bytes::from_static(body))?;
    let media = media.map(str::parse).transpose()?;
    request.headers_mut().extend(media.map(|media| (CONTENT_TYPE, media)));

    Ok(client()?.send(request).await?.status())
}

/// The fields that were sent, among those that the handler received.
fn sent(answer: &Answer) -> std::result::Result<Value, Box<dyn Error + Send + Sync>> {
    let mut members: Map<String, Value> = serde_json::from_value(received(answer)?)?;
    members.retain(|_, value| !value.is_null());

    Ok(members.into())
}

#[tokio::test]
async fn reads_each_type_from_a_body() -> Test {
    let body = json!({
        "email": "ada@example.com", "site": "https://a.dev", "age": 36, "offset": -5, "rating": 4.5, "active": true,
        "tags": ["a", "b"], "seats": [1], "sort": "-id", "type": "seated", "address": { "city": "Nice", "zip": 6000 },
        "currency": "EUR", "price": { "city": "Nice", "zip": 6000 }, "extra": { "id": 1 }
    });
    let mut more = body.clone();
    more.as_object_mut().into_iter().for_each(|members| members.extend([(String::from("unknown"), json!(1))]));

    assert_eq!(sent(&client()?.post("/", &more).await?)?, body);
    Ok(())
}

#[tokio::test]
async fn reads_each_type_from_a_query_string() -> Test {
    let query = "email=ada%40example.com&site=&age=36&offset=-5&rating=4.5&active=true&tags=a&tags=2&seats=1&seats=2\
        &sort=-id&sort=name&type=standing&currency=EUR&price=3&extra=x";
    let expected = json!({
        "email": "ada@example.com", "age": 36, "offset": -5, "rating": 4.5, "active": true, "tags": ["a", "2"],
        "seats": [1, 2], "sort": "name", "type": "standing", "currency": "EUR", "price": 3, "extra": "x"
    });

    assert_eq!(sent(&client()?.get(&format!("/?{query}")).await?)?, expected);
    Ok(())
}

/// Sends a body that is refused, and returns the errors of its fields.
async fn refused(body: Value) -> std::result::Result<Value, Box<dyn Error + Send + Sync>> {
    let answer = client()?.post("/", &body).await?;
    assert_eq!(answer.status(), StatusCode::UNPROCESSABLE_ENTITY);

    Ok(errors(&answer)?)
}

#[tokio::test]
async fn reports_every_wrong_type_at_once() -> Test {
    let body = json!({
        "active": 1, "tags": ["a", 2], "sort": "id", "type": "x", "age": "1", "offset": 1.5, "rating": "x",
        "address": { "zip": "a" }, "price": "free"
    });
    let expected = json!({
        "active": ["The active field must be a boolean."],
        "address.city": ["The address.city field is required."],
        "address.zip": ["The address.zip field must be an integer."],
        "age": ["The age field must be an integer."],
        "email": ["The email field is required."],
        "offset": ["The offset field must be an integer."],
        "price": ["The price field is invalid."],
        "rating": ["The rating field must be a number."],
        "sort": ["The sort field must be one of: -id, name."],
        "tags.1": ["The tags.1 field must be a string."],
        "type": ["The type field must be one of: seated, standing."]
    });

    assert_eq!(refused(body).await?, expected);
    Ok(())
}

#[tokio::test]
async fn refuses_null_for_a_field_that_the_client_may_leave_out() -> Test {
    let body = json!({ "email": null, "age": null, "sort": null, "type": null, "address": null, "tags": [null] });
    let expected = json!({
        "address": ["The address field must be an object."],
        "age": ["The age field must be an integer."],
        "email": ["The email field must be a string."],
        "sort": ["The sort field must be a string.", "The sort field must be one of: -id, name."],
        "tags.0": ["The tags.0 field must be a string."],
        "type": ["The type field must be one of: seated, standing."]
    });

    assert_eq!(refused(body).await?, expected);
    assert_eq!(sent(&client()?.post("/", &json!({ "email": "a@b.dev", "extra": null })).await?)?.get("extra"), None);
    Ok(())
}

#[tokio::test]
async fn reports_every_rule_that_is_broken() -> Test {
    let body = json!({
        "email": "ada.lovelace.example.com", "site": "javascript:alert(1)", "age": 12, "offset": -6, "rating": 5.5,
        "tags": [], "address": { "city": "N", "zip": -1 }
    });
    let expected = json!({
        "address.city": ["The address.city field must be at least 2 characters."],
        "address.zip": ["The address.zip field must be at least 0."],
        "age": ["The age field must be at least 13."],
        "email": ["The email field must be at most 20 characters.", "The email field must be a valid email address."],
        "offset": ["The offset field must be at least -5."],
        "rating": ["The rating field must be at most 5."],
        "site": ["The site field must be a valid http or https URL."],
        "tags": ["The tags field must be at least 1 items."]
    });

    assert_eq!(refused(body).await?, expected);
    Ok(())
}

#[tokio::test]
async fn reports_what_a_type_refuses_beyond_its_schema() -> Test {
    let currency = json!({ "currency": ["The currency field is invalid: a currency is a code such as EUR."] });
    let range = "The address.zip field is invalid: invalid value: integer `1099511627776`, expected u32.";
    let far = json!({ "email": "a@b.dev", "address": { "city": "Nice", "zip": 1_u64 << 40 } });

    assert_eq!(refused(json!({ "email": "a@b.dev", "currency": "euro" })).await?, currency);
    let seats = refused(json!({ "email": "a@b.dev", "seats": [1, 1_u64 << 40] })).await?;

    assert_eq!(refused(far).await?, json!({ "address.zip": [range] }));
    assert!(seats.get("seats.1").is_some(), "{seats}");
    Ok(())
}

#[tokio::test]
async fn keeps_clears_or_sets_a_field_of_a_patch() -> Test {
    let client = client()?;

    assert_eq!(received(&client.patch("/ticket", &json!({})).await?)?, "A1");
    assert_eq!(received(&client.patch("/ticket", &json!({ "seat": null })).await?)?, Value::Null);
    assert_eq!(received(&client.patch("/ticket", &json!({ "seat": "B2" })).await?)?, "B2");
    assert_eq!(client.patch("/ticket", &json!({ "seat": "B200" })).await?.status(), StatusCode::UNPROCESSABLE_ENTITY);
    Ok(())
}

#[tokio::test]
async fn reports_the_wrong_text_of_a_query_string() -> Test {
    let refused = client()?.get("/?rating=NaN&age=ten&active=yes&tags=long&seats=x").await?;
    let expected = json!({
        "active": ["The active field must be a boolean."],
        "age": ["The age field must be an integer."],
        "email": ["The email field is required."],
        "rating": ["The rating field must be a number."],
        "seats.0": ["The seats.0 field must be an integer."],
        "tags.0": ["The tags.0 field must be at most 3 characters."]
    });

    assert_eq!(errors(&refused)?, expected);
    Ok(())
}

#[tokio::test]
async fn reads_json_bodies_only() -> Test {
    let valid = br#"{"email": "ada@example.com"}"#;

    assert_eq!(send(Some("application/json; charset=utf-8"), valid).await?, StatusCode::OK);
    assert_eq!(send(Some("application/vnd.api+json"), valid).await?, StatusCode::OK);
    assert_eq!(send(Some("application/merge-patch+json"), valid).await?, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(send(None, valid).await?, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(send(Some("text/plain"), valid).await?, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(send(Some("application/x-www-form-urlencoded"), b"").await?, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    Ok(())
}

#[tokio::test]
async fn refuses_a_body_that_is_no_json_object() -> Test {
    assert_eq!(send(Some("application/json"), b"{").await?, StatusCode::BAD_REQUEST);
    assert_eq!(send(Some("application/json"), b"[]").await?, StatusCode::BAD_REQUEST);
    assert_eq!(send(None, b"").await?, StatusCode::UNPROCESSABLE_ENTITY);
    Ok(())
}
