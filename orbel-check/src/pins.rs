use std::fs;
use std::path::Path;

use toml::{Table, Value};

use crate::versions;
use crate::violation::Violation;

/// Files that must be exactly these copies: a looser one would quiet a rule.
const PINNED_FILES: [(&str, &str); 5] = [
    ("clippy.toml", include_str!("../config/clippy.toml")),
    ("rustfmt.toml", include_str!("../config/rustfmt.toml")),
    ("rust-toolchain.toml", include_str!("../config/rust-toolchain.toml")),
    (".cargo/config.toml", include_str!("../config/cargo-config.toml")),
    ("xtask/src/main.rs", include_str!("../config/xtask.rs")),
];
/// Files that the tools read instead of a pinned one.
const SHADOWS: [&str; 4] = [".clippy.toml", ".rustfmt.toml", ".cargo/config", "rust-toolchain"];
/// The `[workspace.lints]` table of the root `Cargo.toml`.
const WORKSPACE_LINTS: &str = include_str!("../config/lints.toml");

/// The pinned files and lint tables of the repository at `root` that differ from their copy.
pub(crate) fn violations(root: &Path) -> Vec<Violation> {
    let files = PINNED_FILES
        .into_iter()
        .filter(|(path, copy)| fs::read_to_string(root.join(path)).ok().as_deref() != Some(copy));
    let mut found: Vec<Violation> =
        files.map(|(path, _)| pinned(path, "differs from the copy pinned by orbel-check")).collect();

    let shadows = SHADOWS.into_iter().filter(|path| root.join(path).exists());
    found.extend(shadows.map(|path| pinned(path, "takes the place of a file pinned by orbel-check")));

    match read_table(root, "Cargo.toml") {
        Some(manifest) => {
            found.extend(manifest_violations(root, &manifest));
            found.extend(version_violations(root, &manifest));
        }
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
    let root_package = manifest.contains_key("package").then(|| String::from("Cargo.toml"));

    root_package.into_iter().chain(member_manifests(manifest)).collect()
}

fn member_manifests(manifest: &Table) -> Vec<String> {
    let members = manifest.get("workspace").and_then(|workspace| workspace.get("members")).and_then(Value::as_array);

    members.into_iter().flatten().filter_map(Value::as_str).map(|member| format!("{member}/Cargo.toml")).collect()
}

/// The versions that the manifest of the workspace and those of its members ask for.
fn version_violations(root: &Path, manifest: &Table) -> Vec<Violation> {
    let members = member_manifests(manifest).into_iter().filter_map(|path| Some((read_table(root, &path)?, path)));
    let loose = members.flat_map(|(member, path)| loose_versions(&member, &path));

    loose_versions(manifest, "Cargo.toml").into_iter().chain(loose).collect()
}

fn loose_versions(manifest: &Table, path: &str) -> Vec<Violation> {
    versions::breaches(manifest).iter().map(|breach| pinned(path, breach)).collect()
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

        assert_eq!(
            paths,
            [
                "clippy.toml",
                "rustfmt.toml",
                "rust-toolchain.toml",
                ".cargo/config.toml",
                "xtask/src/main.rs",
                "Cargo.toml"
            ]
        );
        Ok(())
    }

    /// The violations of a folder with these files, after those of the pinned files that it does not have.
    fn report(name: &str, files: &[(&str, &str)]) -> Result<Vec<String>, Box<dyn Error>> {
        let folder = scratch::folder(name)?;
        fs::create_dir_all(folder.join("member"))?;

        for (path, text) in files {
            fs::write(folder.join(path), text)?;
        }

        Ok(violations(&folder).iter().skip(5).map(ToString::to_string).collect())
    }

    #[test]
    fn refuses_loosened_lints_and_versions() -> Result<(), Box<dyn Error>> {
        let root = "[package]\nname = \"loose\"\n\n[workspace]\nmembers = [\"member\"]\n\n\
             [workspace.lints.rust]\nunsafe_code = \"allow\"\n";
        let member = "[dependencies]\norbel = \"1\"\n";
        let expected = [
            "Cargo.toml:1: [workspace.lints] differs from the table pinned by orbel-check",
            "Cargo.toml:1: [lints] must be exactly `workspace = true`",
            "member/Cargo.toml:1: [lints] must be exactly `workspace = true`",
            "member/Cargo.toml:1: `orbel` needs an exact version, such as \"=1.2.3\"",
        ];

        assert_eq!(report("pins-loose", &[("Cargo.toml", root), ("member/Cargo.toml", member)])?, expected);
        Ok(())
    }

    #[test]
    fn refuses_a_file_that_the_tools_read_instead_of_a_pinned_one() -> Result<(), Box<dyn Error>> {
        let expected =
            [".clippy.toml:1: takes the place of a file pinned by orbel-check", "Cargo.toml:1: cannot be read as TOML"];

        assert_eq!(report("pins-shadow", &[(".clippy.toml", "")])?, expected);
        Ok(())
    }
}
