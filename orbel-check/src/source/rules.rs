use proc_macro2::Ident;
use syn::{Block, Signature};

use super::Checker;
use crate::meter;
use crate::names;
use crate::syntax::is_constructor;
use crate::violation::Violation;

/// Parameters of a constructor: an associated function without `self` that returns `Self`.
const MAX_CONSTRUCTOR_PARAMETERS: usize = 2;
/// Lines of a file.
const MAX_FILE_LINES: usize = 300;
/// Characters of a line.
const MAX_LINE_CHARACTERS: usize = 120;
/// Names that the application layer of a domain never uses: it knows nothing of HTTP nor of the interface layer.
const OUTER_LAYERS: [&str; 5] = ["interface", "http", "hyper", "axum", "tower"];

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

    /// A name chosen here, not imposed by the trait that an impl block implements.
    pub(super) fn own_name(&mut self, ident: &Ident) {
        if !self.trait_impl {
            self.name(ident);
        }
    }

    pub(super) fn function(&mut self, signature: &Signature, body: &Block) {
        let name = &signature.ident;

        for breach in meter::breaches(body) {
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
        if self.kind.application && OUTER_LAYERS.contains(&ident.to_string().as_str()) {
            let message = format!("the application layer uses `{ident}`: only the interface layer knows of it");
            self.flag(ident.span().start().line, message);
        }
    }
}
