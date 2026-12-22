use axum::Extension;
use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use http::StatusCode;
use http::header::{HeaderValue, WWW_AUTHENTICATE};
use serde_json::Value;

use super::claim::Claim;
use super::{Session, Sessions};
use crate::config::Config;
use crate::problem::Problem;
use crate::reply::Result;

/// The answer to a wrong or expired token (RFC 6750): the client cannot tell which.
const REFUSED: &str = "The token is invalid or expired.";
const CHALLENGE: HeaderValue =
    HeaderValue::from_static("Bearer error=\"invalid_token\", error_description=\"The token is invalid or expired.\"");

/// Lets a request reach its handler only with a session: that of its bearer token or, with `SESSION_COOKIE=true`, of
/// its cookie.
#[derive(Debug, Clone)]
pub(crate) struct SessionGuard {
    sessions: Sessions,
    cookies: bool,
}

impl SessionGuard {
    pub(crate) fn new(config: &Config) -> Self {
        Self { sessions: Sessions::new(config), cookies: config.session_cookie }
    }

    /// Tells whether the claim opens a session, for the list of the tools.
    pub(crate) async fn knows(&self, claim: Option<Claim>) -> Result<bool> {
        match self.verified(claim).await {
            Err(problem) if problem.status().is_server_error() => Err(problem),
            found => Ok(found.is_ok()),
        }
    }

    pub(crate) fn claim(&self, request: &Request) -> Option<Claim> {
        let cookie = Claim::cookie(request).filter(|_| self.cookies);

        Claim::bearer(request).or(cookie)
    }

    /// The session of the claim, or why it opens none.
    async fn verified(&self, claim: Option<Claim>) -> Result<Session<Value>> {
        let claim =
            claim.ok_or_else(|| unauthorized("A bearer token is required.", HeaderValue::from_static("Bearer")))?;
        let found = self.sessions.find(&claim.token).await?;
        let session = found.ok_or_else(session_over)?;

        if claim.is_proven(&session) { Ok(session) } else { Err(forged()) }
    }
}

/// Answers a request only with a session, that it gives to the handler. The API gives its guard to every request.
pub(crate) async fn require(guard: Extension<SessionGuard>, mut request: Request, next: Next) -> Result<Response> {
    let claim = guard.claim(&request);
    request.extensions_mut().insert(guard.verified(claim).await?);

    Ok(next.run(request).await)
}

/// The answer to a token whose session is over.
pub(super) fn session_over() -> Problem {
    unauthorized(REFUSED, CHALLENGE)
}

fn unauthorized(detail: &str, challenge: HeaderValue) -> Problem {
    Problem::new(StatusCode::UNAUTHORIZED, detail).with_header(WWW_AUTHENTICATE, challenge)
}

/// The answer to a request of the cookie that another site may have made the browser send.
fn forged() -> Problem {
    Problem::new(StatusCode::FORBIDDEN, "The X-CSRF-Token header is missing or does not match the session.")
}
