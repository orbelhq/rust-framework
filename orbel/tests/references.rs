//! What a foreign key refuses, told apart from a value that is already taken.

use std::error::Error;

use orbel::{Config, Pool, Problem, StatusCode, Storage, StorageError};
use sqlx::raw_sql;

type Test = Result<(), Box<dyn Error + Send + Sync>>;

/// A category whose products keep it, by each of the two ways of the standard.
const CREATE: &str = "DROP TABLE IF EXISTS products; DROP TABLE IF EXISTS drafts; DROP TABLE IF EXISTS categories;
    CREATE TABLE categories (id BIGINT PRIMARY KEY);
    CREATE TABLE products (category_id BIGINT, FOREIGN KEY (category_id) REFERENCES categories (id));
    CREATE TABLE drafts (
        category_id BIGINT, FOREIGN KEY (category_id) REFERENCES categories (id) ON DELETE RESTRICT
    );
    INSERT INTO categories (id) VALUES (1), (2), (3);
    INSERT INTO products (category_id) VALUES (1);
    INSERT INTO drafts (category_id) VALUES (2)";

fn open(url: &str) -> Result<Storage, Box<dyn Error + Send + Sync>> {
    Ok(Storage::new(&Config { database_url: url.parse()?, ..Config::default() }))
}

async fn run(storage: &Storage, statement: &'static str) -> Result<(), StorageError> {
    match storage.pool()? {
        Pool::Sqlite(pool) => raw_sql(statement).execute(pool).await.map(drop),
        Pool::Postgres(pool) => raw_sql(statement).execute(pool).await.map(drop),
        Pool::MySql(pool) => raw_sql(statement).execute(pool).await.map(drop),
    }?;

    Ok(())
}

async fn refuse(storage: &Storage) -> Test {
    run(storage, CREATE).await?;

    for broken in ["DELETE FROM categories WHERE id = 1", "DELETE FROM categories WHERE id = 2"] {
        assert!(matches!(run(storage, broken).await, Err(StorageError::Reference(_))), "{broken}");
    }

    let missing = run(storage, "INSERT INTO products (category_id) VALUES (9)").await;
    let taken = run(storage, "INSERT INTO categories (id) VALUES (1)").await;
    assert!(matches!(missing, Err(StorageError::Reference(_))));
    assert!(matches!(taken, Err(StorageError::Duplicate(_))));
    Ok(run(storage, "DELETE FROM categories WHERE id = 3").await?)
}

#[tokio::test]
async fn tells_a_broken_reference_from_a_duplicate_in_sqlite() -> Test {
    refuse(&open("sqlite::memory:")?).await
}

/// `TEST_DATABASES` names each server, as in `databases.rs`. Without it, this test checks nothing.
#[tokio::test]
async fn tells_a_broken_reference_from_a_duplicate_in_a_server() -> Test {
    for server in std::env::var("TEST_DATABASES").unwrap_or_default().split_whitespace() {
        let (_name, url) = server.split_once('=').ok_or("no address")?;
        refuse(&open(url)?).await?;
    }

    Ok(())
}

#[test]
fn says_what_refuses_the_change() {
    let refused = Problem::from(StorageError::Reference("products_category_id_fkey".into()));

    assert_eq!(refused.status(), StatusCode::CONFLICT);
    assert_eq!(
        refused.to_string(),
        "409 Conflict: The resource is used by another one, or names one that does not exist."
    );
}
