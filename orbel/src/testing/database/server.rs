use sqlx::{AssertSqlSafe, Connection, Database, Encode, Executor, FromRow, IntoArguments, Type, query_as, raw_sql};

/// How a server gives its database to one client at a time.
pub(super) struct Server {
    /// How long a client waits for the one before it, in this process or in another one.
    wait: &'static str,
    /// Takes the lock of the database of this name, and asks for what holds its tables: in `MySQL`, itself.
    hold: &'static str,
    /// Erases that place, in one script that the server ends even when the tests are stopped in the middle.
    renew: fn(place: &str) -> String,
}

#[cfg(feature = "postgres")]
pub(super) const POSTGRES: Server = Server {
    wait: "SET lock_timeout = '60s'",
    hold: "SELECT current_schema()::text, pg_advisory_lock(hashtext($1)) IS NOT NULL",
    renew: |place| format!(r#"DROP SCHEMA "{place}" CASCADE; CREATE SCHEMA "{place}""#),
};

#[cfg(feature = "mysql")]
pub(super) const MYSQL: Server = Server {
    wait: "SET lock_wait_timeout = 60",
    hold: "SELECT name, GET_LOCK(CONCAT('orbel.tests.', LEFT(SHA2(name, 256), 40)), 60)
        FROM (SELECT ? AS name) AS tests",
    renew: |place| format!("DROP DATABASE `{place}`; CREATE DATABASE `{place}`"),
};

/// The connection, which holds the lock of its database, emptied.
pub(super) async fn held<C>(mut connection: C, (server, name): (&Server, &str)) -> sqlx::Result<C>
where
    C: Connection,
    for<'own> &'own mut C: Executor<'own, Database = C::Database>,
    for<'row> (String, bool): FromRow<'row, <C::Database as Database>::Row>,
    <C::Database as Database>::Arguments: IntoArguments<C::Database>,
    String: for<'row> Encode<'row, C::Database> + Type<C::Database>,
{
    raw_sql(server.wait).execute(&mut connection).await?;
    let (place, is_held): (String, bool) =
        query_as(server.hold).bind(name.to_owned()).fetch_one(&mut connection).await?;
    is_held.then_some(()).ok_or(sqlx::Error::PoolTimedOut)?;
    // The name of the place is that of the project, not of a client.
    raw_sql(AssertSqlSafe((server.renew)(&place))).execute(&mut connection).await?;

    Ok(connection)
}
