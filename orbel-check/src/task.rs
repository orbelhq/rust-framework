use std::fmt;
use std::path::Path;
use std::process::{ExitCode, ExitStatus};

use crate::command::command;
use crate::files;
use crate::strict;

/// A step of a task: the strict rules of this crate, or a command run at the root of the repository.
#[derive(Debug)]
enum Step {
    Strict,
    Run(&'static str, &'static [&'static str]),
}

const FORMAT: Step = Step::Run("cargo", &["fmt", "--all", "--check"]);
const CLIPPY: Step = Step::Run(
    "cargo",
    &["clippy", "--workspace", "--all-targets", "--all-features", "--locked", "--", "-D", "warnings"],
);
const DOCS: Step = Step::Run(
    "cargo",
    &["doc", "--workspace", "--no-deps", "--locked", "--config", "build.rustdocflags = ['-D', 'warnings']"],
);
const COVERAGE: Step =
    Step::Run("cargo", &["llvm-cov", "--workspace", "--all-features", "--locked", "--fail-under-lines", "100"]);
const DOCTESTS: Step = Step::Run("cargo", &["test", "--workspace", "--doc", "--locked"]);
const AUDIT: Step = Step::Run("cargo", &["audit", "--deny", "warnings"]);
const HOOKS: Step = Step::Run("git", &["config", "core.hooksPath", ".githooks"]);

/// The tasks of `cargo xtask <task>`, with their steps in order: the first failure stops the task.
const TASKS: [(&str, &[Step]); 4] = [
    ("check", &[FORMAT, Step::Strict, CLIPPY, DOCS, COVERAGE, DOCTESTS, AUDIT]),
    ("fast", &[FORMAT, Step::Strict, CLIPPY]),
    ("strict", &[Step::Strict]),
    ("hooks", &[HOOKS]),
];

const USAGE: &str = "Usage: cargo xtask <task>

  check   everything, before a task is declared done: format, strict rules, clippy, docs,
          tests with 100 % line coverage, doctests, cargo audit
  fast    format, strict rules and clippy (the pre-commit hook)
  strict  the strict rules alone
  hooks   makes git run .githooks
";

/// Runs `task` at the root of the repository around `folder`: success when every step passes, 1 when one fails or
/// `folder` is outside a git repository, 2 when the task is unknown.
#[must_use]
pub fn run(folder: &Path, task: Option<&str>) -> ExitCode {
    let Some((_, steps)) = TASKS.iter().find(|(name, _)| Some(*name) == task) else {
        strict::print(USAGE);
        return ExitCode::from(2);
    };

    match files::repository_root(folder) {
        Ok(root) => run_steps(Path::new(&root), steps),
        Err(error) => failure(&format!("Not in a git repository: {error}\n")),
    }
}

fn run_steps(root: &Path, steps: &[Step]) -> ExitCode {
    let failed = steps.iter().find(|step| !step.passes(root));

    failed.map_or(ExitCode::SUCCESS, |step| failure(&format!("Failed: {step}\n")))
}

fn failure(message: &str) -> ExitCode {
    strict::print(message);
    ExitCode::FAILURE
}

impl Step {
    fn passes(&self, root: &Path) -> bool {
        match self {
            Self::Strict => strict::passes(root),
            Self::Run(program, arguments) => {
                command(program, root).args(*arguments).status().as_ref().is_ok_and(ExitStatus::success)
            }
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Strict => formatter.write_str("the strict rules"),
            Self::Run(program, arguments) => write!(formatter, "{program} {}", arguments.join(" ")),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::path::Path;
    use std::process::ExitCode;

    use super::{Step, run, run_steps};
    use crate::scratch;

    #[test]
    fn an_unknown_or_missing_task_is_a_usage_error() {
        assert_eq!(run(Path::new("."), Some("deploy")), ExitCode::from(2));
        assert_eq!(run(Path::new("."), None), ExitCode::from(2));
    }

    #[test]
    fn runs_the_steps_of_a_task() -> Result<(), Box<dyn Error>> {
        // Not in this repository: the task changes its configuration.
        let folder = scratch::folder("task-hooks")?;
        let created = Step::Run("git", &["init", "--quiet"]).passes(&folder);

        assert_eq!((created, run(&folder, Some("hooks"))), (true, ExitCode::SUCCESS));
        Ok(())
    }

    #[test]
    fn fails_outside_a_repository() -> Result<(), Box<dyn Error>> {
        assert_eq!(run(&scratch::folder("task-outside")?, Some("strict")), ExitCode::FAILURE);
        Ok(())
    }

    #[test]
    fn stops_at_the_first_failed_step() -> Result<(), Box<dyn Error>> {
        let steps = [Step::Run("false", &[]), Step::Strict];

        assert_eq!(run_steps(&scratch::folder("task")?, &steps), ExitCode::FAILURE);
        assert_eq!(run_steps(&scratch::folder("task")?, &[Step::Strict]), ExitCode::FAILURE);
        Ok(())
    }
}
