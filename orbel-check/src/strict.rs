use std::io::{self, Write};
use std::path::Path;

use crate::files;
use crate::pins;
use crate::source;
use crate::violation::Violation;

/// Checks the pinned configuration and every Rust file of the repository at `root`, prints each violation, and
/// tells whether there was none.
pub(crate) fn passes(root: &Path) -> bool {
    let report = match violations(root) {
        Ok(found) => lines(&found),
        Err(error) => format!("The strict rules could not list the files: {error}\n"),
    };

    print(&report) && report.is_empty()
}

/// Writes `text` to the standard output, and tells whether it could.
pub(crate) fn print(text: &str) -> bool {
    io::stdout().lock().write_all(text.as_bytes()).is_ok()
}

/// One line per violation.
fn lines(found: &[Violation]) -> String {
    found.iter().flat_map(|violation| [violation.to_string(), String::from("\n")]).collect()
}

fn violations(root: &Path) -> io::Result<Vec<Violation>> {
    let mut found = pins::violations(root);

    for path in files::rust_files(root)? {
        found.extend(source::violations(root, &path));
    }

    Ok(found)
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::process::Command;

    use super::passes;
    use crate::scratch;

    #[test]
    fn passes_on_this_repository() {
        assert!(passes(&scratch::repository()));
    }

    #[test]
    fn prints_each_violation_of_a_repository() -> Result<(), Box<dyn Error>> {
        let folder = scratch::folder("strict-repository")?;
        let initialised = Command::new("git").args(["init", "--quiet"]).current_dir(&folder).status()?;

        assert!(initialised.success());
        assert!(!passes(&folder));
        Ok(())
    }

    #[test]
    fn fails_outside_a_repository() -> Result<(), Box<dyn Error>> {
        assert!(!passes(&scratch::folder("strict")?));
        Ok(())
    }
}
