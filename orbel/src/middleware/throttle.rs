use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::{Request, State};
use axum::middleware::{FromFn, Next, from_fn_with_state};
use axum::response::Response;
use http::header::{HeaderName, HeaderValue, RETRY_AFTER};
use http::{HeaderMap, StatusCode};
use tower::Layer;

use crate::client::ClientIp;
use crate::problem::Problem;
use crate::reply::Result;

/// The most clients counted apart in a window, and the most networks. Beyond it, the new clients are counted by
/// network, then all together, so that a flood of addresses cannot grow the memory of the process without end.
const MAX_COUNTS: usize = 100_000;
/// The host bits of the address that counts for a client: a /64 in IPv6, the smallest network that a provider hands
/// out, and the address itself in IPv4.
const CLIENT_HOST_BITS: (u32, u32) = (64, 0);
/// The host bits of the network that counts for a new client beyond the most: a /48 in IPv6, a /16 in IPv4.
const NETWORK_HOST_BITS: (u32, u32) = (80, 16);
/// The header of the requests that the client has left.
const REMAINING: HeaderName = HeaderName::from_static("ratelimit-remaining");

/// Limits each client, by its IP address, to a number of requests per window: beyond it, `429` with `Retry-After`.
///
/// Every answer carries `RateLimit-Limit`, `RateLimit-Remaining` and `RateLimit-Reset`. The requests are counted in
/// the memory of the process, so each instance of the API has its own count. Behind a load balancer, set
/// `TRUSTED_PROXIES`, or every client shares the address of the balancer. An IPv6 client is counted by its /64.
/// The memory has an end: past 100,000 clients in a window, the new ones are counted by network. A flood from many
/// networks is stopped in front of the API, not here.
///
/// ```
/// use std::time::Duration;
///
/// let throttle = orbel::Throttle::new(60, Duration::from_mins(1));
/// ```
///
/// Its clones share the same count, which a request adds to once, however many of them it goes through. A request that
/// goes through several limits shows the one that has the fewest requests left. A window starts at a fixed time, not at
/// the first request of the client, so that the requests of two windows may follow each other.
#[derive(Debug, Clone)]
pub struct Throttle {
    requests: u32,
    /// The length of a window in seconds, 1 or more.
    seconds: u64,
    counter: Arc<Mutex<Counter>>,
}

impl Throttle {
    /// A limit of `requests` in each `window`, counted in whole seconds, one at least.
    #[must_use]
    pub fn new(requests: u32, window: Duration) -> Self {
        Self { requests, seconds: window.as_secs().max(1), counter: Arc::default() }
    }

    async fn count(self, ClientIp(client): ClientIp, mut request: Request, next: Next) -> Result<Response> {
        if !request.extensions_mut().get_or_insert_default::<Counted>().add(&self.counter) {
            return Ok(next.run(request).await);
        }

        let usage = self.hit(client, unix_time());

        if usage.count > usage.limit {
            return Err(usage.refusal());
        }

        let mut response = next.run(request).await;
        usage.show(response.headers_mut());
        Ok(response)
    }

    /// Counts a request of the client at `now`, in seconds since the Unix epoch.
    fn hit(&self, client: IpAddr, now: u64) -> Usage {
        // A panic cannot leave the counts half written: a poisoned lock is still right.
        let mut counter = self.counter.lock().unwrap_or_else(PoisonError::into_inner);
        let count = counter.hit(network(client, CLIENT_HOST_BITS), now / self.seconds);
        drop(counter);

        Usage { limit: self.requests, count, reset: self.seconds - now % self.seconds }
    }
}

/// The limits that counted a request. The request of a tool carries those of its message, which counts for both.
#[derive(Debug, Clone, Default)]
pub(crate) struct Counted(Vec<Arc<Mutex<Counter>>>);

impl Counted {
    /// Tells whether the counter has not counted the request yet, and remembers it.
    fn add(&mut self, counter: &Arc<Mutex<Counter>>) -> bool {
        let first = !self.0.iter().any(|known| Arc::ptr_eq(known, counter));

        if first {
            self.0.push(Arc::clone(counter));
        }

        first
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
    count: u32,
    reset: u64,
}

impl Usage {
    const fn remaining(self) -> u32 {
        self.limit.saturating_sub(self.count)
    }

    /// Shows the limit in the headers of an answer, unless they show one inside it that is as close or closer.
    fn show(self, headers: &mut HeaderMap) {
        let shown = headers.get(REMAINING).and_then(|shown| shown.to_str().ok()?.parse::<u32>().ok());

        if shown.is_none_or(|shown| self.remaining() < shown) {
            headers.extend(self.headers());
        }
    }

    fn headers(self) -> HeaderMap {
        HeaderMap::from_iter([
            (HeaderName::from_static("ratelimit-limit"), HeaderValue::from(self.limit)),
            (REMAINING, HeaderValue::from(self.remaining())),
            (HeaderName::from_static("ratelimit-reset"), HeaderValue::from(self.reset)),
        ])
    }

    fn refusal(self) -> Problem {
        let detail = format!("Retry in {} seconds.", self.reset);
        let problem =
            Problem::new(StatusCode::TOO_MANY_REQUESTS, detail).with_header(RETRY_AFTER, HeaderValue::from(self.reset));

        self.headers().iter().fold(problem, |problem, (name, value)| problem.with_header(name.clone(), value.clone()))
    }
}

/// The counts of the current window only: a new window frees those of the old one.
#[derive(Debug, Default)]
struct Counter {
    window: u64,
    clients: HashMap<IpAddr, u32>,
    /// The counts of the networks of the clients beyond [`MAX_COUNTS`].
    networks: HashMap<IpAddr, u32>,
    /// The count that the clients of the networks beyond [`MAX_COUNTS`] share.
    overflow: u32,
}

impl Counter {
    fn hit(&mut self, client: IpAddr, window: u64) -> u32 {
        if window != self.window {
            *self = Self { window, ..Self::default() };
        }

        let count = self.count(client);
        *count = count.saturating_add(1);
        *count
    }

    /// The count of the client: its own, that of its network for a new client beyond the most, or the shared one.
    fn count(&mut self, client: IpAddr) -> &mut u32 {
        if has_room(&self.clients, client) {
            return self.clients.entry(client).or_default();
        }

        let network = network(client, NETWORK_HOST_BITS);

        if has_room(&self.networks, network) {
            return self.networks.entry(network).or_default();
        }

        &mut self.overflow
    }
}

/// Tells whether the counts hold the address, or can take it.
fn has_room(counts: &HashMap<IpAddr, u32>, address: IpAddr) -> bool {
    counts.len() < MAX_COUNTS || counts.contains_key(&address)
}

/// The address without its host bits, of which there are `ipv6` or `ipv4`.
fn network(address: IpAddr, (ipv6, ipv4): (u32, u32)) -> IpAddr {
    match address {
        IpAddr::V4(address) => Ipv4Addr::from_bits(address.to_bits() >> ipv4 << ipv4).into(),
        IpAddr::V6(address) => Ipv6Addr::from_bits(address.to_bits() >> ipv6 << ipv6).into(),
    }
}

fn unix_time() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::time::Duration;

    use super::{Counter, MAX_COUNTS, Throttle, Usage};

    #[test]
    fn counts_each_client_in_its_window() -> Result<(), Box<dyn Error>> {
        let throttle = Throttle::new(2, Duration::from_mins(1));
        let (ada, alan) = ("192.0.2.1".parse()?, "192.0.2.2".parse()?);

        assert_eq!(throttle.hit(ada, 130), Usage { limit: 2, count: 1, reset: 50 });
        assert_eq!(throttle.hit(ada, 179), Usage { limit: 2, count: 2, reset: 1 });
        assert_eq!(throttle.hit(alan, 179).count, 1);
        assert_eq!(throttle.hit(ada, 180), Usage { limit: 2, count: 1, reset: 60 });
        Ok(())
    }

    #[test]
    fn counts_an_ipv6_client_by_its_network() -> Result<(), Box<dyn Error>> {
        let throttle = Throttle::new(2, Duration::ZERO);

        assert_eq!(throttle.hit("2001:db8:1:2::1".parse()?, 7).count, 1);
        assert_eq!(throttle.hit("2001:db8:1:2:ffff::9".parse()?, 7).count, 2);
        assert_eq!(throttle.hit("2001:db8:1:3::1".parse()?, 7).count, 1);
        Ok(())
    }

    /// A counter that already counts one request of the most clients, 0.0.0.0 and the next addresses.
    fn full_of_clients() -> Counter {
        let mut counter = Counter::default();
        (0..u32::MAX).take(MAX_COUNTS).for_each(|bits| {
            counter.hit(Ipv4Addr::from_bits(bits).into(), 0);
        });

        counter
    }

    #[test]
    fn counts_the_clients_beyond_the_most_by_network() -> Result<(), Box<dyn Error>> {
        let mut counter = full_of_clients();

        assert_eq!(counter.hit("203.0.113.1".parse()?, 0), 1);
        assert_eq!(counter.hit("203.0.200.1".parse()?, 0), 2);
        assert_eq!(counter.hit("203.1.113.1".parse()?, 0), 1);
        assert_eq!(counter.hit("2001:db8:1:2::".parse()?, 0), 1);
        assert_eq!(counter.hit("2001:db8:1:3::".parse()?, 0), 2);
        assert_eq!(counter.hit("0.0.0.0".parse()?, 0), 2);
        Ok(())
    }

    #[test]
    fn shares_one_count_between_the_networks_beyond_the_most() -> Result<(), Box<dyn Error>> {
        let mut counter = full_of_clients();
        (1..u128::MAX).take(MAX_COUNTS).for_each(|bits| {
            counter.hit(Ipv6Addr::from_bits(bits << 80).into(), 0);
        });

        assert_eq!(counter.hit("2001:db8:1::".parse()?, 0), 1);
        assert_eq!(counter.hit("2001:db8:2::".parse()?, 0), 2);
        assert_eq!(counter.hit(Ipv6Addr::from_bits(1 << 80).into(), 0), 2);
        Ok(())
    }
}
