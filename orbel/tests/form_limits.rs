//! What a form cannot do: hold too much, or name a file that it does not send.

use std::error::Error;

use orbel::testing::{Answer, Client, MultipartForm};
use orbel::{App, Config, Form, Json, Resource, Routes, Upload, post};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

type Test = Result<(), Box<dyn Error + Send + Sync>>;

#[derive(Debug, Deserialize, JsonSchema)]
struct Note {
    file: Upload,
}

async fn form(Form(Note { file }): Form<Note>) -> Resource<u64> {
    Resource(file.size())
}

async fn body(Json(Note { file }): Json<Note>) -> Resource<u64> {
    Resource(file.size())
}

fn client() -> Result<Client, orbel::RouteError> {
    let routes = Routes::new([post("/forms", form), post("/bodies", body)]);

    App::new(Config::default()).routes(|_| routes).build().map(Client::of)
}

async fn answer(form: MultipartForm) -> Result<Answer, Box<dyn Error + Send + Sync>> {
    client()?.post_form("/forms", form).await
}

fn note() -> MultipartForm {
    MultipartForm::new().file("file", "a.txt", b"Hello")
}

#[tokio::test]
async fn takes_1000_fields() -> Test {
    let form = (0..999).fold(note(), |form, _| form.text("a", ""));

    assert_eq!(answer(form.clone()).await?.status(), 200);
    assert_eq!(answer(form.text("a", "")).await?.status(), 413);
    Ok(())
}

#[tokio::test]
async fn takes_20_files() -> Test {
    let form = (0..19).fold(note(), |form, _| form.file("file", "b.txt", b"b"));

    assert_eq!(answer(form.clone()).await?.status(), 200);
    assert_eq!(answer(form.file("file", "b.txt", b"b")).await?.status(), 413);
    Ok(())
}

#[tokio::test]
async fn takes_1_mb_of_texts_in_all() -> Test {
    let half = "a".repeat(1 << 19);

    assert_eq!(answer(note().text("a", &half).text("b", &half)).await?.status(), 200);
    assert_eq!(answer(note().text("a", &half).text("b", &half).text("c", "a")).await?.status(), 413);
    Ok(())
}

#[tokio::test]
async fn a_json_body_names_no_file_of_the_server() -> Test {
    for file in [json!({ "file": "/etc/hostname" }), json!("/etc/hostname"), json!({ "file": "file" })] {
        let refused = client()?.post("/bodies", &json!({ "file": file })).await?;

        assert_eq!(refused.status(), 422);
        assert!(refused.at("/errors/file/0")?.is_string(), "{file}");
    }

    Ok(())
}
