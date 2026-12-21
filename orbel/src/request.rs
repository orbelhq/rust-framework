use std::collections::VecDeque;
use std::error::Error;
use std::net::IpAddr;

use bytes::Bytes;
use http::request::Parts;
use http::{Extensions, HeaderMap, Method};
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Empty};

/// An error of any type, such as that of a connection cut while a body is read.
pub(crate) type BoxError = Box<dyn Error + Send + Sync>;

/// The body of a request, read once by the extractor that needs it.
pub(crate) type Incoming = UnsyncBoxBody<Bytes, BoxError>;

/// A request on its way through the middlewares to its handler.
#[derive(Debug)]
pub struct Request {
    head: Parts,
    body: Incoming,
    client: IpAddr,
    target: String,
    parameters: VecDeque<String>,
}

impl Request {
    pub(crate) fn new(request: http::Request<Incoming>, client: IpAddr) -> Self {
        let (head, body) = request.into_parts();
        let target = head.uri.path().to_owned();

        Self { head, body, client, target, parameters: VecDeque::new() }
    }

    /// The method of the request.
    #[must_use]
    pub const fn method(&self) -> &Method {
        &self.head.method
    }

    /// The path of the request, as the client sent it.
    #[must_use]
    pub fn path(&self) -> &str {
        self.head.uri.path()
    }

    /// The query string, without its `?`: empty when there is none.
    #[must_use]
    pub fn query(&self) -> &str {
        self.head.uri.query().unwrap_or_default()
    }

    /// The headers of the request.
    #[must_use]
    pub const fn headers(&self) -> &HeaderMap {
        &self.head.headers
    }

    /// The value of a header, when it was sent and is visible ASCII.
    ///
    /// Of a header sent twice, this is the first value.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.head.headers.get(name)?.to_str().ok()
    }

    /// The address of the client: that of the connection, or the one that the trusted proxies forward.
    #[must_use]
    pub const fn client(&self) -> IpAddr {
        self.client
    }

    /// The values that the middlewares attached to the request, such as the signed-in user.
    #[must_use]
    pub const fn extensions(&self) -> &Extensions {
        &self.head.extensions
    }

    /// The values attached to the request, to add one that an extractor reads later.
    pub const fn extensions_mut(&mut self) -> &mut Extensions {
        &mut self.head.extensions
    }

    /// The path that the route matched, with the version that `Accept-Version` chose.
    pub(crate) fn target(&self) -> &str {
        &self.target
    }

    /// Gives the request the path that its route matched and the values of the parameters of this path, in order.
    pub(crate) fn matched(&mut self, target: String, parameters: Vec<String>) {
        self.target = target;
        self.parameters = parameters.into();
    }

    /// The next parameter of the path that no extractor took yet.
    pub(crate) fn next_parameter(&mut self) -> Option<String> {
        self.parameters.pop_front()
    }

    /// The body, empty once taken.
    pub(crate) fn take_body(&mut self) -> Incoming {
        std::mem::replace(&mut self.body, Empty::new().map_err(Into::into).boxed_unsync())
    }
}
