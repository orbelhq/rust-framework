//! The migrations of a server, which run on a connection of their own.

#[cfg(feature = "postgres")]
use std::time::Duration;

#[cfg(feature = "postgres")]
use crc::{CRC_32_ISO_HDLC, Crc};
#[cfg(feature = "mysql")]
use sqlx::MySqlPool;
#[cfg(feature = "postgres")]
use sqlx::migrate::Migration;
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::{Connection, Database, Pool, raw_sql};
#[cfg(feature = "postgres")]
use sqlx::{PgConnection, PgPool, query_scalar};
#[cfg(feature = "postgres")]
use tokio::time::sleep;

#[cfg(feature = "postgres")]
use super::concurrent::is_concurrent;

/// The options of the connections of a database.
type Options<D> = <<D as Database>::Connection as Connection>::Options;

/// What `PostgreSQL` runs a migration with: no limit of its time, but one of the wait for a table that a transaction
/// holds, as every query of this table would wait behind the migration.
#[cfg(feature = "postgres")]
const UNLIMITED: &str = "SET statement_timeout = 0";
#[cfg(feature = "postgres")]
const IMPATIENT: &str = "SET lock_timeout = '5s'";
#[cfg(feature = "postgres")]
const PATIENT: &str = "SET lock_timeout = DEFAULT";
/// How often a server asks whether the migrations of another one have ended.
#[cfg(feature = "postgres")]
const TURN: Duration = Duration::from_millis(200);
/// No limit of the time either for `MySQL`, whose comment `MariaDB` skips, and for `MariaDB`, whose comment `MySQL`
/// skips.
#[cfg(feature = "mysql")]
const MIGRATING: &str = "SET /*!50708 SESSION max_execution_time = 0, */ /*M! SESSION max_statement_time = 0, */ \
                         SESSION innodb_lock_wait_timeout = DEFAULT";

/// Runs the migrations on a connection of their own. It first takes the lock that `sqlx` takes again, once more, before
/// it migrates: the wait for the migrations of another server, in [`turn`], has no limit.
#[cfg(feature = "postgres")]
pub(super) async fn migrate_postgres(shared: &PgPool, migrations: &Migrator) -> Result<(), MigrateError> {
    let own = alone(shared);
    let mut connection = own.acquire().await?;
    raw_sql(UNLIMITED).execute(&mut *connection).await?;

    if migrations.locking {
        turn(&mut connection).await?;
    }

    drop(connection);
    let migrated = by_wait(&own, migrations).await;
    own.close().await;

    migrated
}

/// Runs together the migrations that follow each other and wait the same way for a table.
#[cfg(feature = "postgres")]
async fn by_wait(own: &PgPool, migrations: &Migrator) -> Result<(), MigrateError> {
    for alike in migrations.migrations.chunk_by(|one, next| is_patient(one) == is_patient(next)) {
        let wait = if alike.iter().any(is_patient) { PATIENT } else { IMPATIENT };
        raw_sql(wait).execute(own).await?;
        migrations.run_to(alike.iter().map(|migration| migration.version).max().unwrap_or_default(), own).await?;
    }

    // Without any migration, their table is still created.
    migrations.run(own).await
}

/// Tells whether the migration waits for as long as it takes: `CREATE INDEX CONCURRENTLY` that gives up leaves an
/// invalid index, and the queries of the table do not wait behind it.
#[cfg(feature = "postgres")]
fn is_patient(migration: &Migration) -> bool {
    migration.no_tx && is_concurrent(migration.sql.as_str())
}

/// Waits for the lock of the migrations between two statements, never inside one: `CREATE INDEX CONCURRENTLY` waits for
/// the statements of every other connection, and `PostgreSQL` stops it when one of them waits for its lock.
#[cfg(feature = "postgres")]
async fn turn(connection: &mut PgConnection) -> sqlx::Result<()> {
    let name: String = query_scalar("SELECT current_database()").fetch_one(&mut *connection).await?;

    while !query_scalar("SELECT pg_try_advisory_lock($1)").bind(lock_of(&name)).fetch_one(&mut *connection).await? {
        sleep(TURN).await;
    }

    Ok(())
}

/// The lock that `sqlx`, which does not share it, takes to migrate the database of this name.
#[cfg(feature = "postgres")]
fn lock_of(database: &str) -> i64 {
    0x3d32_ad9e * i64::from(Crc::<u32>::new(&CRC_32_ISO_HDLC).checksum(database.as_bytes()))
}

/// Runs the migrations on a connection of their own. One that gave up on a table would leave the mark of a partial
/// migration, which stops the next ones: it waits. The lock that `sqlx` takes has a wait of its own, without a limit.
#[cfg(feature = "mysql")]
pub(super) async fn migrate_mysql(shared: &MySqlPool, migrations: &Migrator) -> Result<(), MigrateError> {
    let own = alone(shared);
    raw_sql(MIGRATING).execute(&mut *own.acquire().await?).await?;

    let migrated = migrations.run(&own).await;
    own.close().await;

    migrated
}

/// A pool like this one, of a single connection that lasts: it keeps its settings and its lock.
fn alone<D: Database>(shared: &Pool<D>) -> Pool<D> {
    let options = Options::<D>::clone(&shared.connect_options());

    shared
        .options()
        .clone()
        .min_connections(0)
        .max_connections(1)
        .max_lifetime(None)
        .idle_timeout(None)
        .connect_lazy_with(options)
}
