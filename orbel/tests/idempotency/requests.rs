//! Which requests are the same one, and which routes can run once.

use orbel::testing::{Answer, Client, MultipartForm};
use orbel::{App, Config, Form, Resource, RouteError, Routes, State, StatusCode, Upload, delete, get, post, put};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{Bank, Outcome, Payments, with, with_key};

/// The answer to a payment that has these headers with its key.
async fn pay_with(bank: &Bank, keys: &[&str]) -> Outcome<Answer> {
    let mut request = http::Request::post("/payments").header("content-type", "application/json");

    for key in keys {
        request = request.header("idempotency-key", *key);
    }

    bank.client.send(request.body(r#"{"cents":5}"#.into())?).await
}

#[tokio::test]
async fn asks_for_a_key() -> Outcome<()> {
    let (bank, long) = (Bank::open().await?, "a".repeat(256));
    let wrong: [&[&str]; 8] = [&[], &[""], &["\"\""], &["a b"], &["a\"b"], &["a\\b"], &["a", "a"], &[&long]];

    for keys in wrong {
        let refused = pay_with(&bank, keys).await?;

        assert_eq!(refused.status(), StatusCode::BAD_REQUEST, "{keys:?}");
        assert_eq!(
            refused.at("/detail")?,
            "Send an Idempotency-Key, such as a new UUID, and the same one to try again."
        );
    }

    assert_eq!((bank.payments.runs(), bank.payments.total().await?), (0, 0));
    Ok(())
}

#[tokio::test]
async fn reads_a_key_with_or_without_its_quotes() -> Outcome<()> {
    let (bank, long) = (Bank::open().await?, "a".repeat(255));

    for keys in ["\"b\"", "b", &long] {
        assert_eq!(pay_with(&bank, &[keys]).await?.status(), StatusCode::CREATED);
    }

    assert_eq!(bank.payments.runs(), 2);
    Ok(())
}

/// The number of the run that answers a change.
async fn change(client: &Client, path: &str, body: &Value) -> Outcome<(StatusCode, Option<Value>)> {
    let answer = client.patch(path, body).await?;

    Ok((answer.status(), answer.at("/data/1").ok()))
}

#[tokio::test]
async fn keeps_an_answer_for_a_path_a_query_and_a_version() -> Outcome<()> {
    let bank = Bank::open().await?;
    let (client, empty) = (with_key(&bank.client, "a")?, json!({}));
    let another = StatusCode::UNPROCESSABLE_ENTITY;

    assert_eq!(change(&client, "/payments/1", &empty).await?, (StatusCode::OK, Some(json!(1))));
    assert_eq!(change(&client, "/payments/2", &empty).await?, (StatusCode::OK, Some(json!(2))));
    assert_eq!(change(&client, "/versions/1", &empty).await?, (StatusCode::OK, Some(json!(3))));
    assert_eq!(change(&client, "/payments/1", &empty).await?, (StatusCode::OK, Some(json!(1))));
    assert_eq!(change(&client, "/payments/1?all=1", &empty).await?.0, another);
    assert_eq!(change(&client, "/payments/1", &json!({ "a": 1 })).await?.0, another);
    assert_eq!(change(&with(&client, "accept-version", "2")?, "/payments/1", &empty).await?.0, another);
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
struct Receipt {
    name: String,
    file: Upload,
    copy: Option<Upload>,
}

async fn store(State(payments): State<Payments>, Form(receipt): Form<Receipt>) -> orbel::Result<Resource<Value>> {
    let size = receipt.file.size() + receipt.copy.map_or(0, |copy| copy.size());

    Ok(Resource(json!([receipt.name, size, payments.ran()])))
}

fn form(name: &str, content: &[u8]) -> MultipartForm {
    MultipartForm::new().text("name", name).file("file", "a.txt", content)
}

/// The form of Ada with another boundary and its fields in another order.
fn reordered() -> http::Result<http::Request<bytes::Bytes>> {
    let body = "--z\r\nContent-Disposition: form-data; name=\"copy\"; filename=\"b.txt\"\r\n\r\nfour\r\n\
                --z\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.txt\"\r\n\r\none\r\n\
                --z\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\nAda\r\n--z--\r\n";

    http::Request::post("/receipts").header("content-type", "multipart/form-data; boundary=z").body(body.into())
}

/// A browser gives another boundary to each form that it sends: what the form holds is what counts.
#[tokio::test]
async fn compares_what_a_form_holds() -> Outcome<()> {
    let receipts = |payments| Routes::new([post("/receipts", store).idempotent()]).with_state(payments);
    let bank = Bank::with(|_, payments| receipts(payments)).await?;
    let client = with_key(&bank.client, "a")?;
    let first = client.post_form("/receipts", form("Ada", b"one").file("copy", "b.txt", b"four")).await?;

    assert_eq!(first.at("/data")?, json!(["Ada", 7, 1]));
    assert_eq!(client.send(reordered()?).await?.at("/data")?, json!(["Ada", 7, 1]));

    let copied = [form("Ada", b"two"), form("Alan", b"one")].map(|other| other.file("copy", "b.txt", b"four"));

    for other in copied.into_iter().chain([form("Ada", b"one")]) {
        assert_eq!(client.post_form("/receipts", other).await?.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    Ok(())
}

/// The same handler reads a form with or without a key: two sends then run twice.
#[tokio::test]
async fn reads_a_form_without_a_key() -> Outcome<()> {
    let bank = Bank::with(|_, payments| Routes::new([post("/receipts", store)]).with_state(payments)).await?;
    let first = bank.client.post_form("/receipts", form("Ada", b"one")).await?;
    let second = bank.client.post_form("/receipts", form("Ada", b"one")).await?;

    assert_eq!([first.at("/data")?, second.at("/data")?], [json!(["Ada", 3, 1]), json!(["Ada", 3, 2])]);
    Ok(())
}

/// The error of an API that has only this route.
fn refused(route: orbel::Route) -> Option<RouteError> {
    App::new(Config::default()).routes(|_| Routes::new([route])).build().err()
}

#[test]
fn runs_once_only_a_post_or_a_patch() {
    let answer = || async { Resource(1) };
    let idempotent = |route: &str| Some(RouteError::Idempotent(route.into()));

    assert_eq!(refused(get("/", answer).idempotent()), idempotent("GET /"));
    assert_eq!(refused(put("/", answer).idempotent()), idempotent("PUT /"));
    assert_eq!(refused(delete("/", answer).idempotent()), idempotent("DELETE /"));
    assert_eq!(refused(post("/", answer).summary("Pay").mcp().idempotent()), idempotent("POST /"));
}

#[tokio::test]
async fn documents_the_key() -> Outcome<()> {
    let bank = Bank::open().await?;
    let operation = bank.client.api().openapi().pointer("/paths/~1payments/post").cloned().unwrap_or_default();
    let key = operation.pointer("/parameters/0").cloned().unwrap_or_default();

    assert_eq!((key.get("name"), key.get("required")), (Some(&json!("Idempotency-Key")), Some(&json!(true))));

    for status in ["400", "409", "422"] {
        assert!(operation.pointer(&format!("/responses/{status}")).is_some(), "{status}");
    }

    Ok(())
}
