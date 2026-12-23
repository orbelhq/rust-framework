use std::any::type_name;
use std::fmt;
use std::time::Duration;

use axum::extract::DefaultBodyLimit;
use axum::routing::MethodRouter;
use http::{HeaderValue, Method};

use super::RouteError;
use super::service::{Middleware, VersionCheck, Wrap, wrap};
use super::template::Template;
use crate::handler::DescribeHandler;
use crate::openapi::Operation;

/// One method of one path, and the handler that answers it: `get("/users", handlers::list)`.
///
/// It is a value, that the list of a domain holds: see [`Routes`](crate::Routes).
#[derive(Clone)]
pub struct Route<S = ()> {
    method: Method,
    path: Template,
    pub(super) service: MethodRouter<S>,
    describe: fn(&mut Operation<'_>),
    /// The middlewares, the first one outermost.
    pub(super) layers: Vec<Wrap>,
    /// What the route does, in a few words.
    summary: Option<String>,
    /// The name of the function that answers it.
    handler: &'static str,
    /// Tells whether an agent can call it.
    is_tool: bool,
    /// Tells whether it answers only a client that has a session.
    pub(super) is_private: bool,
    /// What it does of `If-Match`.
    pub(super) version: VersionCheck,
    pub(super) write: Write,
    /// The media type of the body that it reads.
    pub(super) body: Option<HeaderValue>,
    /// How long a client uses its answer without asking again.
    pub(super) max_age: Option<Duration>,
}

/// The error of a route, by its method and its path.
type Refusal = fn(String) -> RouteError;

/// What a write does beside its handler.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Write {
    /// Tells whether it runs once for each `Idempotency-Key`.
    pub(super) is_idempotent: bool,
    /// Tells whether it answers the resource as a `GET` shows it.
    pub(super) shows_resource: bool,
}

impl<S: Clone + Send + Sync + 'static> Route<S> {
    pub(super) fn new<D, H: DescribeHandler<D>>((method, path): (Method, &str), service: MethodRouter<S>) -> Self {
        Self {
            method,
            path: Template::new(path),
            service,
            describe: H::describe,
            layers: Vec::new(),
            summary: None,
            handler: type_name::<H>(),
            is_tool: false,
            is_private: false,
            version: VersionCheck { is_made: H::CHECKS_VERSION, is_required: false },
            write: Write::default(),
            body: None,
            max_age: None,
        }
    }

    /// Says what the route does, for the `OpenAPI` document and the AI agents: `summary("List the users")`.
    #[must_use]
    pub fn summary(self, summary: &str) -> Self {
        Self { summary: Some(summary.to_owned()), ..self }
    }

    /// Makes the route a tool of `POST /mcp`, for AI agents, which read its [`summary`](Self::summary): expose only
    /// what an agent should be able to do.
    ///
    /// A call goes through the middlewares, the extractors and the handler of the route, as its HTTP request does, with
    /// the `Authorization` of the agent. Those of the application have run around the message.
    #[must_use]
    pub fn mcp(self) -> Self {
        Self { is_tool: true, ..self }
    }

    /// Answers only a client that has a session, with `Authorization: Bearer <token>` or, with `SESSION_COOKIE=true`,
    /// the session cookie: `401` otherwise.
    ///
    /// The handler reads the [`Session`](crate::Session). A request of the cookie that changes something sends the CSRF
    /// token of the session in `X-CSRF-Token`, `403` otherwise. An agent sees the tool only when it has a session.
    #[must_use]
    pub fn require_session(self) -> Self {
        Self { is_private: true, ..self }
    }

    /// Answers `428` to a request without `If-Match`, so that no client changes a version that it has not read. The
    /// handler takes a [`Precondition`](crate::Precondition), or the API does not start.
    #[must_use]
    pub fn require_precondition(self) -> Self {
        Self { version: VersionCheck { is_required: true, ..self.version }, ..self }
    }

    /// Runs a `POST` or a `PATCH` once, however many times its client sends it with the same `Idempotency-Key`: the
    /// others get the answer of the first (draft-ietf-httpapi-idempotency-key-header).
    ///
    /// `400` without a key, `409` while the first one runs, `422` when the key came with another request. An error and
    /// a `5xx` are not kept: nothing was written, and the key serves again.
    ///
    /// The handler runs in a transaction of [`App::storage`](crate::App::storage), which also keeps its answer, for
    /// `IDEMPOTENCY_LIFETIME` seconds: do not answer a secret, call no slow service, and change no table in a task that
    /// it spawns. An answer sent again says `Idempotent-Replayed: true`. The table is one of your migrations, that
    /// `cargo orbel make migration idempotency` writes: without it, [`App::run`](crate::App::run) fails.
    ///
    /// A key belongs to the account of the session, or else to the `Authorization` that the client sends: a middleware
    /// that signs clients in another way names them with an [`Actor`](crate::Actor).
    ///
    /// Experimental: it follows a draft of the IETF, and may change in any release.
    #[must_use]
    pub fn idempotent(self) -> Self {
        Self { write: Write { is_idempotent: true, ..self.write }, ..self }
    }

    /// Lets a client, and the caches between, use the `200` of a `GET` for this time without asking again:
    /// `cache(Duration::from_hours(1))`. The answer to a request with `Authorization` or a cookie stays private.
    ///
    /// Without it, a client keeps the answer but asks each time whether its `ETag` is still the same.
    #[must_use]
    pub fn cache(self, max_age: Duration) -> Self {
        Self { max_age: Some(max_age), ..self }
    }

    /// Runs a middleware around the route, inside those of its groups. The first one declared is the outermost.
    #[must_use]
    pub fn layer(mut self, layer: impl Middleware) -> Self {
        self.layers.push(wrap(layer));
        self
    }

    /// Takes a body of this many bytes at most, where a JSON body has 128 KiB and a form 10 MB: `max_body(1 << 20)` for
    /// 1 MiB.
    #[must_use]
    pub fn max_body(self, bytes: usize) -> Self {
        self.layer(DefaultBodyLimit::max(bytes))
    }

    /// The route inside the guards of its list.
    pub(super) fn guarded(self, layers: &[Wrap], is_private: bool) -> Self {
        let layers = layers.iter().chain(&self.layers).cloned().collect();

        Self { layers, is_private: is_private || self.is_private, ..self }
    }

    /// Runs a middleware around the route, outside all the others.
    pub(crate) fn inside(mut self, layer: impl Middleware) -> Self {
        self.layers.insert(0, wrap(layer));
        self
    }

    pub(crate) fn under(self, prefix: &str) -> Self {
        Self { path: self.path.under(prefix), ..self }
    }

    pub(super) fn with_state<T>(self, state: S) -> Route<T> {
        Route {
            method: self.method,
            path: self.path,
            service: self.service.with_state(state),
            describe: self.describe,
            layers: self.layers,
            summary: self.summary,
            handler: self.handler,
            is_tool: self.is_tool,
            is_private: self.is_private,
            version: self.version,
            write: self.write,
            body: self.body,
            max_age: self.max_age,
        }
    }
}

impl<S> Route<S> {
    pub(crate) const fn method(&self) -> &Method {
        &self.method
    }

    pub(crate) const fn path(&self) -> &Template {
        &self.path
    }

    pub(crate) const fn handler(&self) -> &'static str {
        self.handler
    }

    pub(crate) fn summary_text(&self) -> Option<&str> {
        self.summary.as_deref()
    }

    pub(crate) const fn is_tool(&self) -> bool {
        self.is_tool
    }

    pub(crate) const fn is_private(&self) -> bool {
        self.is_private
    }

    pub(crate) const fn is_idempotent(&self) -> bool {
        self.write.is_idempotent
    }

    /// The route, whose handler reads a body of this type.
    pub(crate) fn taking(self, body: Option<HeaderValue>) -> Self {
        Self { body, ..self }
    }

    /// The media type of the body, for a `PATCH`.
    pub(super) fn patch_type(&self) -> Option<HeaderValue> {
        self.body.clone().filter(|_| self.method == Method::PATCH)
    }

    /// The route, which gives its answers the `ETag` of the resource that they show.
    pub(crate) fn showing_resource(self) -> Self {
        Self { write: Write { shows_resource: true, ..self.write }, ..self }
    }

    /// Refuses what no request could do.
    pub(crate) fn check(&self) -> Result<(), RouteError> {
        let refusals = [
            (self.version.is_required && !self.version.is_made, RouteError::Precondition as Refusal),
            (self.write.is_idempotent && !self.can_be_idempotent(), RouteError::Idempotent),
            (self.max_age.is_some_and(|age| !self.can_be_kept(age)), RouteError::Cache),
        ];
        let found = refusals.into_iter().find(|(is_refused, _)| *is_refused);

        found.map_or(Ok(()), |(_, refusal)| Err(refusal(self.to_string())))
    }

    /// Tells whether a client may keep the answer for this time, which HTTP counts in seconds.
    fn can_be_kept(&self, max_age: Duration) -> bool {
        self.method == Method::GET && max_age.as_secs() > 0
    }

    /// Tells whether a client retries it with a key: the other methods need none, and an agent has none.
    fn can_be_idempotent(&self) -> bool {
        [Method::POST, Method::PATCH].contains(&self.method) && !self.is_tool
    }

    /// The name of the operation and of its tool, which no other route has: `get_v1_users_id` for
    /// `GET /v1/users/{id}`.
    pub(crate) fn name(&self) -> String {
        let spelled = format!("{}{}", self.method, self.path).to_ascii_lowercase();
        let words = spelled.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());

        words.collect::<Vec<_>>().join("_")
    }

    pub(crate) fn describe(&self, operation: &mut Operation<'_>) {
        (self.describe)(operation);

        if self.is_private {
            operation.secured();
        }

        if self.version.is_required {
            operation.requires_version();
        }

        if self.write.is_idempotent {
            operation.idempotent();
        }
    }
}

/// `GET /v1/users/{id}`.
impl<S> fmt::Display for Route<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.method, self.path)
    }
}

impl<S> fmt::Debug for Route<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}
