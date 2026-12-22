//! The table of the sessions, for the tests that keep them in a database.

use std::error::Error;
use std::path::Path;

use orbel::{Database, DatabaseSessions, Secret};
use sqlx::migrate::Migrator;

/// The sessions in the database of this address, whose table is created when it is missing.
pub(crate) async fn open(url: &Secret) -> Result<DatabaseSessions, Box<dyn Error>> {
    let database = Database::connect(url).await?;
    let mut migrations = Migrator::new(Path::new("tests/migrations/sessions")).await?;
    // The other tests have their own migrations in the same servers.
    migrations.table_name = "session_migrations".into();
    database.migrate(&migrations).await?;

    Ok(DatabaseSessions::new(database))
}
