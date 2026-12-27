use std::path::Path;

use proc_macro2::Ident;
use syn::visit::Visit;
use syn::{Attribute, Block, Expr, ItemMacro, Signature};

use super::Checker;
use super::attributes::{derived, refusals};
use crate::condition::is_without_feature;
use crate::exposed::exposures;
use crate::held::misuses;
use crate::macros::{Rule, rules};
use crate::meter;
use crate::names;
use crate::place::Place;
use crate::role::storage_message;
use crate::signature;
use crate::syntax::plain;
use crate::violation::Violation;

/// Parameters of a function, as [`signature::parameters`] counts them.
const MAX_PARAMETERS: usize = 3;
/// Macros whose content the strict rules cannot read.
const OPAQUE_MACROS: [&str; 2] = ["macro_rules", "include"];
/// Lines of a file.
const MAX_FILE_LINES: usize = 300;
/// Characters of a line.
const MAX_LINE_CHARACTERS: usize = 120;

impl Checker<'_, '_> {
    pub(super) fn flag(&mut self, line: usize, message: String) {
        self.found.push(Violation { path: self.path.to_owned(), line, message });
    }

    /// Accepts the condition of an empty trait or implementation that stands in for that of a feature: read here, its
    /// attribute is not read again.
    pub(super) fn twin(&mut self, attributes: &[Attribute], is_empty: bool) {
        let accepted = attributes.iter().filter(|attribute| is_empty && is_without_feature(attribute));

        self.attributes.extend(accepted.map(|attribute| attribute.pound_token.span.start()));
    }

    /// The length of the file and of its lines.
    pub(super) fn layout(&mut self, text: &str) {
        let long_lines = text.lines().enumerate().filter(|(_, line)| line.chars().count() > MAX_LINE_CHARACTERS);
        let breaches: Vec<usize> = long_lines.map(|(index, _)| index + 1).collect();

        for line in breaches {
            self.flag(line, format!("the line is over the limit of {MAX_LINE_CHARACTERS} characters"));
        }

        let lines = text.lines().count();

        if lines > MAX_FILE_LINES {
            self.flag(lines, format!("{lines} lines is over the limit of {MAX_FILE_LINES} lines of a file"));
        }
    }

    pub(super) fn name(&mut self, ident: &Ident) {
        if let Some(word) = names::vague_word(&ident.to_string()) {
            self.flag(ident.span().start().line, format!("`{ident}` uses the vague word `{word}`: name the role"));
        }
    }

    /// The former folder of a layer.
    pub(super) fn folder(&mut self) {
        if let Some(message) = self.place.as_ref().and_then(Place::misplaced) {
            self.flag(1, message.to_owned());
        }
    }

    /// The name of a target that Cargo finds by itself, such as `tests/utils.rs`, which no `mod` names.
    pub(super) fn target(&mut self) {
        let name = Path::new(self.path).file_stem().unwrap_or_default().to_string_lossy();

        if let Some(word) = names::vague_word(&name).filter(|_| self.is_crate_root) {
            self.flag(1, format!("the file `{name}` uses the vague word `{word}`: name the role"));
        }
    }

    /// The name of an item: rustc says nothing of an unused one whose name starts with an underscore.
    pub(super) fn declared(&mut self, ident: &Ident) {
        self.name(ident);

        if ident != "_" && ident.to_string().starts_with('_') {
            self.flag(ident.span().start().line, format!("`{ident}` hides an unused item: use it or delete it"));
        }
    }

    /// A name chosen here, not imposed by the trait that an impl block implements.
    pub(super) fn own_name(&mut self, ident: &Ident) {
        if !self.trait_impl {
            self.declared(ident);
        }
    }

    pub(super) fn function(&mut self, signature: &Signature, body: &Block) {
        self.breaches(&signature.ident, &meter::breaches(body, signature::lists_routes(signature)));
    }

    /// The rules of a `macro_rules!`, each measured as a function, or none when one of them cannot be read. A file of a
    /// domain has none: a path made of the names that it takes would pass its role.
    pub(super) fn macro_rules(&mut self, node: &ItemMacro) -> Option<Vec<Rule>> {
        let name = node.ident.as_ref()?;
        let rules = rules(node.mac.tokens.clone()).filter(|_| self.place.is_none())?;
        self.declared(name);

        for rule in &rules {
            rule.names.iter().for_each(|taken| self.name(taken));
            self.breaches(name, &meter::breaches(&rule.body, false));
        }

        Some(rules)
    }

    /// The value of a constant, whose closures are functions.
    pub(super) fn value(&mut self, name: &Ident, value: &Expr) {
        self.breaches(name, &meter::value_breaches(value));
    }

    fn breaches(&mut self, name: &Ident, breaches: &[String]) {
        for breach in breaches {
            self.flag(name.span().start().line, format!("`{name}`: {breach}"));
        }
    }

    /// The parameters of a function. Those of an `impl` of a trait are imposed.
    pub(super) fn parameters(&mut self, signature: &Signature) {
        let count = signature::parameters(signature);

        if count > MAX_PARAMETERS && !self.trait_impl {
            let name = &signature.ident;
            let message = format!("`{name}`: parameters {count} is over the limit of {MAX_PARAMETERS}");
            self.flag(name.span().start().line, message);
        }
    }

    /// A path that the file imports or writes.
    pub(super) fn used(&mut self, path: &[String], line: usize) {
        let refusal = self.place.as_ref().and_then(|place| place.refusal(path));

        self.refused(refusal, line);
    }

    /// A name alone, which only a glob brings unseen.
    pub(super) fn used_name(&mut self, name: &[String], line: usize) {
        let refusal = self.place.as_ref().and_then(|place| place.refusal_of_name(name));
        self.refused(refusal, line);
    }

    /// The call of a macro, which may be one of the project.
    pub(super) fn expanded(&mut self, name: &str, line: usize) {
        let refusal = self.place.as_ref().and_then(|place| place.refusal_of_macro(name));
        self.refused(refusal, line);
    }

    /// The call of `app.storage()`.
    pub(super) fn asked(&mut self, line: usize) {
        let refusal = self.place.as_ref().and_then(Place::refusal_of_storage);
        self.refused(refusal, line);
    }

    /// `<App>::storage`, which a module writes `app.storage()`.
    pub(super) fn named_storage(&mut self, line: usize) {
        let refusal = self.place.as_ref().filter(|place| !place.role.tables.is_opened());
        self.refused(refusal.map(|_| storage_message("storage")), line);
    }

    fn refused(&mut self, refusal: Option<String>, line: usize) {
        if let Some(message) = refusal {
            self.flag(line, message);
        }
    }

    /// The whole file: its lines, then what its values and its signatures give.
    pub(super) fn file(&mut self, file: &syn::File) {
        self.visit_file(file);
        let Some(place) = &self.place else { return };

        for (line, message) in misuses(place, file).into_iter().chain(exposures(place, file)) {
            self.flag(line, message);
        }

        // Two readings may refuse the same line for the same reason.
        self.found.sort_by_key(|violation| violation.line);
        self.found.dedup();
    }

    /// Reads a module written in the file.
    pub(super) fn within(&mut self, name: &Ident, read: impl FnOnce(&mut Self)) {
        let outer = self.place.clone();

        if let Some(place) = &mut self.place {
            place.module.push(plain(name));
        }

        read(self);
        self.place = outer;
    }

    /// Reads the code of a type, the first of these paths.
    pub(super) fn of_type(&mut self, kind: &[Vec<String>], read: impl FnOnce(&mut Self)) {
        let outer = self.place.clone();
        let typed = outer.as_ref().zip(kind.first()).map(|(place, kind)| place.of_type(kind));
        self.place = typed.or_else(|| outer.clone());
        read(self);
        self.place = outer;
    }

    pub(super) fn attribute(&mut self, attribute: &Attribute, line: usize) {
        for message in refusals(attribute) {
            self.flag(line, message);
        }

        for path in derived(&attribute.meta) {
            self.used(&path, line);
        }
    }

    /// The name of a macro that is called or imported.
    pub(super) fn opaque(&mut self, name: &str, line: usize) {
        if OPAQUE_MACROS.contains(&name) {
            self.flag(line, format!("`{name}!` is refused: the strict rules cannot read what it holds"));
        }
    }
}
