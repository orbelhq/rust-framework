//! The tables of the application, on each database.

use std::collections::HashMap;
use std::error::Error;
use std::path::Path;

use futures_util::future::join_all;
use orbel::{Changed, Check, Config, Model, Paging, Pool, Problem, Storage, StorageError, StoreError, Table, Values};
use serde_json::json;
use sqlx::migrate::Migrator;
use time::OffsetDateTime;
use time::macros::datetime;

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
struct Book {
    id: i64,
    title: String,
    isbn: Option<String>,
    pages: Option<i64>,
    lent: bool,
    added: OffsetDateTime,
}

impl Model for Book {
    type Id = i64;

    const TABLE: &'static str = "books";
    const COLUMNS: &'static [&'static str] = &["title", "isbn", "pages", "lent", "added"];

    fn id(&self) -> &i64 {
        &self.id
    }

    fn values(&self) -> Values {
        let Self { id: _, title, isbn, pages, lent, added } = self;

        vec![
            ("title", title.into()),
            ("isbn", isbn.clone().into()),
            ("pages", (*pages).into()),
            ("lent", (*lent).into()),
            ("added", (*added).into()),
        ]
    }
}

/// The refusal of a domain that knows nothing of Orbel.
#[derive(Debug, PartialEq)]
struct NotLent;

impl Book {
    /// Changes the book before it refuses: nothing of it is stored.
    fn give_back(&mut self) -> Result<(), NotLent> {
        self.title.clear();

        if !self.lent {
            return Err(NotLent);
        }

        self.lent = false;
        Ok(())
    }

    fn add_page(&mut self) -> Result<(), StoreError> {
        let pages = self.pages.ok_or_else(|| StoreError::refused("The number of pages is unknown."))?;
        self.pages = Some(pages + 1);

        Ok(())
    }
}

fn book(title: &str, pages: Option<i64>) -> Book {
    let added = datetime!(2026-12-22 08:30 UTC);

    Book { id: 9, title: title.into(), isbn: None, pages, lent: title == "Dune", added }
}

fn open(url: &str) -> Outcome<Storage> {
    Ok(Storage::new(&Config { database_url: url.parse()?, ..Config::default() }))
}

/// Applies the migrations of a folder of `tests/migrations`.
async fn migrate(storage: &Storage, folder: &str) -> Outcome<()> {
    let pool = storage.pool()?;
    let migrations = Migrator::new(Path::new("tests/migrations").join(folder)).await?;
    assert_eq!(pool.applied(&migrations).await?.len(), 0);
    pool.migrate(&migrations).await?;

    // The second time changes nothing.
    pool.migrate(&migrations).await?;
    assert_eq!(pool.applied(&migrations).await?.len(), migrations.iter().count());
    Ok(())
}

/// Three books in a new table.
async fn library(storage: &Storage, folder: &str) -> Outcome<Table<Book>> {
    storage.pool()?.ping().await?;
    migrate(storage, folder).await?;
    let books = Table::new(storage);

    for (title, pages) in [("Emma", Some(400)), ("Dune", Some(612)), ("Emma", None)] {
        books.create(book(title, pages)).await?;
    }

    Ok(books)
}

/// What the service of an application does with its table, the same on every database.
async fn use_table(books: &Table<Book>) -> Outcome<()> {
    read_page(books).await?;
    read_some(books).await?;
    change_rows(books).await?;
    refuse_by_rule(books).await?;
    refuse_twice(books).await?;
    refuse_an_unknown_column(books).await?;

    change_at_once(books).await
}

async fn read_page(books: &Table<Book>) -> Outcome<()> {
    let page = books.select().sort_by(Some("-title")).paginate(Paging::new(1, 2).ok_or("no page")?).await?;
    let expected = json!({ "data": [1, 3], "meta": { "page": 1, "per_page": 2, "total": 3, "last_page": 2 } });
    assert_eq!(serde_json::to_value(page.map(|book| book.id))?, expected);

    let lent = books.select().filter("lent", Some(true)).filter("title", None::<&str>).first().await?;
    assert_eq!(lent, Some(Book { id: 2, ..book("Dune", Some(612)) }));
    Ok(())
}

/// A missing value equals nothing, on every database.
async fn read_some(books: &Table<Book>) -> Outcome<()> {
    let found = books.find_many([2, 9, 2]).await?;

    assert_eq!(found, HashMap::from([(2, Book { id: 2, ..book("Dune", Some(612)) })]));
    assert_eq!(books.find_many(Vec::<i64>::new()).await?, HashMap::new());
    assert_eq!(books.select().filter("pages", Some(None::<i64>)).first().await?, None);
    Ok(())
}

/// The changes that the database keeps, but the id.
async fn change_rows(books: &Table<Book>) -> Outcome<()> {
    let rename = |book: &mut Book| {
        (book.id, book.title, book.pages) = (8, "Persuasion".into(), None);
        Ok::<(), StoreError>(())
    };
    let renamed = books.change(1, rename).await?;
    assert_eq!((&renamed, books.find(1).await?), (&Book { id: 1, ..book("Persuasion", None) }, renamed.clone()));

    books.delete(3, Check::default()).await?;
    assert_missing(books, 3).await;
    assert_eq!(books.create(book("Ubik", None)).await?.id, 4);
    Ok(())
}

/// Every way to a missing row answers the same.
async fn assert_missing(books: &Table<Book>, id: i64) {
    let missing = [
        books.find(id).await.err(),
        books.change(id, Book::add_page).await.err().map(Into::into),
        books.delete(id, Check::default()).await.err(),
    ];

    for error in missing {
        assert_eq!(error.map(|error| error.to_string()), Some(format!("No book has the id {id}.")));
    }
}

async fn refuse_by_rule(books: &Table<Book>) -> Outcome<()> {
    let is_lent = |book: &Book| if book.lent { Ok(()) } else { Err(StoreError::refused("The book is not lent.")) };

    assert!(matches!(books.change(1, Book::give_back).await, Err(Changed::Refused(NotLent))));
    assert!(matches!(books.delete(1, Check::new(is_lent)).await, Err(StoreError::Refused(_))));
    assert_eq!(books.find(1).await?.title, "Persuasion");
    assert!(books.change(2, Book::give_back).await.is_ok_and(|book| !book.lent));
    Ok(())
}

/// An ISBN is that of one book. So are a title and a number of pages, together.
async fn refuse_twice(books: &Table<Book>) -> Outcome<()> {
    let solaris = Book { isbn: Some(String::from("0156027607")), ..book("Solaris", Some(204)) };
    books.create(solaris.clone()).await?;
    let taken = books.create(Book { title: String::from("Eden"), ..solaris.clone() }).await;
    let changed = books.change(1, |book| {
        book.isbn.clone_from(&solaris.isbn);
        Ok::<(), StoreError>(())
    });

    assert!(matches!(taken, Err(StoreError::Taken("isbn"))), "{taken:?}");
    assert!(matches!(changed.await, Err(Changed::Store(StoreError::Taken("isbn")))));
    let again = books.create(book("Solaris", Some(204))).await;
    assert!(matches!(again, Err(StoreError::Storage(StorageError::Duplicate(_)))), "{again:?}");
    Ok(())
}

async fn refuse_an_unknown_column(books: &Table<Book>) -> Outcome<()> {
    let sorted = books.select().sort_by(Some("size")).first().await.err().ok_or("no error")?;
    let filtered = books.select().filter("size", Some("size")).first().await.err().ok_or("no error")?;

    assert_eq!([sorted, filtered].map(status), [500, 500]);
    Ok(())
}

fn status(error: StoreError) -> u16 {
    Problem::from(error).status().as_u16()
}

/// Of the changes of one book at once, none is lost.
async fn change_at_once(books: &Table<Book>) -> Outcome<()> {
    let changes = join_all((0..30).map(|_| books.change(2, Book::add_page))).await;

    assert!(changes.iter().all(Result::is_ok), "{changes:?}");
    assert_eq!(books.find(2).await?.pages, Some(642));
    Ok(())
}

/// A file for the database, and a database in memory.
#[tokio::test]
async fn keeps_the_rows_in_sqlite() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let file = format!("sqlite:{}", folder.path().join("storage/api.sqlite").display());

    for url in [file.as_str(), "sqlite::memory:"] {
        use_table(&library(&open(url)?, "sqlite").await?).await?;
    }

    Ok(())
}

/// Drops what an earlier run left in the server.
async fn clear(pool: &Pool) -> Outcome<()> {
    let tables = "DROP TABLE IF EXISTS books, _sqlx_migrations";

    match pool {
        Pool::Postgres(pool) => sqlx::query(tables).execute(pool).await.map(drop)?,
        Pool::MySql(pool) => sqlx::query(tables).execute(pool).await.map(drop)?,
        Pool::Sqlite(_) => {}
    }

    Ok(())
}

/// `TEST_DATABASES` names each server, as in the CI: `postgres=postgres://... mysql=mysql://...`. Without it, this test
/// checks nothing.
#[tokio::test]
async fn keeps_the_rows_in_a_server() -> Outcome<()> {
    for server in std::env::var("TEST_DATABASES").unwrap_or_default().split_whitespace() {
        let (folder, url) = server.split_once('=').ok_or("no address")?;
        let storage = open(url)?;
        clear(storage.pool()?).await?;

        use_table(&library(&storage, folder).await?).await?;
    }

    Ok(())
}

/// A database in memory lives as long as its connection: a second one would not see its tables.
#[tokio::test]
async fn keeps_one_connection_to_a_database_in_memory() -> Outcome<()> {
    for url in ["sqlite::memory:", "sqlite:books?mode=memory"] {
        let storage = open(url)?;
        let Pool::Sqlite(pool) = storage.pool()? else { return Err("not SQLite".into()) };

        assert_eq!(pool.options().get_max_connections(), 1, "{url}");
    }

    Ok(())
}

/// Nothing listens on port 1.
#[tokio::test(start_paused = true)]
async fn asks_to_retry_while_its_server_is_away() -> Outcome<()> {
    for url in ["postgres://localhost:1/api", "mysql://localhost:1/api"] {
        let storage = open(url)?;

        assert!(migrate(&storage, "sqlite").await.is_err());
        assert!(storage.pool()?.migrate(&Migrator::DEFAULT).await.is_err());
        assert_eq!(Table::<Book>::new(&storage).find(1).await.err().map(status), Some(503));
    }

    Ok(())
}

#[tokio::test]
async fn says_nothing_of_its_connections_in_a_log() -> Outcome<()> {
    let storage = open("postgres://ada:s3cret@localhost/api")?;
    let config = Config { database_url: "postgres://ada:s3cret@localhost/api".parse()?, ..Config::default() };
    let books = Table::<Book>::new(&storage);
    let shown = [format!("{storage:?}"), format!("{books:?}"), format!("{config:?}")];

    assert_eq!(shown.iter().filter(|text| text.contains("s3cret")).count(), 0);
    assert!(shown[1].starts_with("Table { name: \"books\""));
    assert!(format!("{:?}", books.select().sort_by(Some("-title"))).contains("column: \"title\", descending: true"));
    assert_eq!(format!("{:?}", Check::<Book>::default()), "Check { .. }");
    Ok(())
}
