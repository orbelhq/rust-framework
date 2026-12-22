//! The tables of the application, kept in JSON files.

use std::error::Error;
use std::fs;

use orbel::{Model, Paging, Problem, StatusCode, Storage, StorageError, Table, Values};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tempfile::TempDir;

type Test = Result<(), Box<dyn Error>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
struct Book {
    id: i64,
    title: String,
    pages: Option<i64>,
    rating: f64,
    lent: bool,
}

impl Model for Book {
    const TABLE: &'static str = "books";

    fn id_mut(&mut self) -> &mut i64 {
        &mut self.id
    }

    fn values(&self) -> Values {
        vec![
            ("title", self.title.clone().into()),
            ("pages", self.pages.into()),
            ("rating", self.rating.into()),
            ("lent", self.lent.into()),
        ]
    }
}

fn book(title: &str, pages: Option<i64>) -> Book {
    Book { id: 9, title: title.into(), pages, rating: 4.5, lent: title == "Dune" }
}

/// A table of three books, in a folder of its own.
async fn library() -> Result<(TempDir, Table<Book>), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let books = Table::new(&Storage::json(folder.path().join("tables")));

    for (title, pages) in [("Emma", Some(400)), ("Dune", Some(612)), ("Emma", None)] {
        books.create(book(title, pages)).await?;
    }

    Ok((folder, books))
}

#[tokio::test]
async fn keeps_the_models_in_the_file_of_their_table() -> Test {
    let (folder, books) = library().await?;
    let written: Value = serde_json::from_slice(&fs::read(folder.path().join("tables/books.json"))?)?;
    let dune = json!({ "id": 2, "title": "Dune", "pages": 612, "rating": 4.5, "lent": true });

    assert_eq!(written.get("2"), Some(&dune));
    assert_eq!(books.find(2).await?, Some(Book { id: 2, ..book("Dune", Some(612)) }));
    assert!(format!("{books:?}").starts_with("Table { name: \"books\""));
    assert!(format!("{:?}", books.select().sort_by(Some("title"))).contains("column: \"title\""));
    Ok(())
}

#[tokio::test]
async fn finds_nothing_before_the_first_model() -> Test {
    let folder = tempfile::tempdir()?;
    let books = Table::<Book>::new(&Storage::json(folder.path().join("tables")));

    assert_eq!((books.select().first().await?, books.find(1).await?), (None, None));
    assert!(!folder.path().join("tables").exists());
    Ok(())
}

#[tokio::test]
async fn changes_a_model_but_its_id() -> Test {
    let (_folder, books) = library().await?;
    let renamed = books.update(1, |book| (book.id, book.title) = (8, "Persuasion".into())).await?;

    assert_eq!(renamed, Some(Book { id: 1, ..book("Persuasion", Some(400)) }));
    assert_eq!(books.find(1).await?, renamed);
    assert_eq!(books.update(7, |book| book.title.clear()).await?, None);
    Ok(())
}

/// The rule that a book is lent.
#[derive(Debug, PartialEq, Eq)]
struct NotLent;

const fn only_lent(book: &Book) -> Result<(), NotLent> {
    if book.lent { Ok(()) } else { Err(NotLent) }
}

impl Book {
    /// Changes the book before it refuses: nothing of it is stored.
    fn give_back(&mut self) -> Result<(), NotLent> {
        self.title.clear();
        only_lent(self)?;

        self.lent = false;
        Ok(())
    }
}

#[tokio::test]
async fn changes_a_model_only_when_its_rule_lets_it() -> Test {
    let (_folder, books) = library().await?;

    assert_eq!(books.try_update(1, Book::give_back).await?, Err(NotLent));
    assert_eq!(books.find(1).await?, Some(Book { id: 1, ..book("Emma", Some(400)) }));
    assert_eq!(books.try_update(2, Book::give_back).await?, Ok(Some(Book { id: 2, ..book("", Some(612)) })));
    assert_eq!(books.try_update(7, Book::give_back).await?, Ok(None));
    Ok(())
}

#[tokio::test]
async fn deletes_a_model_only_when_its_rule_lets_it() -> Test {
    let (_folder, books) = library().await?;

    assert_eq!(books.try_delete(1, only_lent).await?, Err(NotLent));
    assert!(books.find(1).await?.is_some());
    assert_eq!((books.try_delete(2, only_lent).await?, books.try_delete(2, only_lent).await?), (Ok(true), Ok(false)));
    Ok(())
}

#[tokio::test]
async fn writes_nothing_without_a_change() -> Test {
    let (folder, books) = library().await?;
    let file = folder.path().join("tables/books.json");
    let written = fs::metadata(&file)?.modified()?;

    assert_eq!(books.try_delete(1, only_lent).await?, Err(NotLent));
    assert_eq!(books.try_update(1, Book::give_back).await?, Err(NotLent));
    assert_eq!((books.delete(7).await?, books.update(7, |book| book.lent = true).await?), (false, None));
    assert_eq!(fs::metadata(&file)?.modified()?, written);
    Ok(())
}

/// The ids of the books in this order.
async fn sorted(books: &Table<Book>, column: Option<&'static str>) -> Result<Value, Box<dyn Error>> {
    let page = books.select().sort_by(column).paginate(Paging::default()).await?;

    Ok(serde_json::to_value(page.map(|book| book.id))?.get("data").cloned().unwrap_or_default())
}

#[tokio::test]
async fn never_gives_the_id_of_a_deleted_model_again() -> Test {
    let (_folder, books) = library().await?;

    assert_eq!((books.delete(3).await?, books.delete(3).await?, books.delete(7).await?), (true, false, false));
    assert_eq!(books.create(book("Ubik", None)).await?.id, 4);
    assert_eq!((books.find(3).await?, sorted(&books, None).await?), (None, json!([1, 2, 4])));
    Ok(())
}

#[tokio::test]
async fn sorts_the_models() -> Test {
    let (_folder, books) = library().await?;
    books.create(Book { rating: 3.25, ..book("Ulysses", Some(1730)) }).await?;

    assert_eq!(sorted(&books, Some("-id")).await?, json!([4, 3, 2, 1]));
    assert_eq!(sorted(&books, Some("title")).await?, json!([2, 1, 3, 4]));
    assert_eq!(sorted(&books, Some("-pages")).await?, json!([4, 2, 1, 3]));
    assert_eq!(sorted(&books, Some("rating")).await?, json!([4, 1, 2, 3]));
    assert_eq!(sorted(&books, Some("lent")).await?, json!([1, 3, 4, 2]));
    Ok(())
}

#[tokio::test]
async fn filters_the_models() -> Test {
    let (_folder, books) = library().await?;
    let last = books.select().filter("title", Some("Emma")).sort_by(Some("-id")).first().await?;
    let lent = books.select().filter("title", None::<&str>).filter("lent", Some(true)).first().await?;
    let thick = books.select().filter("pages", Some(612_i32)).first().await?;

    assert_eq!([last, lent, thick].iter().flatten().map(|book| book.id).collect::<Vec<_>>(), [3, 2, 2]);
    assert_eq!(books.select().filter("title", Some("Ulysses")).first().await?, None);
    Ok(())
}

#[tokio::test]
async fn cuts_a_page() -> Test {
    let (_folder, books) = library().await?;
    let second = books.select().paginate(Paging::new(2, 2).ok_or("no page")?).await?.map(|book| book.id);
    let expected = json!({ "data": [3], "meta": { "page": 2, "per_page": 2, "total": 3, "last_page": 2 } });

    assert_eq!(serde_json::to_value(second)?, expected);
    Ok(())
}

#[tokio::test]
async fn refuses_a_column_that_the_model_does_not_have() -> Test {
    let (_folder, books) = library().await?;
    let sorted = books.select().sort_by(Some("-size")).first().await.err();
    let filtered = books.select().filter("size", Some(1)).paginate(Paging::default()).await.err();

    assert_eq!(sorted.map(|error| error.to_string()).as_deref(), Some("the table `books` has no column `size`"));
    assert_eq!(filtered.map(Problem::from).map(|problem| problem.status()), Some(StatusCode::INTERNAL_SERVER_ERROR));
    Ok(())
}

#[tokio::test]
async fn loses_no_change_of_two_requests_at_once() -> Test {
    let folder = tempfile::tempdir()?;
    let open = || Table::<Book>::new(&Storage::json(folder.path()));
    let (one, other) = (open(), open());
    let shared = one.clone();

    for _ in 0..10 {
        tokio::try_join!(one.create(book("a", None)), other.create(book("b", None)), shared.create(book("c", None)))?;
    }

    assert_eq!(one.select().sort_by(Some("-id")).first().await?.map(|book| book.id), Some(30));
    Ok(())
}

#[tokio::test]
async fn says_which_file_is_damaged() -> Test {
    let (folder, books) = library().await?;
    let file = folder.path().join("tables/books.json");
    fs::write(&file, "[]")?;
    let error = books.find(1).await.err().ok_or("no error")?;

    assert!(error.to_string().contains("books.json does not hold these models: "), "{error}");
    assert!(matches!(books.create(book("Emma", None)).await, Err(StorageError::File(_))));
    assert_eq!(fs::read_to_string(file)?, "[]");
    Ok(())
}
