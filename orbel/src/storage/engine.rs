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
pub(super) trait Engine: sqlx::Database {
    type Builder: QueryBuilder + Default;

    /// Starts a transaction that writes.
    const BEGIN: &'static str;

    /// The value as the database compares it.
    fn value(value: Value) -> Value {
        value
    }

    /// The id of the last row that this connection inserted in the table. The query around it reads it once, and finds
    /// the row by its key.
    fn last_id(table: &str) -> Expr;
}

#[cfg(feature = "sqlite")]
impl Engine for Sqlite {
    type Builder = SqliteQueryBuilder;

    /// It has no lock on a row: the transaction waits here for the other writers, rather than fail on its first write.
    const BEGIN: &'static str = "BEGIN IMMEDIATE";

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

    fn last_id(table: &str) -> Expr {
        Expr::cust_with_values("(SELECT currval(pg_get_serial_sequence(quote_ident($1), 'id')))", [table])
    }
}

#[cfg(feature = "mysql")]
impl Engine for MySql {
    type Builder = MysqlQueryBuilder;

    const BEGIN: &'static str = "BEGIN";

    fn last_id(_table: &str) -> Expr {
        Expr::cust("(SELECT LAST_INSERT_ID())")
    }
}

/// `tests/servers.rs` runs these on each server.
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
