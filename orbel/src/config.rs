mod variables;

use std::convert::Infallible;
use std::error::Error;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use ipnet::IpNet;
use tracing::Level;

use crate::database::{DatabaseUrl, DatabaseUrlError};
use crate::middleware::Host;

pub use variables::Variables;

/// The environments of a developer: any other one, even misspelled, is a server.
const DEVELOPMENTS: [&str; 3] = ["local", "development", "testing"];

/// The variable of the most connections.
const MOST: &str = "DATABASE_MAX_CONNECTIONS";

/// The settings of the API, read once at start.
///
/// | Variable | Default | What it does |
/// | --- | --- | --- |
/// | `APP_NAME`, `APP_VERSION` | `Orbel API`, `1.0.0` | The name and the version of the API in its `OpenAPI` document |
/// | `APP_ENV` | `production` | The environment, such as `local` or `production` |
/// | `APP_DEBUG` | `false` | Shows the cause of internal errors, if `APP_ENV` is `local`, `development` or `testing` |
/// | `APP_HOSTS` | none | The hosts that the API answers, besides localhost: `api.example.com,10.0.0.2` |
/// | `HOST`, `PORT` | `127.0.0.1`, `8000` | Where the API listens |
/// | `LOG_LEVEL` | `info` | `trace`, `debug`, `info`, `warn` or `error` |
/// | `ACCESS_LOG_LEVEL` | `debug` | The level of the line that each request writes in the log |
/// | `CACHE_PATH` | `storage/cache` | The folder of the cache and of the sessions |
/// | `UPLOAD_PATH` | `storage/uploads` | The folder of the uploads |
/// | `SESSION_LIFETIME` | `7200` | How long a session lasts, in seconds, 400 days at most |
/// | `SESSION_COOKIE` | `false` | Reads the session of a browser from its cookie too |
/// | `IDEMPOTENCY_LIFETIME` | `86400` | How long an idempotent route keeps an answer, in seconds |
/// | `DATABASE_URL` | `sqlite:storage/database.sqlite` | `sqlite:...`, `postgres://...` or `mysql://...` |
/// | `DATABASE_MAX_CONNECTIONS` | `25` | The most connections open at once to the database |
/// | `DATABASE_TIMEOUT` | `30` | Seconds for a statement on `PostgreSQL` or `MySQL`, `0` for no limit |
/// | `READ_HEADER_TIMEOUT` | `10` | Seconds for a client to send the headers of a request, or its next one |
/// | `READ_TIMEOUT` | `60` | Seconds for a client to send the body of a request |
/// | `WRITE_TIMEOUT` | `60` | Seconds for a handler to answer, and for a client to read on |
/// | `SHUTDOWN_TIMEOUT` | `10` | Seconds for the requests in flight once the API stops |
/// | `TRUSTED_PROXIES` | none | Proxies whose `X-Forwarded-For` names the client: `10.0.0.0/8,192.168.1.10` |
#[derive(Debug, Clone)]
pub struct Config {
    /// The name of the API, in its `OpenAPI` document and for the AI agents.
    pub name: String,
    /// The version of the API, beside its name.
    pub version: String,
    /// Shows the cause of internal errors to the client. Only the requests to localhost and to `hosts` are then
    /// answered.
    pub debug: bool,
    /// The hosts that the API answers, besides localhost: a request to another one gets a `421`, unless it is
    /// `GET /health` or `GET /ready`. Without one, the API answers any host out of debug.
    pub hosts: Vec<Host>,
    /// Where the API listens.
    pub address: SocketAddr,
    /// The lowest level written to the log.
    pub log_level: Level,
    /// The level of the line that each request writes in the log: `debug`, which the log of a server leaves out.
    pub access_log_level: Level,
    /// The address of the database, with its password.
    pub database_url: DatabaseUrl,
    /// The most connections open at once to the database.
    pub database_max_connections: NonZeroU32,
    /// The folder of the cache, and of the sessions unless [`App::session_store`](crate::App::session_store) has
    /// them.
    pub cache_path: PathBuf,
    /// The folder of the files that the clients send.
    pub upload_path: PathBuf,
    /// How long a session lasts after it starts, 400 days at most.
    pub session_lifetime: Duration,
    /// Reads the session of a browser from its cookie too, with a CSRF token on a request that changes something.
    pub session_cookie: bool,
    /// How long a route that is [`idempotent`](crate::Route::idempotent) keeps its answer.
    pub idempotency_lifetime: Duration,
    /// How long the server waits.
    pub timeouts: Timeouts,
    /// The proxies in front of the API.
    pub trusted_proxies: Vec<IpNet>,
    /// The variables themselves, where the project reads its own settings.
    pub variables: Variables,
}

/// How long the server waits, so that a slow client cannot hold a connection forever.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// For the headers of a request, and for the next request of a connection.
    pub read_header: Duration,
    /// For the body of a request: `408` after it.
    pub read: Duration,
    /// For a handler, `503` after it, and for a client that no longer reads its answer.
    pub write: Duration,
    /// For the requests in flight once the server stops: give the orchestrator that stops the process a little more.
    pub shutdown: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        let (short, long) = (Duration::from_secs(10), Duration::from_mins(1));

        Self { read_header: short, read: long, write: long, shutdown: short }
    }
}

impl Timeouts {
    fn of(variables: &Variables) -> Result<Self, ConfigError> {
        let defaults = Self::default();
        let read = |name, default| Ok(variables.get(name)?.map_or(default, seconds));
        variables.database_timeout()?;

        Ok(Self {
            read_header: read("READ_HEADER_TIMEOUT", defaults.read_header)?,
            read: read("READ_TIMEOUT", defaults.read)?,
            write: read("WRITE_TIMEOUT", defaults.write)?,
            shutdown: read("SHUTDOWN_TIMEOUT", defaults.shutdown)?,
        })
    }
}

/// A setting that no log shows: its `Debug` hides the value.
///
/// ```
/// use orbel::Secret;
///
/// let password = Secret::new("s3cret");
/// assert_eq!(password.expose(), "s3cret");
/// assert_eq!(format!("{password:?}"), "Secret(hidden)");
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Hides `value`.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The value itself, for the code that needs it.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(hidden)")
    }
}

impl FromStr for Secret {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<Self, Infallible> {
        Ok(Self::new(text))
    }
}

/// A setting that stops the API at start.
#[derive(Debug)]
pub enum ConfigError {
    /// The file cannot be read, or one of its lines is no `NAME=value`.
    File(Box<dyn Error + Send + Sync>),
    /// The variable of this name has a value that it cannot take.
    Variable(&'static str),
    /// `DATABASE_URL` names no database of the project.
    Database(DatabaseUrlError),
}

impl Default for Config {
    fn default() -> Self {
        Self {
            name: String::from("Orbel API"),
            version: String::from("1.0.0"),
            debug: false,
            hosts: Vec::new(),
            address: SocketAddr::from((Ipv4Addr::LOCALHOST, 8000)),
            log_level: Level::INFO,
            access_log_level: Level::DEBUG,
            database_url: DatabaseUrl::default(),
            database_max_connections: NonZeroU32::new(25).unwrap_or(NonZeroU32::MIN),
            cache_path: PathBuf::from("storage/cache"),
            upload_path: PathBuf::from("storage/uploads"),
            session_lifetime: Duration::from_hours(2),
            session_cookie: false,
            idempotency_lifetime: Duration::from_hours(24),
            timeouts: Timeouts::default(),
            trusted_proxies: Vec::new(),
            variables: Variables::default(),
        }
    }
}

impl Config {
    /// Reads the file, if it exists, then the environment, whose variables win.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, or a variable has a value that it cannot take.
    pub fn load(file: &Path) -> Result<Self, ConfigError> {
        Self::from_variables(&Variables::load(file)?)
    }

    /// Reads the settings from variables by name.
    ///
    /// # Errors
    ///
    /// When a variable has a value that it cannot take.
    pub fn from_variables(variables: &Variables) -> Result<Self, ConfigError> {
        let defaults = Self { variables: variables.clone(), timeouts: Timeouts::of(variables)?, ..Self::default() };

        Ok(Self {
            name: variables.get("APP_NAME")?.unwrap_or(defaults.name),
            version: variables.get("APP_VERSION")?.unwrap_or(defaults.version),
            debug: debug(variables)?,
            hosts: variables.list("APP_HOSTS", str::parse)?,
            address: address(variables, defaults.address)?,
            log_level: variables.get("LOG_LEVEL")?.unwrap_or(defaults.log_level),
            access_log_level: variables.get("ACCESS_LOG_LEVEL")?.unwrap_or(defaults.access_log_level),
            database_url: database_url(variables)?.unwrap_or(defaults.database_url),
            database_max_connections: variables.get(MOST)?.unwrap_or(defaults.database_max_connections),
            cache_path: variables.get("CACHE_PATH")?.unwrap_or(defaults.cache_path),
            upload_path: variables.get("UPLOAD_PATH")?.unwrap_or(defaults.upload_path),
            session_lifetime: variables.get("SESSION_LIFETIME")?.map_or(defaults.session_lifetime, seconds),
            session_cookie: variables.get("SESSION_COOKIE")?.unwrap_or(false),
            idempotency_lifetime: variables.get("IDEMPOTENCY_LIFETIME")?.map_or(defaults.idempotency_lifetime, seconds),
            trusted_proxies: variables.list("TRUSTED_PROXIES", range)?,
            ..defaults
        })
    }

    /// Tells whether `APP_ENV` is `local`, `development` or `testing`: there alone `APP_DEBUG` counts, and
    /// `orbel db reset` may erase the database.
    ///
    /// # Errors
    ///
    /// When `APP_ENV` cannot be read.
    pub fn is_development(&self) -> Result<bool, ConfigError> {
        is_development(&self.variables)
    }
}

/// The address of the database, whose refusal says when a feature is missing.
pub(crate) fn database_url(variables: &Variables) -> Result<Option<DatabaseUrl>, ConfigError> {
    let text = variables.get::<String>("DATABASE_URL")?;

    text.map(|text| text.parse()).transpose().map_err(ConfigError::Database)
}

/// Tells whether `APP_DEBUG` asks for debug, in an environment where it counts.
fn debug(variables: &Variables) -> Result<bool, ConfigError> {
    let is_asked = variables.get("APP_DEBUG")?.unwrap_or(false);

    Ok(is_asked && is_development(variables)?)
}

fn is_development(variables: &Variables) -> Result<bool, ConfigError> {
    let environment = variables.get::<String>("APP_ENV")?.unwrap_or_default();

    Ok(DEVELOPMENTS.contains(&environment.as_str()))
}

/// Where the API listens, by `HOST`, an address or a name such as `localhost`, and `PORT`.
fn address(variables: &Variables, default: SocketAddr) -> Result<SocketAddr, ConfigError> {
    let host = variables.get("HOST")?.unwrap_or_else(|| default.ip().to_string());
    let port: u16 = variables.get("PORT")?.unwrap_or_else(|| default.port());
    let known = (host, port).to_socket_addrs().ok().and_then(|mut known| known.next());

    known.ok_or(ConfigError::Variable("HOST"))
}

/// A lifetime of 0 would open no session and keep no answer, and a timeout of 0 would answer nobody.
fn seconds(count: NonZeroU32) -> Duration {
    Duration::from_secs(count.get().into())
}

/// `10.0.0.0/8`, or an address as the range of itself alone.
fn range(text: &str) -> Result<IpNet, ipnet::AddrParseError> {
    text.parse::<IpAddr>().map_or_else(|_| text.parse(), |address| Ok(address.into()))
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(error) => write!(formatter, "the configuration file cannot be read: {error}"),
            Self::Database(error) => write!(formatter, "DATABASE_URL: {error}"),
            Self::Variable(name) => write!(formatter, "{name} has a value that it cannot take"),
        }
    }
}

impl Error for ConfigError {}
