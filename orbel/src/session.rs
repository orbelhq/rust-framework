//! The sessions of the clients: a token that only the client knows, and the values kept for it.

mod cached;
mod claim;
mod database;
mod guard;
mod outage;
mod owner;
mod store;

use std::fmt;
use std::future::poll_fn;
use std::task::Poll;

use axum::extract::FromRequestParts;
use hmac::digest::Key;
use hmac::{Hmac, KeyInit, Mac};
use http::request::Parts;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sha2::Sha256;

use crate::openapi::Describe;
use crate::problem::Problem;
use crate::reply::Result;
use crate::token::hexadecimal;

use guard::session_over;
use owner::Owner;

pub use database::DatabaseSessions;
pub(crate) use guard::{SessionGuard, require};
pub(crate) use outage::is_outage;
pub use store::Sessions;

/// The session of a signed-in client: its token, and the values given to [`Sessions::start`].
///
/// A handler takes it as an argument on a route declared with
/// [`require_session`](crate::Routes::require_session). Its `Debug` hides the token.
///
/// ```
/// use orbel::{Resource, Routes, Session, get};
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Serialize, Deserialize)]
/// struct Account {
///     name: String,
/// }
///
/// async fn me(session: Session<Account>) -> Resource<String> {
///     Resource(session.values.name)
/// }
///
/// let routes: Routes = Routes::new([get("/me", me)]).require_session();
/// ```
#[derive(Clone)]
pub struct Session<T> {
    token: String,
    owner: Owner,
    /// What the API knows of the client.
    pub values: T,
}

impl<T> Session<T> {
    /// The token of the session, to give to the client once: it sends it as `Authorization: Bearer <token>`.
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// What names the user for ever, as given to [`Sessions::start`]: [`Sessions::end_all`] ends all of their sessions.
    #[must_use]
    pub fn account(&self) -> &str {
        &self.owner.account
    }

    /// The token that a browser sends in `X-CSRF-Token` with the session cookie, on every request that changes
    /// something: an HMAC-SHA256 of the token of the session.
    #[must_use]
    pub fn csrf_token(&self) -> String {
        let mut key = Key::<Hmac<Sha256>>::default();
        // The 64 digits of a token fill the block of SHA-256.
        key.iter_mut().zip(self.token.bytes()).for_each(|(place, byte)| *place = byte);

        hexadecimal(&Hmac::<Sha256>::new(&key).chain_update("csrf").finalize().into_bytes())
    }
}

impl<T: DeserializeOwned, S: Sync> FromRequestParts<S> for Session<T> {
    type Rejection = Problem;

    fn from_request_parts(parts: &mut Parts, _: &S) -> impl Future<Output = Result<Self>> {
        // Read when the future runs: a value that it held would have to be `Send`.
        poll_fn(|_| {
            let found = parts.extensions.get::<Session<Value>>().cloned();
            let Session { token, owner, values } = found
                .ok_or_else(|| Problem::internal("a route whose handler takes a `Session` needs `require_session`"))?;

            Poll::Ready(Ok(Self {
                token,
                owner,
                values: serde_json::from_value(values).map_err(|error| outdated(&error))?,
            }))
        })
    }
}

/// The answer to a session whose values have another type, such as the one that they had before a deployment: the
/// client signs in again.
fn outdated(error: &serde_json::Error) -> Problem {
    tracing::warn!(%error, "a session does not hold the values that the handler reads");

    session_over()
}

impl<T> Describe for Session<T> {}

impl<T: fmt::Debug> fmt::Debug for Session<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Session").field("values", &self.values).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::{Owner, Session};

    #[test]
    fn has_the_csrf_token_of_every_orbel_framework() {
        let owner = Owner { account: String::from("1"), mark: None };
        let session = Session { token: "0123456789abcdef".repeat(4), owner, values: () };

        assert_eq!(session.csrf_token(), "e75c9ea4e99b13623945756792bbd6326b72a89760d2a9868f6175e820cd2eff");
    }
}
