use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use toml::{Table, Value};

use crate::manifest;
use crate::violation::Violation;

/// Files that must be exactly these copies: a looser one would quiet a rule.
const PINNED_FILES: [(&str, &str); 5] = [
    ("clippy.toml", include_str!("../config/clippy-config.toml")),
    ("rustfmt.toml", include_str!("../config/rustfmt-config.toml")),
    ("rust-toolchain.toml", include_str!("../config/toolchain.toml")),
    (".cargo/config.toml", include_str!("../config/cargo-config.toml")),
    ("xtask/src/main.rs", include_str!("../config/xtask.rs")),
];
/// Settings that a tool also reads in another folder, or under another name, instead of a pinned file.
const SETTINGS: [&str; 6] =
    ["clippy.toml", ".clippy.toml", "rustfmt.toml", ".rustfmt.toml", "rust-toolchain", "rust-toolchain.toml"];
/// Settings that Cargo and its tools read in a `.cargo` folder: `audit.toml` can quiet an advisory.
const CARGO_SETTINGS: [&str; 3] = ["config", "config.toml", "audit.toml"];
/// Those at the root, refused even when git ignores them: the check of this computer would use them.
const ROOT_SETTINGS: [&str; 5] =
    [".clippy.toml", ".rustfmt.toml", "rust-toolchain", ".cargo/config", ".cargo/audit.toml"];
/// The `[workspace.lints]` table of the root `Cargo.toml`.
const WORKSPACE_LINTS: &str = include_str!("../config/lints.toml");

/// The pinned files that differ from their copy, and what the settings and the manifests among `files` loosen.
pub(crate) fn violations(root: &Path, files: &[String]) -> Vec<Violation> {
    let changed = PINNED_FILES
        .into_iter()
        .filter(|(path, copy)| fs::read_to_string(root.join(path)).ok().as_deref() != Some(copy))
        .map(|(path, _)| pinned(path, "differs from the copy pinned by orbel-check"));
    let hidden = ROOT_SETTINGS.into_iter().filter(|path| root.join(path).exists());
    let shadows = hidden.chain(files.iter().map(String::as_str).filter(|path| is_shadow(path)));
    let refused = shadows.map(|path| pinned(path, "takes the place of a file pinned by orbel-check"));

    changed.chain(refused).chain(workspace_violation(root)).chain(manifest_violations(root, files)).collect()
}

/// Tells whether a tool reads the file of a folder instead of a pinned one, or beside it.
fn is_shadow(path: &str) -> bool {
    let file = Path::new(path);
    let name = file.file_name().and_then(OsStr::to_str).unwrap_or_default();
    let names = if file.parent().is_some_and(|folder| folder.ends_with(".cargo")) {
        CARGO_SETTINGS.as_slice()
    } else {
        &SETTINGS
    };

    let mut root = PINNED_FILES.iter().map(|(pinned, _)| *pinned).chain(ROOT_SETTINGS);

    names.contains(&name) && root.all(|file| file != path)
}

/// The lints of the workspace, that its packages take.
fn workspace_violation(root: &Path) -> Option<Violation> {
    let manifest = read_table(root, "Cargo.toml").unwrap_or_default();
    let lints = manifest.get("workspace").and_then(|workspace| workspace.get("lints"));
    let pinned_lints = WORKSPACE_LINTS.parse::<Table>().ok().map(Value::Table);

    (lints != pinned_lints.as_ref())
        .then(|| pinned("Cargo.toml", "[workspace.lints] differs from the table pinned by orbel-check"))
}

/// What each manifest loosens, whether or not the workspace names its package.
fn manifest_violations(root: &Path, files: &[String]) -> Vec<Violation> {
    let paths = files.iter().filter(|path| Path::new(path).ends_with("Cargo.toml"));

    paths.flat_map(|path| manifest_breaches(root, path)).collect()
}

fn manifest_breaches(root: &Path, path: &str) -> Vec<Violation> {
    manifest::breaches(path, read_table(root, path).as_ref()).iter().map(|breach| pinned(path, breach)).collect()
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
    use std::path::Path;

    use super::violations;
    use crate::files::checked_files;
    use crate::scratch;

    type Report = Result<Vec<String>, Box<dyn Error>>;

    #[test]
    fn accepts_the_configuration_of_this_repository() -> Result<(), Box<dyn Error>> {
        let root = scratch::repository();

        assert_eq!(violations(&root, &checked_files(&root)?), Vec::new());
        Ok(())
    }

    #[test]
    fn refuses_a_repository_without_the_pinned_files() -> Result<(), Box<dyn Error>> {
        let found = violations(&scratch::folder("pins-empty")?, &[]);
        let paths: Vec<&str> = found.iter().map(|violation| violation.path.as_str()).collect();
        let pinned = ["clippy.toml", "rustfmt.toml", "rust-toolchain.toml", ".cargo/config.toml", "xtask/src/main.rs"];

        assert_eq!(paths, [pinned.as_slice(), &["Cargo.toml"]].concat());
        Ok(())
    }

    fn write(path: &Path, text: &str) -> Result<(), Box<dyn Error>> {
        fs::create_dir_all(path.parent().ok_or("no folder")?)?;

        Ok(fs::write(path, text)?)
    }

    /// The violations of a folder with these files, after those of the pinned files that it does not have.
    fn report(name: &str, files: &[(&str, &str)]) -> Report {
        let folder = scratch::folder(name)?;
        files.iter().try_for_each(|(path, text)| write(&folder.join(path), text))?;
        let paths: Vec<String> = files.iter().map(|(path, _)| String::from(*path)).collect();

        Ok(violations(&folder, &paths).iter().skip(5).map(ToString::to_string).collect())
    }

    #[test]
    fn refuses_loosened_lints_and_versions() -> Result<(), Box<dyn Error>> {
        let root = "[package]\nname = \"loose\"\n\n[workspace]\n\n[workspace.lints.rust]\nunsafe_code = \"allow\"\n";
        let tool = "[package]\nname = \"tool\"\n[dependencies]\norbel = \"1\"\n";
        let mut found = report("pins-loose", &[("Cargo.toml", root), ("tools/Cargo.toml", tool)])?;
        let version = found.pop().ok_or("no violation")?;
        let expected = [
            "Cargo.toml:1: [workspace.lints] differs from the table pinned by orbel-check",
            "Cargo.toml:1: [lints] must be exactly `workspace = true`",
            "tools/Cargo.toml:1: [lints] must be exactly `workspace = true`",
        ];

        assert_eq!(found, expected);
        assert!(version.starts_with("tools/Cargo.toml:1: `orbel` needs the version of these rules"));
        Ok(())
    }

    #[test]
    fn refuses_a_file_that_the_tools_read_instead_of_a_pinned_one() -> Result<(), Box<dyn Error>> {
        let settings = [".clippy.toml", ".cargo/audit.toml", "src/rustfmt.toml", "tools/.cargo/config"];
        let files = [settings.as_slice(), &["src/audit.toml"]].concat();
        let shadows = settings.map(|path| format!("{path}:1: takes the place of a file pinned by orbel-check"));
        let lints = String::from("Cargo.toml:1: [workspace.lints] differs from the table pinned by orbel-check");
        let files: Vec<(&str, &str)> = files.into_iter().map(|path| (path, "")).collect();

        assert_eq!(report("pins-shadow", &files)?, [shadows.as_slice(), &[lints]].concat());
        Ok(())
    }
}
