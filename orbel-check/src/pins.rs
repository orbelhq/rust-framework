use std::fs;
use std::path::Path;

use toml::{Table, Value};

use crate::violation::Violation;

/// Files that must be exactly these copies: a looser one would quiet a rule.
const PINNED_FILES: [(&str, &str); 4] = [
    ("clippy.toml", include_str!("../config/clippy.toml")),
    ("rustfmt.toml", include_str!("../config/rustfmt.toml")),
    ("rust-toolchain.toml", include_str!("../config/rust-toolchain.toml")),
    (".cargo/config.toml", include_str!("../config/cargo-config.toml")),
];
/// The `[workspace.lints]` table of the root `Cargo.toml`.
const WORKSPACE_LINTS: &str = include_str!("../config/lints.toml");

/// The pinned files and lint tables of the repository at `root` that differ from their copy.
pub(crate) fn violations(root: &Path) -> Vec<Violation> {
    let files = PINNED_FILES
        .into_iter()
        .filter(|(path, copy)| fs::read_to_string(root.join(path)).ok().as_deref() != Some(copy));
    let mut found: Vec<Violation> =
        files.map(|(path, _)| pinned(path, "differs from the copy pinned by orbel-check")).collect();

    match read_table(root, "Cargo.toml") {
        Some(manifest) => found.extend(manifest_violations(root, &manifest)),
        None => found.push(pinned("Cargo.toml", "cannot be read as TOML")),
    }

    found
}

/// The lint tables of the workspace and of each of its packages.
fn manifest_violations(root: &Path, manifest: &Table) -> Vec<Violation> {
    let lints = manifest.get("workspace").and_then(|workspace| workspace.get("lints"));
    let pinned_lints = WORKSPACE_LINTS.parse::<Table>().ok().map(Value::Table);
    let workspace = (lints != pinned_lints.as_ref())
        .then(|| pinned("Cargo.toml", "[workspace.lints] differs from the table pinned by orbel-check"));
    let packages = package_manifests(manifest).into_iter().filter_map(|path| package_violation(root, &path));

    workspace.into_iter().chain(packages).collect()
}

/// The manifests of the packages of the workspace: the root one, if it is a package, and those of its members.
fn package_manifests(manifest: &Table) -> Vec<String> {
    let members = manifest.get("workspace").and_then(|workspace| workspace.get("members")).and_then(Value::as_array);
    let paths = members.into_iter().flatten().filter_map(Value::as_str).map(|member| format!("{member}/Cargo.toml"));
    let root_package = manifest.contains_key("package").then(|| String::from("Cargo.toml"));

    root_package.into_iter().chain(paths).collect()
}

/// The package at `path` takes every lint of the workspace, and only them.
fn package_violation(root: &Path, path: &str) -> Option<Violation> {
    let lints = read_table(root, path).and_then(|mut manifest| manifest.remove("lints"));
    let inherited = "workspace = true".parse::<Table>().ok().map(Value::Table);

    (lints != inherited).then(|| pinned(path, "[lints] must be exactly `workspace = true`"))
}

fn read_table(root: &Path, path: &str) -> Option<Table> {
    fs::read_to_string(root.join(path)).ok()?.parse().ok()
}

fn pinned(path: &str, message: &str) -> Violation {
    Violation { path: path.to_owned(), line: 1, message: message.to_owned() }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use super::violations;
    use crate::scratch;

    #[test]
    fn accepts_the_configuration_of_this_repository() {
        assert_eq!(violations(&scratch::repository()), Vec::new());
    }

    #[test]
    fn refuses_a_repository_without_the_pinned_files() -> Result<(), Box<dyn Error>> {
        let found = violations(&scratch::folder("pins-empty")?);
        let paths: Vec<&str> = found.iter().map(|violation| violation.path.as_str()).collect();

        assert_eq!(paths, ["clippy.toml", "rustfmt.toml", "rust-toolchain.toml", ".cargo/config.toml", "Cargo.toml"]);
        Ok(())
    }

    #[test]
    fn refuses_loosened_lints() -> Result<(), Box<dyn Error>> {
        let folder = scratch::folder("pins-loose")?;
        let manifest =
            "[package]\nname = \"loose\"\n\n[workspace]\nmembers = [\"missing\"]\n\n[workspace.lints.rust]\n";
        fs::write(folder.join("Cargo.toml"), format!("{manifest}unsafe_code = \"allow\"\n"))?;
        let found = violations(&folder);
        let messages: Vec<String> = found.iter().skip(4).map(ToString::to_string).collect();

        let expected = [
            "Cargo.toml:1: [workspace.lints] differs from the table pinned by orbel-check",
            "Cargo.toml:1: [lints] must be exactly `workspace = true`",
            "missing/Cargo.toml:1: [lints] must be exactly `workspace = true`",
        ];
        assert_eq!(messages, expected);
        Ok(())
    }
}
