use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{Sqlite, SqlitePool, raw_sql};
use tokio::time::sleep;

use super::{Address, pool};
use crate::file;
use crate::storage::Engine;

/// The options of a database in this file, which the first connection creates.
pub(super) fn options(file: &str) -> SqliteConnectOptions {
    SqliteConnectOptions::new().filename(file).create_if_missing(true)
}

/// The options of a database without a file.
pub(super) fn in_memory() -> SqliteConnectOptions {
    SqliteConnectOptions::new().in_memory(true)
}

/// The address of a file, or of a database in memory.
pub(super) fn address(text: &str, options: SqliteConnectOptions) -> Address {
    if text.contains(":memory:") || text.contains("mode=memory") {
        return Address::Memory(options);
    }

    Address::Sqlite(options.create_if_missing(true))
}

/// The options, once the folder of the database exists: `SQLite` creates the file alone. When the folder cannot be
/// made, the first connection says so.
fn in_a_folder(options: SqliteConnectOptions) -> SqliteConnectOptions {
    options.get_filename().parent().map(file::create).transpose().map_or_else(drop, drop);

    options
}

/// The writes of a file go through a log beside it, so that the reads do not wait for them.
pub(super) fn logged(options: SqliteConnectOptions, most: u32) -> SqlitePool {
    let logged = pool(most).after_connect(|connection, _| Box::pin(start_log(connection)));

    logged.connect_lazy_with(in_a_folder(options))
}

/// `SQLite` refuses at once, without its own wait, some of the processes that ask for the log of a new file together:
/// they ask again, for as long as a request waits for its connection. Any other refusal is left to the first query,
/// which says why: the pool would open the connection again and again.
async fn start_log(connection: &mut SqliteConnection) -> sqlx::Result<()> {
    while let Err(error) = raw_sql("PRAGMA journal_mode = WAL").execute(&mut *connection).await {
        if !error.as_database_error().is_some_and(Sqlite::is_busy) {
            break;
        }

        sleep(Duration::from_millis(1)).await;
    }

    Ok(())
}

/// One connection that never closes: a database in memory ends with it.
pub(super) fn lasting(options: SqliteConnectOptions) -> SqlitePool {
    pool(1).idle_timeout(None).max_lifetime(None).connect_lazy_with(options)
}
