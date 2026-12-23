use std::fs;
use std::path::{Component, Path};

use toml::Table;

use crate::role::{EXPORTS, LIST, MIDDLEWARE, Role, START, impure};

/// The files that make a module of `src/` a domain: flat, or in layers.
const ENTRIES: [&str; 3] = ["routes.rs", "service.rs", "module.rs"];
/// What a domain keeps for itself: another one calls its service or its use cases.
const PRIVATE: [&str; 6] = ["routes", "handlers", "response", "module", "infrastructure", "http"];

/// Where a file of a project sits: `src/users/service.rs`, `src/orders/http/handlers.rs` or `src/bootstrap/app.rs`.
#[derive(Debug)]
pub(crate) struct Place {
    role: Role,
    /// Its names in the crate: `users::service`.
    module: Vec<String>,
    /// The domains of the project.
    domains: Vec<String>,
    /// The crates that the project depends on.
    dependencies: Vec<String>,
}

impl Place {
    /// The place of a file of the repository at `root`, none for a file that no rule is about.
    pub(crate) fn of(root: &Path, file: &str) -> Option<Self> {
        let module = module(file)?;
        let domains = domains(&root.join("src"));
        let role = role(&module, &domains)?;

        Some(Self { role, module, domains, dependencies: dependencies(root) })
    }

    /// Why the file does not use this path, written in `depth` modules of the file.
    pub(crate) fn refusal(&self, path: &[String], depth: usize) -> Option<String> {
        let found = self.absolute(path, depth);

        self.role.concern(path, &self.dependencies).or_else(|| {
            let (domain, inner) = found.as_deref()?.split_first()?;

            if self.module.first() == Some(domain) {
                self.inside(inner.first()?)
            } else {
                self.elsewhere(domain, inner)
            }
        })
    }

    /// The names of a path from the root of the crate, unless it starts with a crate or a name of the file.
    fn absolute(&self, path: &[String], depth: usize) -> Option<Vec<String>> {
        let within = path.iter().take_while(|name| *name == "self").count();
        let above = path.iter().skip(within).take_while(|name| *name == "super").count();
        let mut around = [self.module.clone(), vec![String::from("mod"); depth]].concat();
        around.truncate(around.len().saturating_sub(above));

        match path.first()?.as_str() {
            "crate" => Some(path.iter().skip(1).cloned().collect()),
            "self" | "super" => Some(around.into_iter().chain(path.iter().skip(within + above).cloned()).collect()),
            _ if self.role == EXPORTS => Some([around.as_slice(), path].concat()),
            // It names a domain that it imported.
            _ => (self.role == LIST).then(|| path.to_vec()),
        }
    }

    /// Refuses the files and the layers of its domain that the role does not know, and the names that the domain
    /// exports: a file names the one that has them.
    fn inside(&self, name: &str) -> Option<String> {
        if self.role.never.contains(&name) {
            return Some(format!("`{name}` is not for {}", self.role.who()));
        }

        let is_exported = name.starts_with(|letter: char| letter.is_uppercase() || letter == '*');
        let exported =
            || format!("`{name}` comes from the domain: name the file that has it, such as `super::service`");

        (is_exported && self.role != EXPORTS).then(exported)
    }

    /// Refuses what another domain keeps for itself, and all of it to a pure domain.
    fn elsewhere(&self, domain: &str, inner: &[String]) -> Option<String> {
        if self.role.is_pure() {
            return Some(impure(domain));
        }

        let (name, rest) = inner.split_first()?;

        if self.role == LIST {
            return self.unlisted(domain, name, rest);
        }

        if self.role == MIDDLEWARE {
            return self.shared(domain);
        }

        (PRIVATE.contains(&name.as_str()) && !rest.is_empty())
            .then(|| format!("`{domain}::{name}` is the entry of another domain: call its service instead"))
    }

    /// Refuses a domain to what holds for all of them.
    fn shared(&self, domain: &str) -> Option<String> {
        let is_domain = self.domains.iter().any(|known| known == domain);

        is_domain.then(|| format!("`{domain}` is not for a middleware of the API: it uses HTTP and the core"))
    }

    /// Refuses what the list of the domains does not need.
    fn unlisted(&self, domain: &str, name: &str, rest: &[String]) -> Option<String> {
        let is_domain = self.domains.iter().any(|known| known == domain);

        (is_domain && (name != "routes" || !rest.is_empty()))
            .then(|| format!("`{domain}::{name}` is not for the list of the domains: it takes `{domain}::routes`"))
    }
}

/// The role of a file by its names in the crate, none for one that no rule is about.
fn role(module: &[String], domains: &[String]) -> Option<Role> {
    let names: Vec<&str> = module.iter().map(String::as_str).collect();

    match names.as_slice() {
        ["bootstrap", "routes"] => Some(LIST),
        ["bootstrap", "middleware", ..] => Some(MIDDLEWARE),
        ["bootstrap", _, ..] | ["database", "seeds", ..] => Some(START),
        _ => domains.contains(module.first()?).then(|| Role::of(module)),
    }
}

/// The names of a file of `src/` in its crate: `users::service` for `src/users/service.rs`.
fn module(file: &str) -> Option<Vec<String>> {
    let path = Path::new(file).with_extension("");
    let names = path.strip_prefix("src").ok()?.components().map(text).collect();

    Some(names)
}

fn text(part: Component<'_>) -> String {
    part.as_os_str().to_string_lossy().into_owned()
}

/// The modules of `src/` that are domains.
fn domains(source: &Path) -> Vec<String> {
    let entries = fs::read_dir(source).into_iter().flatten().flatten();
    let folders = entries.filter(|entry| ENTRIES.iter().any(|name| entry.path().join(name).is_file()));

    folders.map(|folder| folder.file_name().to_string_lossy().into_owned()).filter(|name| name != "bootstrap").collect()
}

/// The names in the code of the crates that the manifest at `root` lists.
fn dependencies(root: &Path) -> Vec<String> {
    let manifest = fs::read_to_string(root.join("Cargo.toml")).ok().and_then(|text| text.parse::<Table>().ok());
    let listed = manifest.as_ref().and_then(|manifest| manifest.get("dependencies")?.as_table());

    listed.into_iter().flat_map(Table::keys).map(|name| name.replace('-', "_")).collect()
}
