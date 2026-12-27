use std::io::{self, Write, stderr};
use std::path::Path;
use std::process::Command;

use orbel_check::Checked;
use serde_json::{Value, json};

use crate::command::Run;
use crate::output::{Failure, Output};

/// Runs the checks or the containers of the project.
pub(crate) fn run(program: Run, folder: &Path) -> Result<Output, Failure> {
    match program {
        Run::Check => shown(folder),
        Run::Up => compose(folder, &["up", "--build", "--detach", "--wait"]),
        Run::Down => compose(folder, &["down"]),
        Run::Logs => compose(folder, &["logs", "--follow"]),
    }
}

/// Runs every check, and shows each one as it ends, on the error output: the other one keeps the result of `--json`.
fn shown(folder: &Path) -> Result<Output, Failure> {
    let show = |step: &Checked| writeln!(stderr(), "{step}");

    let steps = orbel_check::check(folder)?.map(|step| show(&step).map(|()| step));

    result(&steps.collect::<io::Result<Vec<_>>>()?)
}

/// Runs every check, for a program that reads the result.
#[cfg(feature = "mcp")]
pub(crate) fn check(folder: &Path) -> Result<Output, Failure> {
    result(&orbel_check::check(folder)?.collect::<Vec<_>>())
}

fn result(steps: &[Checked]) -> Result<Output, Failure> {
    let passed = steps.iter().all(Checked::passed);
    let listed: Vec<Value> = steps.iter().map(described).collect();
    let output = Output::new(json!({ "passed": passed, "steps": listed }), "");

    if passed { Ok(output) } else { Err(output.into()) }
}

fn described(step: &Checked) -> Value {
    json!({ "name": step.name, "passed": step.passed(), "exit_code": step.exit_code, "output": step.output })
}

/// Runs Docker with the input and the output of the terminal.
fn compose(folder: &Path, words: &[&str]) -> Result<Output, Failure> {
    let status = Command::new("docker").arg("compose").args(words).current_dir(folder).status()?;

    if status.success() { Ok(Output::silent()) } else { Err(Failure::new("Docker could not do it: see above.")) }
}
