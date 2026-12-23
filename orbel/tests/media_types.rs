//! The bodies that an API refuses by what their headers say of them.

use std::error::Error;

use http::header::{CONTENT_ENCODING, CONTENT_TYPE};
use orbel::testing::{Answer, Client};
use orbel::{App, Config, Form, Json, NoContent, Routes, StatusCode, patch, post};
use schemars::JsonSchema;
use serde::Deserialize;

type Outcome<T> = Result<T, Box<dyn Error>>;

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

/// The answer to a body of this type, in this coding.
async fn send((method, path): (&str, &str), media: &str, coding: &str) -> Outcome<Answer> {
    let routes = Routes::new([post("/", read), patch("/", read), post("/form", read_form)]);
    let client = Client::of(App::new(Config::default()).routes(|_| routes).build()?);
    let content = if path == "/form" { "--a--\r\n" } else { "{}" };
    let request = http::Request::builder().method(method).uri(path);
    let request = request.header(CONTENT_TYPE, media).header(CONTENT_ENCODING, coding).body(content.into())?;

    client.send(request).await
}

#[tokio::test]
async fn refuses_a_compressed_body() -> Outcome<()> {
    for (path, media) in [("/", "application/json"), ("/form", FORM)] {
        let refused = send(("POST", path), media, "gzip").await?;

        assert_eq!(
            (refused.status(), refused.header("accept-encoding")),
            (StatusCode::UNSUPPORTED_MEDIA_TYPE, Some("identity"))
        );
        assert_eq!(refused.at("/detail")?, "Send the body without a Content-Encoding.");
        assert_eq!(send(("POST", path), media, "Identity").await?.status(), StatusCode::NO_CONTENT, "{path}");
        assert_eq!(send(("POST", path), media, "").await?.status(), StatusCode::NO_CONTENT, "{path}");
    }

    Ok(())
}

/// A list of changes is not the object that the route reads, and only a `PATCH` says what it takes.
#[tokio::test]
async fn says_what_a_patch_takes() -> Outcome<()> {
    let changed = send(("PATCH", "/"), MERGE_PATCH, "").await?;
    let created = send(("POST", "/"), MERGE_PATCH, "").await?;
    let list = send(("PATCH", "/"), "application/json-patch+json", "").await?;

    assert_eq!(changed.header("accept-patch"), Some("application/json"));
    assert_eq!(created.header("accept-patch"), None);
    assert_eq!([changed, created, list].map(|answer| answer.status()), [StatusCode::UNSUPPORTED_MEDIA_TYPE; 3]);
    assert_eq!(send(("PATCH", "/"), "application/json", "").await?.status(), StatusCode::NO_CONTENT);
    Ok(())
}
