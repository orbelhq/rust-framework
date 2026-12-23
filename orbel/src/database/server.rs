use sqlx::{Connection, Database, Pool};

use super::{Address, DatabaseUrl, pool};

/// The options of the connections of a database.
type Options<D> = <<D as Database>::Connection as Connection>::Options;

/// A pool that connects with its first query.
pub(super) fn lazy<D: Database>(options: Options<D>, most: u32) -> Pool<D> {
    pool(most).connect_lazy_with(options)
}

pub(super) async fn ping<D: Database>(pool: &Pool<D>) -> sqlx::Result<()> {
    pool.acquire().await?.ping().await
}

/// The name of the database of the tests, beside that of the project.
pub(super) fn beside(name: Option<&str>) -> String {
    format!("{}_test", name.unwrap_or_default())
}

impl DatabaseUrl {
    /// The name of the database, on a server.
    pub(crate) fn name(&self) -> &str {
        let name = match &self.0 {
            #[cfg(feature = "sqlite")]
            Address::Sqlite(_) | Address::Memory(_) => None,
            #[cfg(feature = "postgres")]
            Address::Postgres(options) => options.get_database(),
            #[cfg(feature = "mysql")]
            Address::MySql(options) => options.get_database(),
        };

        name.unwrap_or_default()
    }
}
