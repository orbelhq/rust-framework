use async_trait::async_trait;
use sea_query::{
    Expr, ExprTrait, InsertStatement, MysqlQueryBuilder, OnConflict, PostgresQueryBuilder, Query, SelectStatement,
    SqliteQueryBuilder,
};
use sea_query_sqlx::{SqlxBinder, SqlxValues};
use serde_json::Value;
use sqlx::error::DatabaseError;
use sqlx::{AssertSqlSafe, Executor, FromRow, IntoArguments, Pool, query_as_with, query_with};
use time::OffsetDateTime;
use tower_sessions_core::session::{Id, Record};
use tower_sessions_core::session_store::{Error, Result};
use tower_sessions_core::{ExpiredDeletion, SessionStore};

use crate::database::Database;

const TABLE: &str = "sessions";
const ID: &str = "id";
const CONTENT: &str = "content";
const EXPIRES_AT: &str = "expires_at";

/// The content of a session and the second when it expires.
type Row = (String, i64);

/// The sessions in the database of the API, for the servers that share it: see [`Sessions`](crate::Sessions).
///
/// Its table is one of your migrations, the same for `SQLite`, `PostgreSQL` and `MySQL`:
///
/// ```sql
/// CREATE TABLE sessions (id VARCHAR(32) PRIMARY KEY, content TEXT NOT NULL, expires_at BIGINT NOT NULL);
/// CREATE INDEX sessions_expires_at ON sessions (expires_at);
/// ```
///
/// In `MySQL`, a `TEXT` holds 64 KB: write `MEDIUMTEXT` for larger sessions.
///
/// An expired session opens nothing, but its row stays: remove these rows now and then, on one server or on each.
///
/// ```no_run
/// use std::sync::Arc;
/// use std::time::Duration;
///
/// use orbel::{Config, Database, DatabaseSessions, ExpiredDeletion, Secret};
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let mut config = Config::default();
/// let database = Database::connect(&Secret::new("postgres://api:secret@db.internal/api")).await?;
/// let sessions = DatabaseSessions::new(database);
/// config.session_store = Some(Arc::new(sessions.clone()));
///
/// tokio::spawn(async move {
///     loop {
///         tokio::time::sleep(Duration::from_mins(15)).await;
///
///         if let Err(error) = sessions.delete_expired().await {
///             tracing::error!(%error, "expired sessions not deleted");
///         }
///     }
/// });
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct DatabaseSessions(Database);

impl DatabaseSessions {
    /// The sessions in the table `sessions` of this database.
    #[must_use]
    pub const fn new(database: Database) -> Self {
        Self(database)
    }

    /// Inserts the record, and tells whether its id was free: the key of the table lets one insertion succeed, whatever
    /// the servers that try at once.
    async fn insert(&self, record: &Record) -> Result<bool> {
        let inserted = self.execute(&insertion(record)).await;

        if inserted.as_ref().is_err_and(is_taken) {
            return Ok(false);
        }

        inserted.map(|()| true).map_err(|error| failure(&error))
    }

    async fn change(&self, statement: &(impl SqlxBinder + Sync)) -> Result<()> {
        self.execute(statement).await.map_err(|error| failure(&error))
    }

    async fn execute(&self, statement: &(impl SqlxBinder + Sync)) -> sqlx::Result<()> {
        match &self.0 {
            Database::Sqlite(pool) => execute(pool, statement.build_sqlx(SqliteQueryBuilder)).await,
            Database::Postgres(pool) => execute(pool, statement.build_sqlx(PostgresQueryBuilder)).await,
            Database::MySql(pool) => execute(pool, statement.build_sqlx(MysqlQueryBuilder)).await,
        }
    }

    async fn select(&self, statement: &SelectStatement) -> sqlx::Result<Option<Row>> {
        match &self.0 {
            Database::Sqlite(pool) => select(pool, statement.build_sqlx(SqliteQueryBuilder)).await,
            Database::Postgres(pool) => select(pool, statement.build_sqlx(PostgresQueryBuilder)).await,
            Database::MySql(pool) => select(pool, statement.build_sqlx(MysqlQueryBuilder)).await,
        }
    }
}

#[async_trait]
impl SessionStore for DatabaseSessions {
    async fn create(&self, record: &mut Record) -> Result<()> {
        while !self.insert(record).await? {
            record.id = Id::default();
        }

        Ok(())
    }

    async fn save(&self, record: &Record) -> Result<()> {
        let mut statement = insertion(record);
        statement.on_conflict(OnConflict::column(ID).update_columns([CONTENT, EXPIRES_AT]).to_owned());

        self.change(&statement).await
    }

    async fn load(&self, id: &Id) -> Result<Option<Record>> {
        let mut statement = Query::select();
        statement.columns([CONTENT, EXPIRES_AT]).from(TABLE).and_where(is(id)).and_where(expired().not());
        let found = self.select(&statement).await.map_err(|error| failure(&error))?;

        found.map(|row| record(*id, &row)).transpose().map_err(|error| Error::Decode(error.to_string()))
    }

    async fn delete(&self, id: &Id) -> Result<()> {
        self.change(Query::delete().from_table(TABLE).and_where(is(id))).await
    }
}

#[async_trait]
impl ExpiredDeletion for DatabaseSessions {
    async fn delete_expired(&self) -> Result<()> {
        self.change(Query::delete().from_table(TABLE).and_where(expired())).await
    }
}

fn insertion(record: &Record) -> InsertStatement {
    let content = Value::from_iter(record.data.clone()).to_string();
    let expires_at = record.expiry_date.unix_timestamp();
    let mut statement = Query::insert();
    // It panics on another number of values than columns.
    statement.into_table(TABLE).columns([ID, CONTENT, EXPIRES_AT]).values_panic([
        key(&record.id).into(),
        content.into(),
        expires_at.into(),
    ]);

    statement
}

/// The record that a row holds.
fn record(id: Id, (content, expires_at): &Row) -> std::result::Result<Record, Box<dyn std::error::Error>> {
    let expiry_date = OffsetDateTime::from_unix_timestamp(*expires_at)?;

    Ok(Record { id, data: serde_json::from_str(content)?, expiry_date })
}

fn is(id: &Id) -> Expr {
    Expr::col(ID).eq(key(id))
}

fn expired() -> Expr {
    Expr::col(EXPIRES_AT).lte(OffsetDateTime::now_utc().unix_timestamp())
}

/// The id in digits that every database compares alike, whatever its collation.
fn key(Id(number): &Id) -> String {
    format!("{number:032x}")
}

/// Tells whether another row has the id.
fn is_taken(error: &sqlx::Error) -> bool {
    error.as_database_error().is_some_and(DatabaseError::is_unique_violation)
}

fn failure(error: &sqlx::Error) -> Error {
    Error::Backend(error.to_string())
}

async fn execute<D: sqlx::Database>(pool: &Pool<D>, (sql, values): (String, SqlxValues)) -> sqlx::Result<()>
where
    SqlxValues: IntoArguments<D>,
    for<'connection> &'connection mut D::Connection: Executor<'connection, Database = D>,
{
    query_with(AssertSqlSafe(sql), values).execute(pool).await.map(drop)
}

async fn select<D: sqlx::Database>(pool: &Pool<D>, (sql, values): (String, SqlxValues)) -> sqlx::Result<Option<Row>>
where
    Row: for<'row> FromRow<'row, D::Row>,
    SqlxValues: IntoArguments<D>,
    for<'connection> &'connection mut D::Connection: Executor<'connection, Database = D>,
{
    query_as_with(AssertSqlSafe(sql), values).fetch_optional(pool).await
}
