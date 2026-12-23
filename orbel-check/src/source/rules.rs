use std::path::Path;

use proc_macro2::Ident;
use syn::{Attribute, Block, Expr, ItemMacro, Signature};

use super::Checker;
use super::attributes::{derived, refusals};
use crate::condition::is_without_feature;
use crate::macros::{Rule, rules};
use crate::meter;
use crate::names;
use crate::signature;
use crate::violation::Violation;

/// Parameters of a function, as [`signature::parameters`] counts them.
const MAX_PARAMETERS: usize = 3;
/// Macros whose content the strict rules cannot read.
const OPAQUE_MACROS: [&str; 2] = ["macro_rules", "include"];
/// Lines of a file.
const MAX_FILE_LINES: usize = 300;
/// Characters of a line.
const MAX_LINE_CHARACTERS: usize = 120;

impl Checker<'_> {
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
        let refusal = self.place.as_ref().and_then(|place| place.refusal(path, self.depth));

        if let Some(message) = refusal {
            self.flag(line, message);
        }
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
