use std::collections::{BTreeMap, BTreeSet};

use crate::outline::{Sort, Unit};
use crate::role::Tables;
use crate::scope::Scopes;
use crate::storage::opens;

/// What leads to the tables, by its path from `crate`, whatever stands between.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Leads {
    /// What belongs to the service: a class of queries, a function, a trait that one of them implements.
    pub(crate) free: BTreeSet<Vec<String>>,
    /// The adapters.
    pub(crate) adapters: BTreeSet<Vec<String>>,
    /// The methods of each trait of `domain` or `application` that an adapter implements.
    pub(crate) ports: BTreeMap<Vec<String>, BTreeSet<String>>,
}

/// An item read in its place: the paths are those from the crate.
struct Part<'unit> {
    unit: &'unit Unit,
    name: Vec<String>,
    implemented: Option<Vec<String>>,
    above: Vec<Vec<String>>,
    uses: BTreeSet<Vec<String>>,
    tables: Tables,
}

impl Leads {
    /// What leads to the tables among these items, each with what its file does with them.
    pub(crate) fn among(units: &[(Unit, Tables)], scopes: &Scopes) -> Self {
        let parts: Vec<Part<'_>> = units.iter().map(|(unit, tables)| Part::of(unit, *tables, scopes)).collect();
        let mut leads = Self::default();

        while leads.grow(&parts, scopes) {}

        leads
    }

    /// The item that the path is, or is a part of, when it leads to the tables.
    pub(crate) fn lead(&self, path: &[String]) -> Option<&Vec<String>> {
        longest(path, |known| self.free.get(known))
    }

    /// The adapter that the path is, or is a part of.
    pub(crate) fn adapter(&self, path: &[String]) -> Option<&Vec<String>> {
        longest(path, |known| self.adapters.get(known))
    }

    /// The methods of the port that the path is.
    pub(crate) fn port(&self, path: &[String]) -> Option<&BTreeSet<String>> {
        self.ports.get(path)
    }

    /// Adds what one step more finds, and tells whether there was any.
    fn grow(&mut self, parts: &[Part<'_>], scopes: &Scopes) -> bool {
        let known = self.clone();

        for part in parts {
            self.read(part, scopes);
        }

        *self != known
    }

    fn read(&mut self, part: &Part<'_>, scopes: &Scopes) {
        if part.tables.is_led() && self.reaches(part, scopes) {
            self.reached(part);
        }

        self.extend(part);
    }

    fn reaches(&self, part: &Part<'_>, scopes: &Scopes) -> bool {
        let is_reached = |path: &Vec<String>| {
            opens(path, &scopes.crates)
                || self.lead(path).is_some()
                || (part.tables == Tables::Adapter && self.adapter(path).is_some())
        };

        part.unit.asks_storage || part.uses.iter().any(is_reached)
    }

    /// Keeps the item, and the trait that it implements: a port for an adapter, else a lead as the item is.
    fn reached(&mut self, part: &Part<'_>) {
        let implemented = part.implemented.as_ref().filter(|path| is_own(path));

        if part.tables == Tables::Adapter {
            self.adapters.extend(part.own_name());

            if let Some(port) = implemented {
                self.ports.entry(port.clone()).or_default();
            }
        } else {
            self.free.extend(part.own_name());
            self.free.extend(implemented.cloned());
        }
    }

    /// Gives a port its methods, and makes one of the trait that asks for a port.
    fn extend(&mut self, part: &Part<'_>) {
        let above: Vec<&BTreeSet<String>> = part.above.iter().filter_map(|path| self.ports.get(path)).collect();
        let is_port = !above.is_empty() || (part.unit.sort == Sort::Trait && self.ports.contains_key(&part.name));

        if is_port {
            let methods = above.into_iter().flatten().chain(&part.unit.methods).cloned().collect();
            self.ports.insert(part.name.clone(), methods);
        }
    }
}

impl<'unit> Part<'unit> {
    fn of(unit: &'unit Unit, tables: Tables, scopes: &Scopes) -> Self {
        let resolved = |path: &Vec<String>| scopes.resolved(&unit.module, path);

        Self {
            unit,
            name: resolved(&unit.name),
            implemented: unit.implemented.as_ref().map(resolved),
            above: unit.above.iter().map(resolved).collect(),
            uses: unit.uses.iter().map(resolved).collect(),
            tables,
        }
    }
}

impl Part<'_> {
    /// Its name, unless its type is one of another crate.
    fn own_name(&self) -> Option<Vec<String>> {
        is_own(&self.name).then(|| self.name.clone())
    }
}

fn is_own(path: &[String]) -> bool {
    path.first().is_some_and(|first| first == "crate")
}

/// What the longest start of the path is known as.
fn longest<'known>(
    path: &[String],
    known: impl Fn(&[String]) -> Option<&'known Vec<String>>,
) -> Option<&'known Vec<String>> {
    (1..=path.len()).rev().find_map(|end| known(path.get(..end)?))
}
