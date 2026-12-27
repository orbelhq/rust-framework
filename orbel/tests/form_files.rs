//! The files of a form are on the disk only as long as their request needs them. The test counts them in a temporary
//! folder of its own: no other one is in this file.

use std::error::Error;
use std::fs;
use std::path::Path;

use orbel::testing::{Client, MultipartForm};
use orbel::{App, Config, Form, Problem, Resource, Result, Routes, State, Upload, post};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Debug, Deserialize, JsonSchema)]
struct Note {
    #[schemars(with = "Option<String>")]
    size: Option<u8>,
    file: Upload,
}

/// Fails unless the file that the handler holds is the only one of the temporary folder.
async fn hold(State(folder): State<Box<Path>>, Form(note): Form<Note>) -> Result<Resource<(u64, Option<u8>)>> {
    let files = fs::read_dir(folder).map_err(Problem::internal)?.count();

    if files != 1 {
        return Err(Problem::internal(format!("{files} files")));
    }

    Ok(Resource((note.file.size(), note.size)))
}

/// Forms with a file, and the status of their answers.
fn forms() -> [(MultipartForm, u16); 5] {
    let form = || MultipartForm::new().file("file", "a.txt", b"first");

    [
        (form(), 200),
        (form().file("file", "b.txt", b"second"), 200),
        (form().file("unknown", "b.txt", b"b"), 200),
        (form().text("size", "large"), 422),
        (form().file("size", "b.txt", &vec![b'b'; 11 << 20]), 413),
    ]
}

#[tokio::test]
async fn leaves_no_file_behind_a_request() -> std::result::Result<(), Box<dyn Error + Send + Sync>> {
    let folder = tempfile::tempdir()?;
    tempfile::env::override_temp_dir(folder.path()).map_err(|_| "another test has a folder")?;
    let routes = Routes::new([post("/notes", hold)]).with_state(folder.path().into());
    let client = Client::of(App::new(Config::default()).routes(|_| routes).build()?);

    for (form, status) in forms() {
        let answer = client.post_form("/notes", form).await?;
        assert_eq!((answer.status().as_u16(), fs::read_dir(folder.path())?.count()), (status, 0));
    }

    Ok(())
}
