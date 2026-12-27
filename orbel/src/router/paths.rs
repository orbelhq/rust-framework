use std::collections::{HashMap, HashSet};

use http::Method;

use super::template::Template;
use super::{Route, RouteError};

/// The paths of the routes, matched as Axum does: by the same crate.
#[derive(Debug, Clone, Default)]
pub(crate) struct Paths {
    /// The routes that a path leads to, as it is declared.
    matcher: matchit::Router<String>,
    methods: HashMap<String, HashSet<Method>>,
    /// The name of the parameter at each place, by the path before it.
    parameters: HashMap<String, String>,
}

impl Paths {
    /// The paths of `routes`, or the first route that Axum would refuse with a panic or that hides another one.
    pub(crate) fn new<S>(routes: &[Route<S>]) -> Result<Self, RouteError> {
        routes.iter().try_fold(Self::default(), Self::with)
    }

    fn with<S>(mut self, route: &Route<S>) -> Result<Self, RouteError> {
        if !route.path().is_well_formed() {
            return Err(RouteError::MalformedPath(route.to_string()));
        }

        if !self.agrees_with(route.path()) {
            return Err(RouteError::Conflict(route.to_string()));
        }

        if !self.insert(route.method(), route.path().to_string()) {
            return Err(RouteError::Duplicate(route.to_string()));
        }

        Ok(self)
    }

    /// Remembers the parameters of the path, and tells whether no other path calls one differently at the same place.
    fn agrees_with(&mut self, path: &Template) -> bool {
        let mut before = String::new();
        let mut agrees = true;

        for segment in path.segments() {
            agrees &= segment.parameter().is_none_or(|name| self.is_named(&before, name));
            before.extend(["/", &segment.to_string()]);
        }

        agrees
    }

    /// Tells whether the parameter after this path has this name, that of the first route that has one there.
    fn is_named(&mut self, before: &str, name: &str) -> bool {
        self.parameters.entry(before.to_owned()).or_insert_with(|| name.to_owned()) == name
    }

    /// Adds a route, and tells whether no other one answers the same requests.
    fn insert(&mut self, method: &Method, path: String) -> bool {
        let known = self.methods.contains_key(&path);
        let is_new = self.methods.entry(path.clone()).or_default().insert(method.clone());

        is_new && (known || self.matcher.insert(path.clone(), path).is_ok())
    }

    /// Adds a path of the framework, and tells whether no route has it.
    #[cfg(feature = "mcp")]
    pub(crate) fn reserve(&mut self, path: &str) -> bool {
        !self.methods.contains_key(path) && self.insert(&Method::POST, path.to_owned())
    }

    /// Tells whether a request of `path` reaches a route.
    pub(crate) fn contain(&self, path: &str) -> bool {
        self.matcher.at(path).is_ok()
    }

    /// Tells whether a request of `path` reaches the route declared as `declared`.
    #[cfg(feature = "mcp")]
    pub(crate) fn lead_to(&self, path: &str, declared: &str) -> bool {
        self.matcher.at(path).is_ok_and(|found| found.value == declared)
    }
}
