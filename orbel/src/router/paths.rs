use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fmt;

use http::Method;

use super::Route;

/// A route that can never answer as it is written, found when the API is built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteError {
    /// The path does not start with `/`, ends with `/`, has an empty segment, or a parameter that is not `{name}`.
    MalformedPath(String),
    /// Another route answers the same requests, or names a parameter at the same place differently, or another tool of
    /// the AI agents has the same name.
    Duplicate(String),
    /// The handler does not take each parameter of the path in its [`Path`](crate::Path).
    Parameters(String),
    /// The JSON Schema of an input is not valid, for example because of the pattern of a field: the route, then the
    /// reason.
    Input(String, String),
    /// The version has no route, or stops answering before it is deprecated.
    Deprecation(u32),
    /// A `summary`, `mcp`, `require_session` or `layer` of a router comes before any route.
    Misplaced,
}

/// The paths of the routes, matched as Axum does: by the same crate.
#[derive(Debug, Clone, Default)]
pub(crate) struct Paths {
    matcher: matchit::Router<String>,
    methods: HashMap<String, HashSet<Method>>,
}

impl Paths {
    /// The paths of `routes`, or the first route that Axum would refuse with a panic.
    pub(crate) fn new<S>(routes: &[Route<S>]) -> Result<Self, RouteError> {
        routes.iter().try_fold(Self::default(), Self::with)
    }

    fn with<S>(mut self, route: &Route<S>) -> Result<Self, RouteError> {
        if !self.methods.contains_key(route.path()) {
            self.insert(route)?;
        }

        if !self.methods.entry(route.path().to_owned()).or_default().insert(route.method().clone()) {
            return Err(RouteError::Duplicate(format!("{route:?}")));
        }

        Ok(self)
    }

    fn insert<S>(&mut self, route: &Route<S>) -> Result<(), RouteError> {
        let path = route.path();

        if !is_well_formed(path) {
            return Err(RouteError::MalformedPath(format!("{route:?}")));
        }

        // The path is well formed: only another one that matches the same requests is left to refuse.
        self.matcher.insert(path, path.to_owned()).map_err(|_| RouteError::Duplicate(format!("{route:?}")))
    }

    /// Tells whether a request of `path` reaches a route, with a `/` at its end or without.
    pub(crate) fn contain(&self, path: &str) -> bool {
        let trimmed = path.trim_end_matches('/');

        self.matcher.at(if trimmed.is_empty() { "/" } else { trimmed }).is_ok()
    }

    /// Tells whether a request of `path` reaches the route declared as `declared`.
    pub(crate) fn lead_to(&self, path: &str, declared: &str) -> bool {
        self.matcher.at(path).is_ok_and(|found| found.value == declared)
    }
}

/// Tells whether the path is `/`, or a `/` before each of its segments.
fn is_well_formed(path: &str) -> bool {
    path == "/" || path.strip_prefix('/').is_some_and(|rest| rest.split('/').all(is_segment))
}

/// Tells whether the text is a word or a parameter `{name}`. Axum takes `x{name}` and `{*rest}` too, which `OpenAPI`
/// cannot describe.
fn is_segment(text: &str) -> bool {
    let word = text.strip_prefix('{').and_then(|rest| rest.strip_suffix('}')).unwrap_or(text);

    !word.is_empty() && !word.contains(['{', '}', '*'])
}

impl fmt::Display for RouteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(route, reason) => {
                write!(formatter, "the route `{route}` reads an input whose JSON Schema is not valid: {reason}")
            }
            Self::MalformedPath(route) | Self::Duplicate(route) | Self::Parameters(route) => {
                write!(formatter, "the route `{route}` {}", self.fault())
            }
            Self::Deprecation(_) | Self::Misplaced => self.fmt_without_route(formatter),
        }
    }
}

impl RouteError {
    /// Writes an error that no route of the API holds.
    fn fmt_without_route(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Self::Deprecation(version) = self {
            return write!(
                formatter,
                "version {version} has no route to deprecate, or stops answering before it is deprecated"
            );
        }

        formatter.write_str("`summary`, `mcp`, `require_session` and `layer` come after the routes that they are for")
    }

    /// What is wrong with the path of a route.
    const fn fault(&self) -> &'static str {
        match self {
            Self::MalformedPath(_) => "has a malformed path",
            Self::Duplicate(_) => "answers the same paths, or has the same tool name, as another one",
            _ => "has a handler that does not take each parameter of the path in its `Path`",
        }
    }
}

impl Error for RouteError {}
