use sqlx::{AssertSqlSafe, Executor, FromRow, IntoArguments, query_as, raw_sql};

use super::{Pool, StorageError};

/// Asks for the script that drops all that the database holds. The views go first, then the virtual tables, which take
/// their own tables with them. It is one transaction, so that an API that runs meanwhile sees the tables before it or
/// none.
#[cfg(feature = "sqlite")]
const ERASER: &str = r#"
    SELECT 'PRAGMA foreign_keys = OFF; BEGIN IMMEDIATE; ' || coalesce(group_concat(statement, ' '), '')
        || ' COMMIT; PRAGMA foreign_keys = ON;'
    FROM (
        SELECT 'DROP ' || type || ' IF EXISTS "' || replace(name, '"', '""') || '";' AS statement FROM sqlite_master
        WHERE type IN ('table', 'view') AND substr(name, 1, 7) <> 'sqlite_'
        ORDER BY type = 'table', sql NOT LIKE 'CREATE VIRTUAL%'
    )"#;

impl Pool {
    /// Drops every table of the database with its rows, that of the migrations included, for [`migrate`](Self::migrate)
    /// to write them again: the whole file with `SQLite`, the schema that is open with `PostgreSQL`, and the whole
    /// database with `MySQL`, whose user needs the right to create it again. What else they hold goes too, whoever made
    /// it. No other connection of the pool is in use meanwhile.
    ///
    /// # Errors
    ///
    /// When the database refuses.
    pub async fn erase(&self) -> Result<(), StorageError> {
        let erased = match self {
            #[cfg(feature = "sqlite")]
            Self::Sqlite(pool) => erase(pool, ERASER, str::to_owned).await,
            #[cfg(feature = "postgres")]
            Self::Postgres(pool) => erase(pool, "SELECT current_schema()::text", new_schema).await,
            #[cfg(feature = "mysql")]
            Self::MySql(pool) => erase(pool, "SELECT DATABASE()", new_database).await,
        };

        Ok(erased?)
    }
}

/// The script that erases a schema of `PostgreSQL`, one that the server ends even when its client stops in the middle.
#[cfg(feature = "postgres")]
pub(crate) fn new_schema(name: &str) -> String {
    let name = name.replace('"', r#""""#);

    format!(r#"DROP SCHEMA "{name}" CASCADE; CREATE SCHEMA "{name}""#)
}

/// The script that erases a database of `MySQL`, one that the server ends even when its client stops in the middle.
#[cfg(feature = "mysql")]
pub(crate) fn new_database(name: &str) -> String {
    let name = name.replace('`', "``");

    format!("DROP DATABASE `{name}`; CREATE DATABASE `{name}`; USE `{name}`")
}

/// Runs the script that the answer of a question gives, on one connection.
async fn erase<D>(pool: &sqlx::Pool<D>, question: &'static str, script: fn(&str) -> String) -> sqlx::Result<()>
where
    D: sqlx::Database,
    for<'own> &'own mut D::Connection: Executor<'own, Database = D>,
    for<'row> (String,): FromRow<'row, D::Row>,
    D::Arguments: IntoArguments<D>,
{
    let mut connection = pool.acquire().await?;
    let (answer,): (String,) = query_as(question).fetch_one(&mut *connection).await?;
    // The names in the script are those of the project, not of a client.
    raw_sql(AssertSqlSafe(script(&answer))).execute(&mut *connection).await?;

    Ok(())
}
