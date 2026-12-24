use std::mem::discriminant;

use super::{Address, DatabaseUrl};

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
