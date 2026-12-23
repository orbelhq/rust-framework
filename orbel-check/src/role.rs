/// What a file of a project never uses, by its name or by its layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Role {
    pub(crate) name: &'static str,
    /// The other files and layers of its domain that it never uses.
    pub(crate) never: &'static [&'static str],
    knows_http: bool,
    knows_storage: bool,
    reach: Reach,
}

/// How far from the domain a file goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// It reaches the system: a file, the network, the runtime or the cache.
    System,
    /// It reaches the system by the ports of the domain.
    Ports,
    /// It uses nothing but itself and what computes in the standard library.
    Nothing,
}

/// A role that knows neither HTTP nor the storage.
const PLAIN: Role = Role { name: "", never: &[], knows_http: false, knows_storage: false, reach: Reach::System };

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
    Role {
        name: "domain",
        never: &["application", "infrastructure", "http", "module"],
        reach: Reach::Nothing,
        ..PLAIN
    },
    Role { name: "application", never: &["infrastructure", "http", "module"], reach: Reach::Ports, ..PLAIN },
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

/// The names of the standard library, of which `core` and `alloc` are parts.
const STANDARD: [&str; 3] = ["std", "core", "alloc"];
/// The modules of the standard library that reach the network, a file or the environment.
const OUTSIDE: [&str; 7] = ["env", "fs", "io", "net", "os", "process", "thread"];
/// What `std::time` holds that reads the clock of the computer: a pure domain takes the time from its caller.
const CLOCKS: [&str; 4] = ["Instant", "SystemTime", "UNIX_EPOCH", "*"];
/// The crate that a pure domain may name: it writes the `Display` of an error when the domain is compiled, and leaves
/// nothing in the program.
const DERIVES: &str = "thiserror";
/// The names of `orbel` that reach a file.
const FILES_OF_ORBEL: [&str; 2] = ["Cache", "Uploads"];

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

        if self.is_pure() {
            return outside(path, dependencies).map(|reached| impure(&reached));
        }

        let http = (!self.knows_http && is_http(first, second))
            .then(|| format!("`{named}` is of HTTP, which is not for {}", self.who()));

        http.or_else(|| self.refused_storage(first, second).then(|| storage_message(named)))
            .or_else(|| self.refused_system(first, second))
    }

    /// Tells whether it uses nothing but itself and what computes.
    pub(crate) fn is_pure(self) -> bool {
        self.reach == Reach::Nothing
    }

    /// Why a use case does not reach the system by this path: a port of the domain does, that the infrastructure has.
    fn refused_system(self, first: &str, second: &str) -> Option<String> {
        let reached = system(first, second).filter(|_| self.reach == Reach::Ports)?;

        Some(format!("`{reached}` is not for {}: the infrastructure reaches the system", self.who()))
    }

    fn refused_storage(self, first: &str, second: &str) -> bool {
        !self.knows_storage && is_storage(first, second)
    }
}

fn storage_message(name: &str) -> String {
    format!("`{name}` is storage, which only the service or the infrastructure of a domain uses")
}

/// Why a pure domain does not use a module or a crate.
pub(crate) fn impure(name: &str) -> String {
    format!("`{name}` is not for the layer domain, which uses only itself and what computes")
}

/// What a path of a pure domain leaves it for: a dependency, or what the standard library does outside.
fn outside(path: &[String], dependencies: &[String]) -> Option<String> {
    let (first, inner) = path.split_first()?;

    if STANDARD.contains(&first.as_str()) {
        return reached(inner).map(|module| format!("{first}::{module}"));
    }

    dependencies.iter().find(|name| *name == first && *name != DERIVES).cloned()
}

/// What a path of the standard library reaches beside computing, after `std`. `std::time` alone gives its clocks too.
fn reached(path: &[String]) -> Option<String> {
    let (module, inner) = path.split_first()?;

    if module == "time" {
        return clock(inner.first());
    }

    OUTSIDE.contains(&module.as_str()).then(|| module.clone())
}

/// The clock that a name of `std::time` gives, or the whole module, which `use std::time::{self}` names too.
fn clock(name: Option<&String>) -> Option<String> {
    let Some(name) = name.filter(|name| *name != "self") else { return Some(String::from("time")) };

    CLOCKS.contains(&name.as_str()).then(|| format!("time::{name}"))
}

/// What a path reaches of the system.
fn system(first: &str, second: &str) -> Option<String> {
    match first {
        "tokio" => Some(String::from("tokio")),
        "orbel" => FILES_OF_ORBEL.contains(&second).then(|| second.to_owned()),
        _ => (STANDARD.contains(&first) && second != "io" && OUTSIDE.contains(&second))
            .then(|| format!("{first}::{second}")),
    }
}

fn is_http(first: &str, second: &str) -> bool {
    HTTP_CRATES.contains(&first) || (first == "orbel" && HTTP.contains(&second))
}

/// A model still derives `sqlx::FromRow`.
fn is_storage(first: &str, second: &str) -> bool {
    (first == "orbel" && STORAGE.contains(&second)) || (first == "sqlx" && second != "FromRow")
}
