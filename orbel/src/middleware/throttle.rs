use std::error::Error;
use std::net::{IpAddr, Ipv4Addr};
use std::num::NonZeroU32;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::{Request, State};
use axum::middleware::{FromFn, Next, from_fn_with_state};
use axum::response::Response;
use http::header::{HeaderName, HeaderValue, RETRY_AFTER};
use http::{HeaderMap, StatusCode};
use tokio::time::timeout;
use tower::Layer;

use super::counter::{Memory, RateCounter, network};
use crate::client::ClientIp;
use crate::problem::Problem;
use crate::reply::Result;

/// The host bits of the address that counts for a client: a /64 in IPv6, the smallest network that a provider hands
/// out, and the address itself in IPv4.
const CLIENT_HOST_BITS: (u32, u32) = (64, 0);
/// How long a request waits for a shared counter.
const PATIENCE: Duration = Duration::from_secs(5);
/// The headers of a limit, and of what is left of it (draft-ietf-httpapi-ratelimit-headers).
const POLICY: HeaderName = HeaderName::from_static("ratelimit-policy");
const LEFT: HeaderName = HeaderName::from_static("ratelimit");

/// Limits each client, by its IP address, to a number of requests per window: beyond it, `429` with `Retry-After`.
///
/// Every answer carries the limit in `RateLimit-Policy`, `"60-per-60s";q=60;w=60`, and what is left of it in
/// `RateLimit`, `"60-per-60s";a=59;w=42`: 59 requests in the 42 seconds until the next window. The requests are
/// counted in the memory of the process, so each instance of the API has its own count, unless they share one: see
/// [`Throttle::shared`]. Behind a load balancer, set `TRUSTED_PROXIES`, or every client shares the address of the
/// balancer. An IPv6 client is counted by its /64. That memory has an end: past 100,000 clients in a window, the new
/// ones are counted by network. A flood from many networks is stopped in front of the API, not here.
///
/// ```
/// use std::time::Duration;
///
/// let throttle = orbel::Throttle::new(60, Duration::from_mins(1));
/// ```
///
/// Its clones share the same count, for one limit on two routes. The limit of a sign-in, inside that of the API, is
/// listed beside it. A window starts at a fixed time, not at the first request of the client, so
/// that the requests of two windows may follow each other.
#[derive(Debug, Clone)]
pub struct Throttle {
    requests: u32,
    /// The length of a window in seconds, 1 or more.
    seconds: u64,
    limit: Arc<Limit>,
}

impl Throttle {
    /// A limit of `requests` in each `window`, counted in whole seconds, one at least.
    #[must_use]
    pub fn new(requests: u32, window: Duration) -> Self {
        Self { requests, seconds: window.as_secs().max(1), limit: Arc::new(Limit::default()) }
    }

    /// Counts in a counter that several servers share, under a name that no other limit has there, such as `login`.
    ///
    /// When the counter fails, gives no answer in 5 seconds, or gives 0, the request gets a `503`: a limit that stops
    /// an attack is never lifted in silence. `GET /ready` sees it once [`Throttle::check`] is one of the checks.
    #[must_use]
    pub fn shared(self, name: &str, counter: Arc<dyn RateCounter>) -> Self {
        Self { limit: Arc::new(Limit { name: name.to_owned(), counter }), ..self }
    }

    /// Tells whether the counter still counts, by a request of no client, `0.0.0.0`: give it to
    /// [`App::checks`](crate::App::checks), so that `GET /ready` answers `503` while a shared counter is down.
    ///
    /// ```
    /// use orbel::{App, Throttle};
    ///
    /// fn guarded(app: App, login: &Throttle) -> App {
    ///     let login = login.clone();
    ///
    ///     app.checks(move || login.clone().check())
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// When the counter fails, gives no answer in 5 seconds, or gives 0.
    pub async fn check(self) -> std::result::Result<(), Box<dyn Error + Send + Sync>> {
        self.counted(Ipv4Addr::UNSPECIFIED.into(), unix_time()).await.map(drop)
    }

    async fn count(self, ClientIp(client): ClientIp, request: Request, next: Next) -> Result<Response> {
        let usage = self.hit(client).await?;

        if usage.count > usage.limit {
            return Err(usage.refusal()?);
        }

        let mut response = next.run(request).await;
        usage.show(response.headers_mut())?;
        Ok(response)
    }

    /// Counts a request of the client.
    async fn hit(&self, client: IpAddr) -> Result<Usage> {
        let now = unix_time();
        let count = self.counted(client, now).await.map_err(uncounted)?;

        Ok(Usage { limit: self.requests, seconds: self.seconds, count, reset: self.reset(now) })
    }

    /// The requests of the client in the window of `now`, with this one.
    async fn counted(&self, client: IpAddr, now: u64) -> std::result::Result<u32, Box<dyn Error + Send + Sync>> {
        let Limit { name, counter } = &*self.limit;
        let hit = counter.hit(name, network(client, CLIENT_HOST_BITS), now + self.reset(now));
        // The request itself counts: a counter at 0 has lost it, and would never reach the limit.
        let count = NonZeroU32::new(timeout(PATIENCE, hit).await??).ok_or("the counter gives 0")?;

        Ok(count.get())
    }

    /// The seconds until the next window at `now`, in seconds since the Unix epoch.
    const fn reset(&self, now: u64) -> u64 {
        self.seconds - now % self.seconds
    }
}

/// The answer to a request that the counter cannot count.
fn uncounted(cause: impl Into<Box<dyn Error + Send + Sync>>) -> Problem {
    Problem::new(StatusCode::SERVICE_UNAVAILABLE, "The API cannot count its requests. Try again in a moment.")
        .with_cause(cause)
}

/// What the clones of a [`Throttle`] share: they are one limit.
#[derive(Debug)]
struct Limit {
    /// The name of the limit in a shared counter.
    name: String,
    counter: Arc<dyn RateCounter>,
}

impl Default for Limit {
    fn default() -> Self {
        Self { name: String::new(), counter: Arc::new(Memory::default()) }
    }
}

/// The function that [`Throttle`] runs around a service, as [`from_fn_with_state`] takes it.
type Count = fn(State<Throttle>, ClientIp, Request, Next) -> Pin<Box<dyn Future<Output = Result<Response>> + Send>>;

impl<S> Layer<S> for Throttle {
    type Service = FromFn<Count, Self, S, (State<Self>, ClientIp, Request)>;

    fn layer(&self, inner: S) -> Self::Service {
        let count: Count = |State(throttle), client, request, next| Box::pin(throttle.count(client, request, next));

        from_fn_with_state(self.clone(), count).layer(inner)
    }
}

/// The requests of a client in the current window, and the seconds until the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Usage {
    limit: u32,
    seconds: u64,
    count: u32,
    reset: u64,
}

impl Usage {
    /// Adds the limit to those of an answer, unless one inside it has the same numbers.
    fn show(self, headers: &mut HeaderMap) -> Result<()> {
        let [policy, left] = self.headers()?;

        if !headers.get_all(POLICY).iter().any(|listed| listed == policy) {
            headers.append(POLICY, policy);
            headers.append(LEFT, left);
        }

        Ok(())
    }

    /// The limit, then what is left of it.
    fn headers(self) -> Result<[HeaderValue; 2]> {
        let Self { limit, seconds, count, reset } = self;
        let name = format!("\"{limit}-per-{seconds}s\"");
        let left = limit.saturating_sub(count);
        let [policy, left] = [format!("{name};q={limit};w={seconds}"), format!("{name};a={left};w={reset}")];

        Ok([header(policy)?, header(left)?])
    }

    fn refusal(self) -> Result<Problem> {
        let detail = format!("Retry in {} seconds.", self.reset);
        let [policy, left] = self.headers()?;
        let problem = Problem::new(StatusCode::TOO_MANY_REQUESTS, detail);

        Ok(problem
            .with_header(RETRY_AFTER, HeaderValue::from(self.reset))
            .with_header(POLICY, policy)
            .with_header(LEFT, left))
    }
}

fn header(text: String) -> Result<HeaderValue> {
    HeaderValue::try_from(text).map_err(Problem::internal)
}

fn unix_time() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::time::Duration;

    use super::Throttle;

    #[test]
    fn tells_the_seconds_until_the_next_window() {
        let throttle = Throttle::new(2, Duration::from_mins(1));

        assert_eq!([130, 179, 180].map(|now| throttle.reset(now)), [50, 1, 60]);
    }

    #[tokio::test]
    async fn counts_an_ipv6_client_by_its_network() -> Result<(), Box<dyn Error + Send + Sync>> {
        let throttle = Throttle::new(2, Duration::from_hours(1_000_000));

        assert_eq!(throttle.hit("2001:db8:1:2::1".parse()?).await?.count, 1);
        assert_eq!(throttle.hit("2001:db8:1:2:ffff::9".parse()?).await?.count, 2);
        assert_eq!(throttle.hit("2001:db8:1:3::1".parse()?).await?.count, 1);
        Ok(())
    }

    #[test]
    fn counts_in_windows_of_one_second_at_least() {
        assert_eq!(Throttle::new(2, Duration::ZERO).reset(7), 1);
    }
}
