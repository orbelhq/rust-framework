//! The table of the sessions, for the tests that keep them in a database.

use std::error::Error;
use std::path::Path;

use orbel::{Config, DatabaseSessions, Storage};
use sqlx::migrate::Migrator;

/// The sessions in the database of this address, whose table is created when it is missing.
pub(crate) async fn open(url: &str) -> Result<DatabaseSessions, Box<dyn Error + Send + Sync>> {
    let storage = storage(url)?;
    let mut migrations = Migrator::new(Path::new("tests/migrations/sessions")).await?;
    // The other tests have their own migrations in the same servers.
    migrations.table_name = "session_migrations".into();
    storage.pool()?.migrate(&migrations).await?;

    Ok(DatabaseSessions::new(&storage))
}

pub(crate) fn storage(url: &str) -> Result<Storage, Box<dyn Error + Send + Sync>> {
    Ok(Storage::new(&Config { database_url: url.parse()?, ..Config::default() }))
}
