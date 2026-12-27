mod declared;
mod value;
mod walk;

use std::collections::{BTreeMap, BTreeSet};

use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{Expr, ExprCall, ExprMethodCall, Pat, Type};

use crate::outline::paths_of;
use crate::place::Place;
use crate::storage::{builds_sessions, opens};
use crate::syntax::{is_storage_call, names, plain};
use declared::Declared;
use value::{bound_name, bound_names, generic, is_project, member, parts};

/// What gives the same value again.
const SAME: [&str; 6] = ["as_ref", "borrow", "clone", "replica", "to_owned", "by_ref"];

/// What a value reaches.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    /// The storage, that a module gives to what opens the tables.
    Storage,
    /// An adapter, or something on the tables that belongs to no domain. Its builders give it back.
    Opener(BTreeSet<String>),
    /// A port, by its methods.
    Port(BTreeSet<String>),
}

/// A line, and what is wrong there.
pub(crate) type Finding = (usize, String);

/// Finds where a file reads the tables by a value whose type it does not name.
pub(crate) fn misuses(place: &Place<'_>, file: &syn::File) -> Vec<Finding> {
    if !place.role.tables.is_given() && place.role.name != "interfaces" {
        return Vec::new();
    }

    let mut reader = Reader { place: place.clone(), known: BTreeMap::new(), found: Vec::new() };
    // The fields may come after the code that reads them.
    Declared(&mut reader).visit_file(file);
    reader.visit_file(file);

    reader.found
}

struct Reader<'project> {
    place: Place<'project>,
    /// What the names of the file hold: a variable, a type parameter, or a field after a dot.
    known: BTreeMap<String, Kind>,
    found: Vec<Finding>,
}

impl Reader<'_> {
    fn resolved(&self, path: &[String]) -> Vec<String> {
        self.place.project.scopes.resolved(&self.place.module, path)
    }

    fn flag(&mut self, node: &impl Spanned, message: String) {
        self.found.push((node.span().start().line, message));
    }

    /// What a value of the type reaches, by the first of the names in it that says so.
    fn kind_of(&self, kind: &Type) -> Option<Kind> {
        paths_of(kind).iter().find_map(|path| self.kind_of_path(path))
    }

    fn kind_of_path(&self, path: &[String]) -> Option<Kind> {
        if let [name] = path
            && let Some(known) = self.known.get(&generic(name))
        {
            return Some(known.clone());
        }

        let found = self.resolved(path);
        let leads = &self.place.project.leads;
        let port = || leads.port(&found).map(|methods| Kind::Port(methods.clone()));

        self.storage(&found).or_else(|| self.opener(&found)).or_else(port)
    }

    fn storage(&self, path: &[String]) -> Option<Kind> {
        let is_storage = opens(path, &self.place.project.scopes.crates) && !builds_sessions(path);

        is_storage.then_some(Kind::Storage)
    }

    fn opener(&self, path: &[String]) -> Option<Kind> {
        let leads = &self.place.project.leads;
        let opener = leads.lead(path).or_else(|| leads.adapter(path))?;

        Some(Kind::Opener(self.place.project.builders(opener)))
    }

    /// What the value of the expression reaches.
    fn held(&self, value: &Expr) -> Option<Kind> {
        match value {
            Expr::Path(path) => self.known.get(&names(&path.path).join("::")).cloned(),
            Expr::MethodCall(call) => self.given_by_method(call),
            Expr::Call(call) => self.given_by_call(call),
            Expr::Field(field) => self.known.get(&member(field)).cloned(),
            other => parts(other).into_iter().find_map(|part| self.held(part)),
        }
    }

    fn given_by_method(&self, call: &ExprMethodCall) -> Option<Kind> {
        if is_storage_call(call) {
            return Some(Kind::Storage);
        }

        self.held(&call.receiver).filter(|kind| kind.gives_itself(&call.method.to_string()))
    }

    fn given_by_call(&self, call: &ExprCall) -> Option<Kind> {
        let Expr::Path(called) = &*call.func else { return None };
        let path = self.resolved(&names(&called.path));

        if is_project(&path) {
            return self.opener(&path).or_else(|| self.answered(&path));
        }

        // `Arc::new` and `Some` hold what they take.
        let holds = path.first().is_none_or(|first| first != "orbel");
        call.args.iter().filter(|_| holds).find_map(|argument| self.held(argument))
    }

    /// What a function of the project answers.
    fn answered(&self, path: &[String]) -> Option<Kind> {
        let project = self.place.project;

        project.answer(path).iter().find_map(|answer| self.storage(answer).or_else(|| self.opener(answer)))
    }

    /// Tells whether what is called takes the storage to open the tables.
    fn takes_storage(&self, called: &Expr) -> bool {
        let Expr::Path(called) = called else { return false };
        let path = self.resolved(&names(&called.path));

        builds_sessions(&path) || self.opener(&path).is_some() || self.place.project.takes_storage(&path)
    }

    /// Remembers what a pattern of one name holds. Another pattern would take the storage apart.
    fn bind(&mut self, pattern: &Pat, kind: Option<Kind>) {
        let bound = bound_name(pattern);

        match (bound, kind) {
            (Some(name), Some(kind)) => drop(self.known.insert(name, kind)),
            (Some(name), None) => drop(self.known.remove(&name)),
            (None, Some(kind)) => self.bind_all(pattern, &kind),
            (None, None) => {}
        }
    }

    fn bind_all(&mut self, pattern: &Pat, kind: &Kind) {
        self.known.extend(bound_names(pattern).into_iter().map(|name| (name, kind.clone())));
    }

    /// Reads a function, whose variables are its own.
    fn function(&mut self, read: impl FnOnce(&mut Self)) {
        let outer = self.known.clone();
        read(self);
        self.known = outer;
    }

    /// Binds what `self` is, when it is a port.
    fn own(&mut self, kind: Option<Kind>) {
        let Some(kind @ Kind::Port(_)) = kind else { return };

        self.known.insert(String::from("self"), kind.clone());
        self.known.insert(generic("Self"), kind);
    }

    /// Binds what the closures take from what holds one of these values: `Some(orders).map(|orders| …)`.
    fn passed<'ast>(&mut self, from: &[&'ast Expr], to: impl IntoIterator<Item = &'ast Expr>) {
        let Some(kind) = from.iter().find_map(|value| self.held(value)) else { return };

        let closures = to.into_iter().filter_map(|value| match value {
            Expr::Closure(closure) => Some(&closure.inputs),
            _ => None,
        });

        closures.flatten().for_each(|input| self.bind_all(input, &kind));
    }

    fn called(&mut self, call: &ExprMethodCall) {
        let method = plain(&call.method);
        let refusal = self.held(&call.receiver).and_then(|kind| kind.refusal(&method));

        if let Some(message) = refusal {
            self.flag(&call.method, message);
        }

        if call.args.iter().any(|argument| self.held(argument) == Some(Kind::Storage)) {
            self.flag(&call.method, given_message());
        }
    }
}

impl Kind {
    /// Tells whether the method gives the same value back.
    fn gives_itself(&self, method: &str) -> bool {
        match self {
            Self::Storage => SAME.contains(&method),
            Self::Opener(builders) => SAME.contains(&method) || builders.contains(method),
            // Its other methods are those of what holds it, such as `unwrap`.
            Self::Port(methods) => !methods.contains(method),
        }
    }

    /// Why the method is not called here.
    fn refusal(&self, method: &str) -> Option<String> {
        let message = if matches!(self, Self::Port(_)) { port_message(method) } else { given_message() };

        (!self.gives_itself(method)).then_some(message)
    }
}

fn given_message() -> String {
    String::from("the storage is only given here, to the service or to the adapter that opens the tables")
}

fn port_message(method: &str) -> String {
    format!("`{method}` is a port on the tables: call a use case of the layer application")
}
