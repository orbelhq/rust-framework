use std::fs;
use std::path::{Component, Path};

use crate::project::Project;
use crate::role::{EXPORTS, LIST, MIDDLEWARE, Role, SEEDS, SETTINGS, START, Tables, impure, storage_message};

/// The files that make a module of `src/` a domain: flat, or in layers.
const ENTRIES: [&str; 3] = ["routes.rs", "service.rs", "module.rs"];
/// What a domain keeps for itself: another one calls its service or its use cases.
const PRIVATE: [&str; 7] = ["routes", "jobs", "handlers", "response", "module", "infrastructure", "http"];
/// What the list of the domains takes of each one.
const LISTED: [&str; 2] = ["routes", "jobs"];
/// Where a file of a project sits: `src/users/service.rs`, `src/orders/http/handlers.rs` or `src/bootstrap/app.rs`.
#[derive(Debug, Clone)]
pub(crate) struct Place<'project> {
    pub(crate) project: &'project Project,
    pub(crate) role: Role,
    /// Its names in the crate, with the modules written in the file: `users::service`.
    pub(crate) module: Vec<String>,
}

impl<'project> Place<'project> {
    /// The place of a file of the project, none for a file that no rule is about.
    pub(crate) fn of(project: &'project Project, file: &str) -> Option<Self> {
        let module = module(file)?;
        let mut role = role(&module, &project.domains)?;
        role.tables = project.tables(&module, role.tables);

        Some(Self { project, role, module })
    }

    /// Why the file does not use this path. What an import that is refused brings is refused once, where it is
    /// imported.
    pub(crate) fn refusal(&self, path: &[String]) -> Option<String> {
        let import = self.project.scopes.import(&self.module, path);

        if import.is_some_and(|import| import != path && self.refusal(import).is_some()) {
            return None;
        }

        let found = self.project.scopes.rooted(&self.module, path);

        self.structure(&found).or_else(|| self.reached(path))
    }

    /// Why the path of a name alone is refused: a glob brings it, as no import shows it.
    pub(crate) fn refusal_of_name(&self, name: &[String]) -> Option<String> {
        let is_unseen = self.project.scopes.is_by_glob(&self.module, name);

        // What the file imports is for its other types.
        if self.role.tables == Tables::Mapped { self.reached(name) } else { is_unseen.then(|| self.refusal(name))? }
    }

    /// Why the file does not call the macro of this name.
    pub(crate) fn refusal_of_macro(&self, name: &str) -> Option<String> {
        let is_led = !self.role.tables.is_opened() && self.project.leads_by_macro(name);

        is_led.then(|| led_message(&[name.to_owned()]))
    }

    /// Why the file does not ask the application for its storage.
    pub(crate) fn refusal_of_storage(&self) -> Option<String> {
        let is_closed = matches!(self.role.tables, Tables::Closed | Tables::Mapped);

        is_closed.then(|| storage_message("storage()"))
    }

    /// The place of the code of this type: a model, or a type of a file that opens no table, opens none elsewhere.
    pub(crate) fn of_type(&self, kind: &[String]) -> Self {
        let mut place = self.clone();

        if place.role.tables.is_opened() && self.project.is_closed(&self.module, kind) {
            place.role.tables = Tables::Mapped;
        }

        place
    }

    /// Why the file does not use what the path is in the end: something of a crate, or what leads to the tables.
    fn reached(&self, path: &[String]) -> Option<String> {
        let found = self.project.scopes.resolved(&self.module, path);

        self.role
            .concern(&found, &self.project.scopes.crates)
            .or_else(|| self.led(&found))
            .or_else(|| self.led_by_glob(&found))
    }

    /// Refuses the glob that brings a trait whose methods open the tables, which the code calls without its name.
    fn led_by_glob(&self, path: &[String]) -> Option<String> {
        let from = path.strip_suffix(&[String::from("*")])?;

        self.project.led_by_glob(from).and_then(|lead| self.led(lead))
    }

    /// Refuses what leads to the tables to all but the service of its domain, and what that uses.
    fn led(&self, path: &[String]) -> Option<String> {
        let lead = self.project.leads.lead(path)?;

        (!self.builds(lead) && !self.opens(lead)).then(|| led_message(lead))
    }

    /// Tells whether the file builds this: it belongs to no domain, and is no trait, whose methods open the tables.
    fn builds(&self, lead: &[String]) -> bool {
        let is_built = self.role.tables.is_given() && self.project.domain(lead).is_none();

        is_built && !self.project.is_led_trait(lead)
    }

    /// Tells whether the file opens the tables by this, which is of its domain or of none.
    fn opens(&self, lead: &[String]) -> bool {
        let domain = self.project.domain(lead);

        self.role.tables.is_opened() && (domain.is_none() || domain == self.module.first())
    }

    /// Refuses what the files and the domains keep for themselves, whatever they export again.
    fn structure(&self, path: &[String]) -> Option<String> {
        // `use crate::users::{self}` names the domain.
        let named = path.strip_suffix(&[String::from("self")]).unwrap_or(path);
        let (domain, inner) = named.strip_prefix(&[String::from("crate")])?.split_first()?;

        if self.module.first() == Some(domain) { self.inside(inner.first()?) } else { self.elsewhere(domain, inner) }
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

        if [MIDDLEWARE, SETTINGS].contains(&self.role) {
            return self.shared(domain, inner);
        }

        (PRIVATE.contains(&name.as_str()) && !rest.is_empty())
            .then(|| format!("`{domain}::{name}` is the entry of another domain: call its service instead"))
    }

    /// Refuses a domain to what holds for all of them, but for the errors that the start of the API answers.
    fn shared(&self, domain: &str, inner: &[String]) -> Option<String> {
        let is_domain = self.project.domains.iter().any(|known| known == domain);
        let is_error = self.role == SETTINGS && inner.iter().any(|name| name.ends_with("Error"));
        let whose = if self.role == SETTINGS { "the settings" } else { "a middleware" };

        (is_domain && !is_error).then(|| format!("`{domain}` is not for {whose} of the API: it uses HTTP and the core"))
    }

    /// Refuses what the list of the domains does not need.
    fn unlisted(&self, domain: &str, name: &str, rest: &[String]) -> Option<String> {
        let is_domain = self.project.domains.iter().any(|known| known == domain);

        (is_domain && !(LISTED.contains(&name) && rest.is_empty()))
            .then(|| format!("`{domain}::{name}` is not for the list of the domains: it takes `{domain}::routes`"))
    }
}

fn led_message(lead: &[String]) -> String {
    let name = lead.last().map(String::as_str).unwrap_or_default();

    format!("`{name}` leads to the tables, which only the service of its domain uses: call the service")
}

/// The role of a file by its names in the crate, none for one that no rule is about.
pub(crate) fn role(module: &[String], domains: &[String]) -> Option<Role> {
    let Some((first, inner)) = module.split_first() else { return Some(START) };
    let inner: Vec<&str> = inner.iter().map(String::as_str).collect();

    match first.as_str() {
        "bootstrap" => Some(bootstrap(&inner)),
        "database" => (inner.first() == Some(&"seeds")).then_some(SEEDS),
        "bin" => Some(START),
        _ => domains.contains(first).then(|| Role::of(module)),
    }
}

/// The role of a file of `src/bootstrap/`, or of `src/bootstrap.rs`.
fn bootstrap(inner: &[&str]) -> Role {
    match inner {
        [] => START,
        ["routes"] => LIST,
        ["middleware", ..] => MIDDLEWARE,
        _ => SETTINGS,
    }
}

/// The names of a file of `src/` in its crate: `users::service` for `src/users/service.rs`.
pub(crate) fn module(file: &str) -> Option<Vec<String>> {
    let path = Path::new(file).with_extension("");
    let names: Vec<String> = path.strip_prefix("src").ok()?.components().map(text).collect();
    let is_root = matches!(names.as_slice(), [name] if name == "lib" || name == "main");

    Some(if is_root { Vec::new() } else { names })
}

fn text(part: Component<'_>) -> String {
    part.as_os_str().to_string_lossy().into_owned()
}

/// The modules of `src/` that are domains.
pub(crate) fn domains(source: &Path) -> Vec<String> {
    let entries = fs::read_dir(source).into_iter().flatten().flatten();
    let folders = entries.filter(|entry| ENTRIES.iter().any(|name| entry.path().join(name).is_file()));

    folders.map(|folder| folder.file_name().to_string_lossy().into_owned()).filter(|name| name != "bootstrap").collect()
}
