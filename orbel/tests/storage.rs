//! The tables of the application, kept in JSON files.

use std::error::Error;
use std::fs;

use orbel::{Choice, Config, Paging, Patch, Problem, StatusCode, Storage, StorageError, Table};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tempfile::TempDir;

type Test = Result<(), Box<dyn Error>>;

#[derive(Debug, PartialEq, Deserialize)]
struct Book {
    id: i64,
    title: String,
    pages: Option<f64>,
    #[serde(default)]
    lent: bool,
}

/// The order of a list, as a client asks for it.
#[derive(Debug, Clone, Copy, Choice)]
enum Sort {
    Title,
    #[choice("-pages")]
    Longest,
}

/// The changes of a book: only the fields sent change.
#[derive(Serialize)]
struct UpdateBook {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Patch::is_keep")]
    pages: Patch<u32>,
}

fn storage(folder: &TempDir) -> Storage {
    Storage::new(&Config { storage_path: folder.path().join("tables"), ..Config::default() })
}

/// A table of three books, in a folder of its own.
async fn library() -> Result<(TempDir, Table<Book>), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let books = Table::new(&storage(&folder));

    for (title, pages) in [("Emma", json!(400)), ("Dune", json!(612.5)), ("Emma", Value::Null)] {
        books.create(&json!({ "id": 9, "title": title, "pages": pages, "lent": title == "Dune" })).await?;
    }

    Ok((folder, books))
}

fn ids(books: impl IntoIterator<Item = Book>) -> Vec<i64> {
    books.into_iter().map(|book| book.id).collect()
}

#[tokio::test]
async fn keeps_the_models_in_the_file_of_their_table() -> Test {
    let (folder, books) = library().await?;
    let written: Value = serde_json::from_slice(&fs::read(folder.path().join("tables/books.json"))?)?;

    assert_eq!(written.pointer("/2"), Some(&json!({ "title": "Dune", "pages": 612.5, "lent": true })));
    assert_eq!(books.find(2).await?, Book { id: 2, title: "Dune".into(), pages: Some(612.5), lent: true });
    assert_eq!(books.clone().find_many(&[3, 7, 1]).await?.into_keys().collect::<Vec<_>>(), [1, 3]);
    Ok(())
}

#[tokio::test]
async fn changes_the_fields_sent_only() -> Test {
    let (_folder, books) = library().await?;
    let renamed = books.update(1, &UpdateBook { title: Some("Persuasion".into()), pages: Patch::Keep }).await?;
    let cleared = books.update(1, &UpdateBook { title: None, pages: Patch::Clear }).await?;
    let set = books.update(1, &UpdateBook { title: None, pages: Patch::Set(249) }).await?;

    assert_eq!((renamed.title.as_str(), renamed.pages), ("Persuasion", Some(400.0)));
    assert_eq!((cleared.title.as_str(), cleared.pages), ("Persuasion", None));
    assert_eq!(books.find(1).await?, set);
    Ok(())
}

#[tokio::test]
async fn never_gives_the_id_of_a_deleted_model_again() -> Test {
    let (_folder, books) = library().await?;
    books.delete(3).await?;

    assert_eq!(books.create(&json!({ "title": "Ulysses" })).await?.id, 4);
    assert_eq!(ids(books.select().paginate(Paging::default()).await?.into_records()), [1, 2, 4]);
    Ok(())
}

#[tokio::test]
async fn answers_404_for_a_missing_model() -> Test {
    let (_folder, books) = library().await?;
    books.delete(2).await?;
    let missing = [books.find(2).await.err(), books.update(2, &json!({})).await.err(), books.delete(2).await.err()];

    for error in missing.into_iter().chain([books.delete(8).await.err()]) {
        assert!(matches!(error, Some(StorageError::Missing { model: "Book", .. })));
    }

    let problem = Problem::from(StorageError::Missing { model: "Book", id: 2 });
    assert_eq!(
        (problem.status(), problem.to_string().as_str()),
        (StatusCode::NOT_FOUND, "404 Not Found: Book 2 does not exist.")
    );
    Ok(())
}

/// The ids of the books in this order.
async fn sorted(books: &Table<Book>, field: &'static str) -> Result<Vec<i64>, StorageError> {
    Ok(ids(books.select().sort_by(Some(field)).paginate(Paging::default()).await?.into_records()))
}

#[tokio::test]
async fn sorts_the_models() -> Test {
    let (_folder, books) = library().await?;
    books.create(&json!({ "title": "Ulysses", "pages": 730 })).await?;

    assert_eq!(sorted(&books, "-id").await?, [4, 3, 2, 1]);
    assert_eq!(sorted(&books, Sort::Title.into()).await?, [2, 1, 3, 4]);
    assert_eq!(sorted(&books, Sort::Longest.into()).await?, [4, 2, 1, 3]);
    assert_eq!(sorted(&books, "lent").await?, [4, 1, 3, 2]);
    Ok(())
}

#[tokio::test]
async fn filters_the_models() -> Test {
    let (_folder, books) = library().await?;
    let shortest = books.select().filter("title", Some("Emma")).sort_by(Some("pages")).first().await?;
    let lent = books.select().filter("title", None::<&str>).filter("lent", Some(true)).first().await?;

    assert_eq!((ids(shortest), ids(lent)), (vec![3], vec![2]));
    assert_eq!(books.select().filter("title", Some("Ulysses")).first().await?, None);
    Ok(())
}

#[tokio::test]
async fn cuts_a_page() -> Test {
    let (_folder, books) = library().await?;
    let second = books.select().paginate(Paging::new(2, 2).ok_or("no page")?).await?.map(|book| book.id);

    assert_eq!(
        serde_json::to_value(second)?,
        json!({ "data": [3], "meta": { "page": 2, "per_page": 2, "total": 3, "last_page": 2 } })
    );
    Ok(())
}

#[tokio::test]
async fn refuses_a_field_that_the_model_does_not_have() -> Test {
    let (_folder, books) = library().await?;
    let sorted = books.select().sort_by(Some("-size")).first().await.err();
    let filtered = books.select().filter("size", Some(1)).paginate(Paging::default()).await.err();

    assert_eq!(sorted.map(|error| error.to_string()).as_deref(), Some("Book has no field `size`"));
    assert_eq!(filtered.map(Problem::from).map(|problem| problem.status()), Some(StatusCode::INTERNAL_SERVER_ERROR));
    Ok(())
}

#[tokio::test]
async fn never_stores_values_that_make_no_model() -> Test {
    let (_folder, books) = library().await?;

    assert!(books.create(&json!({ "pages": 3 })).await.is_err());
    assert!(books.create(&"Emma").await.is_err());
    assert!(books.update(1, &json!({ "title": null })).await.is_err());
    assert_eq!(books.find(1).await?.title, "Emma");
    assert_eq!(ids(books.select().paginate(Paging::default()).await?.into_records()), [1, 2, 3]);
    Ok(())
}

/// A model that flattens another one: serde does not tell its fields.
#[derive(Debug, Deserialize)]
struct Loan {
    #[serde(flatten)]
    book: Book,
}

#[tokio::test]
async fn filters_a_model_that_does_not_tell_its_fields() -> Test {
    let folder = tempfile::tempdir()?;
    let loans = Table::<Loan>::new(&storage(&folder));
    loans.create(&json!({ "title": "Emma" })).await?;
    let found = loans.select().filter("title", Some("Emma")).first().await?;

    assert_eq!(found.map(|loan| loan.book.id), Some(1));
    assert!(folder.path().join("tables/loans.json").exists());
    Ok(())
}

#[tokio::test]
async fn loses_no_change_of_two_requests_at_once() -> Test {
    let folder = tempfile::tempdir()?;
    let (one, other) = (Table::<Book>::new(&storage(&folder)), Table::<Book>::new(&storage(&folder)));
    let book = json!({ "title": "Emma" });

    for _ in 0..10 {
        tokio::try_join!(one.create(&book), other.create(&book), one.create(&book))?;
    }

    assert_eq!(one.find(30).await?.id, 30);
    Ok(())
}

#[tokio::test]
async fn says_which_file_is_damaged() -> Test {
    let (folder, books) = library().await?;
    fs::write(folder.path().join("tables/books.json"), "[]")?;
    let message = books.find(1).await.err().ok_or("no error")?.to_string();

    assert!(message.contains("books.json is not a table: "), "{message}");
    assert!(books.create(&json!({ "title": "Emma" })).await.is_err());
    assert_eq!(fs::read_to_string(folder.path().join("tables/books.json"))?, "[]");
    Ok(())
}
