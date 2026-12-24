use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use time::OffsetDateTime;
use tower_sessions_core::SessionStore;
use tower_sessions_core::session::{Id, Record};
use tower_sessions_core::session_store;

use super::Session;
use super::cached::CachedSessions;
use super::claim::COOKIE;
use super::guard::session_over;
use super::outage;
use super::owner::{self, Owner};
use crate::cache::Cache;
use crate::config::Config;
use crate::reply::Result;
use crate::token;

/// The place of the owner and the values in the record of a session.
const SESSION: &str = "session";
/// The place of the mark in the record of an account.
const MARK: &str = "mark";
/// The place, left empty, in the record that tells that a token was rotated.
const ROTATED: &str = "rotated";
/// The longest life of a session, that of a cookie in a browser.
const LONGEST: Duration = Duration::from_hours(400 * 24);
/// The life of a mark: longer than any session that it ended, with a day for the clocks of the servers and the requests
/// in flight. It does not follow `SESSION_LIFETIME`, which a deployment may lower.
const MARK_LIFETIME: Duration = Duration::from_hours(401 * 24);

/// Starts, finds and ends the sessions of the clients.
///
/// Only a hash of each token is stored, for `SESSION_LIFETIME` seconds: a copy of what is stored opens no session.
/// Each request with a session reads the store twice: for the session, and for the end of those of its account.
///
/// The sessions are in the files of `CACHE_PATH`, for one server. For several servers, give a store that they share to
/// [`App::session_store`](crate::App::session_store): [`DatabaseSessions`](crate::DatabaseSessions) for the database
/// of the API, or any [`SessionStore`] of [tower-sessions](https://docs.rs/tower-sessions), such as
/// `tower-sessions-redis-store` for Redis.
///
/// ```
/// use orbel::{App, Config};
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> std::io::Result<()> {
/// # let folder = tempfile::tempdir()?;
/// # let config = Config { cache_path: folder.path().into(), ..Config::default() };
/// let sessions = App::new(config).sessions();
/// let started = sessions.start("1", String::from("Ada")).await?;
/// let found = sessions.find::<String>(started.token()).await?;
///
/// assert_eq!(found.map(|session| session.values), Some(String::from("Ada")));
/// # Ok(())
/// # }
/// ```
///
/// The store must keep each record until it expires: one that drops them early, such as a Redis that evicts keys when
/// its memory is full, may also forget that [`end_all`](Self::end_all) ended a session. The expired ones are its own to
/// remove. When it fails, a request with a session, or one that starts or ends one with `?`, answers `503`.
///
/// Its `create` must give another id to a record whose id is taken, in one step: this is how one request
/// [rotates](Self::rotate) a token, among all the servers. The stores of `tower-sessions-sqlx-store` 0.16 for
/// `PostgreSQL` and `MySQL` take two steps: use [`DatabaseSessions`](crate::DatabaseSessions).
#[derive(Debug, Clone)]
pub struct Sessions {
    store: Arc<dyn SessionStore>,
    /// Whether the store is one that the servers share, in place of the files.
    is_shared: bool,
    lifetime: Duration,
}

impl Sessions {
    /// The sessions of an API, in its cache unless it has a store for them.
    pub(crate) fn new(config: &Config, store: Option<Arc<dyn SessionStore>>) -> Self {
        let is_shared = store.is_some();
        let store = store.unwrap_or_else(|| Arc::new(CachedSessions(Cache::new(&config.cache_path))));

        Self { store, is_shared, lifetime: config.session_lifetime.min(LONGEST) }
    }

    /// Starts a session of `account`, for example when a user signs in. Give its token to the client once.
    ///
    /// The account is what names the user for ever, such as an id: [`end_all`](Self::end_all) ends its sessions.
    ///
    /// # Errors
    ///
    /// When the values cannot be written as JSON, or the store cannot keep them.
    pub async fn start<T: Serialize + Send + Sync>(&self, account: &str, values: T) -> io::Result<Session<T>> {
        let owner = Owner { account: account.to_owned(), mark: self.mark(account).await? };

        self.open(owner, values).await
    }

    async fn open<T: Serialize + Send + Sync>(&self, owner: Owner, values: T) -> io::Result<Session<T>> {
        let session = Session { token: token::random()?, owner, values };
        let kept = serde_json::to_value((&session.owner, &session.values))?;
        let mut record = record(&session.token, self.lifetime);
        record.data.insert(SESSION.to_owned(), kept);
        self.answered(self.store.create(&mut record).await)?;

        Ok(session)
    }

    /// The session of a token, `None` when the token is unknown or expired, or [`end_all`](Self::end_all) ended it.
    ///
    /// # Errors
    ///
    /// When the store cannot be read, or the session holds values of another type.
    pub async fn find<T: DeserializeOwned>(&self, token: &str) -> io::Result<Option<Session<T>>> {
        let Some((owner, values)) = self.kept::<(Owner, T)>(token, SESSION).await? else { return Ok(None) };
        let mark = self.mark(&owner.account).await?;

        Ok(owner.is_current(mark.as_deref()).then(|| Session { token: token.to_owned(), owner, values }))
    }

    /// Ends every session of the account, on every server that shares the store, for example when its password changes:
    /// then [`start`](Self::start) a new one for the client that changed it.
    ///
    /// # Errors
    ///
    /// When the store cannot be read or written: the sessions may then go on.
    pub async fn end_all(&self, account: &str) -> io::Result<()> {
        let key = owner::key(account);
        let mut record = record(&key, MARK_LIFETIME);
        record.data.insert(MARK.to_owned(), token::random()?.into());
        self.answered(self.store.save(&record).await)?;

        // Some stores, such as that of Redis, save only a record that exists. When two calls create the first mark at
        // once, the store keeps the second one apart, which no session has: the first one ends them all the same.
        if self.mark(account).await?.is_none() {
            self.answered(self.store.create(&mut record).await)?;
        }

        Ok(())
    }

    /// The mark of the last [`end_all`](Self::end_all) of the account.
    async fn mark(&self, account: &str) -> io::Result<Option<String>> {
        self.kept(&owner::key(account), MARK).await
    }

    /// What the store keeps for the key, at its place in the record.
    async fn kept<T: DeserializeOwned>(&self, key: &str, place: &str) -> io::Result<Option<T>> {
        let record = self.answered(self.store.load(&id(key)).await)?;
        let kept = record.and_then(|mut record| record.data.remove(place));

        Ok(kept.map(serde_json::from_value).transpose()?)
    }

    /// Gives the session a new token and ends the old one, for example when a user gets more rights: a token that
    /// leaked before stops working. The other sessions of the account go on, see [`end_all`](Self::end_all). Give the
    /// new token, or the new cookie, to the client.
    ///
    /// # Errors
    ///
    /// A `401` when another request has rotated the token. Otherwise when the store cannot keep the new session or end
    /// the old one, which then goes on alone.
    pub async fn rotate<T: Serialize + Send + Sync>(&self, session: Session<T>) -> Result<Session<T>> {
        let old = session.token;
        let rotated = self.open(session.owner, session.values).await?;

        if let Err(refused) = self.end_once(&old).await {
            self.end(&rotated).await?;
            return Err(refused);
        }

        Ok(rotated)
    }

    /// Ends the session of the token for one request, and refuses the others.
    async fn end_once(&self, token: &str) -> Result<()> {
        let (mark, is_first) = self.mark_rotated(token).await?;
        let ended = if is_first { self.forget(&id(token)).await } else { Err(session_over()) };

        if ended.is_err() {
            self.forget(&mark).await?;
        }

        ended
    }

    /// Marks the token as rotated: the id of the mark, and whether it is the first. The others ask for an id that is
    /// taken, so that the store gives them another one.
    async fn mark_rotated(&self, token: &str) -> Result<(Id, bool)> {
        let mut mark = record(&format!("rotated:{token}"), self.lifetime);
        mark.data.insert(ROTATED.to_owned(), Value::Null);
        let asked = mark.id;
        self.answered(self.store.create(&mut mark).await)?;

        Ok((mark.id, mark.id == asked))
    }

    async fn forget(&self, id: &Id) -> Result<()> {
        Ok(self.answered(self.store.delete(id).await)?)
    }

    /// What the store answered, or its error as that of the system.
    fn answered<T>(&self, answer: session_store::Result<T>) -> io::Result<T> {
        answer.map_err(|error| outage::failure(error, self.is_shared))
    }

    /// Ends a session, for example when a user signs out: its token stops working.
    ///
    /// # Errors
    ///
    /// When the store cannot forget it: the token would go on working.
    pub async fn end<T: Sync>(&self, session: &Session<T>) -> io::Result<()> {
        self.answered(self.store.delete(&id(&session.token)).await)
    }

    /// The `Set-Cookie` that gives the session to a browser, for as long as it lasts. The API reads this cookie with
    /// `SESSION_COOKIE=true`:
    ///
    /// ```
    /// use orbel::header::{HeaderName, SET_COOKIE};
    /// use orbel::{App, NoContent, Result, Routes, Sessions, State, post};
    ///
    /// async fn sign_in(State(sessions): State<Sessions>) -> Result<([(HeaderName, String); 1], NoContent)> {
    ///     let session = sessions.start("1", String::from("Ada")).await?;
    ///
    ///     Ok(([(SET_COOKIE, sessions.cookie(&session))], NoContent))
    /// }
    ///
    /// fn routes(app: &App) -> Routes {
    ///     Routes::new([post("/sign-in", sign_in).summary("Sign in")]).with_state(app.sessions())
    /// }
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

/// A record that keeps nothing yet.
fn record(key: &str, lifetime: Duration) -> Record {
    let expiry_date = OffsetDateTime::now_utc() + lifetime;

    Record { id: id(key), data: HashMap::new(), expiry_date }
}

fn set_cookie(token: &str, lifetime: Duration) -> String {
    format!("{COOKIE}={token}; Path=/; Max-Age={}; HttpOnly; Secure; SameSite=Lax", lifetime.as_secs())
}

/// The id of a record in the store, from the token of its session or the key of its account.
fn id(key: &str) -> Id {
    Id(token::id(key))
}
