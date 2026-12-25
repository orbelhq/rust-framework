//! What the API needs besides its database.

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures_util::future::join_all;
use orbel::testing::Client;
use orbel::{App, Config, StatusCode};
use serde_json::json;
use tokio::time::{Instant, sleep, timeout};

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

async fn ping_cache() -> Result<(), std::io::Error> {
    Ok(())
}

async fn ping_queue() -> Result<(), &'static str> {
    Err("the queue of ada is down")
}

/// An API that asks whether its cache answers.
fn app() -> Outcome<App> {
    let config = Config { database_url: "sqlite::memory:".parse()?, ..Config::default() };

    Ok(App::new(config).checks(ping_cache))
}

#[tokio::test]
async fn is_ready_while_what_it_checks_answers() -> Outcome<()> {
    let ready = Client::of(app()?.build()?).get("/ready").await?;

    assert_eq!((ready.status(), ready.at("/data")?), (StatusCode::OK, json!({ "status": "ok" })));
    Ok(())
}

#[tokio::test]
async fn is_alive_but_not_ready_while_a_check_fails() -> Outcome<()> {
    let client = Client::of(app()?.checks(ping_queue).build()?);

    let down = client.get("/ready").await?;
    assert_eq!(
        (down.status(), down.at("/detail")?),
        (StatusCode::SERVICE_UNAVAILABLE, json!("What the API needs does not answer."))
    );
    assert_eq!(client.get("/health").await?.status(), StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn does_not_start_while_a_check_fails() -> Outcome<()> {
    let refused = app()?.checks(ping_queue).run().await;

    assert_eq!(refused.err().map(|error| error.to_string()), Some(String::from("the queue of ada is down")));
    Ok(())
}

/// An API that counts how many times it is checked, each time for this long.
fn counted(lasts: Duration) -> Outcome<(Client, Arc<AtomicUsize>)> {
    let runs = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&runs);
    let app = app()?.checks(move || {
        counter.fetch_add(1, Ordering::Relaxed);
        async move {
            sleep(lasts).await;
            ping_cache().await
        }
    });

    Ok((Client::of(app.build()?), runs))
}

#[tokio::test]
async fn checks_once_for_the_calls_that_wait_together() -> Outcome<()> {
    let (client, runs) = counted(Duration::from_millis(300))?;
    let answers = join_all((0..50).map(|_| client.get("/ready"))).await;

    for ready in answers {
        assert_eq!(ready?.status(), StatusCode::OK);
    }

    // The calls that came once the first check had begun share the second one.
    assert!((1..=2).contains(&runs.load(Ordering::Relaxed)));
    Ok(())
}

#[tokio::test]
async fn checks_again_for_each_later_call() -> Outcome<()> {
    let (client, runs) = counted(Duration::ZERO)?;
    client.get("/ready").await?;
    client.get("/ready").await?;

    assert_eq!(runs.load(Ordering::Relaxed), 2);
    Ok(())
}

#[tokio::test]
async fn is_not_ready_while_a_check_does_not_end() -> Outcome<()> {
    let (client, runs) = counted(Duration::from_hours(1))?;
    let start = Instant::now();

    let late = client.get("/ready").await?;
    assert_eq!(late.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(late.at("/detail")?, "What the API needs does not answer in time.");
    assert!((5..8).contains(&start.elapsed().as_secs()));
    assert_eq!(runs.load(Ordering::Relaxed), 1);
    Ok(())
}

/// The probe in front leaves each time, and its check is lost: the last call does not wait for all of them.
#[tokio::test]
async fn does_not_wait_for_the_calls_that_left() -> Outcome<()> {
    let (client, _) = counted(Duration::from_hours(1))?;
    let start = Instant::now();
    let leaving = join_all((1..=3).map(|turn| timeout(Duration::from_secs(4 * turn), client.get("/ready"))));
    let last = async {
        sleep(Duration::from_secs(1)).await;
        client.get("/ready").await
    };
    let (_, last) = tokio::join!(leaving, last);

    assert_eq!(last?.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(start.elapsed().as_secs() < 13);
    Ok(())
}

#[tokio::test]
async fn is_ready_for_a_call_that_waits_behind_a_slow_check() -> Outcome<()> {
    let (client, _) = counted(Duration::from_secs(3))?;
    let second = async {
        sleep(Duration::from_millis(500)).await;
        client.get("/ready").await
    };
    let (first, second) = tokio::join!(client.get("/ready"), second);

    assert_eq!((first?.status(), second?.status()), (StatusCode::OK, StatusCode::OK));
    Ok(())
}
