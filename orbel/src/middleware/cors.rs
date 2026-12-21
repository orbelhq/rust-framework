use std::collections::HashSet;

use bytes::Bytes;
use http::header::{
    ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS,
    ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_EXPOSE_HEADERS, ACCESS_CONTROL_MAX_AGE, ACCESS_CONTROL_REQUEST_HEADERS,
    ACCESS_CONTROL_REQUEST_METHOD, HeaderMap, HeaderValue, ORIGIN, VARY,
};
use http::{Method, StatusCode};

use super::{Middleware, Next};
use crate::reply::{Response, Result};
use crate::request::Request;

/// The headers that a script of an allowed origin may read.
const EXPOSED: HeaderValue = HeaderValue::from_static(
    "Location, ETag, Retry-After, RateLimit-Limit, RateLimit-Remaining, RateLimit-Reset, X-Request-Id",
);
/// How long, in seconds, a browser keeps the answer to a preflight request.
const MAX_AGE: HeaderValue = HeaderValue::from_static("600");

/// Lets the browsers call the API from other origins, and answers their preflight requests.
///
/// ```
/// let cors = orbel::Cors::origins(["https://app.example.com"]);
/// ```
#[derive(Debug, Clone)]
pub struct Cors {
    /// `None` allows any origin.
    origins: Option<HashSet<String>>,
    credentials: bool,
}

impl Cors {
    /// Allows any origin, without credentials: for a public API.
    #[must_use]
    pub const fn any() -> Self {
        Self { origins: None, credentials: false }
    }

    /// Allows the listed origins, without credentials.
    #[must_use]
    pub fn origins<const N: usize>(origins: [&str; N]) -> Self {
        Self { origins: Some(origins.map(str::to_owned).into()), credentials: false }
    }

    /// Allows the listed origins to send cookies and client certificates too: name only sites you trust.
    #[must_use]
    pub fn origins_with_credentials<const N: usize>(origins: [&str; N]) -> Self {
        Self { credentials: true, ..Self::origins(origins) }
    }

    /// The value of `Access-Control-Allow-Origin` for this request, `None` when its origin is not allowed.
    fn allowed_origin(&self, request: &Request) -> Option<HeaderValue> {
        let origin = request.headers().get(ORIGIN)?;
        let Some(origins) = &self.origins else {
            return Some(HeaderValue::from_static("*"));
        };
        let listed = origins.contains(origin.to_str().ok()?);

        listed.then(|| origin.clone())
    }

    /// The headers that allow the origin on any answer.
    fn grant(&self, origin: HeaderValue) -> HeaderMap {
        let mut headers = HeaderMap::from_iter([(ACCESS_CONTROL_ALLOW_ORIGIN, origin)]);
        let credentials =
            self.credentials.then(|| (ACCESS_CONTROL_ALLOW_CREDENTIALS, HeaderValue::from_static("true")));
        headers.extend(credentials);
        headers
    }

    /// Names `Origin` in `Vary` when the answer depends on it, for a refused origin too, so that a shared cache never
    /// gives the answer of one origin to another.
    fn vary(&self, response: &mut Response) {
        if self.origins.is_some() {
            response.headers_mut().append(VARY, HeaderValue::from_static("Origin"));
        }
    }
}

impl Middleware for Cors {
    async fn handle(&self, request: Request, next: Next<'_>) -> Result<Response> {
        let granted = self.allowed_origin(&request).map(|origin| self.grant(origin));
        let preflight = preflight_answer(&request).filter(|_| granted.is_some());
        let mut response = match preflight {
            Some(answer) => answer,
            None => exposed(next.run(request).await, granted.is_some()),
        };

        response.headers_mut().extend(granted.unwrap_or_default());
        self.vary(&mut response);
        Ok(response)
    }
}

/// The answer to a preflight request, an `OPTIONS` that asks for a method; `None` for any other request.
fn preflight_answer(request: &Request) -> Option<Response> {
    let asked = request.headers();
    let method = asked.get(ACCESS_CONTROL_REQUEST_METHOD).filter(|_| request.method() == Method::OPTIONS)?;
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = StatusCode::NO_CONTENT;
    let headers = response.headers_mut();
    headers.extend([(ACCESS_CONTROL_ALLOW_METHODS, method.clone()), (ACCESS_CONTROL_MAX_AGE, MAX_AGE)]);
    headers
        .extend(asked.get(ACCESS_CONTROL_REQUEST_HEADERS).map(|names| (ACCESS_CONTROL_ALLOW_HEADERS, names.clone())));

    Some(response)
}

fn exposed(mut response: Response, granted: bool) -> Response {
    response.headers_mut().extend(granted.then_some((ACCESS_CONTROL_EXPOSE_HEADERS, EXPOSED)));
    response
}
