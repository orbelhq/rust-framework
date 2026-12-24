use std::time::Duration;

use crate::config::Config;

/// How long a statement may run in a server by default.
pub(crate) const DATABASE_TIMEOUT: Duration = Duration::from_secs(30);

/// What the connections of a pool may take.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// The most of them open at once.
    pub(crate) most: u32,
    /// How long a statement may run in a server, zero without a limit.
    #[cfg(any(feature = "postgres", feature = "mysql"))]
    pub(crate) statement: Duration,
}

impl Limits {
    /// One connection, whose statements last.
    pub(crate) const ONE: Self = Self {
        most: 1,
        #[cfg(any(feature = "postgres", feature = "mysql"))]
        statement: Duration::ZERO,
    };
}

impl From<&Config> for Limits {
    fn from(config: &Config) -> Self {
        Self {
            most: config.database_max_connections.get(),
            #[cfg(any(feature = "postgres", feature = "mysql"))]
            statement: config.variables.database_timeout().unwrap_or(DATABASE_TIMEOUT),
        }
    }
}
