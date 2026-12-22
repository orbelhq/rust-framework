use std::fmt;

use axum::middleware::from_fn;
use axum::routing::MethodRouter;
use http::Method;

use crate::openapi::Operation;
use crate::session;

/// One method of one path.
#[derive(Clone)]
pub(crate) struct Route<S = ()> {
    pub(super) method: Method,
    pub(super) path: String,
    pub(super) service: MethodRouter<S>,
    pub(super) describe: fn(&mut Operation<'_>),
    /// What the route does, in a few words.
    pub(super) summary: Option<String>,
    /// Tells whether an agent can call it.
    pub(super) tool: bool,
    /// Tells whether it answers only a client that has a session.
    pub(super) private: bool,
}

impl Route {
    pub(super) fn add_to(router: axum::Router, route: Self) -> axum::Router {
        router.route(&route.path, route.service)
    }
}

impl<S: Clone + Send + Sync + 'static> Route<S> {
    pub(super) fn under(self, prefix: &str) -> Self {
        let path = if self.path == "/" { prefix.to_owned() } else { format!("{prefix}{}", self.path) };

        Self { path, ..self }
    }

    pub(super) fn with_state<T>(self, state: S) -> Route<T> {
        let Self { method, path, service, describe, summary, tool, private } = self;

        Route { method, path, service: service.with_state(state), describe, summary, tool, private }
    }

    pub(super) fn require_session(&mut self) {
        self.private = true;
        self.service = self.service.clone().route_layer(from_fn(session::require));
    }
}

impl<S> Route<S> {
    pub(crate) const fn method(&self) -> &Method {
        &self.method
    }

    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    /// Tells whether the path is a prefix, such as `/v1`, or goes on under it.
    pub(crate) fn is_under(&self, prefix: &str) -> bool {
        self.path.strip_prefix(prefix).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    pub(crate) fn summary(&self) -> Option<&str> {
        self.summary.as_deref()
    }

    pub(crate) const fn is_tool(&self) -> bool {
        self.tool
    }

    pub(crate) const fn is_private(&self) -> bool {
        self.private
    }

    pub(crate) fn describe(&self, operation: &mut Operation<'_>) {
        (self.describe)(operation);

        if self.private {
            operation.secured();
        }
    }
}

impl<S> fmt::Debug for Route<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.method, self.path)
    }
}
