use std::io;
use std::path::Path;
use std::process::Command;

/// The Rust files of the repository at `root`: the tracked ones and the new ones that `.gitignore` keeps, in the
/// order of git.
pub(crate) fn rust_files(root: &Path) -> io::Result<Vec<String>> {
    let listing = git(root, &["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "*.rs"])?;
    let present = |path: &&str| root.join(path).is_file();

    Ok(listing.split_terminator('\0').filter(present).map(str::to_owned).collect())
}

/// The folder that holds the repository around `folder`.
pub(crate) fn repository_root(folder: &Path) -> io::Result<String> {
    let root = git(folder, &["rev-parse", "--show-toplevel"])?;

    Ok(root.trim_end().to_owned())
}

/// The standard output of `git` run in `folder`, or its standard error as the error.
fn git(folder: &Path, arguments: &[&str]) -> io::Result<String> {
    let output = Command::new("git").args(arguments).current_dir(folder).output()?;

    if !output.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim_end().to_owned()));
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::path::Path;

    use super::{repository_root, rust_files};
    use crate::scratch;

    #[test]
    fn lists_the_rust_files_of_the_repository() -> Result<(), Box<dyn Error>> {
        let files = rust_files(&scratch::repository())?;

        assert!(files.iter().any(|path| path == "orbel-check/src/files.rs"));
        assert!(files.iter().all(|path| Path::new(path).extension().is_some_and(|extension| extension == "rs")));
        Ok(())
    }

    #[test]
    fn finds_no_repository_outside_one() -> Result<(), Box<dyn Error>> {
        assert!(repository_root(&scratch::folder("files")?).is_err());
        Ok(())
    }
}
