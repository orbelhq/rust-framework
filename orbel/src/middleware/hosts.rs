use std::net::IpAddr;
use std::str::FromStr;
use std::sync::Arc;

use axum::Extension;
use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use http::StatusCode;
use http::header::HOST;
use http::uri::Authority;

use crate::config::Config;
use crate::problem::Problem;
use crate::reply::Result;

/// A name or an address that the clients call the API by, without a scheme nor a port.
///
/// ```
/// use orbel::Host;
///
/// assert_eq!("API.example.com".parse::<Host>(), "api.example.com".parse());
/// assert!("https://api.example.com".parse::<Host>().is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host(String);

/// A text that is not the host of an API, such as a URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a host is a name or an address, without a scheme nor a port")]
pub struct HostError;

impl FromStr for Host {
    type Err = HostError;

    /// Reads a host in its one form: a name in lower case, an address in its shortest text.
    fn from_str(text: &str) -> std::result::Result<Self, HostError> {
        let address = text.parse::<IpAddr>().map(|address| address.to_canonical().to_string());

        address.or_else(|_| name(text)).map(Self)
    }
}

impl Host {
    /// Tells whether this host is the computer of the API itself.
    fn is_loopback(&self) -> bool {
        self.0 == "localhost" || self.0.parse::<IpAddr>().is_ok_and(|address| address.is_loopback())
    }
}

/// A host name in lower case, such as `api.example.com` or a service of Docker Compose.
fn name(text: &str) -> std::result::Result<String, HostError> {
    text.split('.').all(is_label).then(|| text.to_ascii_lowercase()).ok_or(HostError)
}

fn is_label(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// The hosts of the API: this computer, and those of the configuration.
#[derive(Debug, Clone)]
pub(crate) struct Hosts {
    listed: Arc<[Host]>,
    /// Always in debug, where a page of another site whose name was rebound to this computer would read the API and
    /// the causes of its errors; out of debug, once the configuration lists the hosts.
    are_checked: bool,
}

impl Hosts {
    pub(crate) fn new(config: &Config) -> Self {
        Self { listed: config.hosts.as_slice().into(), are_checked: config.debug || !config.hosts.is_empty() }
    }

    /// Tells whether an authority, `api.example.com:8000`, names one of the hosts, on any port.
    pub(crate) fn include(&self, authority: &Authority) -> bool {
        let host = authority.host().trim_matches(['[', ']']).parse::<Host>();

        host.is_ok_and(|host| host.is_loopback() || self.listed.contains(&host))
    }
}

/// Answers `421` to a request to another host than those of the API, and `400` to one that names two.
pub(crate) async fn own_hosts_only(
    Extension(hosts): Extension<Hosts>,
    request: Request,
    next: Next,
) -> Result<Response> {
    // Of two hosts, a proxy could have checked one and the API read the other (RFC 9112 §3.2).
    if request.headers().get_all(HOST).iter().nth(1).is_some() {
        return Err(Problem::new(StatusCode::BAD_REQUEST, "Send one Host header."));
    }

    if hosts.are_checked && !called(&request).is_some_and(|authority| hosts.include(&authority)) {
        return Err(Problem::new(StatusCode::MISDIRECTED_REQUEST, "This API does not answer this host."));
    }

    Ok(next.run(request).await)
}

/// The host and the port that the client called: those of a target that is a whole URL count, and not the header
/// (RFC 9112 §3.2.2).
pub(crate) fn called(request: &Request) -> Option<Authority> {
    if let Some(authority) = request.uri().authority() {
        return Some(authority.clone());
    }

    request.headers().get(HOST)?.to_str().ok()?.parse().ok()
}
