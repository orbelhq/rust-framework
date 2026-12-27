//! A limit that several servers share.

use std::collections::HashMap;
use std::error::Error;
use std::future::pending;
use std::io;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use orbel::testing::Client;
use orbel::{App, Config, NoContent, RateCounter, Routes, StatusCode, Throttle, get};
use tokio::sync::Mutex;
use tokio::time::Instant;

/// A window that no test sees the end of.
const WINDOW: Duration = Duration::from_hours(1_000_000);

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// A store that servers share, such as Redis.
#[derive(Debug, Default)]
struct Store(Mutex<HashMap<(String, IpAddr, u64), u32>>);

#[async_trait]
impl RateCounter for Store {
    async fn hit(&self, limit: &str, client: IpAddr, until: u64) -> io::Result<u32> {
        let key = (limit.to_owned(), client, until);

        Ok(*self.0.lock().await.entry(key).and_modify(|count| *count += 1).or_insert(1))
    }
}

/// A store that does not answer.
#[derive(Debug)]
struct Down;

#[async_trait]
impl RateCounter for Down {
    async fn hit(&self, _: &str, _: IpAddr, _: u64) -> io::Result<u32> {
        Err(io::Error::other("the store is down"))
    }
}

/// A store that keeps its clients waiting.
#[derive(Debug)]
struct Stuck;

#[async_trait]
impl RateCounter for Stuck {
    async fn hit(&self, _: &str, _: IpAddr, _: u64) -> io::Result<u32> {
        pending().await
    }
}

/// A store that forgets what it counts.
#[derive(Debug)]
struct Forgetful;

#[async_trait]
impl RateCounter for Forgetful {
    async fn hit(&self, _: &str, _: IpAddr, _: u64) -> io::Result<u32> {
        Ok(0)
    }
}

/// A server of the API, whose whole and one route each have a limit.
fn server(whole: Throttle, route: Throttle) -> Outcome<Client> {
    let login = Routes::new([get("/login", async || NoContent).layer(route)]);
    let routes = Routes::new([get("/", async || NoContent)]).group("", login);

    Ok(Client::of(App::new(Config::default()).routes(|_| routes).layer(whole).build()?))
}

/// What is left of the first limit of an answer, the innermost.
async fn remaining(client: &Client, path: &str) -> Outcome<Option<String>> {
    let answer = client.get(path).await?;

    Ok(answer.header("ratelimit").and_then(|limit| limit.split(';').nth(1)).map(str::to_owned))
}

/// A server whose limits are both counted in the store.
fn sharing(store: &Arc<Store>) -> Outcome<Client> {
    let limit = |name, requests| Throttle::new(requests, WINDOW).shared(name, Arc::<Store>::clone(store));

    server(limit("whole", 9), limit("login", 2))
}

#[tokio::test]
async fn servers_that_share_a_counter_share_the_limit() -> Outcome<()> {
    let store = Arc::default();
    let (first, second) = (sharing(&store)?, sharing(&store)?);

    assert_eq!(remaining(&first, "/login").await?.as_deref(), Some("a=1"));
    assert_eq!(remaining(&second, "/login").await?.as_deref(), Some("a=0"));
    assert_eq!(first.get("/login").await?.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(remaining(&second, "/").await?.as_deref(), Some("a=5"));
    Ok(())
}

#[tokio::test]
async fn a_count_ends_with_its_window() -> Outcome<()> {
    let store: Arc<Store> = Arc::default();
    let hourly = Throttle::new(9, Duration::from_hours(1)).shared("hourly", Arc::<Store>::clone(&store));
    let start = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    server(hourly.clone(), hourly)?.get("/").await?;
    let ends: Vec<u64> = store.0.lock().await.keys().map(|(_, _, until)| *until).collect();

    assert_eq!(ends.iter().map(|until| until % 3600).collect::<Vec<_>>(), [0]);
    assert!(ends.iter().all(|until| (start + 1..=start + 3601).contains(until)));
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn refuses_the_requests_that_it_cannot_count() -> Outcome<()> {
    let counters: [Arc<dyn RateCounter>; 3] = [Arc::new(Down), Arc::new(Stuck), Arc::new(Forgetful)];

    for counter in counters {
        let limit = Throttle::new(9, WINDOW).shared("whole", counter);
        let start = Instant::now();
        let refused = server(limit, Throttle::new(9, WINDOW))?.get("/").await?;

        assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(refused.at("/detail")?, "The API cannot count its requests. Try again in a moment.");
        assert!(!String::from_utf8_lossy(refused.body()).contains("the store is down"));
        assert!(start.elapsed() < Duration::from_secs(6));
    }

    Ok(())
}

/// The API is not ready while the counter of one of its routes is down.
#[tokio::test]
async fn is_ready_while_its_counter_counts() -> Outcome<()> {
    let store: Arc<Store> = Arc::default();
    let counters: [(Arc<dyn RateCounter>, StatusCode); 2] =
        [(store, StatusCode::OK), (Arc::new(Down), StatusCode::SERVICE_UNAVAILABLE)];

    for (counter, status) in counters {
        let limit = Throttle::new(9, WINDOW).shared("login", counter);
        let app = App::new(Config { database_url: "sqlite::memory:".parse()?, ..Config::default() });
        let client = Client::of(app.checks(move || limit.clone().check()).build()?);

        assert_eq!(client.get("/ready").await?.status(), status);
    }

    Ok(())
}
