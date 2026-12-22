use sea_query::{Expr, MysqlQueryBuilder, PostgresQueryBuilder, QueryBuilder, SqliteQueryBuilder};
use sqlx::mysql::MySqlQueryResult;
use sqlx::postgres::PgQueryResult;
use sqlx::sqlite::SqliteQueryResult;
use sqlx::{MySql, Postgres, Sqlite};

/// What differs between the databases, beside the SQL that sea-query writes for each.
pub(super) trait Engine: sqlx::Database {
    type Builder: QueryBuilder + Default;

    /// Starts a transaction that writes.
    const BEGIN: &'static str;

    /// The id of the last row that this connection inserted in the table. The query around it reads it once, and finds
    /// the row by its key.
    fn last_id(table: &str) -> Expr;

    /// The number of rows that a statement changed.
    fn changed(result: &Self::QueryResult) -> u64;
}

impl Engine for Sqlite {
    type Builder = SqliteQueryBuilder;

    /// It has no lock on a row: the transaction waits here for the other writers, rather than fail on its first write.
    const BEGIN: &'static str = "BEGIN IMMEDIATE";

    fn last_id(_table: &str) -> Expr {
        Expr::cust("(SELECT last_insert_rowid())")
    }

    fn changed(result: &SqliteQueryResult) -> u64 {
        result.rows_affected()
    }
}

impl Engine for Postgres {
    type Builder = PostgresQueryBuilder;

    const BEGIN: &'static str = "BEGIN";

    fn last_id(table: &str) -> Expr {
        Expr::cust_with_values("(SELECT currval(pg_get_serial_sequence(quote_ident($1), 'id')))", [table])
    }

    fn changed(result: &PgQueryResult) -> u64 {
        result.rows_affected()
    }
}

impl Engine for MySql {
    type Builder = MysqlQueryBuilder;

    const BEGIN: &'static str = "BEGIN";

    fn last_id(_table: &str) -> Expr {
        Expr::cust("(SELECT LAST_INSERT_ID())")
    }

    fn changed(result: &MySqlQueryResult) -> u64 {
        result.rows_affected()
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

    #[test]
    fn counts_no_row_before_a_statement() {
        let counts = (MySql::changed(&MySqlQueryResult::default()), Postgres::changed(&PgQueryResult::default()));

        assert_eq!(counts, (0, 0));
    }
}
