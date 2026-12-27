use std::io::ErrorKind;
use std::time::Duration;

use futures_util::FutureExt;
use tokio::time::timeout;

#[cfg(feature = "postgres")]
use super::server::is_limited;
use super::{Address, DatabaseUrl, Limits};

/// How long the API waits for the answer to a statement. The server stops one at its limit: without an answer a little
/// later, it froze, or the network lost it, and the statement would hold its request and its connection.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Patience(Duration);

impl Patience {
    /// The answer, or the error of a connection that broke: the server may have run the statement.
    pub(crate) fn wait<T>(
        self,
        answer: impl Future<Output = sqlx::Result<T>>,
    ) -> impl Future<Output = sqlx::Result<T>> {
        timeout(self.0, answer).map(|answered| answered.map_err(|_| sqlx::Error::Io(ErrorKind::TimedOut.into()))?)
    }
}

impl DatabaseUrl {
    /// The wait for a server that has the limit. A file always answers, and the API does not know the limit of the
    /// address, such as `?options=-c statement_timeout=5000`.
    pub(crate) fn patience(&self, limits: Limits) -> Patience {
        let is_bounded = match &self.0 {
            #[cfg(feature = "sqlite")]
            Address::Sqlite(_) | Address::Memory(_) => false,
            #[cfg(feature = "postgres")]
            Address::Postgres(options) => !is_limited(options),
            #[cfg(feature = "mysql")]
            Address::MySql(_) => true,
        };

        Patience(is_bounded.then(|| limits.longest()).flatten().unwrap_or(Duration::MAX))
    }
}

#[cfg(all(test, feature = "sqlite", feature = "postgres", feature = "mysql"))]
mod tests {
    use std::time::Duration;

    use super::Patience;
    use crate::database::{DatabaseUrl, DatabaseUrlError, Limits};

    fn longest(url: &str, seconds: u64) -> Result<Duration, DatabaseUrlError> {
        let limits = Limits { statement: Duration::from_secs(seconds), ..Limits::ONE };
        let Patience(longest) = url.parse::<DatabaseUrl>()?.patience(limits);

        Ok(longest)
    }

    #[test]
    fn waits_a_little_more_than_the_server_that_it_limits() -> Result<(), DatabaseUrlError> {
        let limited = "postgres://a/b?options=-c%20statement_timeout%3D7000";

        for server in ["postgres://a/b", "mysql://a/b"] {
            assert_eq!([longest(server, 2)?, longest(server, 0)?], [Duration::from_secs(7), Duration::MAX]);
        }

        assert_eq!([longest(limited, 2)?, longest("sqlite:a", 2)?], [Duration::MAX; 2]);
        Ok(())
    }
}
