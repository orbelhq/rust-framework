use toml::{Table, Value};

/// The crates that hold the rules, and that share one version.
const CRATES: [&str; 3] = ["orbel", "orbel-check", "orbel-console"];
/// What makes a dependency another crate than the one of its name on crates.io.
const ELSEWHERE: [&str; 3] = ["git", "package", "registry"];

/// What lets a manifest build with other rules than those of the version that it names.
pub(crate) fn breaches(manifest: &Table) -> Vec<String> {
    let patches = manifest.get("patch").and_then(Value::as_table).into_iter().flat_map(Table::values);
    let crates = patches.filter_map(Value::as_table).flat_map(Table::keys);
    let taken = crates.filter(|name| CRATES.contains(&name.as_str()));
    let refused = taken.map(|name| format!("[patch] takes the place of `{name}`, which holds the rules"));
    let replace = manifest.contains_key("replace").then(|| String::from("[replace] is refused: Cargo gave it up"));

    refused.chain(replace).chain(loose(manifest)).collect()
}

/// The crates of Orbel without an exact version, in the dependencies of the table and of those that it holds.
fn loose(table: &Table) -> Vec<String> {
    table.iter().filter_map(|(name, value)| Some((name, value.as_table()?))).flat_map(loose_in).collect()
}

fn loose_in((name, table): (&String, &Table)) -> Vec<String> {
    if name.ends_with("dependencies") { inexact(table) } else { loose(table) }
}

fn inexact(dependencies: &Table) -> Vec<String> {
    let loose = dependencies.iter().filter(|(name, value)| CRATES.contains(&name.as_str()) && !is_exact(value));

    loose.map(|(name, _)| format!("`{name}` needs an exact version, such as \"=1.2.3\"")).collect()
}

/// Tells whether a dependency names one version of the crate itself, or takes that of the workspace.
fn is_exact(dependency: &Value) -> bool {
    let replaced = ELSEWHERE.iter().any(|source| dependency.get(*source).is_some());
    let version = dependency.get("version").unwrap_or(dependency).as_str().unwrap_or_default();

    dependency.get("workspace").is_some() || (!replaced && is_whole(version))
}

/// Tells whether a requirement gives the three numbers after its `=`: Cargo reads `=1` and `=1.*` as any `1.x`.
fn is_whole(requirement: &str) -> bool {
    requirement.strip_prefix('=').is_some_and(|version| version.split('.').count() >= 3 && !version.contains('*'))
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::breaches;

    #[test]
    fn accepts_exact_versions() -> Result<(), Box<dyn Error>> {
        let manifest = "[workspace.dependencies]\norbel = \"=1.2.3\"\norbel-check = { version = \"=1.2.3\" }\n\
             serde = \"1\"\n[patch.crates-io]\nserde = { path = \"serde\" }\n\
             [dependencies]\norbel.workspace = true\n[features]\norbel = []\n";

        assert_eq!(breaches(&manifest.parse()?), Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn refuses_what_can_change_the_rules() -> Result<(), Box<dyn Error>> {
        let manifest = "[dependencies]\norbel = \"=1\"\n[target.'cfg(unix)'.dependencies]\n\
             orbel-check = { version = \"=1.2.3\", git = \"https://example.com\" }\n\
             [build-dependencies]\norbel-console = \"=1.2.*\"\n[replace]\n\
             [patch.crates-io]\norbel-check = { path = \"mine\" }\n";
        let expected = [
            "[patch] takes the place of `orbel-check`, which holds the rules",
            "[replace] is refused: Cargo gave it up",
            "`orbel-console` needs an exact version, such as \"=1.2.3\"",
            "`orbel` needs an exact version, such as \"=1.2.3\"",
            "`orbel-check` needs an exact version, such as \"=1.2.3\"",
        ];

        assert_eq!(breaches(&manifest.parse()?), expected);
        Ok(())
    }
}
