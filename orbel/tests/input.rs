//! How the body and the query string of a request become the input of a handler.

use std::error::Error;

use orbel::input::Field;
use orbel::testing::{Answer, Client};
use orbel::{App, Body, Choice, Config, Input, Page, Paging, Patch, Query, Resource, Result, Router, StatusCode};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};

type Test = std::result::Result<(), Box<dyn Error>>;

#[derive(Debug, Choice, Serialize, JsonSchema)]
enum Sort {
    #[choice("-id")]
    NewestFirst,
    Name,
}

#[derive(Debug, Input, Serialize, JsonSchema)]
struct Everything {
    #[input(email, max = 20)]
    email: String,
    #[input(url)]
    site: Option<String>,
    #[input(min = 13, max = 130)]
    age: Option<u32>,
    #[input(min = -5)]
    offset: Option<i32>,
    #[input(max = 10)]
    delta: Option<i64>,
    #[input(min = 1)]
    size: Option<u64>,
    #[input(min = 0, max = 5)]
    rating: Option<f64>,
    active: Option<bool>,
    #[input(min = 1, max = 2)]
    tags: Option<Vec<String>>,
    sort: Option<Sort>,
    #[input(name = "type")]
    kind: Option<Value>,
}

#[derive(Debug, Input)]
struct UpdateTicket {
    #[input(max = 3)]
    seat: Patch<String>,
}

async fn from_body((): (), Body(input): Body<Everything>) -> Result<Resource<Everything>> {
    Ok(Resource(input))
}

async fn from_query((): (), Query(input): Query<Everything>) -> Result<Resource<Everything>> {
    Ok(Resource(input))
}

/// Updates a ticket whose seat is A1.
async fn update((): (), Body(input): Body<UpdateTicket>) -> Result<Resource<Option<String>>> {
    let mut seat = Some(String::from("A1"));
    input.seat.apply(&mut seat);

    Ok(Resource(seat))
}

async fn paged((): (), paging: Paging) -> Result<Page<i64>> {
    Ok(Page::new(vec![paging.offset(), paging.limit()], paging.meta(41)))
}

fn client() -> std::result::Result<Client, orbel::RouteError> {
    let router =
        Router::new(()).post("/", from_body).get("/", from_query).get("/pages", paged).patch("/ticket", update);

    App::new(Config::default()).routes(router).build().map(Client::new)
}

/// What the handler answered: the input that it received.
fn received(answer: &Answer) -> serde_json::Result<Value> {
    answer.at("/data")
}

fn errors(answer: &Answer) -> serde_json::Result<Value> {
    answer.at("/errors")
}

async fn send(media: Option<&str>, body: &'static [u8]) -> std::result::Result<StatusCode, Box<dyn Error>> {
    let mut request = http::Request::post("/").body(bytes::Bytes::from_static(body))?;
    let media = media.map(str::parse).transpose()?;
    request.headers_mut().extend(media.map(|media| (http::header::CONTENT_TYPE, media)));

    Ok(client()?.send(request).await?.status())
}

#[tokio::test]
async fn reads_each_type_from_a_body() -> Test {
    let body = json!({
        "email": "ada@example.com", "site": "https://a.dev", "age": 36, "offset": -5, "delta": -9, "size": 1,
        "rating": 4.5, "active": true, "tags": ["a", "b"], "sort": "-id", "type": {"id": 1}, "extra": 1
    });
    let expected = json!({
        "email": "ada@example.com", "site": "https://a.dev", "age": 36, "offset": -5, "delta": -9, "size": 1,
        "rating": 4.5, "active": true, "tags": ["a", "b"], "sort": "NewestFirst", "kind": {"id": 1}
    });

    assert_eq!(received(&client()?.post("/", &body).await?)?, expected);
    Ok(())
}

#[tokio::test]
async fn reads_each_type_from_a_query_string() -> Test {
    let query = "email=ada%40example.com&site=&age=36&offset=-5&delta=-9&size=1&rating=4.5&active=true\
        &tags=a&tags=b&sort=id&sort=name&type=x";
    let expected = json!({
        "email": "ada@example.com", "site": null, "age": 36, "offset": -5, "delta": -9, "size": 1, "rating": 4.5,
        "active": true, "tags": ["a", "b"], "sort": "Name", "kind": "x"
    });

    assert_eq!(received(&client()?.get(&format!("/?{query}")).await?)?, expected);
    Ok(())
}

/// Sends a body that is refused, and returns the errors of its fields.
async fn refused(body: Value) -> std::result::Result<Value, Box<dyn Error>> {
    let answer = client()?.post("/", &body).await?;
    assert_eq!(answer.status(), StatusCode::UNPROCESSABLE_ENTITY);

    Ok(errors(&answer)?)
}

#[tokio::test]
async fn reports_every_wrong_type_at_once() -> Test {
    let texts = json!({ "email": " ", "active": 1, "tags": ["a", 2], "sort": "id" });
    let numbers =
        json!({ "email": "a@b.dev", "age": -1, "offset": 1_u64 << 40, "delta": 1.5, "size": "1", "rating": "x" });
    let wrong_texts = json!({
        "active": ["The active field must be a boolean."],
        "email": ["The email field must be a non-empty string."],
        "sort": ["The sort field must be one of: -id, name."],
        "tags": ["The tags field must be a list of valid values."]
    });
    let wrong_numbers = json!({
        "age": ["The age field must be a positive integer or zero."],
        "delta": ["The delta field must be an integer."],
        "offset": ["The offset field must be an integer."],
        "rating": ["The rating field must be a number."],
        "size": ["The size field must be a positive integer or zero."]
    });

    assert_eq!(refused(texts).await?, wrong_texts);
    assert_eq!(refused(numbers).await?, wrong_numbers);
    Ok(())
}

#[tokio::test]
async fn reports_every_number_out_of_bounds() -> Test {
    let body =
        json!({ "email": "a@b.dev", "age": 12, "offset": -6, "delta": 11, "size": 0, "rating": 5.5, "tags": [] });
    let expected = json!({
        "age": ["The age field must be at least 13."],
        "delta": ["The delta field must be at most 10."],
        "offset": ["The offset field must be at least -5."],
        "rating": ["The rating field must be at most 5."],
        "size": ["The size field must be at least 1."],
        "tags": ["The tags field must be at least 1 entries."]
    });

    assert_eq!(refused(body).await?, expected);
    Ok(())
}

#[tokio::test]
async fn reports_every_broken_rule_of_a_field() -> Test {
    let expected = json!({
        "email": ["The email field must be a valid email address.", "The email field must be at most 20 characters."],
        "site": ["The site field must be a valid http or https URL."]
    });

    assert_eq!(refused(json!({ "email": "ada.lovelace.example.com", "site": "javascript:alert(1)" })).await?, expected);
    Ok(())
}

#[tokio::test]
async fn refuses_null_unless_the_field_can_be_cleared() -> Test {
    let expected = json!({
        "age": ["The age field must be a positive integer or zero."],
        "email": ["The email field must be a non-empty string."],
        "tags": ["The tags field must be a list of valid values."]
    });

    assert_eq!(refused(json!({ "email": null, "age": null, "tags": null })).await?, expected);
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

#[test]
fn reads_one_text_as_a_list() {
    assert_eq!(Vec::<u32>::from_text("7"), Some(vec![7]));
    assert_eq!(Vec::<u32>::from_text("x"), None);
}

#[tokio::test]
async fn reports_the_wrong_text_of_a_query_string() -> Test {
    let refused = client()?.get("/?rating=NaN&age=ten&active=yes&tags=+").await?;
    let expected = json!({
        "active": ["The active field must be a boolean."],
        "age": ["The age field must be a positive integer or zero."],
        "email": ["The email field is required."],
        "rating": ["The rating field must be a number."],
        "tags": ["The tags field must be a list of valid values."]
    });

    assert_eq!(errors(&refused)?, expected);
    Ok(())
}

#[tokio::test]
async fn reads_json_bodies_only() -> Test {
    let valid = br#"{"email": "ada@example.com"}"#;

    assert_eq!(send(Some("application/json; charset=utf-8"), valid).await?, StatusCode::OK);
    assert_eq!(send(Some("application/merge-patch+json"), valid).await?, StatusCode::OK);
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

#[tokio::test]
async fn refuses_a_body_over_a_megabyte() -> Test {
    let body = json!({ "email": "a".repeat(1 << 20) });

    assert_eq!(client()?.post("/", &body).await?.status(), StatusCode::PAYLOAD_TOO_LARGE);
    Ok(())
}

#[tokio::test]
async fn reads_the_page_of_a_list() -> Test {
    let first = json!({ "data": [0, 20], "meta": { "page": 1, "per_page": 20, "total": 41, "last_page": 3 } });
    let second = json!({ "data": [5, 5], "meta": { "page": 2, "per_page": 5, "total": 41, "last_page": 9 } });

    assert_eq!(client()?.get("/pages").await?.json::<Value>()?, first);
    assert_eq!(client()?.get("/pages?page=2&per_page=5").await?.json::<Value>()?, second);
    Ok(())
}

#[test]
fn cuts_a_page_out_of_a_list() -> Test {
    let second = Paging::new(2, 2).ok_or("out of range")?;
    let page = Page::cut(vec!["a", "b", "c"], second);
    let expected = json!({ "data": ["c"], "meta": { "page": 2, "per_page": 2, "total": 3, "last_page": 2 } });

    assert_eq!(serde_json::to_value(page)?, expected);
    Ok(())
}

#[tokio::test]
async fn refuses_a_page_out_of_range() -> Test {
    for query in ["page=0", "page=-1", "page=x", "per_page=0", "per_page=101", "per_page="] {
        let answer = client()?.get(&format!("/pages?{query}")).await?;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{query}");
    }

    Ok(())
}
