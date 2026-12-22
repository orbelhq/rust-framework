//! The tables of the application, kept in a database.

use std::error::Error;
use std::ops::Bound::{Excluded, Unbounded};
use std::path::Path;
use std::time::Duration;

use futures_util::future::join_all;
use orbel::{
    Config, Database, Model, Paging, Problem, Secret, StatusCode, Storage, StorageDriver, StorageError, Table, Values,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::migrate::Migrator;
use sqlx::mysql::MySqlPoolOptions;
use sqlx::postgres::PgPoolOptions;
use tempfile::TempDir;
use time::OffsetDateTime;
use time::macros::datetime;

type Test = Result<(), Box<dyn Error>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
struct Book {
    id: i64,
    title: String,
    pages: Option<i64>,
    lent: bool,
    #[serde(with = "time::serde::rfc3339")]
    added: OffsetDateTime,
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
            ("lent", self.lent.into()),
            ("added", self.added.into()),
        ]
    }
}

fn book(title: &str, pages: Option<i64>) -> Book {
    Book { id: 9, title: title.into(), pages, lent: title == "Dune", added: datetime!(2026-12-22 08:30 UTC) }
}

/// The tables of a new database of `SQLite`, opened by the settings of the API.
async fn sqlite() -> Result<(TempDir, Storage), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let url = Secret::new(format!("sqlite:{}", folder.path().join("api.sqlite").display()));
    let config = Config { storage_driver: StorageDriver::Database, database_url: Some(url), ..Config::default() };

    Ok((folder, Storage::open(&config).await?))
}

/// Applies the migrations of a folder of `tests/migrations`.
async fn migrate(storage: &Storage, folder: &str) -> Test {
    let Storage::Database(database) = storage else { return Err("no database".into()) };
    let migrations = Migrator::new(Path::new("tests/migrations").join(folder)).await?;
    assert_eq!(database.applied(&migrations).await?.len(), 0);
    database.migrate(&migrations).await?;

    // The second time changes nothing.
    database.migrate(&migrations).await?;
    assert_eq!(database.applied(&migrations).await?.len(), migrations.iter().count());
    Ok(())
}

/// Applies no migration.
async fn apply(storage: &Storage) -> Test {
    let Storage::Database(database) = storage else { return Err("no database".into()) };

    Ok(database.migrate(&Migrator::DEFAULT).await?)
}

/// Three books in a new table.
async fn library(storage: &Storage, folder: &str) -> Result<Table<Book>, Box<dyn Error>> {
    storage.ping().await?;
    migrate(storage, folder).await?;
    let books = Table::new(storage);

    for (title, pages) in [("Emma", Some(400)), ("Dune", Some(612)), ("Emma", None)] {
        books.create(book(title, pages)).await?;
    }

    Ok(books)
}

/// What the service of an application does with its table, the same on every database.
async fn use_table(books: &Table<Book>) -> Test {
    read_page(books).await?;
    read_ranges(books).await?;
    change_models(books).await?;
    refuse_twice(books).await?;
    change_if_seen(books).await?;
    change_at_once(books).await
}

async fn read_page(books: &Table<Book>) -> Test {
    let page = books.select().sort_by(Some("-title")).paginate(Paging::new(1, 2).ok_or("no page")?).await?;
    let expected = json!({ "data": [1, 3], "meta": { "page": 1, "per_page": 2, "total": 3, "last_page": 2 } });
    assert_eq!(serde_json::to_value(page.map(|book| book.id))?, expected);

    Ok(())
}

/// The filters keep the same books on every database, and in the JSON files.
async fn read_ranges(books: &Table<Book>) -> Test {
    let next = books.select().filter_range("id", (Excluded(1), Unbounded)).take(1).await?;
    assert_eq!(next.into_iter().map(|book| book.id).collect::<Vec<_>>(), [2]);

    let moment = datetime!(2026-12-22 09:30 +01:00);
    assert_eq!(books.select().filter_range("added", moment..=moment).count().await?, 3);
    assert_eq!(books.select().filter_range("added", moment - Duration::from_secs(1)..moment).count().await?, 0);
    // A book without a number of pages is in no range of them.
    assert_eq!(books.select().filter_range("pages", ..=400_i64).count().await?, 1);
    assert_eq!(books.select().filter("pages", Some(None::<i64>)).count().await?, 0);
    Ok(())
}

/// The changes that the database keeps, but the id.
async fn change_models(books: &Table<Book>) -> Test {
    let lent = books.select().filter("lent", Some(true)).filter("title", None::<&str>).first().await?;
    assert_eq!(lent, Some(Book { id: 2, ..book("Dune", Some(612)) }));

    let renamed = books.update(1, |book| (book.id, book.title, book.pages) = (8, "Persuasion".into(), None)).await?;
    assert_eq!(renamed, Some(Book { id: 1, ..book("Persuasion", None) }));
    assert_eq!((books.find(1).await?, books.update(7, |book| book.lent = true).await?), (renamed, None));
    assert_eq!((books.delete(3).await?, books.delete(3).await?, books.find(3).await?), (true, false, None));
    assert_eq!(books.create(book("Ubik", None)).await?.id, 4);
    Ok(())
}

/// A title is unique among the books of the same number of pages.
async fn refuse_twice(books: &Table<Book>) -> Test {
    let refused = Problem::from(books.create(book("Dune", Some(612))).await.err().ok_or("no error")?);

    assert_eq!(refused.status(), StatusCode::CONFLICT);
    assert_eq!(books.select().sort_by(Some("size")).first().await.err().map(status), Some(500));
    assert_eq!(books.select().filter("size", Some("size")).first().await.err().map(status), Some(500));
    Ok(())
}

/// The book is no longer in the version that a client saw.
#[derive(Debug, PartialEq, Eq)]
struct Changed;

fn seen(book: &Book) -> Result<(), Changed> {
    if book.pages == Some(612) { Ok(()) } else { Err(Changed) }
}

fn add_page_if_seen(book: &mut Book) -> Result<(), Changed> {
    seen(book)?;
    add_page(book);

    Ok(())
}

/// Of ten clients that saw the same version of a book, one changes it.
async fn change_if_seen(books: &Table<Book>) -> Test {
    let changes = join_all((0..10).map(|_| books.try_update(2, add_page_if_seen))).await;
    let refused = changes.iter().filter(|change| matches!(change, Ok(Err(Changed)))).count();

    assert_eq!((refused, books.find(2).await?.and_then(|book| book.pages)), (9, Some(613)));
    assert_eq!(books.try_delete(2, seen).await?, Err(Changed));
    assert_eq!(books.try_update(7, add_page_if_seen).await?, Ok(None));
    assert_eq!(books.try_delete(7, seen).await?, Ok(false));
    Ok(())
}

fn status(error: StorageError) -> u16 {
    Problem::from(error).status().as_u16()
}

fn add_page(book: &mut Book) {
    book.pages = book.pages.map(|pages| pages + 1);
}

/// Changes of one book at once are both kept.
async fn change_at_once(books: &Table<Book>) -> Test {
    for _ in 0..10 {
        tokio::try_join!(books.update(2, add_page), books.update(2, add_page), books.update(2, add_page))?;
    }

    assert_eq!(books.find(2).await?.and_then(|book| book.pages), Some(643));
    Ok(())
}

#[tokio::test]
async fn keeps_the_models_in_sqlite() -> Test {
    let (_folder, storage) = sqlite().await?;
    let books = library(&storage, "sqlite").await?;

    use_table(&books).await
}

/// Drops what an earlier run left in the server.
async fn clear(database: &Database) -> Result<u64, sqlx::Error> {
    let tables = "DROP TABLE IF EXISTS books, _sqlx_migrations";

    match database {
        Database::Postgres(pool) => Ok(sqlx::query(tables).execute(pool).await?.rows_affected()),
        Database::MySql(pool) => Ok(sqlx::query(tables).execute(pool).await?.rows_affected()),
        Database::Sqlite(_) => Ok(0),
    }
}

/// `TEST_DATABASES` names each server, as in the CI: `postgres=postgres://... mysql=mysql://...`. Without it, this test
/// checks nothing.
#[tokio::test]
async fn keeps_the_models_in_a_server() -> Test {
    for server in std::env::var("TEST_DATABASES").unwrap_or_default().split_whitespace() {
        let (folder, url) = server.split_once('=').ok_or("no address")?;
        let database = Database::connect(&Secret::new(url)).await?;
        clear(&database).await?;
        let storage = Storage::Database(database);

        use_table(&library(&storage, folder).await?).await?;
    }

    Ok(())
}

#[tokio::test]
async fn keeps_the_models_in_files_by_default() -> Test {
    let folder = tempfile::tempdir()?;
    let config = Config { storage_path: folder.path().into(), ..Config::default() };
    let books = Table::new(&Storage::open(&config).await?);

    for (title, pages) in [("Emma", Some(400)), ("Dune", Some(612)), ("Emma", None)] {
        books.create(book(title, pages)).await?;
    }

    read_ranges(&books).await?;

    assert!(folder.path().join("books.json").exists());
    Ok(())
}

#[tokio::test]
async fn needs_the_address_of_a_known_database() -> Test {
    let database = Config { storage_driver: StorageDriver::Database, ..Config::default() };
    let missing = Storage::open(&database).await.err().ok_or("no error")?;
    let unknown = Database::connect(&Secret::new("redis://localhost")).await.err().ok_or("no error")?;

    assert!(missing.to_string().ends_with("DATABASE_URL must start with `sqlite:`, `postgres:` or `mysql:`"));
    assert_eq!(unknown.to_string(), missing.to_string());
    Ok(())
}

#[tokio::test]
async fn refuses_an_address_with_a_wrong_setting() -> Test {
    for url in ["postgres://localhost/api?sslmode=wrong", "mysql://localhost/api?ssl-mode=wrong"] {
        assert!(matches!(Database::connect(&Secret::new(url)).await, Err(StorageError::Database(_))), "{url}");
    }

    Ok(())
}

/// Nothing listens on port 1.
#[tokio::test]
async fn asks_to_retry_while_its_server_is_away() -> Test {
    let soon = Duration::from_millis(20);
    let postgres = PgPoolOptions::new().acquire_timeout(soon).connect_lazy("postgres://localhost:1/api")?;
    let mysql = MySqlPoolOptions::new().acquire_timeout(soon).connect_lazy("mysql://localhost:1/api")?;

    for storage in [Database::Postgres(postgres), Database::MySql(mysql)].map(Storage::Database) {
        assert!(migrate(&storage, "sqlite").await.is_err());
        assert!(apply(&storage).await.is_err());
        assert_eq!(Table::<Book>::new(&storage).find(1).await.err().map(status), Some(503));
    }

    Ok(())
}
