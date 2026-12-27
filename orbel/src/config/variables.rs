use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use super::ConfigError;
use crate::database::{DATABASE_TIMEOUT, DatabaseUrl};

/// The longest limit of a statement: the servers count it in milliseconds, up to some 24 days.
const LONGEST: Duration = Duration::from_hours(24 * 24);

/// The variables that [`Config`](super::Config) was read from, those of the project among them.
///
/// Read a setting of your own when the API starts, so that a wrong value stops it. A test gives its own variables:
///
/// ```
/// use orbel::{Config, ConfigError, Secret, Variables};
///
/// fn admin_key(config: &Config) -> Result<Option<Secret>, ConfigError> {
///     config.variables.get("ADMIN_KEY")
/// }
///
/// let variables: Variables = [("ADMIN_KEY", "s3cret")].into_iter().collect();
/// let config = Config { variables, ..Config::default() };
///
/// assert_eq!(admin_key(&config)?, Some(Secret::new("s3cret")));
/// assert_eq!(admin_key(&Config::default())?, None);
/// # Ok::<(), ConfigError>(())
/// ```
///
/// Its `Debug` hides them all, as some are secret.
#[derive(Clone, Default)]
pub struct Variables(HashMap<String, String>);

impl Variables {
    /// The value of a variable, `None` when it is missing or empty.
    ///
    /// # Errors
    ///
    /// When the variable has a value that `T` cannot take.
    pub fn get<T: FromStr>(&self, name: &'static str) -> Result<Option<T>, ConfigError> {
        let text = self.0.get(name).map(|text| text.trim()).filter(|text| !text.is_empty());
        let value = text.map(str::parse).transpose();

        value.map_err(|_| ConfigError::Variable(name))
    }

    /// The entries of a variable, separated by commas; none when it is missing or empty.
    pub(super) fn list<T, E>(
        &self,
        name: &'static str,
        entry: fn(&str) -> Result<T, E>,
    ) -> Result<Vec<T>, ConfigError> {
        let text = self.get::<String>(name)?;
        let entries: Result<Vec<T>, E> =
            text.iter().flat_map(|text| text.split(',')).map(|text| entry(text.trim())).collect();

        entries.map_err(|_| ConfigError::Variable(name))
    }

    /// The address of the database, whose refusal says when a feature is missing.
    pub(crate) fn database_url(&self) -> Result<Option<DatabaseUrl>, ConfigError> {
        let text = self.get::<String>("DATABASE_URL")?;

        text.map(|text| text.parse()).transpose().map_err(ConfigError::Database)
    }

    /// The address of the database, once that of its replica has been checked.
    pub(super) fn replicated_database_url(&self) -> Result<DatabaseUrl, ConfigError> {
        let main = self.database_url()?.unwrap_or_default();
        self.database_read_url(&main)?;

        Ok(main)
    }

    /// The address of the replica of the database: a server of the same kind.
    pub(crate) fn database_read_url(&self, main: &DatabaseUrl) -> Result<Option<DatabaseUrl>, ConfigError> {
        let replica = self.get::<DatabaseUrl>("DATABASE_READ_URL")?;

        if replica.as_ref().is_some_and(|replica| !replica.is_server_like(main)) {
            return Err(ConfigError::Variable("DATABASE_READ_URL"));
        }

        Ok(replica)
    }

    /// How long a statement may run in the database, zero without a limit.
    pub(crate) fn database_timeout(&self) -> Result<Duration, ConfigError> {
        let limit = self.get("DATABASE_TIMEOUT")?.map_or(DATABASE_TIMEOUT, Duration::from_secs);

        if limit > LONGEST { Err(ConfigError::Variable("DATABASE_TIMEOUT")) } else { Ok(limit) }
    }

    /// The variables of the file, if it exists, then those of the environment, which win.
    pub(crate) fn load(file: &Path) -> Result<Self, ConfigError> {
        let mut variables = file_variables(file)?;
        variables.extend(
            std::env::vars_os().filter_map(|(name, value)| name.into_string().ok().zip(value.into_string().ok())),
        );

        Ok(Self(variables))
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

impl<N: Into<String>, V: Into<String>> FromIterator<(N, V)> for Variables {
    fn from_iter<I: IntoIterator<Item = (N, V)>>(variables: I) -> Self {
        Self(variables.into_iter().map(|(name, value)| (name.into(), value.into())).collect())
    }
}

impl fmt::Debug for Variables {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Variables(hidden)")
    }
}
