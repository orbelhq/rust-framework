use std::collections::HashMap;
use std::convert::Infallible;
use std::error::Error;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use ipnet::IpNet;
use tower_sessions_core::SessionStore;
use tracing::Level;

use crate::middleware::Host;

/// The environments where `APP_DEBUG` counts.
const DEBUG_ENVIRONMENTS: [&str; 3] = ["local", "development", "testing"];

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
/// | `STORAGE_PATH` | `storage/data` | The folder of the tables of [`Storage::json`](crate::Storage::json) |
/// | `STORAGE_DRIVER` | `json` | Where the tables are: `json`, or `database` for those of `DATABASE_URL` |
/// | `CACHE_PATH` | `storage/cache` | The folder of the [`Cache`](crate::Cache) |
/// | `SESSION_PATH` | `storage/sessions` | The folder of the [`Sessions`](crate::Sessions) |
/// | `UPLOAD_PATH` | `storage/uploads` | The folder of the [`Uploads`](crate::Uploads) |
/// | `SESSION_LIFETIME` | `7200` | How long a session lasts, in seconds, 400 days at most |
/// | `SESSION_COOKIE` | `false` | Reads the session of a browser from its cookie too |
/// | `DATABASE_URL` | none | The database: `sqlite:storage/api.sqlite`, `postgres://...` or `mysql://...` |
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
    /// The folder of the tables, a JSON file each.
    pub storage_path: PathBuf,
    /// Where [`Storage::open`](crate::Storage::open) keeps the tables.
    pub storage_driver: StorageDriver,
    /// The folder of the cache.
    pub cache_path: PathBuf,
    /// The folder of the sessions, unless `session_store` keeps them.
    pub session_path: PathBuf,
    /// The folder of the files that the clients send.
    pub upload_path: PathBuf,
    /// How long a session lasts after it starts, 400 days at most.
    pub session_lifetime: Duration,
    /// Reads the session of a browser from its cookie too, with a CSRF token on a request that changes something.
    pub session_cookie: bool,
    /// Where the sessions are kept: `None` keeps them in `session_path`, for one server. No variable sets it, see
    /// [`Sessions`](crate::Sessions).
    pub session_store: Option<Arc<dyn SessionStore>>,
    /// The address of the database, with its password.
    pub database_url: Option<Secret>,
    /// The proxies in front of the API.
    pub trusted_proxies: Vec<IpNet>,
}

/// Where the tables of the API are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StorageDriver {
    /// In JSON files, enough to prototype without a database.
    #[default]
    Json,
    /// In the database of `DATABASE_URL`.
    Database,
}

impl FromStr for StorageDriver {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        match text {
            "json" => Ok(Self::Json),
            "database" => Ok(Self::Database),
            _ => Err(()),
        }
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
            storage_path: PathBuf::from("storage/data"),
            storage_driver: StorageDriver::default(),
            cache_path: PathBuf::from("storage/cache"),
            session_path: PathBuf::from("storage/sessions"),
            upload_path: PathBuf::from("storage/uploads"),
            session_lifetime: Duration::from_hours(2),
            session_cookie: false,
            session_store: None,
            database_url: None,
            trusted_proxies: Vec::new(),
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
        let mut variables = file_variables(file)?;
        variables.extend(
            std::env::vars_os().filter_map(|(name, value)| name.into_string().ok().zip(value.into_string().ok())),
        );

        Self::from_variables(&variables)
    }

    /// Reads the settings from variables by name.
    ///
    /// # Errors
    ///
    /// When a variable has a value that it cannot take.
    pub fn from_variables(variables: &HashMap<String, String>) -> Result<Self, ConfigError> {
        let defaults = Self::default();

        Ok(Self {
            name: read(variables, "APP_NAME")?.unwrap_or(defaults.name),
            version: read(variables, "APP_VERSION")?.unwrap_or(defaults.version),
            debug: debug(variables)?,
            hosts: list(variables, "APP_HOSTS", str::parse)?,
            address: address(variables, defaults.address)?,
            log_level: read(variables, "LOG_LEVEL")?.unwrap_or(defaults.log_level),
            storage_path: read(variables, "STORAGE_PATH")?.unwrap_or(defaults.storage_path),
            storage_driver: read(variables, "STORAGE_DRIVER")?.unwrap_or_default(),
            cache_path: read(variables, "CACHE_PATH")?.unwrap_or(defaults.cache_path),
            session_path: read(variables, "SESSION_PATH")?.unwrap_or(defaults.session_path),
            upload_path: read(variables, "UPLOAD_PATH")?.unwrap_or(defaults.upload_path),
            session_lifetime: read(variables, "SESSION_LIFETIME")?.map_or(defaults.session_lifetime, seconds),
            session_cookie: read(variables, "SESSION_COOKIE")?.unwrap_or(false),
            database_url: read(variables, "DATABASE_URL")?,
            trusted_proxies: list(variables, "TRUSTED_PROXIES", range)?,
            ..defaults
        })
    }
}

/// The variables of a file, none when it does not exist.
fn file_variables(file: &Path) -> Result<HashMap<String, String>, ConfigError> {
    if !file.exists() {
        return Ok(HashMap::new());
    }

    let variables = dotenvy::from_path_iter(file).and_then(Iterator::collect);

    variables.map_err(|error| ConfigError::File(error.into()))
}

/// Tells whether `APP_DEBUG` asks for debug, in an environment where it counts.
fn debug(variables: &HashMap<String, String>) -> Result<bool, ConfigError> {
    let environment = read::<String>(variables, "APP_ENV")?.unwrap_or_default();
    let is_asked = read(variables, "APP_DEBUG")?.unwrap_or(false);

    Ok(is_asked && DEBUG_ENVIRONMENTS.contains(&environment.as_str()))
}

/// Where the API listens, by `HOST` and `PORT`.
fn address(variables: &HashMap<String, String>, default: SocketAddr) -> Result<SocketAddr, ConfigError> {
    let host: IpAddr = read(variables, "HOST")?.unwrap_or_else(|| default.ip());
    let port = read(variables, "PORT")?.unwrap_or_else(|| default.port());

    Ok(SocketAddr::from((host, port)))
}

/// The value of a variable, `None` when it is missing or empty.
fn read<T: FromStr>(variables: &HashMap<String, String>, name: &'static str) -> Result<Option<T>, ConfigError> {
    let text = variables.get(name).map(|text| text.trim()).filter(|text| !text.is_empty());
    let value = text.map(str::parse).transpose();

    value.map_err(|_| ConfigError::Variable(name))
}

/// A lifetime of 0 would open no session.
fn seconds(count: NonZeroU32) -> Duration {
    Duration::from_secs(count.get().into())
}

/// The entries of a variable, separated by commas; none when it is missing or empty.
fn list<T, E>(
    variables: &HashMap<String, String>,
    name: &'static str,
    entry: fn(&str) -> Result<T, E>,
) -> Result<Vec<T>, ConfigError> {
    let text = read::<String>(variables, name)?;
    let entries: Result<Vec<T>, E> =
        text.iter().flat_map(|text| text.split(',')).map(|text| entry(text.trim())).collect();

    entries.map_err(|_| ConfigError::Variable(name))
}

/// `10.0.0.0/8`, or an address as the range of itself alone.
fn range(text: &str) -> Result<IpNet, ipnet::AddrParseError> {
    text.parse::<IpAddr>().map_or_else(|_| text.parse(), |address| Ok(address.into()))
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(error) => write!(formatter, "the configuration file cannot be read: {error}"),
            Self::Variable(name) => write!(formatter, "{name} has a value that it cannot take"),
        }
    }
}

impl Error for ConfigError {}
