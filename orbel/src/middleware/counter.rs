use std::collections::HashMap;
use std::fmt::Debug;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;

/// The most clients counted apart in a window, and the most networks. Beyond it, the new clients are counted by
/// network, then all together, so that a flood of addresses cannot grow the memory of the process without end.
const MAX_COUNTS: usize = 100_000;
/// The host bits of the network that counts for a new client beyond the most: a /48 in IPv6, a /16 in IPv4.
const NETWORK_HOST_BITS: (u32, u32) = (80, 16);

/// Counts the requests of the clients of a [`Throttle`](crate::Throttle).
///
/// Several servers count together with one on a store that they share: give it to
/// [`Throttle::shared`](crate::Throttle::shared). In `PostgreSQL`, with the crate `async-trait`:
///
/// ```
/// use std::io;
/// use std::net::IpAddr;
///
/// use async_trait::async_trait;
/// use orbel::RateCounter;
///
/// /// `CREATE TABLE hits (name TEXT, client TEXT, until BIGINT, count BIGINT, PRIMARY KEY (name, client, until))`,
/// /// where a task runs `DELETE FROM hits WHERE until < extract(epoch FROM now())` every minute.
/// #[derive(Debug)]
/// struct Hits(sqlx::PgPool);
///
/// #[async_trait]
/// impl RateCounter for Hits {
///     async fn hit(&self, limit: &str, client: IpAddr, until: u64) -> io::Result<u32> {
///         let add = "INSERT INTO hits (name, client, until, count) VALUES ($1, $2, $3, 1)
///             ON CONFLICT (name, client, until) DO UPDATE SET count = hits.count + 1 RETURNING count";
///         let query = sqlx::query_scalar::<_, i64>(add).bind(limit).bind(client.to_string());
///         let until = i64::try_from(until).map_err(io::Error::other)?;
///         let count = query.bind(until).fetch_one(&self.0).await.map_err(io::Error::other)?;
///
///         u32::try_from(count).map_err(io::Error::other)
///     }
/// }
/// ```
#[async_trait]
pub trait RateCounter: Debug + Send + Sync {
    /// Adds a request of the client to its count for this limit, and gives the count, this request included.
    ///
    /// A count ends at `until`, in seconds since the Unix epoch: another `until` is another count, and the old one can
    /// be deleted. Two requests at once must both count, so add in one step of the store. A flood brings as many
    /// clients as it has addresses, so bound what the store keeps. The client is an IPv4 address or the /64 of an IPv6
    /// one, a personal datum: keep the store private.
    ///
    /// # Errors
    ///
    /// When the store does not answer: the request gets a `503`, as after 5 seconds without an answer or for a count of
    /// 0.
    async fn hit(&self, limit: &str, client: IpAddr, until: u64) -> io::Result<u32>;
}

/// The counts of one limit in the memory of the process.
#[derive(Debug, Default)]
pub(super) struct Memory(Mutex<Counts>);

#[async_trait]
impl RateCounter for Memory {
    async fn hit(&self, _: &str, client: IpAddr, until: u64) -> io::Result<u32> {
        // A panic cannot leave the counts half written: a poisoned lock is still right.
        Ok(self.0.lock().unwrap_or_else(PoisonError::into_inner).hit(client, until))
    }
}

/// The counts of the current window only: a new window frees those of the old one.
#[derive(Debug, Default)]
struct Counts {
    /// The end of the window.
    until: u64,
    clients: HashMap<IpAddr, u32>,
    /// The counts of the networks of the clients beyond [`MAX_COUNTS`].
    networks: HashMap<IpAddr, u32>,
    /// The count that the clients of the networks beyond [`MAX_COUNTS`] share.
    overflow: u32,
}

impl Counts {
    fn hit(&mut self, client: IpAddr, until: u64) -> u32 {
        if until != self.until {
            *self = Self { until, ..Self::default() };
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
pub(super) fn network(address: IpAddr, (ipv6, ipv4): (u32, u32)) -> IpAddr {
    match address {
        IpAddr::V4(address) => Ipv4Addr::from_bits(address.to_bits() >> ipv4 << ipv4).into(),
        IpAddr::V6(address) => Ipv6Addr::from_bits(address.to_bits() >> ipv6 << ipv6).into(),
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::{Counts, MAX_COUNTS};

    #[test]
    fn counts_each_client_in_its_window() -> Result<(), Box<dyn Error + Send + Sync>> {
        let mut counts = Counts::default();
        let (ada, alan) = ("192.0.2.1".parse()?, "192.0.2.2".parse()?);

        assert_eq!((counts.hit(ada, 2), counts.hit(ada, 2)), (1, 2));
        assert_eq!(counts.hit(alan, 2), 1);
        assert_eq!(counts.hit(ada, 3), 1);
        Ok(())
    }

    /// Counts that already hold one request of the most clients, 0.0.0.0 and the next addresses.
    fn full_of_clients() -> Counts {
        let mut counts = Counts::default();
        (0..u32::MAX).take(MAX_COUNTS).for_each(|bits| {
            counts.hit(Ipv4Addr::from_bits(bits).into(), 0);
        });

        counts
    }

    #[test]
    fn counts_the_clients_beyond_the_most_by_network() -> Result<(), Box<dyn Error + Send + Sync>> {
        let mut counts = full_of_clients();

        assert_eq!(counts.hit("203.0.113.1".parse()?, 0), 1);
        assert_eq!(counts.hit("203.0.200.1".parse()?, 0), 2);
        assert_eq!(counts.hit("203.1.113.1".parse()?, 0), 1);
        assert_eq!(counts.hit("2001:db8:1:2::".parse()?, 0), 1);
        assert_eq!(counts.hit("2001:db8:1:3::".parse()?, 0), 2);
        assert_eq!(counts.hit("0.0.0.0".parse()?, 0), 2);
        Ok(())
    }

    #[test]
    fn shares_one_count_between_the_networks_beyond_the_most() -> Result<(), Box<dyn Error + Send + Sync>> {
        let mut counts = full_of_clients();
        (1..u128::MAX).take(MAX_COUNTS).for_each(|bits| {
            counts.hit(Ipv6Addr::from_bits(bits << 80).into(), 0);
        });

        assert_eq!(counts.hit("2001:db8:1::".parse()?, 0), 1);
        assert_eq!(counts.hit("2001:db8:2::".parse()?, 0), 2);
        assert_eq!(counts.hit(Ipv6Addr::from_bits(1 << 80).into(), 0), 2);
        Ok(())
    }
}
