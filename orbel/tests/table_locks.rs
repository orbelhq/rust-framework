//! The migrations that wait for a table, or for those of another server.

use std::error::Error;
use std::time::Duration;

use futures_util::future::join_all;
use orbel::{Config, Pool, Storage};
use sqlx::migrate::{Migrate, Migration, MigrationType, Migrator};
use sqlx::{AssertSqlSafe, Connection, PgConnection, SqlSafeStr, raw_sql};
use tokio::time::{Instant, sleep};

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// The addresses of the servers that `TEST_DATABASES` names, as in `databases.rs`. Without it, a test checks nothing.
fn servers() -> Vec<String> {
    let named = std::env::var("TEST_DATABASES").unwrap_or_default();

    named.split_whitespace().filter_map(|server| Some(server.split_once('=')?.1.to_owned())).collect()
}

fn storage(url: &str) -> Outcome<Storage> {
    Ok(Storage::new(&Config { database_url: url.parse()?, ..Config::default() }))
}

async fn run(storage: &Storage, statements: &str) -> Outcome<()> {
    let statements = AssertSqlSafe(statements.to_owned());
    match storage.pool()? {
        Pool::Postgres(pool) => raw_sql(statements).execute(pool).await.map(drop)?,
        Pool::MySql(pool) => raw_sql(statements).execute(pool).await.map(drop)?,
        Pool::Sqlite(_) => return Err("not a server".into()),
    }

    Ok(())
}

async fn count(storage: &Storage, statement: &'static str) -> Outcome<i64> {
    Ok(match storage.pool()? {
        Pool::Postgres(pool) => sqlx::query_scalar(statement).fetch_one(pool).await?,
        Pool::MySql(pool) => sqlx::query_scalar(statement).fetch_one(pool).await?,
        Pool::Sqlite(_) => return Err("not a server".into()),
    })
}

/// One migration, whose record is in a table of its own.
fn migration(table: &str, statement: String) -> Migrator {
    let sql = AssertSqlSafe(statement).into_sql_str();
    let mut migrations = Migrator::DEFAULT;
    migrations.migrations = vec![Migration::new(1, "one".into(), MigrationType::Simple, sql, false)].into();
    migrations.table_name = table.to_owned().into();

    migrations
}

/// Starts a transaction that reads the table for this many seconds.
fn hold(storage: &Storage, table: &str, sleep: &str) -> tokio::task::JoinHandle<Outcome<()>> {
    let (storage, statements) =
        (storage.clone(), format!("BEGIN; LOCK TABLE {table} IN ROW EXCLUSIVE MODE; SELECT {sleep}; COMMIT"));

    tokio::spawn(async move { run(&storage, &statements).await })
}

fn sleep_of(url: &str, seconds: u32) -> String {
    let function = if url.starts_with("postgres") { "pg_sleep" } else { "SLEEP" };

    format!("{function}({seconds})")
}

/// The migration of the table `held`. The other test holds the lock of the migrations, which this one does without.
fn alteration() -> Migrator {
    let mut migrations = migration("held_migrations", "ALTER TABLE held ADD COLUMN name INT".into());
    migrations.locking = false;

    migrations
}

/// The migration gives up, so that the queries behind it wait for 5 seconds at most.
async fn gives_up(url: &str, storage: &Storage) -> Outcome<()> {
    run(storage, "DROP TABLE IF EXISTS held; DROP TABLE IF EXISTS held_migrations; CREATE TABLE held (id INT)").await?;
    let holding = hold(storage, "held", &sleep_of(url, 9));
    sleep(Duration::from_millis(500)).await;
    let start = Instant::now();

    assert!(storage.pool()?.migrate(&alteration()).await.is_err());
    assert!((4..8).contains(&start.elapsed().as_secs()));
    holding.await?
}

/// Nothing is left of the migration that gave up.
async fn migrates_again(storage: &Storage) -> Outcome<()> {
    storage.pool()?.migrate(&alteration()).await?;

    assert_eq!(count(storage, "SELECT COUNT(name) FROM held").await?, 0);
    Ok(())
}

/// The index, then a change of the table that has no transaction either.
fn index_then_alteration() -> Migrator {
    let sql = AssertSqlSafe("-- after CONCURRENTLY\nALTER TABLE busy ADD COLUMN name INT").into_sql_str();
    let mut migrations = index("busy");
    migrations.migrations.to_mut().push(Migration::new(2, "two".into(), MigrationType::Simple, sql, true));

    migrations
}

#[tokio::test]
async fn gives_up_without_a_transaction_too() -> Outcome<()> {
    for url in servers().into_iter().filter(|url| url.starts_with("postgres")) {
        let storage = storage(&url)?;
        run(&storage, "DROP TABLE IF EXISTS busy, busy_migrations; CREATE TABLE busy (id INT)").await?;
        storage.pool()?.migrate(&index("busy")).await?;
        let holding = hold(&storage, "busy", &sleep_of(&url, 9));
        sleep(Duration::from_millis(500)).await;

        assert!(storage.pool()?.migrate(&index_then_alteration()).await.is_err());
        assert!(!holding.is_finished());
        holding.await??;
        storage.pool()?.migrate(&index_then_alteration()).await?;
    }

    Ok(())
}

#[tokio::test]
async fn gives_up_on_a_table_that_a_transaction_holds() -> Outcome<()> {
    // MySQL would refuse the next migrations: there, it waits.
    for url in servers().into_iter().filter(|url| url.starts_with("postgres")) {
        let storage = storage(&url)?;
        gives_up(&url, &storage).await?;
        migrates_again(&storage).await?;
    }

    Ok(())
}

const VALID: &str = "SELECT COUNT(*) FROM pg_index WHERE indexrelid = 'shared_id'::regclass AND indisvalid";

/// An index built without a transaction, which would stay invalid if it gave up.
fn index(table: &str) -> Migrator {
    let statement = format!("CREATE INDEX CONCURRENTLY {table}_id ON {table} (id)");
    let sql = AssertSqlSafe(statement).into_sql_str();
    let mut migrations = migration(&format!("{table}_migrations"), String::new());
    migrations.migrations = vec![Migration::new(1, "one".into(), MigrationType::Simple, sql, true)].into();
    migrations.locking = false;

    migrations
}

#[tokio::test]
async fn waits_for_a_table_without_a_transaction() -> Outcome<()> {
    for url in servers().into_iter().filter(|url| url.starts_with("postgres")) {
        let storage = storage(&url)?;
        run(&storage, "DROP TABLE IF EXISTS kept, kept_migrations; CREATE TABLE kept (id INT)").await?;
        let holding = hold(&storage, "kept", &sleep_of(&url, 7));
        sleep(Duration::from_millis(500)).await;

        storage.pool()?.migrate(&index("kept")).await?;
        assert_eq!(count(&storage, "SELECT COUNT(*) FROM pg_index WHERE NOT indisvalid").await?, 0);
        holding.await??;
    }

    Ok(())
}

/// A server that waits for its turn never stops the index of the one that migrates, which waits for every statement.
#[tokio::test]
async fn builds_an_index_while_other_servers_wait() -> Outcome<()> {
    let mut migrations = index("shared");
    migrations.locking = true;

    for url in servers().into_iter().filter(|url| url.starts_with("postgres")) {
        let storages = [storage(&url)?, storage(&url)?, storage(&url)?];
        run(&storages[0], "DROP TABLE IF EXISTS shared, shared_migrations; CREATE TABLE shared (id INT)").await?;
        let migrated = join_all(storages.iter().map(async |storage| storage.pool()?.migrate(&migrations).await)).await;

        assert!(migrated.iter().all(Result::is_ok), "{migrated:?}");
        assert_eq!(count(&storages[0], VALID).await?, 1);
    }

    Ok(())
}

/// The lock is that of `sqlx`, which its command and the earlier versions take: a server waits for them the same way.
async fn waits_for_the_command(url: &str) -> Outcome<()> {
    let (api, mut command) = (storage(url)?, PgConnection::connect(url).await?);
    run(&api, "DROP TABLE IF EXISTS after, after_migrations").await?;
    command.lock().await?;
    let pool = api.pool()?.clone();
    let migrations = migration("after_migrations", "CREATE TABLE after (id INT)".into());
    let migrating = tokio::spawn(async move { pool.migrate(&migrations).await });
    sleep(Duration::from_secs(1)).await;

    assert_eq!(count(&api, "SELECT COUNT(*) FROM pg_locks WHERE locktype = 'advisory' AND NOT granted").await?, 0);
    assert!(!migrating.is_finished());
    command.unlock().await?;
    Ok(migrating.await??)
}

#[tokio::test]
async fn waits_without_a_statement_for_what_migrates_with_sqlx() -> Outcome<()> {
    for url in servers().into_iter().filter(|url| url.starts_with("postgres")) {
        waits_for_the_command(&url).await?;
    }

    Ok(())
}

/// Two servers migrate at once, for longer than a migration waits for a table.
async fn takes_turns(url: &str) -> Outcome<()> {
    let (first, second) = (storage(url)?, storage(url)?);
    run(&first, "DROP TABLE IF EXISTS turns; DROP TABLE IF EXISTS turn_migrations").await?;
    let migrations =
        migration("turn_migrations", format!("CREATE TABLE turns AS SELECT 1 AS n; SELECT {}", sleep_of(url, 7)));
    let (one, other) = tokio::join!(first.pool()?.migrate(&migrations), second.pool()?.migrate(&migrations));

    assert!(one.is_ok() && other.is_ok(), "{one:?} {other:?}");
    assert_eq!(count(&first, "SELECT COUNT(*) FROM turns").await?, 1);
    Ok(())
}

#[tokio::test]
async fn waits_for_the_migrations_of_another_server() -> Outcome<()> {
    for url in servers() {
        takes_turns(&url).await?;
    }

    Ok(())
}
