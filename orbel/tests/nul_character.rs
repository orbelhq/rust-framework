//! The NUL character, which not every storage can keep: no input lets it in.

use std::error::Error;

use orbel::testing::{Answer, Client, MultipartForm};
use orbel::{App, Config, Form, Json, Path, Query, Resource, RouteError, Routes, StatusCode, get, post};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

type Test = Result<(), Box<dyn Error + Send + Sync>>;

#[derive(Debug, Deserialize, JsonSchema)]
struct Note {
    title: Option<String>,
    /// Any JSON.
    extra: Option<Value>,
}

impl Note {
    fn into_answer(self) -> Resource<Value> {
        Resource(json!([self.title, self.extra]))
    }
}

async fn from_body(Json(note): Json<Note>) -> Resource<Value> {
    note.into_answer()
}

async fn from_query(Query(note): Query<Note>) -> Resource<Value> {
    note.into_answer()
}

async fn from_form(Form(note): Form<Note>) -> Resource<Value> {
    note.into_answer()
}

async fn from_path(Path(title): Path<String>) -> Resource<String> {
    Resource(title)
}

fn client() -> Result<Client, RouteError> {
    let routes = Routes::new([
        post("/notes", from_body).summary("Create a note").mcp(),
        get("/notes", from_query),
        post("/forms", from_form),
        get("/notes/{title}", from_path),
    ]);

    App::new(Config::default()).routes(|_| routes).build().map(Client::of)
}

/// The fields that the 422 names.
fn refused(answer: &Answer) -> Result<Value, Box<dyn Error + Send + Sync>> {
    assert_eq!(answer.status(), StatusCode::UNPROCESSABLE_ENTITY);

    Ok(answer.at("/errors")?)
}

#[tokio::test]
async fn refuses_it_anywhere_in_a_body() -> Test {
    let bodies = [
        ("title", json!({ "title": "a\0b" })),
        ("extra.b\0", json!({ "extra": { "b\0": 1 } })),
        ("extra.rows.1.seat", json!({ "extra": { "rows": ["a", { "seat": "\0" }] } })),
    ];

    for (name, body) in bodies {
        let expected = json!({ name: [format!("The {name} field must not contain the NUL character.")] });
        assert_eq!(refused(&client()?.post("/notes", &body).await?)?, expected);
    }

    Ok(())
}

#[tokio::test]
async fn refuses_it_in_a_query_string_and_a_form() -> Test {
    let expected = json!({ "title": ["The title field must not contain the NUL character."] });
    let form = MultipartForm::new().text("title", "a\0b");

    assert_eq!(refused(&client()?.get("/notes?title=a%00b").await?)?, expected);
    assert_eq!(refused(&client()?.post_form("/forms", form).await?)?, expected);
    Ok(())
}

#[tokio::test]
async fn finds_nothing_at_a_path_that_has_one() -> Test {
    assert_eq!(client()?.get("/notes/a%00b").await?.status(), StatusCode::NOT_FOUND);
    assert_eq!(client()?.get("/notes/a%2500b").await?.at("/data")?, "a%00b");
    Ok(())
}

#[tokio::test]
async fn refuses_it_in_the_arguments_of_a_tool() -> Test {
    let params = json!({ "name": "post_notes", "arguments": { "title": "a\0b" } });
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
    let answer = client()?.post("/mcp", &message).await?;

    let text = answer.at("/result/content/0/text")?.to_string();

    assert_eq!(answer.at("/result/isError")?, true);
    assert!(text.contains("The title field must not contain the NUL character."), "{text}");
    Ok(())
}
