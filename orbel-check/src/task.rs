use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{fmt, io};

use crate::command::command;
use crate::files;
use crate::strict;

/// A step of a task: the strict rules of this crate, or a command run at the root of the repository.
#[derive(Debug, Clone, Copy)]
enum Step {
    Strict,
    Run(&'static str, &'static [&'static str]),
}

/// How a step of a check ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// Its name, such as `lint`.
    pub name: &'static str,
    /// The exit code of its command, 0 when it passes.
    pub exit_code: i32,
    /// What it says.
    pub output: String,
}

const FORMAT: (&str, Step) = ("format", Step::Run("cargo", &["fmt", "--all", "--check"]));
const STRICT: (&str, Step) = ("strict", Step::Strict);
const LINT: (&str, Step) = (
    "lint",
    Step::Run(
        "cargo",
        &["clippy", "--workspace", "--all-targets", "--all-features", "--locked", "--", "-D", "warnings"],
    ),
);
const DOCS: (&str, Step) = (
    "docs",
    Step::Run(
        "cargo",
        &[
            "doc",
            "--workspace",
            "--all-features",
            "--no-deps",
            "--locked",
            "--config",
            "build.rustdocflags = ['-D', 'warnings']",
        ],
    ),
);
const TEST: (&str, Step) = (
    "test",
    Step::Run("cargo", &["llvm-cov", "--workspace", "--all-features", "--locked", "--fail-under-lines", "100"]),
);
const EXAMPLES: (&str, Step) =
    ("examples", Step::Run("cargo", &["test", "--workspace", "--all-features", "--doc", "--locked"]));
const AUDIT: (&str, Step) = ("audit", Step::Run("cargo", &["audit", "--deny", "warnings"]));
const HOOKS: (&str, Step) = ("hooks", Step::Run("git", &["config", "core.hooksPath", ".githooks"]));

const CHECK: [(&str, Step); 7] = [FORMAT, STRICT, LINT, DOCS, TEST, EXAMPLES, AUDIT];

/// The tasks of `cargo xtask <task>`, with their steps in order. Every step runs, even after a failure: one run shows
/// all there is to fix.
const TASKS: [(&str, &[(&str, Step)]); 4] =
    [("check", &CHECK), ("fast", &[FORMAT, STRICT, LINT]), ("strict", &[STRICT]), ("hooks", &[HOOKS])];

const USAGE: &str = "Usage: cargo xtask <task>

  check   everything, before a task is declared done: format, strict rules, clippy, docs,
          tests with 100 % line coverage, examples, cargo audit
  fast    format, strict rules and clippy (the pre-commit hook)
  strict  the strict rules alone
  hooks   makes git run .githooks
";

/// Runs `task` at the root of the repository around `folder`, and prints how each step ended: success when all pass, 1
/// when one fails or `folder` is outside a git repository, 2 when the task is unknown.
#[must_use]
pub fn run(folder: &Path, task: Option<&str>) -> ExitCode {
    let Some((_, steps)) = TASKS.iter().find(|(name, _)| Some(*name) == task) else {
        strict::print(USAGE);
        return ExitCode::from(2);
    };

    match files::repository_root(folder) {
        Ok(root) => printed(checked(root.into(), steps)),
        Err(error) => refused(&error),
    }
}

/// Runs the steps of `cargo xtask check` one after the other, as they are asked for: `orbel check` shows them.
///
/// # Errors
///
/// When `folder` is outside a git repository.
pub fn check(folder: &Path) -> io::Result<impl Iterator<Item = Checked>> {
    Ok(checked(files::repository_root(folder)?.into(), &CHECK))
}

fn checked(root: PathBuf, steps: &[(&'static str, Step)]) -> impl Iterator<Item = Checked> {
    steps.iter().map(move |(name, step)| step.checked(name, &root))
}

fn printed(steps: impl Iterator<Item = Checked>) -> ExitCode {
    let failures = steps.filter(|step| !(strict::print(&format!("{step}\n")) && step.passed())).count();

    if failures == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn refused(error: &io::Error) -> ExitCode {
    strict::print(&format!("Not in a git repository: {error}\n"));
    ExitCode::FAILURE
}

impl Step {
    fn checked(self, name: &'static str, root: &Path) -> Checked {
        let (exit_code, output) = match self {
            Self::Strict => strict::report(root),
            Self::Run(program, arguments) => ended(program, arguments, root),
        };

        Checked { name, exit_code, output }
    }
}

/// The exit code of a command, and what it says; 1 and the reason when it does not start.
fn ended(program: &str, arguments: &[&str], root: &Path) -> (i32, String) {
    let ended = command(program, root).args(arguments).output();

    ended.map_or_else(
        |error| (1, format!("{program}: {error}")),
        |output| {
            (
                output.status.code().unwrap_or(1),
                String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned(),
            )
        },
    )
}

impl Checked {
    /// Tells whether there is nothing to fix.
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.exit_code == 0
    }
}

/// `✓ lint`, or `✗ lint` with what there is to fix.
impl fmt::Display for Checked {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.passed() {
            return write!(formatter, "✓ {}", self.name);
        }

        write!(formatter, "✗ {}\n{}", self.name, self.output.trim_end())
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::path::Path;
    use std::process::ExitCode;

    use super::{STRICT, Step, check, checked, printed, run};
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
        let created = Step::Run("git", &["init", "--quiet"]).checked("created", &folder);

        assert!(created.passed());
        assert_eq!(run(&folder, Some("hooks")), ExitCode::SUCCESS);
        assert_eq!(check(&folder)?.next().map(|step| step.name), Some("format"));
        Ok(())
    }

    #[test]
    fn fails_outside_a_repository() -> Result<(), Box<dyn Error>> {
        assert_eq!(run(&scratch::folder("task-outside")?, Some("strict")), ExitCode::FAILURE);
        assert!(check(&scratch::folder("task-outside")?).is_err());
        Ok(())
    }

    #[test]
    fn runs_every_step_even_after_a_failure() -> Result<(), Box<dyn Error>> {
        let steps =
            [("missing", Step::Run("no-such-program", &[])), ("version", Step::Run("git", &["--version"])), STRICT];
        let folder = scratch::folder("task")?;
        let shown: Vec<String> = checked(folder.clone(), &steps).map(|step| step.to_string()).collect();
        let [missing, version, strict] = shown.as_slice() else { return Err("three steps".into()) };

        assert!(missing.starts_with("✗ missing\nno-such-program: "));
        assert_eq!(version, "✓ version");
        assert!(strict.starts_with("✗ strict\nThe strict rules could not list the files"));
        assert_eq!(printed(checked(folder, &steps)), ExitCode::FAILURE);
        Ok(())
    }
}
