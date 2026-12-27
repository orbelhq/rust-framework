use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::crates::Crates;
use crate::leads::Leads;
use crate::outline::{Outline, Sort, Unit};
use crate::place::{domains, layered, module, role};
use crate::role::Tables;
use crate::scope::Scopes;
use crate::storage::opens;

/// The code of `src/` as a whole: the names of each module, and what leads to the tables.
#[derive(Debug, Default)]
pub(crate) struct Project {
    pub(crate) scopes: Scopes,
    pub(crate) leads: Leads,
    /// The modules that are domains.
    pub(crate) domains: Vec<String>,
    /// The domains in layers.
    pub(crate) layered: Vec<String>,
    /// What each item does with the tables, as its file does.
    types: BTreeMap<Vec<String>, Tables>,
    /// The macros that lead to the tables: a file may name one without an import.
    macros: BTreeSet<String>,
    /// The traits that lead to the tables, by the names that a glob may bring them by.
    traits: Vec<(String, Vec<String>)>,
    /// The modules that hold a model.
    models: BTreeSet<Vec<String>>,
    /// The functions and the types, but the closed ones, that name the storage that they take.
    takers: BTreeSet<Vec<String>>,
    /// What each function answers, by its path from the crate.
    answers: BTreeMap<Vec<String>, Vec<Vec<String>>>,
    /// The methods of each type that give it back.
    builders: BTreeMap<Vec<String>, BTreeSet<String>>,
}

impl Project {
    /// Reads these files of the repository at `root`. One that does not parse is a violation of its own.
    pub(crate) fn of(root: &Path, files: &[String]) -> Self {
        let domains = domains(&root.join("src"));
        let mut scopes = Scopes { crates: Crates::of(root), ..Scopes::default() };
        let mut units = Vec::new();

        for (module, text) in files.iter().filter_map(|file| read(root, file)) {
            let Ok(file) = syn::parse_file(&text) else { continue };
            let tables = role(&module, &domains).map_or(Tables::Free, |role| role.tables);
            let outline = Outline::of(&module, &file);
            scopes.merge(outline.scopes);
            units.extend(outline.units.into_iter().map(|unit| (unit, tables)));
        }

        Self { scopes, domains, layered: layered(&root.join("src")), ..Self::default() }.with(units)
    }

    /// Reads the items, once every module is known.
    fn with(mut self, mut units: Vec<(Unit, Tables)>) -> Self {
        self.models = models(&units, &self.scopes);

        for (unit, tables) in &mut units {
            *tables = self.tables(&unit.module, *tables);
        }

        self.types = types(&units, &self.scopes);
        self.answers = answers(&units, &self.scopes);
        self.builders = builders(&units, &self.scopes);
        let led: Vec<(Unit, Tables)> = units.into_iter().filter(|(unit, _)| !self.is_closed_unit(unit)).collect();
        self.leads = Leads::among(&led, &self.scopes);
        self.takers = takers(&led, &self.scopes);
        self.traits = traits(&led, &self.leads, &self.scopes);
        self.macros = led.into_iter().filter_map(|(unit, _)| self.led_macro(unit)).collect();

        self
    }

    /// What a file of a domain does with the tables: one that holds a model has none.
    pub(crate) fn tables(&self, module: &[String], tables: Tables) -> Tables {
        let is_model = (1..=module.len()).any(|end| module.get(..end).is_some_and(|part| self.models.contains(part)));
        let is_of_a_domain = module.first().is_some_and(|name| self.domains.contains(name));

        if tables == Tables::Free && is_model && is_of_a_domain { Tables::Mapped } else { tables }
    }

    /// The name of a macro that leads to the tables.
    fn led_macro(&self, unit: Unit) -> Option<String> {
        let path = self.scopes.resolved(&unit.module, &unit.name);

        unit.name.into_iter().next().filter(|_| unit.sort == Sort::Macro && self.leads.lead(&path).is_some())
    }

    /// Tells whether the item, or its type, opens no table: what it names of the storage is refused where it is.
    fn is_closed_unit(&self, unit: &Unit) -> bool {
        unit.sort != Sort::Trait && self.is_closed(&unit.module, &unit.name)
    }

    /// Tells whether a macro of this name leads to the tables.
    pub(crate) fn leads_by_macro(&self, name: &str) -> bool {
        self.macros.contains(name)
    }

    /// What a function answers, by its path from the crate.
    pub(crate) fn answer(&self, function: &[String]) -> &[Vec<String>] {
        self.answers.get(function).map(Vec::as_slice).unwrap_or_default()
    }

    /// The methods of a type that give it back.
    pub(crate) fn builders(&self, kind: &[String]) -> BTreeSet<String> {
        self.builders.get(kind).cloned().unwrap_or_default()
    }

    /// Tells whether what is called is, or is of, a service or what names the storage that it takes.
    pub(crate) fn takes_storage(&self, path: &[String]) -> bool {
        let mut parts = (1..=path.len()).filter_map(|end| path.get(..end));

        parts.any(|part| self.takers.contains(part) || self.types.get(part) == Some(&Tables::Opens))
    }

    /// Tells whether the path is a trait that leads to the tables: its methods open them from any value.
    pub(crate) fn is_led_trait(&self, path: &[String]) -> bool {
        self.traits.iter().any(|(_, known)| known == path)
    }

    /// The trait that a glob of this module of the project brings, among those that lead to the tables.
    pub(crate) fn led_by_glob(&self, from: &[String]) -> Option<&Vec<String>> {
        let brings = |name: &String, known: &Vec<String>| {
            let path = [from, std::slice::from_ref(name)].concat();

            &self.scopes.resolved(&[], &path) == known
        };

        self.traits.iter().find(|(name, known)| brings(name, known)).map(|(_, known)| known)
    }

    /// Tells whether the type, as the module writes it, is a model or one of a file that opens no table.
    pub(crate) fn is_closed(&self, module: &[String], kind: &[String]) -> bool {
        matches!(self.types.get(&self.scopes.resolved(module, kind)), Some(Tables::Closed | Tables::Mapped))
    }

    /// The domain of a path from the crate.
    pub(crate) fn domain<'path>(&self, path: &'path [String]) -> Option<&'path String> {
        path.get(1).filter(|name| self.domains.contains(name))
    }
}

/// The names in the crate and the text of a file of `src/`. The two files that start a crate have the same names.
fn read(root: &Path, file: &str) -> Option<(Vec<String>, String)> {
    let module = module(file)?;

    Some((module, fs::read_to_string(root.join(file)).ok()?))
}

/// What each item of the project does with the tables, as its file does.
fn types(units: &[(Unit, Tables)], scopes: &Scopes) -> BTreeMap<Vec<String>, Tables> {
    let declared = units.iter().filter(|(unit, _)| unit.sort != Sort::Implementation);

    declared.map(|(unit, tables)| (scopes.resolved(&unit.module, &unit.name), *tables)).collect()
}

fn models(units: &[(Unit, Tables)], scopes: &Scopes) -> BTreeSet<Vec<String>> {
    units.iter().map(|(unit, _)| unit).filter(|unit| is_model(unit, scopes)).map(|unit| unit.module.clone()).collect()
}

/// Tells whether the item implements the trait of the core for what a table keeps.
fn is_model(unit: &Unit, scopes: &Scopes) -> bool {
    let implemented = unit.implemented.as_ref().map(|path| scopes.resolved(&unit.module, path));

    implemented.is_some_and(|path| path == ["orbel", "Model"])
}

fn takers(units: &[(Unit, Tables)], scopes: &Scopes) -> BTreeSet<Vec<String>> {
    let takes = |unit: &Unit| unit.uses.iter().any(|path| opens(&scopes.resolved(&unit.module, path), &scopes.crates));
    let named = units.iter().map(|(unit, _)| unit).filter(|unit| takes(unit));

    named.map(|unit| scopes.resolved(&unit.module, &unit.name)).collect()
}

/// The traits that lead to the tables, by their own names and by those of the imports.
fn traits(units: &[(Unit, Tables)], leads: &Leads, scopes: &Scopes) -> Vec<(String, Vec<String>)> {
    let declared = units.iter().map(|(unit, _)| unit).filter(|unit| unit.sort == Sort::Trait);
    let led = declared.filter_map(|unit| Some((unit.name.first()?.clone(), scopes.resolved(&unit.module, &unit.name))));
    let mut led: Vec<(String, Vec<String>)> = led.filter(|(_, path)| leads.free.contains(path)).collect();
    let paths: BTreeSet<Vec<String>> = led.iter().map(|(_, path)| path.clone()).collect();

    for (module, scope) in &scopes.modules {
        let brought = scope.imports.iter().map(|(name, path)| (name.clone(), scopes.resolved(module, path)));
        led.extend(brought.filter(|(_, path)| paths.contains(path)));
    }

    led
}

fn answers(units: &[(Unit, Tables)], scopes: &Scopes) -> BTreeMap<Vec<String>, Vec<Vec<String>>> {
    let functions = units.iter().map(|(unit, _)| unit).filter(|unit| !unit.answer.is_empty());

    functions
        .map(|unit| {
            let answer = unit.answer.iter().map(|path| scopes.resolved(&unit.module, path)).collect();

            (scopes.resolved(&unit.module, &unit.name), answer)
        })
        .collect()
}

fn builders(units: &[(Unit, Tables)], scopes: &Scopes) -> BTreeMap<Vec<String>, BTreeSet<String>> {
    let mut builders: BTreeMap<Vec<String>, BTreeSet<String>> = BTreeMap::new();

    for (unit, _) in units.iter().filter(|(unit, _)| unit.sort == Sort::Implementation) {
        let name = scopes.resolved(&unit.module, &unit.name);
        builders.entry(name).or_default().extend(unit.methods.iter().cloned());
    }

    builders
}
