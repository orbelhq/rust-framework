use std::collections::{BTreeMap, BTreeSet};

use crate::crates::Crates;

/// How many imports lead from a name to what it is: more are a circle.
const MOST_IMPORTS: usize = 16;

/// The names that a module of the project knows without a path.
#[derive(Debug, Default)]
pub(crate) struct Scope {
    /// What each import brings, by the name that the module gives it.
    pub(crate) imports: BTreeMap<String, Vec<String>>,
    /// The modules whose every name it imports.
    pub(crate) globs: Vec<Vec<String>>,
    /// What it declares.
    pub(crate) own: BTreeSet<String>,
}

/// The modules of a project. A path that they give starts with `crate`, or with the name of a package.
#[derive(Debug, Default)]
pub(crate) struct Scopes {
    pub(crate) modules: BTreeMap<Vec<String>, Scope>,
    pub(crate) crates: Crates,
}

impl Scopes {
    /// Adds the modules of a file. The two files that start a crate are the same one.
    pub(crate) fn merge(&mut self, scopes: BTreeMap<Vec<String>, Scope>) {
        for (module, scope) in scopes {
            let known = self.modules.entry(module).or_default();
            known.imports.extend(scope.imports);
            known.globs.extend(scope.globs);
            known.own.extend(scope.own);
        }
    }

    /// What an import of the module brings by the first name of the path, as the import writes it.
    pub(crate) fn import(&self, module: &[String], path: &[String]) -> Option<&Vec<String>> {
        self.modules.get(module)?.imports.get(path.first()?)
    }

    /// Tells whether the name comes from a glob alone.
    pub(crate) fn is_by_glob(&self, module: &[String], path: &[String]) -> bool {
        let is_known = self.modules.get(module).zip(path.first()).is_some_and(|(scope, name)| scope.knows(name));

        !is_known && self.by_glob(module, path, MOST_IMPORTS).is_some()
    }

    /// The path from its crate, as this module writes it: what another one exports again is not looked for.
    pub(crate) fn rooted(&self, module: &[String], path: &[String]) -> Vec<String> {
        self.rooted_within(module, path, MOST_IMPORTS)
    }

    /// The path from its crate of what the path is in the end, whatever exports it again.
    pub(crate) fn resolved(&self, module: &[String], path: &[String]) -> Vec<String> {
        let mut found = self.rooted(module, path);

        for _ in 0..MOST_IMPORTS {
            let Some(next) = self.exported(&found) else { break };
            found = next;
        }

        found
    }

    fn rooted_within(&self, module: &[String], path: &[String], left: usize) -> Vec<String> {
        match path.first().map(String::as_str).unwrap_or_default() {
            "crate" => path.to_vec(),
            "self" | "super" => around(module, path),
            _ => self
                .imported(module, path, left)
                .or_else(|| self.declared(module, path))
                .or_else(|| self.by_glob(module, path, left))
                .unwrap_or_else(|| self.of_crate(path)),
        }
    }

    fn imported(&self, module: &[String], path: &[String], left: usize) -> Option<Vec<String>> {
        let import = self.import(module, path)?;
        let rest = path.get(1..)?;

        // `use serde;` brings the crate of this name, and `use users::users;` what the module of this name has.
        if left == 0 || import.first() == path.first() {
            let known = self.declared(module, import);

            return Some([known.unwrap_or_else(|| self.of_crate(import)).as_slice(), rest].concat());
        }

        Some([self.rooted_within(module, import, left - 1).as_slice(), rest].concat())
    }

    /// The path of a crate, by the name of its package.
    fn of_crate(&self, path: &[String]) -> Vec<String> {
        let package = path.first().map(|first| self.crates.package(first).to_owned());

        package.into_iter().chain(path.iter().skip(1).cloned()).collect()
    }

    fn declared(&self, module: &[String], path: &[String]) -> Option<Vec<String>> {
        let is_own = self.modules.get(module)?.own.contains(path.first()?);

        is_own.then(|| [&[String::from("crate")], module, path].concat())
    }

    fn by_glob(&self, module: &[String], path: &[String], left: usize) -> Option<Vec<String>> {
        let globs = &self.modules.get(module)?.globs;

        globs.iter().filter(|_| left > 0).find_map(|glob| {
            let from = self.rooted_within(module, glob, left - 1);

            self.gives(&from, path.first()?).then(|| [from.as_slice(), path].concat())
        })
    }

    /// Tells whether a glob of this module or of this crate brings the name. That of a crate brings those of the
    /// storage at least, which are the ones looked for.
    fn gives(&self, from: &[String], name: &str) -> bool {
        match from.split_first() {
            Some((first, module)) if first == "crate" => {
                self.modules.get(module).is_some_and(|scope| scope.knows(name))
            }
            _ => name.starts_with(char::is_uppercase) && !STANDARD.contains(&name),
        }
    }

    /// The path one import further, when a module of the project only exports it again.
    fn exported(&self, path: &[String]) -> Option<Vec<String>> {
        let (_, inner) = path.split_first().filter(|(first, _)| *first == "crate")?;
        let depth = (0..inner.len()).rev().find(|end| self.modules.contains_key(inner.get(..*end).unwrap_or(inner)))?;
        let (module, rest) = inner.split_at(depth);
        let brought = self.imported(module, rest, MOST_IMPORTS).or_else(|| self.by_glob(module, rest, MOST_IMPORTS));

        brought.filter(|next| next != path)
    }
}

/// The names of the standard library that no import brings.
const STANDARD: [&str; 12] =
    ["Box", "Default", "Err", "From", "Into", "None", "Ok", "Option", "Result", "Some", "String", "Vec"];

impl Scope {
    fn knows(&self, name: &str) -> bool {
        self.own.contains(name) || self.imports.contains_key(name)
    }
}

/// The path from the crate of one that starts with `self` or `super`.
fn around(module: &[String], path: &[String]) -> Vec<String> {
    let within = path.iter().take_while(|name| *name == "self").count();
    let above = path.iter().skip(within).take_while(|name| *name == "super").count();
    let kept = module.iter().take(module.len().saturating_sub(above));

    let named = kept.chain(path.iter().skip(within + above)).cloned();

    std::iter::once(String::from("crate")).chain(named).collect()
}
