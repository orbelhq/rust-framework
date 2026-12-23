//! A form with files: how it becomes the input of a handler, and where the files go.

use std::error::Error;
use std::path::Path;

use orbel::axum::body::Bytes;
use orbel::testing::{Answer, Client, MultipartForm};
use orbel::{
    App, Config, Form, Image, Problem, Resource, Result, RouteError, Routes, State, StatusCode, Upload, Uploads,
    header, post,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

type Test = std::result::Result<(), Box<dyn Error + Send + Sync>>;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n....";
const GIF: &[u8] = b"GIF89a....";

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Shape {
    Round,
    Square,
}

/// A file of any type, in a type of the application.
#[derive(Debug, Deserialize, JsonSchema)]
struct Attachment(Upload);

#[derive(Debug, Deserialize, JsonSchema)]
struct Profile {
    #[schemars(length(min = 1, max = 5))]
    name: String,
    age: Option<u8>,
    shape: Option<Shape>,
    /// A shape that the schema shows as any text.
    #[schemars(with = "Option<String>")]
    frame: Option<Shape>,
    extra: Option<Value>,
    #[serde(default)]
    tags: Vec<String>,
    avatar: Image,
    notes: Option<Attachment>,
}

async fn create(State(uploads): State<Uploads>, Form(input): Form<Profile>) -> Result<Resource<Value>> {
    let Profile { name, age, shape, frame, extra, tags, avatar, notes } = input;
    let notes = match notes {
        Some(Attachment(file)) => json!([file.name(), file.size(), file.content().await.map_err(Problem::internal)?]),
        None => Value::Null,
    };
    let path = uploads.store(avatar.0, "avatars").await?;

    let texts = json!([name, age, shape, frame, extra, tags]);

    Ok(Resource(json!({ "texts": texts, "notes": notes, "avatar": path })))
}

fn client(folder: &Path) -> std::result::Result<Client, RouteError> {
    let uploads = Uploads::new(folder);
    let small = Routes::new([post("/small", create).max_body(100)]);
    let router = Routes::new([post("/profiles", create)]).group("", small).with_state(uploads);

    Ok(Client::of(App::new(Config::default()).routes(|_| router).build()?))
}

/// The answer to a form sent as it is.
async fn answer(path: &str, form: MultipartForm) -> std::result::Result<Answer, Box<dyn Error + Send + Sync>> {
    let folder = tempfile::tempdir()?;
    let client = client(folder.path())?;

    client.post_form(path, form).await
}

fn profile() -> MultipartForm {
    MultipartForm::new().text("name", "Ada").file("avatar", "ada.png", PNG)
}

#[tokio::test]
async fn reads_the_texts_with_their_types() -> Test {
    let texts = [("age", "36"), ("shape", "round"), ("frame", "square"), ("extra", "x"), ("tags", "a"), ("tags", "b")];
    let form = texts.into_iter().fold(profile(), |form, (name, text)| form.text(name, text));
    let nothing = profile().text("age", "").text("shape", "");

    assert_eq!(
        answer("/profiles", form).await?.at("/data/texts")?,
        json!(["Ada", 36, "round", "square", "x", ["a", "b"]])
    );
    assert_eq!(answer("/profiles", nothing).await?.at("/data/texts")?, json!(["Ada", null, null, null, null, []]));
    assert_eq!(
        answer("/profiles", profile().text("age", "null")).await?.at("/errors")?,
        json!({ "age": ["The age field must be an integer."] })
    );
    Ok(())
}

#[tokio::test]
async fn reads_the_files_and_stores_them() -> Test {
    let folder = tempfile::tempdir()?;
    let form = profile().file("notes", "../n.txt", b"Hello");
    let created = client(folder.path())?.post_form("/profiles", form).await?;
    let path: String = serde_json::from_value(created.at("/data/avatar")?)?;
    let stored = path.strip_prefix("uploads/").ok_or("the path does not start with uploads/")?;

    assert_eq!(created.at("/data/notes")?, json!(["../n.txt", 5, b"Hello"]));
    assert_eq!(std::fs::read(folder.path().join(stored))?, PNG);
    Ok(())
}

#[tokio::test]
async fn names_every_wrong_field() -> Test {
    let wrong = answer("/profiles", MultipartForm::new().text("name", "Lovelace").text("age", "old")).await?;

    assert_eq!(wrong.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        wrong.at("/errors")?,
        json!({
            "age": ["The age field must be an integer."],
            "avatar": ["The avatar field is required."],
            "name": ["The name field must be at most 5 characters."],
        })
    );
    Ok(())
}

/// Every error of a form, as JSON.
async fn errors(form: MultipartForm) -> std::result::Result<String, Box<dyn Error + Send + Sync>> {
    Ok(answer("/profiles", form).await?.at("/errors")?.to_string())
}

#[tokio::test]
async fn refuses_a_file_in_the_place_of_a_text() -> Test {
    let expected = [
        ("age", "The age field must be an integer."),
        ("name", "The name field must be at least 1 characters."),
        ("shape", "The shape field must be one of: round, square."),
        ("frame", "The frame field is invalid"),
        ("tags", "The tags field must be an array."),
        ("extra", "The extra field must not be a file."),
    ];

    for (field, message) in expected {
        let errors = errors(profile().file(field, "round.txt", b"round")).await?;

        assert!(errors.contains(message), "{errors}");
    }

    Ok(())
}

#[tokio::test]
async fn refuses_what_is_no_image() -> Test {
    let text = errors(MultipartForm::new().text("name", "Ada").text("avatar", "ada.png")).await?;
    let file = errors(profile().file("avatar", "ada.png", b"no image")).await?;

    assert!(text.contains("The avatar field is invalid") && text.contains("expected a file"), "{text}");
    assert_eq!(file, r#"{"avatar":["The avatar field is invalid: it must be a JPEG, PNG, GIF or WebP image."]}"#);
    Ok(())
}

#[tokio::test]
async fn a_browser_without_a_chosen_file_sends_none() -> Test {
    let sent = answer("/profiles", profile().file("notes", "", b"")).await?;

    assert_eq!((sent.status(), sent.at("/data/notes")?), (StatusCode::OK, Value::Null));
    Ok(())
}

#[tokio::test]
async fn takes_10_mb_unless_the_route_sets_another_limit() -> Test {
    let sizes = [("/profiles", 9 << 20, 200), ("/profiles", 11 << 20, 413), ("/small", 10, 413)];

    for (path, size, status) in sizes {
        let form = profile().file("notes", "notes.txt", &vec![b'a'; size]);

        assert_eq!(answer(path, form).await?.status(), status, "{path} {size}");
    }

    Ok(())
}

/// The status of the answer to a body sent as `media`.
async fn status(media: &'static str, body: &'static [u8]) -> std::result::Result<u16, Box<dyn Error + Send + Sync>> {
    let client = client(Path::new("unused"))?;
    let request = http::Request::post("/profiles").header(header::CONTENT_TYPE, media);

    Ok(client.send(request.body(Bytes::from_static(body))?).await?.status().as_u16())
}

#[tokio::test]
async fn refuses_a_text_that_is_not_utf_8() -> Test {
    let body = b"--x\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\nAd\xff\r\n--x--\r\n";

    assert_eq!(status("multipart/form-data; boundary=x", body).await?, 400);
    Ok(())
}

#[tokio::test]
async fn refuses_a_body_that_is_no_form() -> Test {
    assert_eq!(status("application/json", b"{}").await?, 415);
    assert_eq!(status("multipart/form-data", b"{}").await?, 400);
    assert_eq!(status("multipart/form-data; boundary=x", b"{}").await?, 400);
    Ok(())
}

#[tokio::test]
async fn the_document_shows_a_form() -> Test {
    let router = Routes::new([post("/profiles", create)]).with_state(Uploads::new("unused"));
    let api = App::new(Config::default()).routes(|_| router).build()?;
    let body = api.openapi().pointer("/paths/~1profiles/post/requestBody").cloned().unwrap_or_default();
    let avatar = body.pointer("/content/multipart~1form-data/schema/properties/avatar/format");

    assert_eq!((body.get("required"), avatar), (Some(&json!(true)), Some(&json!("binary"))));
    Ok(())
}

/// The extension of the stored file.
async fn extension(name: &str, content: &[u8]) -> std::result::Result<Option<String>, Box<dyn Error + Send + Sync>> {
    let folder = tempfile::tempdir()?;
    let path = Uploads::new(folder.path()).store(Upload::new(name, content)?, "files").await?;

    Ok(Path::new(&path).extension().and_then(|extension| extension.to_str()).map(str::to_owned))
}

#[tokio::test]
async fn keeps_only_a_safe_extension() -> Test {
    assert_eq!(extension("photo.png", GIF).await?.as_deref(), Some("gif"));
    assert_eq!(extension("Report.DOCX", b"PK\x03\x04....").await?.as_deref(), Some("docx"));
    assert_eq!(extension("shell.php", b"<?php").await?, None);
    assert_eq!(extension("photo.svg", GIF).await?.as_deref(), Some("gif"));
    Ok(())
}

#[tokio::test]
async fn refuses_a_folder_that_could_leave_the_uploads() -> Test {
    let uploads = Uploads::new("unused");

    for folder in ["", "..", "a/b", "Avatars"] {
        assert!(uploads.store(Upload::new("a.txt", "a")?, folder).await.is_err(), "{folder}");
    }

    Ok(())
}
