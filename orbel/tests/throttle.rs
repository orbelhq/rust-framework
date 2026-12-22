//! A limit that several servers share.

use std::collections::HashMap;
use std::error::Error;
use std::io;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use orbel::testing::Client;
use orbel::{App, Config, NoContent, RateCounter, Router, StatusCode, Throttle};
use tokio::sync::Mutex;

/// A window that no test sees the end of.
const WINDOW: Duration = Duration::from_hours(1_000_000);

type Outcome<T> = Result<T, Box<dyn Error>>;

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

/// A server of the API, whose whole and one route each have a limit.
fn server(whole: Throttle, route: Throttle) -> Outcome<Client> {
    let login = Router::new().get("/login", async || NoContent).layer(route);
    let routes = Router::new().get("/", async || NoContent).merge(login);

    Ok(Client::new(App::new(Config::default()).routes(routes).layer(whole).build()?))
}

async fn remaining(client: &Client, path: &str) -> Outcome<Option<String>> {
    Ok(client.get(path).await?.header("ratelimit-remaining").map(str::to_owned))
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

    assert_eq!(remaining(&first, "/login").await?.as_deref(), Some("1"));
    assert_eq!(remaining(&second, "/login").await?.as_deref(), Some("0"));
    assert_eq!(first.get("/login").await?.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(remaining(&second, "/").await?.as_deref(), Some("5"));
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

#[tokio::test]
async fn refuses_the_requests_that_it_cannot_count() -> Outcome<()> {
    let client = server(Throttle::new(9, WINDOW).shared("whole", Arc::new(Down)), Throttle::new(9, WINDOW))?;

    let refused = client.get("/").await?;

    assert_eq!(refused.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!String::from_utf8_lossy(refused.body()).contains("the store is down"));
    Ok(())
}

#[tokio::test]
async fn counts_a_request_once_for_the_clones_of_a_shared_limit() -> Outcome<()> {
    let limit = Throttle::new(9, WINDOW).shared("whole", Arc::new(Store::default()));
    let client = server(limit.clone(), limit)?;

    assert_eq!(remaining(&client, "/login").await?.as_deref(), Some("8"));
    assert_eq!(remaining(&client, "/login").await?.as_deref(), Some("7"));
    Ok(())
}
