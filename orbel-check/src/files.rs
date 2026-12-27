use std::io;
use std::path::Path;

use crate::command::command;

/// What the strict rules read: the code, the manifests, and the settings of the tools.
const CHECKED: [&str; 4] = ["*.rs", "*.toml", "*rust-toolchain", "*.cargo/config"];

/// The files of the repository at `root` that the strict rules read, in the order of git: the tracked ones and the new
/// ones that `.gitignore` keeps.
pub(crate) fn checked_files(root: &Path) -> io::Result<Vec<String>> {
    let arguments = ["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--"];
    let listing = git(root, &[arguments.as_slice(), &CHECKED].concat())?;
    let present = |path: &&str| root.join(path).is_file();

    Ok(listing.split_terminator('\0').filter(present).map(str::to_owned).collect())
}

/// Tells whether the strict rules read the file as code.
pub(crate) fn is_code(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|extension| extension == "rs")
}

/// The folder that holds the repository around `folder`.
pub(crate) fn repository_root(folder: &Path) -> io::Result<String> {
    let root = git(folder, &["rev-parse", "--show-toplevel"])?;

    Ok(root.trim_end().to_owned())
}

/// The standard output of `git` run in `folder`, or its standard error as the error.
fn git(folder: &Path, arguments: &[&str]) -> io::Result<String> {
    let output = command("git", folder).args(arguments).output()?;

    if !output.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim_end().to_owned()));
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::{checked_files, repository_root};
    use crate::scratch;

    #[test]
    fn lists_the_code_and_the_settings_of_the_repository() -> Result<(), Box<dyn Error>> {
        let files = checked_files(&scratch::repository())?;

        assert!(files.iter().any(|path| path == "orbel-check/src/files.rs"));
        assert!(files.iter().any(|path| path == ".cargo/config.toml"));
        assert!(files.iter().all(|path| path != "README.md" && !path.starts_with("target/")));
        Ok(())
    }

    #[test]
    fn finds_no_repository_outside_one() -> Result<(), Box<dyn Error>> {
        assert!(repository_root(&scratch::folder("files")?).is_err());
        Ok(())
    }
}
