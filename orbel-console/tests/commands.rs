//! The commands of a project, as a person and a program run them.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use orbel::{App, Config, Domain, NoContent, Routes, delete, get};
use orbel_console::{Console, Outcome};
use serde_json::{Value, json};

type Test = Result<(), Box<dyn Error + Send + Sync>>;

async fn nothing() -> NoContent {
    NoContent
}

fn api(config: Config) -> App {
    let users = |_: &App| Routes::new([get("/users", nothing).summary("List the users"), delete("/users", nothing)]);

    App::new(config)
        .version(1, users)
        .routes(|_| Routes::new([get("/webhook", nothing)]))
        .domains([Domain::new("orders").entry(2, |_| Routes::new([]))])
        .migrations(sqlx::migrate!("tests/migrations"))
}

/// An API that has no migration, and a route that cannot be.
fn broken(config: Config) -> App {
    App::new(config).routes(|_| Routes::new([get("users", nothing)]))
}

/// The settings of a project whose files are all in this folder.
fn settings(folder: &Path) -> Result<Config, Box<dyn Error + Send + Sync>> {
    let database_url = format!("sqlite:{}", folder.join("api.sqlite").display()).parse()?;

    Ok(Config { cache_path: folder.join("cache"), database_url, ..Config::default() })
}

/// The outcome of a command in this folder.
async fn orbel(folder: &Path, line: &[&str]) -> Result<Outcome, Box<dyn Error + Send + Sync>> {
    let config = settings(folder)?;

    Ok(Console::new(api).call(folder, config, line).await)
}

/// What a command answers to a program, in a folder of its own.
async fn answer(line: &[&str]) -> Result<Value, Box<dyn Error + Send + Sync>> {
    let folder = tempfile::tempdir()?;
    let answered = orbel(folder.path(), &[line, &["--json"]].concat()).await?;

    Ok(serde_json::from_str(&answered.output)?)
}

/// What a command shows to a person, in a folder of its own.
async fn shown(line: &[&str]) -> Result<String, Box<dyn Error + Send + Sync>> {
    Ok(orbel(tempfile::tempdir()?.path(), line).await?.output)
}

const COMMANDS: [&str; 23] = [
    "list",
    "check",
    "up",
    "down",
    "logs",
    "version new",
    "version deprecate",
    "ai install",
    "make migration",
    "make seed",
    "make resource",
    "make api",
    "about",
    "routes",
    "openapi",
    "mcp",
    "serve",
    "cache clear",
    "cache prune",
    "db reset",
    "db seed",
    "migrate",
    "migrate status",
];

#[tokio::test]
async fn lists_the_commands() -> Test {
    let listed = answer(&["list"]).await?;
    let names = listed.get("commands").and_then(Value::as_array).into_iter().flatten();
    let names: Vec<&str> = names.filter_map(|command| command.get("name")?.as_str()).collect();

    assert_eq!(names, COMMANDS);
    // A line without a command lists them too.
    assert!(shown(&[]).await?.contains("\ncache clear        Remove every entry of the cache"));
    Ok(())
}

#[tokio::test]
async fn shows_the_settings() -> Test {
    let about = answer(&["about"]).await?;

    assert_eq!(about.get("orbel"), Some(&json!(env!("CARGO_PKG_VERSION"))));
    assert_eq!(about.get("database"), Some(&json!("sqlite")));
    assert_eq!(about.get("routes"), Some(&json!(3)));
    assert!(shown(&["about"]).await?.contains("environment  production\ndebug        false\n"));
    Ok(())
}

#[tokio::test]
async fn names_the_database() -> Test {
    for name in ["postgres", "mysql"] {
        let config = Config { database_url: format!("{name}://localhost/api").parse()?, ..Config::default() };
        let about = Console::new(api).call(Path::new("."), config, &["about"]).await;

        assert!(about.output.contains(&format!("database     {name}\n")), "{about:?}");
    }

    Ok(())
}

#[tokio::test]
async fn lists_the_routes() -> Test {
    let webhook = json!({
        "method": "GET", "path": "/webhook", "version": null, "handler": "nothing", "summary": "",
        "tool": false, "input": { "type": "object", "properties": {}, "required": [] },
    });

    let routes = answer(&["routes"]).await?;

    assert_eq!(routes.pointer("/routes/2"), Some(&webhook));
    assert_eq!(routes.get("pending"), Some(&json!(["orders::routes_v2"])));
    assert_eq!(
        shown(&["routes"]).await?,
        "METHOD  PATH       VERSION  HANDLER  SUMMARY\n\
         GET     /v1/users  1        nothing  List the users\n\
         DELETE  /v1/users  1        nothing\n\
         GET     /webhook            nothing\n\
         Not served, as its version is not open: orders::routes_v2\n"
    );
    Ok(())
}

#[tokio::test]
async fn prints_or_writes_the_document() -> Test {
    let folder = tempfile::tempdir()?;
    let printed = answer(&["openapi"]).await?;
    let written = orbel(folder.path(), &["openapi", "--output", "openapi.json"]).await?;
    let file = folder.path().join("openapi.json");

    assert_eq!(printed.get("openapi"), Some(&json!("3.1.0")));
    assert_eq!(written.output, format!("Written: {}\n", file.display()));
    assert_eq!(serde_json::from_str::<Value>(&fs::read_to_string(file)?)?, printed);
    Ok(())
}

#[tokio::test]
async fn creates_the_next_migration() -> Test {
    let folder = tempfile::tempdir()?;
    let make = async |name| orbel(folder.path(), &["make", "migration", name]).await;
    let first =
        "Written: src/database/migrations/0001_create_users.sql\nWrite its SQL, then apply it: cargo orbel migrate\n";
    let second = folder.path().join("src/database/migrations/0002_create_orders.sql");

    assert_eq!(make("create_users").await?.output, first);
    assert_eq!(make("create_orders").await?.code, 0);
    assert_eq!(make("../orders").await?.code, 1);
    assert!(fs::read_to_string(second)?.starts_with("-- create_orders: applied once by `orbel migrate`"));
    Ok(())
}

/// Makes one migration eight times at once: how many commands succeed, and what the others say.
async fn made_at_once(folder: &Path) -> Result<(usize, Vec<String>), Box<dyn Error + Send + Sync>> {
    let make = |folder: PathBuf| async move { orbel(&folder, &["make", "migration", "create_users"]).await };
    let started: Vec<_> = (0..8).map(|_| tokio::spawn(make(folder.to_owned()))).collect();
    let mut refusals = Vec::new();

    for command in started {
        refusals.push(command.await??.errors);
    }

    refusals.retain(|refusal| !refusal.is_empty());
    Ok((8 - refusals.len(), refusals))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn never_writes_two_migrations_in_one_file() -> Test {
    for _ in 0..20 {
        let folder = tempfile::tempdir()?;
        let (made, refusals) = made_at_once(folder.path()).await?;
        let files = fs::read_dir(folder.path().join("src/database/migrations"))?.count();

        assert_eq!(made, files, "{refusals:?}");
        assert!(refusals.iter().all(|refusal| refusal.contains("_create_users.sql: File exists")), "{refusals:?}");
    }

    Ok(())
}

#[tokio::test]
async fn tells_what_the_system_refuses() -> Test {
    let folder = tempfile::tempdir()?;
    fs::write(folder.path().join("src"), "")?;
    let failed = orbel(folder.path(), &["make", "migration", "create_users"]).await?;

    assert_eq!((failed.code, failed.output.as_str()), (1, ""));
    assert!(!failed.errors.is_empty());
    Ok(())
}

#[tokio::test]
async fn says_why_a_command_fails() -> Test {
    let expected = [
        ("routes", "the route `GET users` has a malformed path: write it as `/users/{id}`"),
        ("serve", "the route `GET users` has a malformed path: write it as `/users/{id}`"),
        ("mcp", "the route `GET users` has a malformed path: write it as `/users/{id}`"),
        ("migrate", "The API has no migrations: declare them with `.migrations(...)` in src/bootstrap/app.rs."),
    ];

    for (command, reason) in expected {
        let folder = tempfile::tempdir()?;
        let failed = Console::new(broken).call(folder.path(), settings(folder.path())?, &[command, "--json"]).await;

        assert_eq!((failed.code, serde_json::from_str(&failed.output)?), (1, json!({ "error": reason })));
    }

    Ok(())
}

/// It sends the signal to the process of the tests: only the API waits for it.
#[cfg(unix)]
#[tokio::test]
async fn serves_the_api_until_a_sigterm() -> Test {
    let folder = tempfile::tempdir()?;
    let config = Config { address: "127.0.0.1:0".parse()?, ..settings(folder.path())? };
    let served = tokio::spawn(async move { Console::new(api).call(folder.path(), config, &["serve"]).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    std::process::Command::new("kill").args(["-TERM", &std::process::id().to_string()]).status()?;
    let stopped = served.await?;

    assert_eq!((stopped.code, stopped.output.as_str()), (0, ""), "{stopped:?}");
    Ok(())
}

#[tokio::test]
async fn runs_every_check_even_after_a_failure() -> Test {
    let folder = tempfile::tempdir()?;
    let outside = orbel(folder.path(), &["check"]).await?;
    std::process::Command::new("git").args(["init", "--quiet"]).current_dir(folder.path()).status()?;
    let failed = orbel(folder.path(), &["check", "--json"]).await?;
    let steps: Value = serde_json::from_str(&failed.output)?;

    assert_eq!((outside.code, failed.code), (1, 1));
    assert_eq!(steps.get("passed"), Some(&json!(false)));
    assert_eq!(steps.pointer("/steps/6/name"), Some(&json!("audit")));
    Ok(())
}

/// There is no container to run in an empty folder.
#[tokio::test]
async fn runs_the_containers_of_the_project() -> Test {
    for command in ["up", "down", "logs"] {
        let failed = orbel(tempfile::tempdir()?.path(), &[command]).await?;

        assert_eq!(failed.code, 1, "{failed:?}");
    }

    Ok(())
}

#[tokio::test]
async fn explains_the_line() -> Test {
    let folder = tempfile::tempdir()?;
    let help = orbel(folder.path(), &["--help"]).await?;
    let unknown = orbel(folder.path(), &["unknown"]).await?;

    assert!(help.code == 0 && help.output.contains("List the routes"), "{help:?}");
    assert!(unknown.code == 2 && unknown.errors.contains("unrecognized subcommand"), "{unknown:?}");
    Ok(())
}
