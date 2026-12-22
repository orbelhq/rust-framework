use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use time::OffsetDateTime;
use tower_sessions_core::SessionStore;
use tower_sessions_core::session::{Id, Record};

use super::Session;
use super::cached::CachedSessions;
use super::claim::COOKIE;
use crate::cache::Cache;
use crate::config::Config;
use crate::token;

/// The place of the values in the record of a session.
const VALUES: &str = "values";

/// Starts, finds and ends the sessions of the clients.
///
/// Only a hash of each token is stored, for `SESSION_LIFETIME` seconds: a copy of what is stored opens no session.
///
/// The sessions are in the cache of `CACHE_PATH`, the files of one server. For several servers, set
/// [`Config::session_store`] to a store that they share, any [`SessionStore`] of
/// [tower-sessions](https://docs.rs/tower-sessions): `tower-sessions-redis-store` for Redis, or
/// `tower-sessions-sqlx-store` for the database of the API.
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
///
/// In the database of the tables:
///
/// ```
/// use std::sync::Arc;
///
/// use orbel::{Config, Database, Secret};
/// use tower_sessions_sqlx_store::SqliteStore;
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let folder = tempfile::tempdir()?;
/// # let url = Secret::new(format!("sqlite:{}/api.sqlite", folder.path().display()));
/// # let mut config = Config::default();
/// if let Database::Sqlite(pool) = Database::connect(&url).await? {
///     let store = SqliteStore::new(pool);
///     store.migrate().await?;
///     config.session_store = Some(Arc::new(store));
/// }
/// # assert!(config.session_store.is_some());
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Sessions {
    store: Arc<dyn SessionStore>,
    lifetime: Duration,
}

impl Sessions {
    /// The sessions of the API that has these settings.
    #[must_use]
    pub fn new(config: &Config) -> Self {
        let shared = config.session_store.clone();
        let store = shared.unwrap_or_else(|| Arc::new(CachedSessions(Cache::new(&config.cache_path))));

        Self { store, lifetime: config.session_lifetime }
    }

    /// Starts a session, for example when a user signs in. Give its token to the client once.
    ///
    /// # Errors
    ///
    /// When the values cannot be written as JSON, or the store cannot keep them.
    pub async fn start<T: Serialize + Send + Sync>(&self, values: T) -> io::Result<Session<T>> {
        let session = Session { token: token::random()?, values };
        let contents = HashMap::from([(VALUES.to_owned(), serde_json::to_value(&session.values)?)]);
        let mut record =
            Record { id: id(&session.token), data: contents, expiry_date: OffsetDateTime::now_utc() + self.lifetime };
        self.store.create(&mut record).await.map_err(io::Error::other)?;

        Ok(session)
    }

    /// The session of a token, `None` when the token is unknown or expired.
    ///
    /// # Errors
    ///
    /// When the store cannot be read, or the session holds values of another type.
    pub async fn find<T: DeserializeOwned>(&self, token: &str) -> io::Result<Option<Session<T>>> {
        let record = self.store.load(&id(token)).await.map_err(io::Error::other)?;
        let values =
            record.and_then(|mut record| record.data.remove(VALUES)).map(serde_json::from_value).transpose()?;

        Ok(values.map(|values| Session { token: token.to_owned(), values }))
    }

    /// Gives the session a new token and ends the old one, for example when a user signs in or changes a password: a
    /// token that leaked before stops working. Give the new token, or the new cookie, to the client.
    ///
    /// # Errors
    ///
    /// When the store cannot keep the new session or end the old one, which then goes on alone.
    pub async fn rotate<T: Serialize + Send + Sync>(&self, session: Session<T>) -> io::Result<Session<T>> {
        let old = id(&session.token);
        let rotated = self.start(session.values).await?;

        if let Err(error) = self.store.delete(&old).await {
            return self.end(&rotated).await.and(Err(io::Error::other(error)));
        }

        Ok(rotated)
    }

    /// Ends a session, for example when a user signs out: its token stops working.
    ///
    /// # Errors
    ///
    /// When the store cannot forget it: the token would go on working.
    pub async fn end<T: Sync>(&self, session: &Session<T>) -> io::Result<()> {
        self.store.delete(&id(&session.token)).await.map_err(io::Error::other)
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

/// The id of a session in its store.
fn id(token: &str) -> Id {
    Id(token::id(token))
}
