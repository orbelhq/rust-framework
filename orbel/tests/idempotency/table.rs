//! The table of the keys, which a migration of the project creates.

use orbel::testing::Client;
use orbel::{App, Config, NoContent, Routes, StatusCode, post};
use tempfile::TempDir;

use crate::api::{Bank, Outcome, run, with_key};

async fn pay() -> NoContent {
    NoContent
}

/// An API without migrations, in a folder that it is deleted with.
fn without_table() -> Outcome<(App, TempDir)> {
    let folder = tempfile::tempdir()?;
    let database_url = format!("sqlite:{}", folder.path().join("api.sqlite").display()).parse()?;
    let cache_path = folder.path().join("cache");
    let config = Config { database_url, cache_path, ..Config::default() };

    Ok((App::new(config).routes(|_| Routes::new([post("/payments", pay).idempotent()])), folder))
}

/// The answer names no table: the log does.
#[tokio::test]
async fn is_not_ready_without_the_table() -> Outcome<()> {
    let (app, _folder) = without_table()?;
    let unready = Client::of(app.build()?).get("/ready").await?;

    assert_eq!(unready.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(unready.at("/detail")?, "The storage is not ready.");
    assert_eq!(Bank::open().await?.client.get("/ready").await?.status(), StatusCode::OK);
    Ok(())
}

/// The key of a process that was killed serves again after the lease, and not before.
#[tokio::test]
async fn keeps_a_key_that_was_not_given_back_for_the_lease() -> Outcome<()> {
    let bank = Bank::open().await?;
    let client = with_key(&bank.client, "a")?;
    let storage = &bank.payments.storage;
    bank.pay("a", 5).await?;
    run(storage, "UPDATE idempotency_keys SET owner = 'killed', response = '', expires_at = expires_at - 86390")
        .await?;
    let taken = client.post("/payments", &serde_json::json!({ "cents": 5 })).await?;

    assert_eq!(taken.status(), StatusCode::CONFLICT);
    assert!(matches!(taken.header("retry-after"), Some("8" | "9" | "10")));
    run(storage, "UPDATE idempotency_keys SET expires_at = expires_at - 10").await?;
    assert_eq!(bank.pay("a", 5).await?.status(), StatusCode::CREATED);
    assert_eq!(bank.payments.runs(), 2);
    Ok(())
}

/// Another attempt can give the key back between two statements of this one: a trigger does it each time.
#[tokio::test]
async fn answers_409_when_the_key_goes_away_in_the_meantime() -> Outcome<()> {
    for moment in ["INSERT", "UPDATE"] {
        let bank = Bank::open().await?;
        let trigger = format!(
            "CREATE TRIGGER given_back AFTER {moment} ON idempotency_keys BEGIN DELETE FROM idempotency_keys; END"
        );
        run(&bank.payments.storage, &trigger).await?;
        let refused = bank.pay("a", 100).await?;

        assert_eq!((refused.status(), refused.header("retry-after")), (StatusCode::CONFLICT, Some("1")), "{moment}");
        assert_eq!(bank.payments.total().await?, 0);
    }

    Ok(())
}
