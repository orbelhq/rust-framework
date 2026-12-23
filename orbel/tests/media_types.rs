//! The bodies that an API refuses by what their headers say of them.

use std::error::Error;

use http::header::{ACCEPT, CONTENT_ENCODING, CONTENT_TYPE};
use orbel::testing::{Answer, Client};
use orbel::{App, Config, Form, Json, Method, NoContent, RouteError, Routes, StatusCode, patch, post};
use schemars::JsonSchema;
use serde::Deserialize;

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

const MERGE_PATCH: &str = "application/merge-patch+json";
const FORM: &str = "multipart/form-data; boundary=a";

#[derive(Debug, Deserialize, JsonSchema)]
struct Nothing {}

async fn read(Json(Nothing {}): Json<Nothing>) -> NoContent {
    NoContent
}

async fn read_form(Form(Nothing {}): Form<Nothing>) -> NoContent {
    NoContent
}

fn client() -> Result<Client, RouteError> {
    let routes = Routes::new([
        post("/", read),
        patch("/", read),
        post("/form", read_form),
        patch("/form", read_form),
        post("/avatar", read_form),
    ]);

    App::new(Config::default()).routes(|_| routes).build().map(Client::of)
}

/// The answer to a request, such as `POST /form`, whose body has this type and this coding.
async fn send(line: &str, media: &str, coding: &str) -> Outcome<Answer> {
    let (method, path) = line.split_once(' ').ok_or("a line has a method and a path")?;
    let content = if path == "/form" { "--a--\r\n" } else { "{}" };
    let request = http::Request::builder().method(method).uri(path);
    let request = request.header(CONTENT_TYPE, media).header(CONTENT_ENCODING, coding).body(content.into())?;

    client()?.send(request).await
}

#[tokio::test]
async fn refuses_a_compressed_body() -> Outcome<()> {
    for (path, media) in [("/", "application/json"), ("/form", FORM)] {
        let refused = send(&format!("POST {path}"), media, "gzip").await?;

        assert_eq!(
            (refused.status(), refused.header("accept-encoding")),
            (StatusCode::UNSUPPORTED_MEDIA_TYPE, Some("identity"))
        );
        assert_eq!(refused.at("/detail")?, "Send the body without a Content-Encoding.");
        assert_eq!(send(&format!("POST {path}"), media, "Identity").await?.status(), StatusCode::NO_CONTENT, "{path}");
        assert_eq!(send(&format!("POST {path}"), media, "").await?.status(), StatusCode::NO_CONTENT, "{path}");
    }

    Ok(())
}

/// A list of changes is not the object that the route reads, and only a `PATCH` says what it takes.
#[tokio::test]
async fn says_what_a_patch_takes() -> Outcome<()> {
    let changed = send("PATCH /", MERGE_PATCH, "").await?;
    let created = send("POST /", MERGE_PATCH, "").await?;
    let list = send("PATCH /", "application/json-patch+json", "").await?;

    assert_eq!(changed.header("accept-patch"), Some("application/json"));
    assert_eq!(created.header("accept-patch"), None);
    assert_eq!([changed, created, list].map(|answer| answer.status()), [StatusCode::UNSUPPORTED_MEDIA_TYPE; 3]);
    assert_eq!(send("PATCH /", "application/json", "").await?.status(), StatusCode::NO_CONTENT);
    for (method, path, taken) in [
        ("OPTIONS", "/", Some("application/json")),
        ("PUT", "/", Some("application/json")),
        ("OPTIONS", "/form", Some("multipart/form-data")),
        ("PATCH", "/form", Some("multipart/form-data")),
        ("OPTIONS", "/avatar", None),
    ] {
        let answer = send(&format!("{method} {path}"), "text/plain", "").await?;
        assert_eq!(answer.header("accept-patch"), taken, "{method} {path}");
    }

    Ok(())
}

#[tokio::test]
async fn reads_utf_8_alone() -> Outcome<()> {
    let refused = StatusCode::UNSUPPORTED_MEDIA_TYPE;

    for (path, media, status) in [
        ("/", "application/json; charset=iso-8859-1", refused),
        ("/", "application/json; Charset=\"UTF-16\"", refused),
        ("/form", "multipart/form-data; boundary=a; charset=latin1", refused),
        ("/", "application/json; charset=\"UTF-8\"", StatusCode::NO_CONTENT),
        ("/", "application/json; charset=us-ascii", StatusCode::NO_CONTENT),
        ("/", "application/json; profile=\"a; charset=latin1\"", StatusCode::NO_CONTENT),
    ] {
        assert_eq!(send(&format!("POST {path}"), media, "").await?.status(), status, "{media}");
    }

    let answer = send("POST /", "application/json; charset=utf-16", "").await?;
    assert_eq!(answer.at("/detail")?, "Send the body in UTF-8.");
    Ok(())
}

/// The next request of the client does not have the header.
#[tokio::test]
async fn sends_the_headers_of_one_request() -> Outcome<()> {
    let client = client()?;
    let coded = client.request(Method::POST, "/").json(&serde_json::json!({})).header(CONTENT_ENCODING, "gzip");

    assert_eq!(coded.send().await?.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(client.post("/", &serde_json::json!({})).await?.status(), StatusCode::NO_CONTENT);
    assert!(client.request(Method::GET, "/").header(ACCEPT, "a\nb").send().await.is_err());
    Ok(())
}
