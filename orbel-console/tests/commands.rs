//! The commands of a project, as a person and a program run them.

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use orbel::{Api, App, Cache, Config, NoContent, Router, Secret};
use orbel_console::{Console, Outcome};
use serde_json::{Value, json};

type Test = Result<(), Box<dyn Error>>;

async fn nothing() -> NoContent {
    NoContent
}

async fn api(config: Config) -> Result<Api, Box<dyn Error>> {
    let router = Router::new().get("/users", nothing).summary("List the users").delete("/users", nothing);

    Ok(App::new(config).version(1, router.require_session()).build()?)
}

async fn broken(config: Config) -> Result<Api, Box<dyn Error>> {
    Ok(App::new(config).routes(Router::new().get("users", nothing)).build()?)
}

/// Fills the table with a file, in the place of a table.
async fn seed(config: Config) -> Result<(), Box<dyn Error>> {
    Ok(fs::write(config.storage_path.join("seeded"), "")?)
}

fn console() -> Console {
    Console::new(api).seed(seed).migrations(sqlx::migrate!("tests/migrations"))
}

/// The settings of a project whose files are all in this folder.
fn settings(folder: &Path) -> Config {
    let address = format!("sqlite:{}", folder.join("api.sqlite").display());
    let folder = folder.to_path_buf();

    Config {
        cache_path: folder.join("cache"),
        storage_path: folder,
        database_url: Some(Secret::new(address)),
        ..Config::default()
    }
}

fn json(outcome: &Outcome) -> serde_json::Result<Value> {
    serde_json::from_str(&outcome.output)
}

#[tokio::test]
async fn lists_the_routes() -> Test {
    let text = console().call(Config::default(), &["orbel", "routes"]).await;
    let object = json(&console().call(Config::default(), &["orbel", "routes", "--json"]).await)?;
    let first = json!({ "method": "GET", "path": "/v1/users", "session": false, "summary": "List the users" });

    assert_eq!(text.code, 0);
    assert_eq!(
        text.output,
        "METHOD  PATH       SESSION   SUMMARY\n\
         GET     /v1/users            List the users\n\
         DELETE  /v1/users  required\n"
    );
    assert_eq!(object.pointer("/routes/0"), Some(&first));
    Ok(())
}

#[tokio::test]
async fn prints_or_writes_the_document() -> Test {
    let folder = tempfile::tempdir()?;
    let file = format!("{}/openapi.json", folder.path().display());
    let printed = json(&console().call(Config::default(), &["orbel", "openapi"]).await)?;
    let written = console().call(Config::default(), &["orbel", "openapi", "--output", &file]).await;

    assert_eq!(printed.get("openapi"), Some(&json!("3.1.1")));
    assert_eq!(written.output, format!("Written: {file}\n"));
    assert_eq!(serde_json::from_str::<Value>(&fs::read_to_string(file)?)?, printed);
    Ok(())
}

#[tokio::test]
async fn migrates_the_database() -> Test {
    let folder = tempfile::tempdir()?;
    let migrate = async |line| console().call(settings(folder.path()), line).await.output;
    let status = async || console().call(settings(folder.path()), &["orbel", "migrate", "status"]).await.output;

    assert_eq!(status().await, "MIGRATION           STATE\n0001_create_users   pending\n0002_create_orders  pending\n");
    assert_eq!(migrate(&["orbel", "migrate"]).await, "Applied: 0001_create_users\nApplied: 0002_create_orders\n");
    assert!(status().await.contains("0002_create_orders  applied"));
    assert_eq!(migrate(&["orbel", "migrate"]).await, "Nothing to migrate.\n");
    Ok(())
}

#[tokio::test]
async fn seeds_the_tables() -> Test {
    let folder = tempfile::tempdir()?;
    let seeded = console().call(settings(folder.path()), &["orbel", "db", "seed"]).await;

    assert_eq!((seeded.code, seeded.output.as_str()), (0, "Tables seeded.\n"));
    assert!(folder.path().join("seeded").exists());
    Ok(())
}

/// The value that a command leaves in the cache.
async fn left_by(command: &str) -> Result<Option<u8>, Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let cache = Cache::new(folder.path().join("cache"));
    cache.set("kept", &1, None).await?;
    let outcome = console().call(settings(folder.path()), &["orbel", "cache", command]).await;

    assert_eq!(outcome.code, 0, "{outcome:?}");
    Ok(cache.get("kept").await?)
}

#[tokio::test]
async fn empties_the_cache() -> Test {
    assert_eq!(left_by("prune").await?, Some(1));
    assert_eq!(left_by("clear").await?, None);
    Ok(())
}

#[tokio::test]
async fn creates_the_next_migration() -> Test {
    let folder = tempfile::tempdir()?;
    let path = folder.path().to_str().ok_or("the folder has no plain name")?;
    let make =
        async |name| console().call(Config::default(), &["orbel", "make", "migration", "--folder", path, name]).await;

    assert_eq!(make("create_users").await.code, 0);
    assert_eq!(make("create_orders").await.output, format!("Created: {path}/0002_create_orders.sql\n"));
    assert_eq!(make("../orders").await.code, 1);
    assert!(folder.path().join("0001_create_users.sql").exists());
    Ok(())
}

#[tokio::test]
async fn tells_what_the_system_refuses() {
    let line = ["orbel", "make", "migration", "create_users", "--folder", "Cargo.toml"];
    let failed = console().call(Config::default(), &line).await;

    assert!(failed.code == 1 && failed.errors.contains("File exists"), "{failed:?}");
}

#[tokio::test]
async fn says_why_a_command_fails() -> Test {
    let expected = [
        (["orbel", "routes", "--json"], "the route `GET users` has a malformed path"),
        (["orbel", "migrate", "--json"], "No migrations: call `Console::migrations`."),
    ];

    for (line, reason) in expected {
        let failed = Console::new(broken).call(Config::default(), &line).await;

        assert_eq!((failed.code, json(&failed)?), (1, json!({ "error": reason })));
    }

    Ok(())
}

#[tokio::test]
async fn needs_a_seed_to_fill_the_tables() {
    let failed = Console::new(api).call(Config::default(), &["orbel", "db", "seed"]).await;

    assert_eq!((failed.code, failed.errors.as_str()), (1, "Nothing to seed: call `Console::seed`.\n"));
}

#[tokio::test]
async fn needs_a_database_to_migrate() {
    let failed = console().call(Config::default(), &["orbel", "migrate"]).await;

    assert_eq!((failed.code, failed.errors.starts_with("No database: set DATABASE_URL")), (1, true));
}

#[tokio::test]
async fn explains_the_line() {
    let help = console().call(Config::default(), &["orbel", "--help"]).await;
    let unknown = console().call(Config::default(), &["orbel", "unknown"]).await;

    assert!(help.code == 0 && help.output.contains("List the routes"), "{help:?}");
    assert!(unknown.code == 2 && unknown.errors.contains("unrecognized subcommand"), "{unknown:?}");
}

#[tokio::test]
async fn runs_with_the_settings_of_the_environment() {
    let run = async |line: [&str; 2]| console().run(line.map(OsString::from)).await;

    assert_eq!(run(["orbel", "routes"]).await, ExitCode::SUCCESS);
    assert_eq!(run(["orbel", "unknown"]).await, ExitCode::from(2));
    assert!(format!("{:?}", console()).starts_with("Console"));
}
