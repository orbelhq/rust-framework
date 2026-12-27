use std::error::Error;
use std::io;
use std::sync::Arc;
use std::{fmt, iter};

use axum::body::{Body, HttpBody};
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use http::header::{ALLOW, CONTENT_LENGTH, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, WWW_AUTHENTICATE};
use serde_json::{Map, Value, json};

use crate::domain::{Changed, StoreError};
use crate::session::is_outage;

/// The reason phrases of RFC 9110 that the `http` crate still writes as RFC 7231 did.
const TITLES: [(StatusCode, &str); 2] =
    [(StatusCode::PAYLOAD_TOO_LARGE, "Content Too Large"), (StatusCode::UNPROCESSABLE_ENTITY, "Unprocessable Content")];

/// The refusals that RFC 9110 gives a header, which tells the client what to do next (§15.5.2 and §15.5.6).
const EXPLAINED: [(StatusCode, HeaderName); 2] =
    [(StatusCode::UNAUTHORIZED, WWW_AUTHENTICATE), (StatusCode::METHOD_NOT_ALLOWED, ALLOW)];

/// The members of RFC 9457 that an extension cannot replace.
const STANDARD: [&str; 4] = ["type", "title", "status", "detail"];

/// An error that answers the client with a status, as RFC 9457 problem details.
///
/// ```
/// use orbel::{Problem, StatusCode};
///
/// let taken = Problem::new(StatusCode::CONFLICT, "The email is already taken.");
/// assert_eq!(taken.status(), StatusCode::CONFLICT);
/// ```
#[derive(Debug)]
pub struct Problem(Box<Details>);

/// Kept behind a pointer, so that a `Result` stays small.
#[derive(Debug)]
struct Details {
    status: StatusCode,
    /// The URI that names the problem, and what it is in a few words.
    kind: Option<(String, String)>,
    detail: Option<String>,
    extensions: Map<String, Value>,
    headers: HeaderMap,
    cause: Option<Box<dyn Error + Send + Sync>>,
}

impl Problem {
    /// A problem with a status and a detail that the client reads.
    #[must_use]
    pub fn new(status: StatusCode, detail: impl Into<String>) -> Self {
        Self::from_status(status).with_detail(detail)
    }

    /// The 500 of an unexpected error: its cause is logged, and reaches the client in debug only.
    ///
    /// ```
    /// fn read() -> orbel::Result<String> {
    ///     std::fs::read_to_string("/missing").map_err(orbel::Problem::internal)
    /// }
    ///
    /// assert!(read().is_err());
    /// ```
    #[must_use]
    pub fn internal(cause: impl Into<Box<dyn Error + Send + Sync>>) -> Self {
        Self::from_status(StatusCode::INTERNAL_SERVER_ERROR).with_cause(cause)
    }

    /// The `401` of a client that has to sign in, with the challenge that says how: `Bearer`, or another scheme. The
    /// API answers `500` in place of a `401` without one, from a handler or from a layer.
    ///
    /// ```
    /// use orbel::{HeaderValue, Problem};
    ///
    /// let refusal = Problem::unauthorized(HeaderValue::from_static("Bearer")).with_detail("Sign in first.");
    /// assert_eq!(refusal.status(), 401);
    /// ```
    #[must_use]
    pub fn unauthorized(challenge: HeaderValue) -> Self {
        Self::from_status(StatusCode::UNAUTHORIZED).with_header(WWW_AUTHENTICATE, challenge)
    }

    /// The `422` with the messages of each wrong field, by its name.
    pub(crate) fn invalid(errors: Value) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, "The request is invalid.").with_extension("errors", errors)
    }

    fn from_status(status: StatusCode) -> Self {
        let (extensions, headers) = (Map::new(), HeaderMap::new());

        Self(Box::new(Details { status, kind: None, detail: None, extensions, headers, cause: None }))
    }

    /// Says in a sentence what went wrong, for the client.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.0.detail = Some(detail.into());
        self
    }

    /// Names the problem, for a client that tells several of one status apart: a URI, such as
    /// `https://example.com/problems/order-closed`, and what it is in a few words (RFC 9457).
    ///
    /// Without it, the type is `about:blank` and the title the reason phrase of the status.
    #[must_use]
    pub fn with_type(mut self, uri: impl Into<String>, title: impl Into<String>) -> Self {
        self.0.kind = Some((uri.into(), title.into()));
        self
    }

    /// Adds a member to the problem document. It never replaces `type`, `title`, `status` or `detail`; an
    /// `instance` replaces the one that names the request.
    #[must_use]
    pub fn with_extension(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.0.extensions.insert(name.into(), value.into());
        self
    }

    /// Adds a header to the answer.
    #[must_use]
    pub fn with_header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.0.headers.append(name, value);
        self
    }

    /// Keeps the error behind the problem: logged for a status of 500 or more, never shown out of debug.
    #[must_use]
    pub fn with_cause(mut self, cause: impl Into<Box<dyn Error + Send + Sync>>) -> Self {
        self.0.cause = Some(cause.into());
        self
    }

    /// The status of the answer.
    #[must_use]
    pub const fn status(&self) -> StatusCode {
        self.0.status
    }

    /// Logs a status of 500 or more, with the errors behind it, quoted so that none starts a line of its own.
    fn log(&self) {
        if self.0.status.is_server_error() {
            let (status, detail) = (self.0.status.as_u16(), self.0.detail.as_deref());

            tracing::error!(status, detail, cause = self.causes(), "{}", title(self.0.status));
        }
    }

    /// The error behind the problem and those that caused it, the closest first: `price not read: file not found`.
    fn causes(&self) -> Option<String> {
        let causes: Vec<String> =
            iter::successors(self.source(), |&cause| cause.source()).map(ToString::to_string).collect();

        (!causes.is_empty()).then(|| causes.join(": "))
    }

    /// The members of the document, where an `instance` of the problem itself replaces the given one.
    fn document(&self, debug: bool, instance: Option<String>) -> Value {
        let detail = self.shown_detail(debug).map(|detail| ("detail", Value::from(detail)));
        let instance = instance.map(|instance| ("instance", Value::from(instance)));
        let blank = ("about:blank", title(self.0.status));
        let (kind, title) = self.0.kind.as_ref().map_or(blank, |(kind, title)| (kind, title));
        let standard = [
            ("type", Value::from(kind)),
            ("title", Value::from(title)),
            ("status", Value::from(self.0.status.as_u16())),
        ];
        let standard = standard.into_iter().chain(detail).chain(instance).map(|(name, value)| (name.to_owned(), value));
        let others = self.0.extensions.clone().into_iter().filter(|(name, _)| !STANDARD.contains(&name.as_str()));

        Value::Object(standard.chain(others).collect())
    }

    fn shown_detail(&self, debug: bool) -> Option<String> {
        let cause = self.source().filter(|_| debug).map(ToString::to_string);

        self.0.detail.clone().or(cause)
    }
}

/// The answer of the problem, which never shows its cause. The API logs it once every middleware has run.
impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let mut response = Response::new(Body::from(self.document(false, None).to_string()));
        *response.status_mut() = self.0.status;
        response.headers_mut().clone_from(&self.0.headers);
        response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/problem+json"));
        response.extensions_mut().insert(Arc::new(self));
        response
    }
}

/// Finishes the answer to a problem, once the middlewares have run: logs an internal error, shows its cause in debug,
/// and names its occurrence by the id of the request, `urn:orbel:request:...`, unless the problem has an `instance` of
/// its own (RFC 9457 §3.1.5).
pub(crate) fn reported(mut response: Response, id: Option<&HeaderValue>, debug: bool) -> Response {
    let Some(problem) = response.extensions().get::<Arc<Problem>>() else { return response };
    problem.log();
    let instance = id.and_then(|id| id.to_str().ok()).map(|id| format!("urn:orbel:request:{id}"));
    let body = problem.document(debug, instance).to_string();
    response.headers_mut().insert(CONTENT_LENGTH, body.len().into());

    // The answer to a HEAD only has the length of the body.
    if response.body().size_hint().exact() != Some(0) {
        *response.body_mut() = Body::from(body);
    }

    response
}

/// Refuses a `401` without a challenge and a `405` without its methods, whoever answers it: a client of either cannot
/// tell what to send instead.
pub(crate) fn explained(response: Response) -> Response {
    let status = response.status();
    let missing = EXPLAINED.iter().find(|(refusal, name)| *refusal == status && !response.headers().contains_key(name));

    missing.map_or(response, |(_, name)| {
        Problem::internal(format!("a {} needs the header `{name}`", status.as_u16())).into_response()
    })
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.0.status.as_u16(), title(self.0.status))?;

        self.0.detail.iter().try_for_each(|detail| write!(formatter, ": {detail}"))
    }
}

impl Error for Problem {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.0.cause.as_deref().map(|cause| cause as &(dyn Error + 'static))
    }
}

/// The reason phrase of a status.
pub(crate) fn title(status: StatusCode) -> &'static str {
    let renamed = TITLES.iter().find(|(renamed, _)| *renamed == status).map(|(_, title)| *title);

    renamed.or_else(|| status.canonical_reason()).unwrap_or("Error")
}

/// An unexpected error of the system, such as a file that cannot be read: a `500`. That of a store of sessions which
/// does not answer is a `503`.
impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        if is_outage(&error) {
            let detail = "The sessions cannot be reached. Try again in a moment.";
            return Self::new(StatusCode::SERVICE_UNAVAILABLE, detail).with_cause(error);
        }

        Self::internal(error)
    }
}

impl<E: Into<Self>> From<Changed<E>> for Problem {
    fn from(error: Changed<E>) -> Self {
        match error {
            Changed::Refused(error) => error.into(),
            Changed::Store(error) => error.into(),
        }
    }
}

impl From<StoreError> for Problem {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::File(error) => error.into(),
            StoreError::Storage(error) => error.into(),
            refusal => refused(&refusal),
        }
    }
}

/// The answer to what the client can correct, in the sentence of the error.
fn refused(refusal: &StoreError) -> Problem {
    let status = match refusal {
        StoreError::Taken(field) => return invalid(field, &refusal.to_string()),
        StoreError::NotFound { .. } => StatusCode::NOT_FOUND,
        StoreError::Outdated(_) => StatusCode::PRECONDITION_FAILED,
        _ => StatusCode::CONFLICT,
    };

    Problem::new(status, refusal.to_string())
}

/// The same answer as a field that breaks a rule of its input.
fn invalid(field: &str, sentence: &str) -> Problem {
    Problem::invalid(json!({ field: [sentence] }))
}
