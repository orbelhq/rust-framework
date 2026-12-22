use std::path::Path;

use proc_macro2::Ident;
use syn::{Attribute, Block, Expr, Signature};

use super::Checker;
use super::attributes::refusals;
use crate::layer::layer;
use crate::meter;
use crate::names;
use crate::syntax::{is_constructor, plain};
use crate::violation::Violation;

/// Parameters of a constructor: an associated function without `self` that returns `Self`.
const MAX_CONSTRUCTOR_PARAMETERS: usize = 2;
/// Macros whose content the strict rules cannot read.
const OPAQUE_MACROS: [&str; 2] = ["macro_rules", "include"];
/// Why a layer is refused when it takes something from the façade of its domain.
const FACADE: &str =
    "a layer goes through the façade of its domain: name the layer that it uses, `domain` for what several share";
/// Lines of a file.
const MAX_FILE_LINES: usize = 300;
/// Characters of a line.
const MAX_LINE_CHARACTERS: usize = 120;

impl Checker<'_> {
    pub(super) fn flag(&mut self, line: usize, message: String) {
        self.found.push(Violation { path: self.path.to_owned(), line, message });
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

        if let Some(word) = names::vague_word(&name).filter(|_| self.kind.crate_root) {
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
        let name = &signature.ident;

        self.breaches(name, &meter::breaches(body));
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

    pub(super) fn constructor(&mut self, signature: &Signature) {
        if is_constructor(signature) && signature.inputs.len() > MAX_CONSTRUCTOR_PARAMETERS {
            let name = &signature.ident;
            let count = signature.inputs.len();
            let message = format!(
                "constructor `{name}` takes {count} parameters, over the limit of {MAX_CONSTRUCTOR_PARAMETERS}"
            );
            self.flag(name.span().start().line, message);
        }
    }

    pub(super) fn outer_layer(&mut self, ident: &Ident) {
        let place = self.kind.place.as_ref().filter(|place| place.layer.refuses(&plain(ident)));

        if let Some(name) = place.map(|place| place.layer.name) {
            let message = format!("the {name} layer uses `{ident}`, which it knows nothing of");
            self.flag(ident.span().start().line, message);
        }
    }

    /// A name of HTTP that a layer takes from `orbel`, such as `orbel::Problem`.
    pub(super) fn core_name(&mut self, path: &[String], line: usize) {
        let layer = self.kind.place.as_ref().map(|place| place.layer);
        let refused = layer.and_then(|layer| Some((layer.name, layer.refused_from_core(path)?)));

        if let Some((layer, name)) = refused {
            self.flag(line, format!("the {layer} layer uses `orbel::{name}`, which is of HTTP"));
        }
    }

    /// A layer imports nothing from the façade of its domain, which has the names of every layer, nor the façade.
    pub(super) fn facade_import(&mut self, path: &[String], line: usize) {
        let taken = self.taken_from_facade(path).map(|taken| taken.into_iter().next());

        self.facade(taken.map(Option::unwrap_or_default), line);
    }

    /// The same for a path in the code: `pub(super)` names the façade, and takes nothing from it.
    pub(super) fn facade_path(&mut self, path: &[String], line: usize) {
        let taken = self.taken_from_facade(path).and_then(|taken| taken.into_iter().next());

        self.facade(taken, line);
    }

    fn taken_from_facade(&self, path: &[String]) -> Option<Vec<String>> {
        self.kind.place.as_ref()?.taken_from_facade(path, self.depth)
    }

    fn facade(&mut self, taken: Option<String>, line: usize) {
        if taken.is_some_and(|name| layer(&name).is_none()) {
            self.flag(line, String::from(FACADE));
        }
    }

    pub(super) fn attribute(&mut self, attribute: &Attribute, line: usize) {
        for message in refusals(attribute) {
            self.flag(line, message);
        }
    }

    /// The name of a macro that is called or imported.
    pub(super) fn opaque(&mut self, name: &str, line: usize) {
        if OPAQUE_MACROS.contains(&name) {
            self.flag(line, format!("`{name}!` is refused: the strict rules cannot read what it holds"));
        }
    }
}
