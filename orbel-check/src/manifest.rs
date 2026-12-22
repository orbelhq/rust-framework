use std::slice;

use toml::{Table, Value};

use crate::files::is_code;
use crate::versions;

/// The targets that the check builds and tests.
const TARGETS: [&str; 5] = ["lib", "bin", "test", "example", "bench"];

/// What the manifest at `path` loosens.
pub(crate) fn breaches(path: &str, manifest: Option<&Table>) -> Vec<String> {
    let Some(manifest) = manifest else {
        return vec![String::from("cannot be read as TOML")];
    };
    let nested = manifest.contains_key("workspace") && path != "Cargo.toml";
    let workspace = nested.then(|| String::from("[workspace] is refused below the root: it has lints of its own"));

    workspace.into_iter().chain(package_breaches(manifest)).chain(versions::breaches(manifest)).collect()
}

/// A package takes every lint of the workspace, and only them, and the check runs all its tests.
fn package_breaches(manifest: &Table) -> Vec<String> {
    let Some(package) = manifest.get("package") else {
        return Vec::new();
    };
    let inherited = "workspace = true".parse::<Table>().ok().map(Value::Table);
    let lints = (manifest.get("lints") != inherited.as_ref())
        .then(|| String::from("[lints] must be exactly `workspace = true`"));
    let tests = is_off(package, "autotests").then(|| String::from("`autotests = false` is refused: it skips tests"));

    lints
        .into_iter()
        .chain(tests)
        .chain(unread(package, "build"))
        .chain(targets(manifest).flat_map(target_breaches))
        .collect()
}

/// The targets of a package, `[lib]` or each `[[test]]`, with their kind.
fn targets(manifest: &Table) -> impl Iterator<Item = (&'static str, &Value)> {
    let kinds = TARGETS.into_iter().filter_map(|kind| Some((kind, manifest.get(kind)?)));

    kinds.flat_map(|(kind, target)| std::iter::repeat(kind).zip(each(target)))
}

/// A table alone, or each one of an array of tables.
fn each(target: &Value) -> &[Value] {
    target.as_array().map_or_else(|| slice::from_ref(target), Vec::as_slice)
}

fn target_breaches((kind, target): (&str, &Value)) -> Vec<String> {
    // A `[[test]]` may be a program of its own; without the harness, the tests written in the others never run.
    let harness = ["lib", "bin"].contains(&kind).then_some("harness");
    let skipped = ["test", "doctest"].into_iter().chain(harness).filter(|key| is_off(target, key));
    let skipped = skipped.map(|key| format!("`{key} = false` is refused: it skips tests"));

    unread(target, "path").into_iter().chain(skipped).map(|breach| format!("[{kind}] {breach}")).collect()
}

/// Why the file that `key` names is refused, unless the strict rules read it.
fn unread(table: &Value, key: &str) -> Option<String> {
    let path = table.get(key).and_then(Value::as_str).filter(|path| !is_code(path))?;

    Some(format!("`{key} = \"{path}\"` is refused: the strict rules read `.rs` files only"))
}

fn is_off(table: &Value, key: &str) -> bool {
    table.get(key).and_then(Value::as_bool) == Some(false)
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::breaches;

    fn report(manifest: &str) -> Result<Vec<String>, Box<dyn Error>> {
        Ok(breaches("tools/Cargo.toml", Some(&manifest.parse()?)))
    }

    #[test]
    fn accepts_targets_that_the_rules_read_and_test() -> Result<(), Box<dyn Error>> {
        let targets = "[lib]\npath = \"src/tools.rs\"\n[[test]]\nname = \"cli\"\nharness = false\n";
        let package = "[package]\nname = \"tools\"\n[lints]\nworkspace = true\n";

        assert_eq!(report(&format!("{package}{targets}"))?, Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn refuses_targets_out_of_sight() -> Result<(), Box<dyn Error>> {
        let package = "[package]\nname = \"tools\"\nautotests = false\n[lints]\nworkspace = true\n[workspace]\n";
        let targets = "[lib]\ntest = false\nharness = false\n[[bin]]\nname = \"tool\"\npath = \"src/tool.txt\"\n";
        let expected = [
            "[workspace] is refused below the root: it has lints of its own",
            "`autotests = false` is refused: it skips tests",
            "[lib] `test = false` is refused: it skips tests",
            "[lib] `harness = false` is refused: it skips tests",
            "[bin] `path = \"src/tool.txt\"` is refused: the strict rules read `.rs` files only",
        ];

        assert_eq!(report(&format!("{package}{targets}"))?, expected);
        assert_eq!(breaches("Cargo.toml", None), ["cannot be read as TOML"]);
        Ok(())
    }
}
