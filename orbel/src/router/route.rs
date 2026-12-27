mod check;

use std::any::type_name;
use std::fmt;
use std::time::Duration;

use axum::extract::DefaultBodyLimit;
use axum::routing::MethodRouter;
use http::{HeaderValue, Method};

use super::service::{Middleware, VersionCheck, Wrap, wrap};
use super::template::Template;
use crate::handler::DescribeHandler;
use crate::idempotency::Lease;
use crate::openapi::Operation;

/// One method of one path, and the handler that answers it: `get("/users", handlers::list)`.
///
/// It is a value, that the list of a domain holds: see [`Routes`](crate::Routes).
#[derive(Clone)]
pub struct Route<S = ()> {
    pub(super) service: MethodRouter<S>,
    pub(super) contract: Contract,
}

/// What a route declares, whatever the state of its handler.
#[derive(Clone)]
pub(super) struct Contract {
    method: Method,
    path: Template,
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
    body: Option<HeaderValue>,
    /// How long a client uses its answer without asking again.
    pub(super) max_age: Option<Duration>,
}

/// What a write does beside its handler.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Write {
    /// The lease of an `Idempotency-Key`, when the route runs once for each one.
    pub(super) idempotency: Option<Lease>,
    /// Tells whether it answers the resource as a `GET` shows it.
    pub(super) shows_resource: bool,
}

impl<S: Clone + Send + Sync + 'static> Route<S> {
    pub(super) fn new<D, H: DescribeHandler<D>>(method: Method, path: &str, service: MethodRouter<S>) -> Self {
        let contract = Contract {
            method,
            path: Template::new(path),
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
        };

        Self { service, contract }
    }

    /// Says what the route does, for the `OpenAPI` document and the AI agents: `summary("List the users")`.
    #[must_use]
    pub fn summary(mut self, summary: &str) -> Self {
        self.contract.summary = Some(summary.to_owned());
        self
    }

    /// Makes the route a tool of `POST /mcp`, for AI agents, which read its [`summary`](Self::summary): expose only
    /// what an agent should be able to do. It needs the feature `mcp`.
    ///
    /// A call goes through the middlewares, the extractors and the handler of the route, as its HTTP request does, with
    /// the `Authorization` of the agent. Those of the application have run around the message.
    #[cfg(feature = "mcp")]
    #[must_use]
    pub const fn mcp(mut self) -> Self {
        self.contract.is_tool = true;
        self
    }

    /// Answers only a client that has a session, with `Authorization: Bearer <token>` or, with `SESSION_COOKIE=true`,
    /// the session cookie: `401` otherwise.
    ///
    /// The handler reads the [`Session`](crate::Session). A request of the cookie that changes something sends the CSRF
    /// token of the session in `X-CSRF-Token`, `403` otherwise. An agent sees the tool only when it has a session.
    #[must_use]
    pub const fn require_session(mut self) -> Self {
        self.contract.is_private = true;
        self
    }

    /// Answers `428` to a request without `If-Match`, so that no client changes a version that it has not read. The
    /// handler takes a [`Precondition`](crate::Precondition), or the API does not start.
    #[must_use]
    pub const fn require_precondition(mut self) -> Self {
        self.contract.version.is_required = true;
        self
    }

    /// Runs a `POST` or a `PATCH` once, however many times its client sends it with the same `Idempotency-Key`: the
    /// others get the answer of the first (draft-ietf-httpapi-idempotency-key-header).
    ///
    /// `400` without a key, `409` while the first one runs, `422` when the key came with another request. An error and
    /// a `5xx` are not kept: nothing was written, and the key serves again.
    ///
    /// The handler runs in a transaction of [`App::storage`](crate::App::storage), which also keeps its answer, for
    /// `IDEMPOTENCY_LIFETIME` seconds: do not answer a secret, call no slow service, and change no table in a task that
    /// it spawns. In `SQLite`, which has one writer at a time, every other write of the API waits for the handler, 5
    /// seconds at most, then answers `503`.
    ///
    /// An answer sent again says `Idempotent-Replayed: true`. The table is one of your migrations, that
    /// `cargo orbel make migration idempotency` writes: without it, [`App::run`](crate::App::run) fails, and
    /// `GET /ready` answers `503`.
    ///
    /// A process that is killed gives no key back: a client that tries again gets the `409`, with the seconds left in
    /// `Retry-After`, until the end of the [lease](Self::idempotency_lease). Nothing of the first request was stored,
    /// and the next one runs.
    ///
    /// A key belongs to the account of the session, or else to the `Authorization` that the client sends: a middleware
    /// that signs clients in another way names them with an [`Actor`](crate::Actor).
    ///
    /// Experimental: it follows a draft of the IETF, and may change in any release.
    #[must_use]
    pub fn idempotent(self) -> Self {
        self.idempotency_lease(Lease::DEFAULT)
    }

    /// Makes the route [`idempotent`](Self::idempotent), with another lease than a minute: how long a key stays taken
    /// after its process was killed, to the second, one at least. A handler that lasts longer keeps its key to its end.
    /// Call it without `idempotent`, which sets the minute again when it comes after.
    #[must_use]
    pub fn idempotency_lease(mut self, lease: Duration) -> Self {
        self.contract.write.idempotency = Some(Lease::new(lease));
        self
    }

    /// Lets a client, and the caches between, use the `200` of a `GET` for this time without asking again:
    /// `cache(Duration::from_hours(1))`. The answer to a request with `Authorization` or a cookie stays private.
    ///
    /// Without it, a client keeps the answer but asks each time whether its `ETag` is still the same.
    #[must_use]
    pub const fn cache(mut self, max_age: Duration) -> Self {
        self.contract.max_age = Some(max_age);
        self
    }

    /// Runs a middleware around the route, inside those of its groups. The first one declared is the outermost.
    #[must_use]
    pub fn layer(mut self, layer: impl Middleware) -> Self {
        self.contract.layers.push(wrap(layer));
        self
    }

    /// Takes a body of this many bytes at most, where a JSON body has 128 KiB and a form 10 MB: `max_body(1 << 20)` for
    /// 1 MiB. A handler that reads the body itself, from a [`Request`](axum::extract::Request), is held to it too: more
    /// is an error of the body.
    #[must_use]
    pub fn max_body(self, bytes: usize) -> Self {
        self.layer(DefaultBodyLimit::max(bytes))
    }

    /// The route inside the guards of its list.
    pub(super) fn guarded(mut self, layers: &[Wrap], is_private: bool) -> Self {
        self.contract.layers = layers.iter().chain(&self.contract.layers).cloned().collect();
        self.contract.is_private |= is_private;
        self
    }

    /// Runs a middleware around the route, outside all the others.
    pub(crate) fn inside(mut self, layer: impl Middleware) -> Self {
        self.contract.layers.insert(0, wrap(layer));
        self
    }

    pub(crate) fn under(mut self, prefix: &str) -> Self {
        self.contract.path = self.contract.path.under(prefix);
        self
    }

    pub(super) fn with_state<T>(self, state: S) -> Route<T> {
        Route { service: self.service.with_state(state), contract: self.contract }
    }
}

impl<S> Route<S> {
    pub(crate) const fn method(&self) -> &Method {
        &self.contract.method
    }

    pub(crate) const fn path(&self) -> &Template {
        &self.contract.path
    }

    pub(crate) const fn handler(&self) -> &'static str {
        self.contract.handler
    }

    pub(crate) fn summary_text(&self) -> Option<&str> {
        self.contract.summary.as_deref()
    }

    pub(crate) const fn is_tool(&self) -> bool {
        self.contract.is_tool
    }

    #[cfg(feature = "mcp")]
    pub(crate) const fn is_private(&self) -> bool {
        self.contract.is_private
    }

    pub(crate) const fn is_idempotent(&self) -> bool {
        self.contract.write.idempotency.is_some()
    }

    /// The route, whose handler reads a body of this type.
    pub(crate) fn taking(mut self, body: Option<HeaderValue>) -> Self {
        self.contract.body = body;
        self
    }

    /// The media type of the body, for a `PATCH`.
    pub(super) fn patch_type(&self) -> Option<HeaderValue> {
        self.contract.body.clone().filter(|_| self.contract.method == Method::PATCH)
    }

    /// The route, which gives its answers the `ETag` of the resource that they show.
    pub(crate) const fn showing_resource(mut self) -> Self {
        self.contract.write.shows_resource = true;
        self
    }

    /// The name of the operation and of its tool, which no other route has: `get_v1_users_id` for
    /// `GET /v1/users/{id}`.
    pub(crate) fn name(&self) -> String {
        let spelled = format!("{}{}", self.contract.method, self.contract.path).to_ascii_lowercase();
        let words = spelled.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());

        words.collect::<Vec<_>>().join("_")
    }

    pub(crate) fn describe(&self, operation: &mut Operation<'_>) {
        (self.contract.describe)(operation);

        if self.contract.is_private {
            operation.secured();
        }

        if self.contract.version.is_required {
            operation.requires_version();
        }

        if self.is_idempotent() {
            operation.idempotent();
        }
    }
}

/// `GET /v1/users/{id}`.
impl<S> fmt::Display for Route<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.contract.method, self.contract.path)
    }
}

impl<S> fmt::Debug for Route<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}
