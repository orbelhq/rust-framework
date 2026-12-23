/// What a file of a project never uses, by its name or by its layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Role {
    pub(crate) name: &'static str,
    /// The other files and layers of its domain that it never uses.
    pub(crate) never: &'static [&'static str],
    knows_http: bool,
    knows_storage: bool,
    /// Tells whether it uses nothing but itself and what computes in the standard library.
    pub(crate) is_pure: bool,
    /// The modules of the standard library that it leaves to the infrastructure.
    system: &'static [&'static str],
}

/// A role that knows neither HTTP nor the storage.
const PLAIN: Role = Role { name: "", never: &[], knows_http: false, knows_storage: false, is_pure: false, system: &[] };

/// The files of a flat domain.
const FILES: [Role; 5] = [
    Role { name: "routes", knows_http: true, ..PLAIN },
    Role { name: "handlers", never: &["routes"], knows_http: true, ..PLAIN },
    Role { name: "params", never: &["routes", "handlers", "response", "service"], ..PLAIN },
    Role { name: "response", never: &["routes", "handlers", "service"], ..PLAIN },
    Role { name: "service", never: &["routes", "handlers", "response"], knows_storage: true, ..PLAIN },
];
/// The model, and the files that a service adds, such as a query or the client of another API.
const MODEL: Role = Role {
    name: "model",
    never: &["routes", "handlers", "params", "response", "service"],
    knows_storage: true,
    ..PLAIN
};
/// The layers of a domain, and the module that binds them.
const LAYERS: [Role; 5] = [
    Role { name: "domain", never: &["application", "infrastructure", "http", "module"], is_pure: true, ..PLAIN },
    Role { name: "application", never: &["infrastructure", "http", "module"], system: &SYSTEM, ..PLAIN },
    Role { name: "infrastructure", never: &["http", "module"], knows_http: true, knows_storage: true, ..PLAIN },
    Role { name: "http", never: &["infrastructure", "module"], knows_http: true, ..PLAIN },
    Role { name: "module", knows_http: true, knows_storage: true, ..PLAIN },
];
/// The file that declares the domain, and exports what the others use.
pub(crate) const EXPORTS: Role =
    Role { name: "exports", never: &["handlers", "response", "infrastructure", "http"], ..PLAIN };
/// `src/bootstrap/routes.rs`, the list of the domains.
pub(crate) const LIST: Role = Role { name: "list", knows_http: true, ..PLAIN };
/// A middleware of `src/bootstrap/middleware/`, which holds for every domain.
pub(crate) const MIDDLEWARE: Role = Role { name: "middleware", knows_http: true, ..PLAIN };
/// What starts the API, and the seeds: they use a domain as another one does.
pub(crate) const START: Role = Role { name: "start", knows_http: true, knows_storage: true, ..PLAIN };

/// The modules of the standard library that reach the network, a file or the environment.
const OUTSIDE: [&str; 7] = ["env", "fs", "io", "net", "os", "process", "thread"];

/// Those that a use case leaves to the infrastructure.
const SYSTEM: [&str; 5] = ["env", "fs", "net", "os", "process"];

const HTTP_CRATES: [&str; 6] = ["axum", "http", "hyper", "reqwest", "tower", "tower_http"];
/// The names of `orbel` that are of HTTP.
const HTTP: [&str; 37] = [
    "Accepted",
    "Actor",
    "Answer",
    "Api",
    "App",
    "ClientIp",
    "Created",
    "Form",
    "HeaderMap",
    "HeaderName",
    "HeaderValue",
    "Json",
    "Method",
    "Middleware",
    "NoContent",
    "Path",
    "Precondition",
    "Problem",
    "Query",
    "RateCounter",
    "Resource",
    "Result",
    "Route",
    "RouteError",
    "Routes",
    "Session",
    "SessionStore",
    "Sessions",
    "State",
    "StatusCode",
    "Throttle",
    "Versioned",
    "axum",
    "cors",
    "header",
    "openapi",
    "testing",
];
/// The names of `orbel` that open a table.
const STORAGE: [&str; 5] = ["DatabaseSessions", "Pool", "Storage", "Table", "Transaction"];

impl Role {
    /// The role of a file in its domain: that of its layer, or that of its name.
    pub(crate) fn of(module: &[String]) -> Self {
        let Some(name) = module.get(1) else { return EXPORTS };
        let known = LAYERS.into_iter().chain(FILES).find(|role| role.name == name);

        known.unwrap_or(MODEL)
    }

    /// Who the role is, in a message.
    pub(crate) fn who(self) -> String {
        if LAYERS.contains(&self) {
            format!("the layer {}", self.name)
        } else {
            format!("the {} of a domain", self.name)
        }
    }

    /// Why the role does not use this path of a crate: `dependencies` are those of the project.
    pub(crate) fn concern(self, path: &[String], dependencies: &[String]) -> Option<String> {
        let (first, second) = (path.first()?, path.get(1).map(String::as_str).unwrap_or_default());
        let named = if first == "orbel" { second } else { first };

        if self.is_pure {
            let reached = outside(first, second, dependencies)?;
            return Some(format!("`{reached}` is not for the layer domain, which uses only itself and what computes"));
        }

        let system = (first == "std" && self.system.contains(&second))
            .then(|| format!("`std::{second}` is not for {}: the infrastructure reaches the system", self.who()));
        let http = || {
            self.refused_http(first, second).then(|| format!("`{named}` is of HTTP, which is not for {}", self.who()))
        };

        system.or_else(http).or_else(|| self.refused_storage(first, second).then(|| storage_message(named)))
    }

    fn refused_http(self, first: &str, second: &str) -> bool {
        !self.knows_http && is_http(first, second)
    }

    fn refused_storage(self, first: &str, second: &str) -> bool {
        !self.knows_storage && is_storage(first, second)
    }
}

fn storage_message(name: &str) -> String {
    format!("`{name}` is storage, which only the service or the infrastructure of a domain uses")
}

/// What a path of a pure domain leaves it for: a dependency, or what the standard library does outside.
fn outside(first: &str, second: &str, dependencies: &[String]) -> Option<String> {
    if first == "std" && OUTSIDE.contains(&second) {
        return Some(format!("std::{second}"));
    }

    dependencies.iter().find(|name| *name == first).cloned()
}

fn is_http(first: &str, second: &str) -> bool {
    HTTP_CRATES.contains(&first) || (first == "orbel" && HTTP.contains(&second))
}

/// A model still derives `sqlx::FromRow`.
fn is_storage(first: &str, second: &str) -> bool {
    (first == "orbel" && STORAGE.contains(&second)) || (first == "sqlx" && second != "FromRow")
}
