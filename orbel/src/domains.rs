use std::collections::BTreeMap;

use crate::app::App;
use crate::router::{Route, RouteError, Routes};

/// A domain of an API, with its entries: the functions that give its routes, by the version from which each one
/// answers. [`project!`](crate::project) writes those of a project.
#[derive(Debug, Clone)]
pub struct Domain {
    name: &'static str,
    entries: BTreeMap<u32, fn(&App) -> Routes>,
}

impl Domain {
    /// A domain that has no entry yet.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self { name, entries: BTreeMap::new() }
    }

    /// Answers with these routes in this version, and in each later one until the next entry.
    #[must_use]
    pub fn entry(mut self, version: u32, routes: fn(&App) -> Routes) -> Self {
        self.entries.insert(version, routes);
        self
    }

    /// The names of the entries whose version comes after the last one, such as `users::routes_v2`.
    fn pending(&self, last: u32) -> impl Iterator<Item = String> {
        let versions = self.entries.keys().filter(move |version| **version > last);

        versions.map(|version| format!("{}::routes_v{version}", self.name))
    }

    /// The routes of each entry up to the last version, called once whatever the versions that it serves.
    fn opened(&self, app: &App, last: u32) -> BTreeMap<u32, Routes> {
        self.entries.range(..=last).map(|(version, routes)| (*version, routes(app))).collect()
    }
}

/// The versions of an API.
#[derive(Debug)]
pub(crate) struct Versions {
    /// The last one that is open.
    last: u32,
    /// The last one that a line names.
    named: u32,
    /// Whether the API serves domains, in every version from the first to the last.
    has_domains: bool,
    /// The entries of the domains whose version is not open.
    pub(crate) pending: Vec<String>,
}

impl Default for Versions {
    fn default() -> Self {
        Self { last: 1, named: 1, has_domains: false, pending: Vec::new() }
    }
}

impl Versions {
    pub(crate) fn name(&mut self, version: u32) {
        self.named = self.named.max(version);
    }

    /// Refuses a version that the domains would not answer in.
    pub(crate) const fn check(&self) -> Result<(), RouteError> {
        if self.has_domains && self.named > self.last { Err(RouteError::Closed(self.named)) } else { Ok(()) }
    }
}

impl App {
    /// Opens the versions of the domains, from 1 to `last`: `/v1` and `/v2` for `versions(2)`, and `/v1` alone without
    /// it. A domain that has no entry for a version answers in it as in the one before.
    #[must_use]
    pub const fn versions(mut self, last: u32) -> Self {
        self.versions.last = last;
        self
    }

    /// Serves each domain in every version that is open, in this order: the entry of the version, or else the last one
    /// before it. The macro [`project!`](crate::project) calls it, after what the project adds.
    #[must_use]
    pub fn domains(mut self, domains: impl IntoIterator<Item = Domain>) -> Self {
        let last = self.versions.last;
        let domains: Vec<Domain> = domains.into_iter().collect();
        let opened: Vec<_> = domains.iter().map(|domain| domain.opened(&self, last)).collect();

        for version in 1..=last {
            let served = opened.iter().filter_map(|entries| entries.range(..=version).next_back());
            self.routes.extend(served.flat_map(|(_, routes)| under(version, routes.clone())));
        }

        self.versions.pending.extend(domains.iter().flat_map(|domain| domain.pending(last)));
        self.versions.has_domains = true;
        self
    }
}

/// The routes under the path of a version, `/v2`.
pub(crate) fn under(version: u32, routes: Routes) -> impl Iterator<Item = Route> {
    let prefix = format!("/v{version}");

    routes.guarded().map(move |route| route.under(&prefix))
}
