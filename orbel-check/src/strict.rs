use std::io::{self, Write};
use std::path::Path;

use crate::files;
use crate::pins;
use crate::project::Project;
use crate::source;
use crate::violation::Violation;

/// Checks the pinned configuration and every Rust file of the repository at `root`: 0, or 1 with each violation.
pub(crate) fn report(root: &Path) -> (i32, String) {
    match violations(root) {
        Ok(found) => (found.len().min(1).try_into().unwrap_or(1), lines(&found)),
        Err(error) => (1, format!("The strict rules could not list the files: {error}")),
    }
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
    let files = files::checked_files(root)?;
    let project = Project::of(root, &files);
    let code = files.iter().filter(|path| files::is_code(path));

    Ok(pins::violations(root, &files)
        .into_iter()
        .chain(code.flat_map(|path| source::violations(root, &project, path)))
        .collect())
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::report;
    use crate::command::command;
    use crate::scratch;

    #[test]
    fn passes_on_this_repository() {
        assert_eq!(report(&scratch::repository()), (0, String::new()));
    }

    #[test]
    fn prints_each_violation_of_a_repository() -> Result<(), Box<dyn Error>> {
        let folder = scratch::folder("strict-repository")?;
        let initialised = command("git", &folder).args(["init", "--quiet"]).status()?;

        assert!(initialised.success());
        let (code, violations) = report(&folder);

        assert_eq!((code, violations.lines().count()), (1, 6));
        Ok(())
    }

    #[test]
    fn fails_outside_a_repository() -> Result<(), Box<dyn Error>> {
        assert_eq!(report(&scratch::folder("strict")?).0, 1);
        Ok(())
    }
}
