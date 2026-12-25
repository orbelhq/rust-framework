use std::mem::discriminant;

#[cfg(feature = "mysql")]
use sqlx::MySqlConnection;
#[cfg(feature = "postgres")]
use sqlx::PgConnection;
#[cfg(any(feature = "postgres", feature = "mysql"))]
use sqlx::{Connection, Database, query_scalar};

use super::{Address, DatabaseUrl, Pool};
use crate::storage::StorageError;

impl DatabaseUrl {
    /// Tells whether both name a server, of the same kind, as a replica and its database do.
    pub(crate) fn is_server_like(&self, other: &Self) -> bool {
        let is_server = match self.0 {
            #[cfg(feature = "sqlite")]
            Address::Sqlite(_) | Address::Memory(_) => false,
            #[cfg(feature = "postgres")]
            Address::Postgres(_) => true,
            #[cfg(feature = "mysql")]
            Address::MySql(_) => true,
        };

        is_server && discriminant(&self.0) == discriminant(&other.0)
    }
}

impl Pool {
    /// Tells whether the database answers now, and accepts a write.
    pub(crate) async fn writes(&self) -> Result<bool, StorageError> {
        match self {
            #[cfg(feature = "sqlite")]
            Self::Sqlite(_) => self.ping().await.map(|()| true),
            #[cfg(feature = "postgres")]
            Self::Postgres(pool) => writes(pool).await,
            #[cfg(feature = "mysql")]
            Self::MySql(pool) => writes(pool).await,
        }
    }
}

#[cfg(any(feature = "postgres", feature = "mysql"))]
async fn writes<D: Database>(pool: &sqlx::Pool<D>) -> Result<bool, StorageError>
where
    D::Connection: Server,
{
    Ok(pool.acquire().await?.writes().await?)
}

/// A connection to a server, which tells whether this server changes what it stores.
#[cfg(any(feature = "postgres", feature = "mysql"))]
pub(super) trait Server: Connection {
    /// Tells whether the server accepts a write now: a replica refuses it, and so does the server that a failover has
    /// replaced, whose connections go on.
    fn writes(&mut self) -> impl Future<Output = sqlx::Result<bool>> + Send;
}

#[cfg(feature = "postgres")]
impl Server for PgConnection {
    async fn writes(&mut self) -> sqlx::Result<bool> {
        query_scalar("SELECT current_setting('transaction_read_only') = 'off'").fetch_one(self).await
    }
}

#[cfg(feature = "mysql")]
impl Server for MySqlConnection {
    async fn writes(&mut self) -> sqlx::Result<bool> {
        query_scalar("SELECT NOT @@global.read_only").fetch_one(self).await
    }
}
