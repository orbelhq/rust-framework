//! The rows that the databases of the enabled features give, which one derive of `sqlx::FromRow` reads.

use sqlx::FromRow;
#[cfg(feature = "mysql")]
use sqlx::mysql::MySqlRow;
#[cfg(feature = "postgres")]
use sqlx::postgres::PgRow;
#[cfg(feature = "sqlite")]
use sqlx::sqlite::SqliteRow;

/// A type that is read from a row of every database: whatever derives `sqlx::FromRow` is one.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be read from a row of the database",
    note = "a model derives `sqlx::FromRow`"
)]
pub trait FromAnyRow: FromSqlite + FromPostgres + FromMySql + Unpin {}

#[diagnostic::do_not_recommend]
impl<T: FromSqlite + FromPostgres + FromMySql + Unpin> FromAnyRow for T {}

/// A type that is read from a row of `SQLite`, when its feature is enabled.
#[cfg(feature = "sqlite")]
pub trait FromSqlite: for<'row> FromRow<'row, SqliteRow> {}

#[cfg(feature = "sqlite")]
impl<T: for<'row> FromRow<'row, SqliteRow>> FromSqlite for T {}

/// Any type: without its feature, no row comes from `SQLite`.
#[cfg(not(feature = "sqlite"))]
pub trait FromSqlite {}

#[cfg(not(feature = "sqlite"))]
impl<T> FromSqlite for T {}

/// A type that is read from a row of `PostgreSQL`, when its feature is enabled.
#[cfg(feature = "postgres")]
pub trait FromPostgres: for<'row> FromRow<'row, PgRow> {}

#[cfg(feature = "postgres")]
impl<T: for<'row> FromRow<'row, PgRow>> FromPostgres for T {}

/// Any type: without its feature, no row comes from `PostgreSQL`.
#[cfg(not(feature = "postgres"))]
pub trait FromPostgres {}

#[cfg(not(feature = "postgres"))]
impl<T> FromPostgres for T {}

/// A type that is read from a row of `MySQL`, when its feature is enabled.
#[cfg(feature = "mysql")]
pub trait FromMySql: for<'row> FromRow<'row, MySqlRow> {}

#[cfg(feature = "mysql")]
impl<T: for<'row> FromRow<'row, MySqlRow>> FromMySql for T {}

/// Any type: without its feature, no row comes from `MySQL`.
#[cfg(not(feature = "mysql"))]
pub trait FromMySql {}

#[cfg(not(feature = "mysql"))]
impl<T> FromMySql for T {}
