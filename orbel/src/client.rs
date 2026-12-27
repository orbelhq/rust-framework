use std::future::ready;
use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, FromRequestParts, Request};
use http::HeaderMap;
use http::request::Parts;
use ipnet::IpNet;

use crate::openapi::Describe;
use crate::problem::Problem;

/// The address of the client: that of the connection, or the one that the trusted proxies forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientIp(pub IpAddr);

impl<S: Sync> FromRequestParts<S> for ClientIp {
    type Rejection = Problem;

    fn from_request_parts(parts: &mut Parts, _: &S) -> impl Future<Output = Result<Self, Problem>> {
        let client = parts.extensions.get().copied();

        ready(client.ok_or_else(|| Problem::internal("the server gave no address of the client")))
    }
}

impl Describe for ClientIp {}

/// Attaches its [`ClientIp`] to the request, when the server gave the address of the connection.
pub(crate) fn identified(mut request: Request, trusted: &[IpNet]) -> Request {
    let peer = request.extensions().get::<ConnectInfo<SocketAddr>>().map(|ConnectInfo(peer)| peer.ip());

    if let Some(peer) = peer {
        let client = ClientIp(client(peer, request.headers(), trusted));
        request.extensions_mut().insert(client);
    }

    request
}

/// The address of the client: the peer of the connection or, behind trusted proxies, the last address of
/// `X-Forwarded-For` that is not one of them. A client cannot forge it: only what the trusted proxies added is read.
fn client(peer: IpAddr, headers: &HeaderMap, trusted: &[IpNet]) -> IpAddr {
    let mut client = peer.to_canonical();
    let mut hops = hops(headers).into_iter();

    while let Some(hop) = hops.next().filter(|_| is_proxy(client, trusted)) {
        client = hop;
    }

    client
}

fn is_proxy(address: IpAddr, trusted: &[IpNet]) -> bool {
    trusted.iter().any(|proxies| proxies.contains(&address))
}

/// The addresses of `X-Forwarded-For`, the closest first, up to an entry that is no address.
fn hops(headers: &HeaderMap) -> Vec<IpAddr> {
    let lines = headers.get_all("x-forwarded-for").iter().rev();
    let entries = lines.flat_map(|line| line.to_str().unwrap_or_default().rsplit(','));

    entries.map_while(|hop| hop.trim().parse::<IpAddr>().ok()).map(|address| address.to_canonical()).collect()
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::net::IpAddr;

    use http::{HeaderMap, HeaderValue};

    use super::client;

    /// The client of a connection from 10.0.0.1, a trusted proxy, with this `X-Forwarded-For`.
    fn behind_proxy(forwarded: &'static str) -> Result<IpAddr, Box<dyn Error + Send + Sync>> {
        let headers = HeaderMap::from_iter([("x-forwarded-for".parse()?, HeaderValue::from_static(forwarded))]);

        Ok(client("10.0.0.1".parse()?, &headers, &["10.0.0.0/8".parse()?]))
    }

    #[test]
    fn reads_the_last_address_that_is_not_a_proxy() -> Result<(), Box<dyn Error + Send + Sync>> {
        assert_eq!(behind_proxy("198.51.100.9, 203.0.113.7, 10.0.0.2")?, "203.0.113.7".parse::<IpAddr>()?);
        assert_eq!(behind_proxy("203.0.113.7, unknown, 10.0.0.2")?, "10.0.0.2".parse::<IpAddr>()?);
        assert_eq!(behind_proxy("")?, "10.0.0.1".parse::<IpAddr>()?);
        Ok(())
    }

    #[test]
    fn never_reads_the_header_of_a_client() -> Result<(), Box<dyn Error + Send + Sync>> {
        let headers = HeaderMap::from_iter([("x-forwarded-for".parse()?, HeaderValue::from_static("203.0.113.7"))]);

        assert_eq!(client("::ffff:192.0.2.1".parse()?, &headers, &[]), "192.0.2.1".parse::<IpAddr>()?);
        Ok(())
    }
}
