//! The commands that change what an API stores: its tables and its cache.

use std::error::Error;
use std::path::Path;
use std::time::Duration;

use orbel::{App, Config, Seeder, StoreError};
use orbel_console::{Console, Outcome};
use serde_json::{Value, json};

type Outcomes<T> = Result<T, Box<dyn Error + Send + Sync>>;

async fn seed(seeder: &mut Seeder) -> Result<(), StoreError> {
    seeder.add("users", 2, |_, _| async { Ok(()) }).await
}

fn api(config: Config) -> App {
    App::new(config).migrations(sqlx::migrate!("tests/migrations")).seeds(seed)
}

/// The settings of a project whose files are all in this folder, in this environment.
fn settings(folder: &Path, environment: &str) -> Outcomes<Config> {
    let database = format!("sqlite:{}", folder.join("api.sqlite").display());

    let config =
        Config::from_variables(&[("APP_ENV", environment), ("DATABASE_URL", &database)].into_iter().collect())?;

    Ok(Config { cache_path: folder.join("cache"), ..config })
}

async fn orbel(folder: &Path, environment: &str, line: &[&str]) -> Outcomes<Outcome> {
    Ok(Console::new(api).call(folder, settings(folder, environment)?, line).await)
}

/// What a command answers to a program.
async fn answer(folder: &Path, line: &[&str]) -> Outcomes<Value> {
    Ok(serde_json::from_str(&orbel(folder, "local", &[line, &["--json"]].concat()).await?.output)?)
}

#[tokio::test]
async fn migrates_the_database() -> Outcomes<()> {
    let folder = tempfile::tempdir()?;
    let run = async |line: &[&str]| orbel(folder.path(), "production", line).await.map(|outcome| outcome.output);
    let before = run(&["migrate", "status"]).await?;

    assert_eq!(
        before,
        "MIGRATION               APPLIED AT\n0001_create_users.sql   pending\n0002_create_orders.sql  pending\n"
    );
    assert_eq!(run(&["migrate"]).await?, "Applied: 0001_create_users.sql\nApplied: 0002_create_orders.sql\n");
    assert!(run(&["migrate", "status"]).await?.contains("0002_create_orders.sql  20"));
    assert_eq!(run(&["migrate"]).await?, "Nothing to migrate.\n");
    Ok(())
}

const DONE: &str = "Erased the database.\nApplied: 0001_create_users.sql\nApplied: 0002_create_orders.sql\n";

#[tokio::test]
async fn erases_the_database_and_applies_the_migrations() -> Outcomes<()> {
    let folder = tempfile::tempdir()?;
    orbel(folder.path(), "local", &["migrate"]).await?;

    assert_eq!(orbel(folder.path(), "local", &["db", "reset"]).await?.output, DONE);
    let answered = answer(folder.path(), &["db", "reset"]).await?;
    assert_eq!(answered, json!({ "applied": ["0001_create_users.sql", "0002_create_orders.sql"] }));
    Ok(())
}

#[tokio::test]
async fn keeps_the_database_of_a_server() -> Outcomes<()> {
    let folder = tempfile::tempdir()?;
    orbel(folder.path(), "local", &["migrate"]).await?;

    for (environment, named) in [("", "production"), ("staging", "staging"), ("Local", "Local")] {
        let refused = orbel(folder.path(), environment, &["db", "reset"]).await?;

        assert_eq!(refused.code, 1);
        assert!(refused.errors.contains(&format!("development or testing only, not {named:?}.")), "{refused:?}");
    }

    assert_eq!(orbel(folder.path(), "local", &["migrate"]).await?.output, "Nothing to migrate.\n");
    Ok(())
}

#[tokio::test]
async fn erases_nothing_without_a_migration_to_apply() -> Outcomes<()> {
    let folder = tempfile::tempdir()?;
    orbel(folder.path(), "local", &["migrate"]).await?;
    let refused = Console::new(App::new).call(folder.path(), settings(folder.path(), "local")?, &["db", "reset"]).await;

    assert!(refused.errors.contains("The API has no migrations"), "{refused:?}");
    assert_eq!(orbel(folder.path(), "local", &["migrate"]).await?.output, "Nothing to migrate.\n");
    Ok(())
}

#[tokio::test]
async fn seeds_the_tables() -> Outcomes<()> {
    let folder = tempfile::tempdir()?;
    let nothing = Console::new(App::new).call(folder.path(), settings(folder.path(), "local")?, &["db", "seed"]).await;

    assert_eq!(orbel(folder.path(), "local", &["db", "seed"]).await?.output, "Seeded users: 2 rows\n");
    assert_eq!(answer(folder.path(), &["db", "seed"]).await?, json!({ "seeded": { "users": 2 } }));
    assert!(nothing.output.starts_with("Nothing to seed"), "{nothing:?}");
    Ok(())
}

#[tokio::test]
async fn empties_the_cache() -> Outcomes<()> {
    let folder = tempfile::tempdir()?;
    let cache = App::new(settings(folder.path(), "local")?).cache();
    cache.set("kept", &1, Duration::from_mins(1)).await?;

    assert_eq!(orbel(folder.path(), "production", &["cache", "clear"]).await?.output, "Cache cleared.\n");
    assert_eq!(cache.get::<u8>("kept").await?, None);
    Ok(())
}

#[tokio::test]
async fn deletes_what_has_expired() -> Outcomes<()> {
    let folder = tempfile::tempdir()?;
    let cache = App::new(settings(folder.path(), "local")?).cache();
    cache.set("kept", &1, Duration::from_mins(1)).await?;
    cache.set("expired", &1, Duration::ZERO).await?;

    assert_eq!(orbel(folder.path(), "production", &["cache", "prune"]).await?.output, "Expired entries deleted.\n");
    assert_eq!((cache.get("kept").await?, folder.path().join("cache").read_dir()?.count()), (Some(1), 1));
    assert_eq!(answer(folder.path(), &["cache", "prune"]).await?, json!({ "pruned": true }));
    Ok(())
}
