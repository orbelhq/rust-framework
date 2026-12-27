#[cfg(feature = "mysql")]
use sea_query::MysqlQueryBuilder;
#[cfg(feature = "postgres")]
use sea_query::PostgresQueryBuilder;
#[cfg(feature = "sqlite")]
use sea_query::SqliteQueryBuilder;
use sea_query::{Expr, QueryBuilder, Value};
#[cfg(feature = "mysql")]
use sqlx::MySql;
#[cfg(feature = "postgres")]
use sqlx::Postgres;
#[cfg(feature = "sqlite")]
use sqlx::Sqlite;
use sqlx::error::DatabaseError;
#[cfg(feature = "mysql")]
use sqlx::mysql::MySqlDatabaseError;

#[cfg(feature = "sqlite")]
use super::dates::sortable;

/// Runs the code with what the case of the database holds, `on_engine!(Link, link, |source| first(&source).await)`, or
/// gives its result in the case of the same database of another type, `on_engine!(Place => Link, place, |slot| ...)`.
///
/// It writes a case for each database whose feature is enabled. The code is no closure: its `?` and its `.await` are
/// those of the function around the macro.
macro_rules! on_engine {
    ($from:ident, $given:expr, |$held:ident| $run:expr) => {
        match $given {
            #[cfg(feature = "sqlite")]
            $from::Sqlite($held) => $run,
            #[cfg(feature = "postgres")]
            $from::Postgres($held) => $run,
            #[cfg(feature = "mysql")]
            $from::MySql($held) => $run,
        }
    };
    ($from:ident => $into:ident, $given:expr, |$held:ident| $run:expr) => {
        match $given {
            #[cfg(feature = "sqlite")]
            $from::Sqlite($held) => $into::Sqlite($run),
            #[cfg(feature = "postgres")]
            $from::Postgres($held) => $into::Postgres($run),
            #[cfg(feature = "mysql")]
            $from::MySql($held) => $into::MySql($run),
        }
    };
}

pub(crate) use on_engine;

/// What differs between the databases, beside the SQL that sea-query writes for each.
pub(crate) trait Engine: sqlx::Database {
    type Builder: QueryBuilder + Default;

    /// Starts a transaction that writes.
    const BEGIN: &'static str;

    /// Whether it takes one write at a time, whatever the rows.
    const HAS_ONE_WRITER: bool = false;

    /// The codes of a refusal that changed nothing and that passes.
    const BUSY: &'static [&'static str];

    /// Tells whether the refusal changed nothing and passes: the same statement can succeed in a moment.
    fn is_busy(refusal: &dyn DatabaseError) -> bool {
        has_code(refusal, Self::BUSY)
    }

    /// The value as the database compares it.
    fn value(value: Value) -> Value {
        value
    }

    /// The id of the last row that this connection inserted in the table. The query around it reads it once, and finds
    /// the row by its key.
    fn last_id(table: &str) -> Expr;
}

/// Tells whether the refusal has one of these codes.
pub(super) fn has_code(refusal: &dyn DatabaseError, codes: &[&str]) -> bool {
    refusal.code().is_some_and(|code| codes.contains(&&*code))
}

#[cfg(feature = "sqlite")]
impl Engine for Sqlite {
    type Builder = SqliteQueryBuilder;

    /// It has no lock on a row: the transaction waits here for the other writers, rather than fail on its first write.
    const BEGIN: &'static str = "BEGIN IMMEDIATE";

    const HAS_ONE_WRITER: bool = true;

    /// It waited too long for another writer.
    const BUSY: &'static [&'static str] = &["5", "261", "517"];

    /// It has no type for a date: it compares the texts.
    fn value(value: Value) -> Value {
        sortable(value)
    }

    fn last_id(_table: &str) -> Expr {
        Expr::cust("(SELECT last_insert_rowid())")
    }
}

#[cfg(feature = "postgres")]
impl Engine for Postgres {
    type Builder = PostgresQueryBuilder;

    const BEGIN: &'static str = "BEGIN";

    /// It ended the transaction because of another one (`40001`, `40P01`) or of a lock (`55P03`), the statement ran for
    /// too long (`57014`), or the server only reads (`25006`), as one that a failover replaced.
    const BUSY: &'static [&'static str] = &["40001", "40P01", "55P03", "57014", "25006"];

    fn last_id(table: &str) -> Expr {
        Expr::cust_with_values("(SELECT currval(pg_get_serial_sequence(quote_ident($1), 'id')))", [table])
    }
}

#[cfg(feature = "mysql")]
impl Engine for MySql {
    type Builder = MysqlQueryBuilder;

    const BEGIN: &'static str = "BEGIN";

    /// It ended the transaction because of another one.
    const BUSY: &'static [&'static str] = &["40001"];

    /// Only their number tells the other refusals: it has no connection left, waited too long for a lock, the
    /// statement ran for too long, in `MySQL` then in `MariaDB`, or the server only reads, as one that a failover
    /// replaced. The number of this last one is that of any option: its message names it.
    fn is_busy(refusal: &dyn DatabaseError) -> bool {
        let number = refusal.try_downcast_ref::<MySqlDatabaseError>().map(MySqlDatabaseError::number);

        has_code(refusal, Self::BUSY)
            || number.is_some_and(|number| [1040, 1205, 3024, 1969, 1836].contains(&number))
            || (number == Some(1290) && refusal.message().contains("read-only"))
    }

    fn last_id(_table: &str) -> Expr {
        Expr::cust("(SELECT LAST_INSERT_ID())")
    }
}

/// `tests/databases.rs` runs these on each server.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_each_database_for_the_id_of_a_new_row() {
        let asked = [MySql::last_id("users"), Postgres::last_id("users"), Sqlite::last_id("users")];
        let sql = asked.map(|id| sea_query::Query::select().expr(id).to_string(PostgresQueryBuilder));

        assert_eq!(
            sql,
            [
                "SELECT (SELECT LAST_INSERT_ID())",
                "SELECT (SELECT currval(pg_get_serial_sequence(quote_ident('users'), 'id')))",
                "SELECT (SELECT last_insert_rowid())",
            ]
        );
    }
}
