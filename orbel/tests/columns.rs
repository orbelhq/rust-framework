//! Each field of a model has its column, whatever keeps the model.

use std::error::Error;

use orbel::{Database, Model, Problem, Secret, StatusCode, Storage, StorageError, Table, Values};
use serde::{Deserialize, Serialize};
use sqlx::raw_sql;
use tempfile::TempDir;

type Test = Result<(), Box<dyn Error>>;

/// A note whose `values` forgets the color.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
struct Note {
    id: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    text: String,
    #[serde(rename = "type")]
    #[sqlx(rename = "type")]
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
}

impl Model for Note {
    const TABLE: &'static str = "notes";

    fn id_mut(&mut self) -> &mut i64 {
        &mut self.id
    }

    fn values(&self) -> Values {
        vec![("text", self.text.clone().into()), ("type", self.kind.clone().into())]
    }
}

/// The notes in a JSON file, then in a database.
async fn tables() -> Result<(TempDir, [Table<Note>; 2]), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let url = Secret::new(format!("sqlite:{}", folder.path().join("api.sqlite").display()));
    let database = Database::connect(&url).await?;
    let Database::Sqlite(pool) = &database else { return Err("not SQLite".into()) };
    raw_sql("CREATE TABLE notes (id INTEGER PRIMARY KEY, text TEXT NOT NULL, type TEXT NOT NULL, color TEXT)")
        .execute(pool)
        .await?;
    let tables = [Storage::json(folder.path()), Storage::Database(database)];

    Ok((folder, tables.map(|storage| Table::new(&storage))))
}

fn check_forgotten<T>(result: Result<T, StorageError>) -> Test {
    let error = result.err().ok_or("no error")?;

    assert_eq!(error.to_string(), "the `values` of the model of `notes` have no column `color` for its field");
    assert_eq!(Problem::from(error).status(), StatusCode::INTERNAL_SERVER_ERROR);
    Ok(())
}

async fn refuse_the_forgotten_field(notes: &Table<Note>) -> Test {
    let first = notes.create(Note { kind: String::from("list"), ..Note::default() }).await?;

    check_forgotten(notes.create(Note { color: Some(String::from("blue")), ..Note::default() }).await)?;
    check_forgotten(notes.update(first.id, |note| note.color = Some(String::from("red"))).await)?;
    assert_eq!(notes.select().take(9).await?, [first]);
    Ok(())
}

#[tokio::test]
async fn refuses_a_field_that_a_database_would_lose() -> Test {
    let (_folder, [files, database]) = tables().await?;

    refuse_the_forgotten_field(&files).await?;
    refuse_the_forgotten_field(&database).await
}
