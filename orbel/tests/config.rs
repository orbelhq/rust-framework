//! The settings read from the variables and the `.env` file.

use std::error::Error;
use std::path::Path;
use std::time::Duration;
use std::{env, fs, io, process};

use orbel::{Config, ConfigError, Host, Secret};

type Test = Result<(), Box<dyn Error + Send + Sync>>;

fn config(variables: &[(&str, &str)]) -> Result<Config, ConfigError> {
    Config::from_variables(&variables.iter().copied().collect())
}

#[test]
fn has_safe_defaults() -> Test {
    let defaults = config(&[("HOST", ""), ("OTHER", "1")])?;

    assert_eq!(format!("{defaults:?}"), format!("{:?}", Config::default()));
    assert_eq!(defaults.address.to_string(), "127.0.0.1:8000");
    assert!(!defaults.debug);
    Ok(())
}

#[test]
fn reads_each_variable() -> Test {
    let read = config(&[
        ("APP_NAME", "Shop"),
        ("APP_VERSION", "2.1.0"),
        ("APP_ENV", "local"),
        ("APP_DEBUG", "true"),
        ("HOST", "::1"),
        ("PORT", "9000"),
        ("LOG_LEVEL", "debug"),
        ("DATABASE_URL", "postgres://api:s3cret@db/api"),
        ("TRUSTED_PROXIES", "10.0.0.0/8, 192.168.1.10"),
    ])?;

    assert!(read.debug);
    assert_eq!((read.name.as_str(), read.version.as_str()), ("Shop", "2.1.0"));
    assert_eq!(read.address.to_string(), "[::1]:9000");
    assert_eq!(read.log_level.as_str(), "DEBUG");
    assert_eq!(format!("{:?}", read.database_url), "DatabaseUrl(hidden)");
    assert_eq!(read.trusted_proxies, ["10.0.0.0/8".parse()?, "192.168.1.10/32".parse()?]);
    Ok(())
}

#[test]
fn reads_the_hosts_in_one_form() -> Test {
    let read = config(&[("APP_HOSTS", "API.example.com, shop_api, ::FFFF:192.0.2.1")])?;

    assert_eq!(read.hosts, ["api.example.com".parse()?, "shop_api".parse()?, "192.0.2.1".parse()?]);
    Ok(())
}

#[test]
fn refuses_what_is_no_host() {
    let refused = "a.dev:80".parse::<Host>().err().map(|error| error.to_string());
    assert_eq!(refused.as_deref(), Some("a host is a name or an address, without a scheme nor a port"));

    for wrong in ["https://a.dev", "a.dev:8000", "*.a.dev", "a..dev", "[::1]", "a.dev/", "a.dev,"] {
        assert!(config(&[("APP_HOSTS", wrong)]).is_err(), "{wrong}");
    }
}

#[test]
fn reads_the_folders() -> Test {
    let read = config(&[("CACHE_PATH", "/var/cache/api"), ("UPLOAD_PATH", "/srv/files")])?;

    assert_eq!(
        (read.cache_path.as_path(), read.upload_path.as_path()),
        (Path::new("/var/cache/api"), Path::new("/srv/files"))
    );
    Ok(())
}

#[test]
fn reads_the_settings_of_the_sessions() -> Test {
    let read = config(&[("SESSION_LIFETIME", "60"), ("SESSION_COOKIE", "true")])?;

    assert_eq!((read.session_lifetime, read.session_cookie), (Duration::from_mins(1), true));
    Ok(())
}

#[test]
fn reads_the_time_that_each_step_may_take() -> Test {
    let read = config(&[
        ("READ_HEADER_TIMEOUT", "1"),
        ("READ_TIMEOUT", "2"),
        ("WRITE_TIMEOUT", "3"),
        ("SHUTDOWN_TIMEOUT", "4"),
        ("IDEMPOTENCY_LIFETIME", "5"),
    ])?;
    let timeouts = [read.timeouts.read_header, read.timeouts.read, read.timeouts.write, read.timeouts.shutdown];

    assert_eq!(timeouts, [1, 2, 3, 4].map(Duration::from_secs));
    assert_eq!(read.idempotency_lifetime, Duration::from_secs(5));
    Ok(())
}

#[test]
fn reads_the_database() -> Test {
    let read = config(&[("DATABASE_MAX_CONNECTIONS", "5"), ("DATABASE_URL", "postgres://api:s3cret@db/api")])?;

    assert_eq!((config(&[])?.database_max_connections.get(), read.database_max_connections.get()), (25, 5));
    assert!(!format!("{read:?}").contains("s3cret"));
    Ok(())
}

#[test]
fn refuses_a_replica_that_is_no_server_of_the_same_database() {
    let read =
        |url, replica| config(&[("DATABASE_URL", url), ("DATABASE_READ_URL", replica)]).map_err(|e| e.to_string());
    let refused = Some(String::from("DATABASE_READ_URL has a value that it cannot take"));

    for (url, replica) in [
        ("postgres://db/api", "mysql://copy/api"),
        ("sqlite:api.sqlite", "sqlite:copy.sqlite"),
        ("", "postgres://copy/api"),
        ("mysql://db/api", "redis://copy"),
    ] {
        assert_eq!(read(url, replica).err(), refused);
    }

    assert!(read("postgres://db/api", "postgresql://copy/api").is_ok());
    assert!(read("mysql://db/api", "mariadb://copy/api").is_ok());
}

#[test]
fn refuses_a_limit_of_the_statements_that_is_no_number_of_seconds() {
    let refused = ["-1", "1.5", "soon", "2073601"].map(|limit| config(&[("DATABASE_TIMEOUT", limit)]).is_err());

    assert_eq!(refused, [true; 4]);
    assert!(["0", "2073600"].iter().all(|limit| config(&[("DATABASE_TIMEOUT", limit)]).is_ok()));
}

#[test]
fn hides_a_secret() -> Test {
    let secret: Secret = "s3cret".parse()?;

    assert_eq!((format!("{secret:?}").contains("s3cret"), secret.expose()), (false, "s3cret"));
    assert_eq!(secret, Secret::new("s3cret"));
    Ok(())
}

/// Tells whether `APP_DEBUG=true` counts in this environment.
fn debugs_in(environment: &&str) -> bool {
    config(&[("APP_DEBUG", "true"), ("APP_ENV", environment)]).is_ok_and(|read| read.debug)
}

#[test]
fn debugs_only_while_developing() -> Test {
    let environments = ["local", "", "development", "production", "testing", "prod", "Local"];

    assert_eq!(environments.into_iter().filter(debugs_in).collect::<Vec<_>>(), ["local", "development", "testing"]);
    assert!(!config(&[("APP_DEBUG", "true")])?.debug);
    assert!(config(&[("APP_ENV", "local")])?.is_development()?);
    assert!(!config(&[])?.is_development()?);
    Ok(())
}

#[test]
fn names_the_variable_that_is_wrong() {
    let message = |name, value| Some(config(&[(name, value)]).err()?.to_string());
    let expected = |name| Some(format!("{name} has a value that it cannot take"));

    assert_eq!(message("APP_DEBUG", "yes"), expected("APP_DEBUG"));
    assert_eq!(message("HOST", "no host"), expected("HOST"));
    assert_eq!(message("PORT", "99999"), expected("PORT"));
    assert_eq!(message("LOG_LEVEL", "loud"), expected("LOG_LEVEL"));
    assert_eq!(
        message("DATABASE_URL", "redis://localhost").as_deref(),
        Some("DATABASE_URL: the address of a database starts with `sqlite:`, `postgres:` or `mysql:`")
    );
    assert_eq!(message("DATABASE_MAX_CONNECTIONS", "0"), expected("DATABASE_MAX_CONNECTIONS"));
    assert_eq!(message("SESSION_LIFETIME", "0"), expected("SESSION_LIFETIME"));
    assert_eq!(message("WRITE_TIMEOUT", "0"), expected("WRITE_TIMEOUT"));
    assert_eq!(message("TRUSTED_PROXIES", "10.0.0.0/8,"), expected("TRUSTED_PROXIES"));
}

#[test]
fn keeps_the_variables_of_the_project() -> Test {
    let read = config(&[("PER_MINUTE", "5"), ("REGION", "eu"), ("EMPTY", " ")])?;

    assert_eq!(read.variables.get::<u32>("PER_MINUTE")?, Some(5));
    assert_eq!(read.variables.get::<u32>("EMPTY")?, None);
    assert!(read.variables.get::<u32>("REGION").is_err());
    assert_eq!(format!("{:?}", read.variables), "Variables(hidden)");
    Ok(())
}

/// The configuration loaded from a file that holds `text`.
fn loaded(name: &str, text: &str) -> io::Result<Result<Config, ConfigError>> {
    let file = env::temp_dir().join(format!("orbel-{name}-{}.env", process::id()));
    fs::write(&file, text)?;
    let read = Config::load(&file);
    fs::remove_file(&file)?;

    Ok(read)
}

#[test]
fn loads_a_file_that_may_be_missing() -> Test {
    let read = loaded("valid", "# The port\nPORT=\"9001\"\nREGION=eu\n")??;

    assert_eq!(read.address.port(), 9001);
    assert_eq!(read.variables.get::<String>("REGION")?.as_deref(), Some("eu"));
    assert_eq!(Config::load(Path::new("missing.env"))?.address.port(), 8000);
    Ok(())
}

#[test]
fn refuses_a_file_that_it_cannot_read() -> Test {
    let message = loaded("malformed", "PORT\n")?.err().map(|error| error.to_string());

    assert!(message.is_some_and(|text| text.starts_with("the configuration file cannot be read: ")));
    assert!(Config::load(&env::temp_dir()).is_err());
    Ok(())
}
