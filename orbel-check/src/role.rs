use std::path::Path;

/// What a file of a domain never uses, by the name of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Role {
    pub(crate) name: &'static str,
    /// The other files of its domain that it never uses.
    files: &'static [&'static str],
    knows_http: bool,
    knows_storage: bool,
}

const ROLES: [Role; 5] = [
    Role { name: "routes", files: &[], knows_http: true, knows_storage: false },
    Role { name: "handlers", files: &["routes"], knows_http: true, knows_storage: false },
    Role {
        name: "params",
        files: &["routes", "handlers", "response", "service"],
        knows_http: false,
        knows_storage: false,
    },
    Role { name: "response", files: &["routes", "handlers", "service"], knows_http: false, knows_storage: false },
    Role { name: "service", files: &["routes", "handlers", "response"], knows_http: false, knows_storage: true },
];
/// The model, and the files that a service adds, such as a query or the client of another API.
const MODEL: Role = Role {
    name: "model",
    files: &["routes", "handlers", "params", "response", "service"],
    knows_http: false,
    knows_storage: true,
};
/// The file that declares the domain, and exports what the others use.
const EXPORTS: Role =
    Role { name: "exports", files: &["handlers", "response"], knows_http: false, knows_storage: false };
/// The files of another domain that no other one uses.
const PRIVATE: [&str; 3] = ["routes", "handlers", "response"];

const HTTP_CRATES: [&str; 6] = ["axum", "http", "hyper", "reqwest", "tower", "tower_http"];
/// The names of `orbel` that are of HTTP.
const HTTP: [&str; 30] = [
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
    "NoContent",
    "Path",
    "Precondition",
    "Problem",
    "Query",
    "Resource",
    "Result",
    "Route",
    "Routes",
    "Session",
    "Sessions",
    "State",
    "StatusCode",
    "Throttle",
    "axum",
    "cors",
    "header",
    "openapi",
    "testing",
];
/// The names of `orbel` that open a table.
const STORAGE: [&str; 5] = ["DatabaseSessions", "Pool", "Storage", "Table", "Transaction"];

/// Where a file of a domain sits: `src/users/service.rs`, or `src/users.rs`.
#[derive(Debug)]
pub(crate) struct Place {
    role: Role,
    domain: String,
}

impl Place {
    /// The place of a file of the repository at `root`. A domain is a module of `src/` whose folder has a `service.rs`
    /// or a `routes.rs`.
    pub(crate) fn of(root: &Path, file: &str) -> Option<Self> {
        let path = Path::new(file).with_extension("");
        let folder = path.parent()?;
        let is_domain = |folder: &Path| {
            folder.parent().is_some_and(|parent| parent.ends_with("src"))
                && ["service.rs", "routes.rs"].iter().any(|name| root.join(folder).join(name).is_file())
        };

        match (is_domain(folder), is_domain(&path)) {
            (true, _) => Some(Self { role: role(&stem(&path)), domain: stem(folder) }),
            (_, true) => Some(Self { role: EXPORTS, domain: stem(&path) }),
            _ => None,
        }
    }

    /// Why the file does not use this path, written in `depth` modules of the file.
    pub(crate) fn refusal(&self, path: &[String], depth: usize) -> Option<String> {
        let refusals = [Self::concern(self.role, path), self.elsewhere(path), self.inside(path, depth)];

        refusals.into_iter().flatten().next()
    }

    /// Refuses HTTP and the storage, whose names come from a crate.
    fn concern(role: Role, path: &[String]) -> Option<String> {
        let refused = |known: bool, is_of: fn(&str, &str) -> bool| {
            let (first, second) = (path.first()?, path.get(1).map(String::as_str).unwrap_or_default());

            (!known && is_of(first, second)).then_some(if first == "orbel" { second } else { first })
        };
        let http = refused(role.knows_http, is_http)
            .map(|name| format!("`{name}` is of HTTP, which is not for the {} of a domain", role.name));

        http.or_else(|| {
            let name = refused(role.knows_storage, is_storage)?;

            Some(format!("`{name}` is storage, which the service of a domain alone uses"))
        })
    }

    /// Refuses what another domain keeps for itself.
    fn elsewhere(&self, path: &[String]) -> Option<String> {
        let [first, domain, name, _, ..] = path else { return None };
        let is_private = first == "crate" && *domain != self.domain && PRIVATE.contains(&name.as_str());

        is_private.then(|| format!("`{domain}::{name}` is the entry of another domain: call its service instead"))
    }

    /// Refuses the files of the domain that the role does not know, and the names that the domain exports: a file names
    /// the one that has them.
    fn inside(&self, path: &[String], depth: usize) -> Option<String> {
        if self.role == EXPORTS {
            return self.refused_file(path.iter().find(|name| *name != "self")?);
        }

        let name = self.own(path, depth)?;
        let is_exported = name.starts_with(|letter: char| letter.is_uppercase() || letter == '*');
        let exported =
            || format!("`{name}` comes from the domain: name the file that has it, such as `super::service`");

        self.refused_file(name).or_else(|| is_exported.then(exported))
    }

    fn refused_file(&self, name: &str) -> Option<String> {
        let is_refused = self.role.files.contains(&name);

        is_refused.then(|| format!("`{name}` is not for the {} of a domain", self.role.name))
    }

    /// The name that a path takes in the domain, if it leads there from a file inside it.
    fn own<'path>(&self, path: &'path [String], depth: usize) -> Option<&'path str> {
        let from_crate = path.strip_prefix([String::from("crate"), self.domain.clone()].as_slice());
        let from_file = || path.strip_prefix(vec![String::from("super"); depth + 1].as_slice());
        let name = from_crate.or_else(from_file)?.first()?;

        (name != "super").then_some(name)
    }
}

fn is_http(first: &str, second: &str) -> bool {
    HTTP_CRATES.contains(&first) || (first == "orbel" && HTTP.contains(&second))
}

/// A model still derives `sqlx::FromRow`.
fn is_storage(first: &str, second: &str) -> bool {
    (first == "orbel" && STORAGE.contains(&second)) || (first == "sqlx" && second != "FromRow")
}

fn role(name: &str) -> Role {
    ROLES.into_iter().find(|role| role.name == name).unwrap_or(MODEL)
}

fn stem(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use super::Place;
    use crate::scratch;

    #[test]
    fn knows_the_role_of_a_file() -> Result<(), Box<dyn Error>> {
        let root = scratch::folder("roles")?;
        fs::create_dir_all(root.join("src/users"))?;
        fs::write(root.join("src/users/service.rs"), "")?;
        let role = |file| Place::of(&root, file).map(|place| place.role.name);

        assert_eq!(role("src/users/handlers.rs"), Some("handlers"));
        assert_eq!(role("src/users/user.rs"), Some("model"));
        assert_eq!(role("src/users.rs"), Some("exports"));
        assert_eq!(role("src/orders.rs"), None);
        assert_eq!(role("src/main.rs"), None);
        assert_eq!(role("users/service.rs"), None);
        Ok(())
    }
}
