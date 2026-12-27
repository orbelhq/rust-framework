use std::time::Duration;

use crate::config::Config;

/// How long a statement may run in a server by default.
pub(crate) const DATABASE_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a server may take to stop a statement at its limit.
pub(super) const MARGIN: Duration = Duration::from_secs(5);

/// What the connections of a pool may take.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// The most of them open at once.
    pub(crate) most: u32,
    /// How long a statement may run in a server, zero without a limit.
    pub(crate) statement: Duration,
    /// Whether the server refuses to change anything, for a replica.
    #[cfg(any(feature = "postgres", feature = "mysql"))]
    pub(crate) is_read_only: bool,
}

impl Limits {
    /// One connection, whose statements last.
    pub(crate) const ONE: Self = Self {
        most: 1,
        statement: Duration::ZERO,
        #[cfg(any(feature = "postgres", feature = "mysql"))]
        is_read_only: false,
    };

    /// The same, for the connections to a replica.
    pub(crate) const fn read_only(self) -> Self {
        let limits = self;
        #[cfg(any(feature = "postgres", feature = "mysql"))]
        let limits = Self { is_read_only: true, ..limits };

        limits
    }

    /// The longest that a server takes to answer a statement, or to stop it, when it has a limit.
    pub(crate) const fn longest(self) -> Option<Duration> {
        if self.statement.is_zero() { None } else { Some(self.statement.saturating_add(MARGIN)) }
    }
}

impl From<&Config> for Limits {
    fn from(config: &Config) -> Self {
        Self {
            most: config.database_max_connections.get(),
            statement: config.variables.database_timeout().unwrap_or(DATABASE_TIMEOUT),
            #[cfg(any(feature = "postgres", feature = "mysql"))]
            is_read_only: false,
        }
    }
}
