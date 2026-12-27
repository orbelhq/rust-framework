use toml::{Table, Value};

/// The crates that hold the rules, and that share one version.
const CRATES: [&str; 4] = ["orbel", "orbel-check", "orbel-console", "orbel-macros"];
/// The version that they share, that of these rules.
const VERSION: &str = concat!("=", env!("CARGO_PKG_VERSION"));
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

/// The crates of Orbel at another version than these rules, in the dependencies of the table and of its tables.
fn loose(table: &Table) -> Vec<String> {
    table.iter().filter_map(|(name, value)| Some((name, value.as_table()?))).flat_map(loose_in).collect()
}

fn loose_in((name, table): (&String, &Table)) -> Vec<String> {
    if name.ends_with("dependencies") { inexact(table) } else { loose(table) }
}

fn inexact(dependencies: &Table) -> Vec<String> {
    let loose = dependencies.iter().filter(|(name, value)| CRATES.contains(&name.as_str()) && !is_exact(value));

    loose.map(|(name, _)| format!("`{name}` needs the version of these rules, \"{VERSION}\"")).collect()
}

/// Tells whether a dependency names the version of these rules, or takes that of the workspace.
fn is_exact(dependency: &Value) -> bool {
    let replaced = ELSEWHERE.iter().any(|source| dependency.get(*source).is_some());
    let version = dependency.get("version").unwrap_or(dependency).as_str().unwrap_or_default();

    dependency.get("workspace").is_some() || (!replaced && version == VERSION)
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::breaches;

    /// A manifest whose `VERSION` is that of these rules.
    fn report(manifest: &str) -> Result<Vec<String>, Box<dyn Error>> {
        Ok(breaches(&manifest.replace("VERSION", env!("CARGO_PKG_VERSION")).parse()?))
    }

    #[test]
    fn accepts_the_version_of_the_rules() -> Result<(), Box<dyn Error>> {
        let manifest = "[workspace.dependencies]\norbel = \"=VERSION\"\norbel-check = { version = \"=VERSION\" }\n\
             serde = \"1\"\n[patch.crates-io]\nserde = { path = \"serde\" }\n\
             [dependencies]\norbel.workspace = true\n[features]\norbel = []\n";

        assert_eq!(report(manifest)?, Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn refuses_what_can_change_the_rules() -> Result<(), Box<dyn Error>> {
        let manifest = "[dependencies]\norbel = \"VERSION\"\n[target.'cfg(unix)'.dependencies]\n\
             orbel-check = { version = \"=VERSION\", git = \"https://example.com\" }\n\
             [build-dependencies]\norbel-console = \"=0.0.1\"\n[replace]\n\
             [patch.crates-io]\norbel-check = { path = \"mine\" }\n";
        let version = |name| format!("`{name}` needs the version of these rules, \"={}\"", env!("CARGO_PKG_VERSION"));
        let expected = [
            String::from("[patch] takes the place of `orbel-check`, which holds the rules"),
            String::from("[replace] is refused: Cargo gave it up"),
            version("orbel-console"),
            version("orbel"),
            version("orbel-check"),
        ];

        assert_eq!(report(manifest)?, expected);
        Ok(())
    }
}
