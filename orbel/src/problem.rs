use std::error::Error;
use std::{fmt, io};

use bytes::Bytes;
use http::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use http::{Response, StatusCode};
use serde_json::{Map, Value};

/// The reason phrases of RFC 9110 that the `http` crate still writes as RFC 7231 did.
const TITLES: [(StatusCode, &str); 2] =
    [(StatusCode::PAYLOAD_TOO_LARGE, "Content Too Large"), (StatusCode::UNPROCESSABLE_ENTITY, "Unprocessable Content")];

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

    fn from_status(status: StatusCode) -> Self {
        Self(Box::new(Details { status, detail: None, extensions: Map::new(), headers: HeaderMap::new(), cause: None }))
    }

    fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.0.detail = Some(detail.into());
        self
    }

    /// Adds a member to the problem document. It never replaces `type`, `title`, `status` or `detail`.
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

    /// The answer of the problem. An internal error is logged here; `debug` shows its cause to the client.
    pub(crate) fn into_response(self, debug: bool) -> Response<Bytes> {
        self.log();

        let body = Value::Object(self.document(debug)).to_string();
        let mut response = Response::new(Bytes::from(body));
        *response.status_mut() = self.0.status;
        *response.headers_mut() = self.0.headers;
        response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/problem+json"));
        response
    }

    fn log(&self) {
        if self.0.status.is_server_error() {
            let (status, cause) = (self.0.status.as_u16(), self.source().map(tracing::field::display));

            tracing::error!(status, cause, "{self}");
        }
    }

    fn document(&self, debug: bool) -> Map<String, Value> {
        let mut document = self.0.extensions.clone();
        document.insert(String::from("type"), Value::from("about:blank"));
        document.insert(String::from("title"), Value::from(title(self.0.status)));
        document.insert(String::from("status"), Value::from(self.0.status.as_u16()));
        document.remove("detail");
        document.extend(self.shown_detail(debug).map(|detail| (String::from("detail"), Value::from(detail))));
        document
    }

    fn shown_detail(&self, debug: bool) -> Option<String> {
        let cause = self.source().filter(|_| debug).map(ToString::to_string);

        self.0.detail.clone().or(cause)
    }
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

fn title(status: StatusCode) -> &'static str {
    let renamed = TITLES.iter().find(|(renamed, _)| *renamed == status).map(|(_, title)| *title);

    renamed.or_else(|| status.canonical_reason()).unwrap_or("Error")
}

/// An unexpected error of the system, such as a file that cannot be read: a `500`.
impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        Self::internal(error)
    }
}
