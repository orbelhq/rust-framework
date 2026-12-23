use std::time::Duration;

use http::Method;

use super::Route;
use crate::router::RouteError;

/// The error of a route, by its method and its path.
type Refusal = fn(String) -> RouteError;

impl<S> Route<S> {
    /// Refuses what no request could do.
    pub(crate) fn check(&self) -> Result<(), RouteError> {
        let refusals = [
            (self.contract.version.is_required && !self.contract.version.is_made, RouteError::Precondition as Refusal),
            (self.is_idempotent() && !self.can_be_idempotent(), RouteError::Idempotent),
            (self.contract.max_age.is_some_and(|age| !self.can_be_kept(age)), RouteError::Cache),
        ];
        let found = refusals.into_iter().find(|(is_refused, _)| *is_refused);

        found.map_or(Ok(()), |(_, refusal)| Err(refusal(self.to_string())))
    }

    /// Tells whether a client may keep the answer for this time, which HTTP counts in seconds.
    fn can_be_kept(&self, max_age: Duration) -> bool {
        self.contract.method == Method::GET && max_age.as_secs() > 0
    }

    /// Tells whether a client retries it with a key: the other methods need none, and an agent has none.
    fn can_be_idempotent(&self) -> bool {
        [Method::POST, Method::PATCH].contains(&self.contract.method) && !self.contract.is_tool
    }
}
