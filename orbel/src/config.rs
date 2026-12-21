use std::collections::HashMap;
use std::convert::Infallible;
use std::error::Error;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::str::FromStr;

use ipnet::IpNet;
use tracing::Level;

/// The settings of the API, read once at start.
///
/// | Variable | Default | What it does |
/// | --- | --- | --- |
/// | `APP_NAME`, `APP_VERSION` | `Orbel API`, `1.0.0` | The name and the version of the API in its `OpenAPI` document |
/// | `APP_ENV` | `production` | The environment, such as `local` or `production` |
/// | `APP_DEBUG` | `false` | Shows the cause of internal errors; ignored with `APP_ENV=production` |
/// | `HOST`, `PORT` | `127.0.0.1`, `8000` | Where the API listens |
/// | `LOG_LEVEL` | `info` | `trace`, `debug`, `info`, `warn` or `error` |
/// | `DATABASE_URL` | none | The database of the API, such as `sqlite:storage/database.sqlite` |
/// | `TRUSTED_PROXIES` | none | Proxies whose `X-Forwarded-For` names the client: `10.0.0.0/8,192.168.1.10` |
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The name of the API, in its `OpenAPI` document and for the AI agents.
    pub name: String,
    /// The version of the API, beside its name.
    pub version: String,
    /// Shows the cause of internal errors to the client. On a loopback address, only requests to localhost are then
    /// answered.
    pub debug: bool,
    /// Where the API listens.
    pub address: SocketAddr,
    /// The lowest level written to the log.
    pub log_level: Level,
    /// The address of the database, with its password.
    pub database_url: Option<Secret>,
    /// The proxies in front of the API.
    pub trusted_proxies: Vec<IpNet>,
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
            address: SocketAddr::from((Ipv4Addr::LOCALHOST, 8000)),
            log_level: Level::INFO,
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
        let local = variables.get("APP_ENV").is_some_and(|environment| environment != "production");
        let host: IpAddr = read(variables, "HOST")?.unwrap_or_else(|| defaults.address.ip());
        let port = read(variables, "PORT")?.unwrap_or_else(|| defaults.address.port());

        Ok(Self {
            name: read(variables, "APP_NAME")?.unwrap_or(defaults.name),
            version: read(variables, "APP_VERSION")?.unwrap_or(defaults.version),
            debug: read(variables, "APP_DEBUG")?.unwrap_or(false) && local,
            address: SocketAddr::from((host, port)),
            log_level: read(variables, "LOG_LEVEL")?.unwrap_or(defaults.log_level),
            database_url: read(variables, "DATABASE_URL")?,
            trusted_proxies: read(variables, "TRUSTED_PROXIES")?.map_or_else(Vec::new, |Proxies(proxies)| proxies),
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

/// The value of a variable, `None` when it is missing or empty.
fn read<T: FromStr>(variables: &HashMap<String, String>, name: &'static str) -> Result<Option<T>, ConfigError> {
    let text = variables.get(name).map(|text| text.trim()).filter(|text| !text.is_empty());
    let value = text.map(str::parse).transpose();

    value.map_err(|_| ConfigError::Variable(name))
}

/// A list of ranges, or of addresses, separated by commas.
struct Proxies(Vec<IpNet>);

impl FromStr for Proxies {
    type Err = ipnet::AddrParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.split(',').map(str::trim).map(range).collect::<Result<_, _>>().map(Self)
    }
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
