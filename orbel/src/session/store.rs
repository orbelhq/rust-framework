use std::io;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::Session;
use super::claim::COOKIE;
use crate::cache::Cache;
use crate::config::Config;
use crate::token;

/// Starts, finds and ends the sessions of the clients.
///
/// Only a hash of each token is stored, in the cache of `CACHE_PATH`, for `SESSION_LIFETIME` seconds: a copy of its
/// files opens no session.
///
/// ```
/// use orbel::{Config, Sessions};
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> std::io::Result<()> {
/// # let folder = tempfile::tempdir()?;
/// # let config = Config { cache_path: folder.path().into(), ..Config::default() };
/// let sessions = Sessions::new(&config);
/// let started = sessions.start(String::from("Ada")).await?;
/// let found = sessions.find::<String>(started.token()).await?;
///
/// assert_eq!(found.map(|session| session.values), Some(String::from("Ada")));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Sessions {
    cache: Cache,
    lifetime: Duration,
}

impl Sessions {
    /// The sessions of the API that has these settings.
    #[must_use]
    pub fn new(config: &Config) -> Self {
        Self { cache: Cache::new(&config.cache_path), lifetime: config.session_lifetime }
    }

    /// Starts a session, for example when a user signs in. Give its token to the client once.
    ///
    /// # Errors
    ///
    /// When the values cannot be written as JSON, or the cache cannot store them.
    pub async fn start<T: Serialize + Send + Sync>(&self, values: T) -> io::Result<Session<T>> {
        let session = Session { token: token::random()?, values };
        self.cache.set(&key(&session.token), &session.values, self.lifetime).await?;

        Ok(session)
    }

    /// The session of a token, `None` when the token is unknown or expired.
    ///
    /// # Errors
    ///
    /// When the cache cannot be read, or the session holds values of another type.
    pub async fn find<T: DeserializeOwned>(&self, token: &str) -> io::Result<Option<Session<T>>> {
        let values = self.cache.get(&key(token)).await?;

        Ok(values.map(|values| Session { token: token.to_owned(), values }))
    }

    /// Gives the session a new token and ends the old one, for example when a user signs in or changes a password: a
    /// token that leaked before stops working. Give the new token, or the new cookie, to the client.
    ///
    /// # Errors
    ///
    /// When the cache cannot store the new session or end the old one, which then goes on alone.
    pub async fn rotate<T: Serialize + Send + Sync>(&self, session: Session<T>) -> io::Result<Session<T>> {
        let old = key(&session.token);
        let rotated = self.start(session.values).await?;

        if let Err(error) = self.cache.delete(&old).await {
            return self.end(&rotated).await.and(Err(error));
        }

        Ok(rotated)
    }

    /// Ends a session, for example when a user signs out: its token stops working.
    ///
    /// # Errors
    ///
    /// When the cache cannot forget it: the token would go on working.
    pub async fn end<T: Sync>(&self, session: &Session<T>) -> io::Result<()> {
        self.cache.delete(&key(&session.token)).await
    }

    /// The `Set-Cookie` that gives the session to a browser, for as long as it lasts. The API reads this cookie with
    /// `SESSION_COOKIE=true`:
    ///
    /// ```
    /// use orbel::header::{HeaderName, SET_COOKIE};
    /// use orbel::{NoContent, Result, Router, Sessions, State};
    ///
    /// async fn sign_in(State(sessions): State<Sessions>) -> Result<([(HeaderName, String); 1], NoContent)> {
    ///     let session = sessions.start(String::from("Ada")).await?;
    ///
    ///     Ok(([(SET_COOKIE, sessions.cookie(&session))], NoContent))
    /// }
    /// # let router: Router = Router::new().post("/", sign_in).with_state(Sessions::new(&orbel::Config::default()));
    /// ```
    #[must_use]
    pub fn cookie<T>(&self, session: &Session<T>) -> String {
        set_cookie(&session.token, self.lifetime)
    }

    /// The `Set-Cookie` that removes the session from a browser, when a user signs out.
    #[must_use]
    pub fn expired_cookie(&self) -> String {
        set_cookie("", Duration::ZERO)
    }
}

fn set_cookie(token: &str, lifetime: Duration) -> String {
    format!("{COOKIE}={token}; Path=/; Max-Age={}; HttpOnly; Secure; SameSite=Lax", lifetime.as_secs())
}

/// The key of a session in the cache.
fn key(token: &str) -> String {
    format!("session.{}", token::sha256(token))
}
