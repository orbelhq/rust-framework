//! The `xtask` binary, as the git hooks and CI run it.

use std::env;
use std::error::Error;
use std::process::Command;

#[test]
fn an_unknown_task_prints_the_usage() -> Result<(), Box<dyn Error>> {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask")).arg("deploy").output()?;

    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8(output.stdout)?.starts_with("Usage: cargo xtask <task>"));
    Ok(())
}

#[test]
fn a_task_outside_a_repository_fails() -> Result<(), Box<dyn Error>> {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask")).arg("strict").current_dir(env::temp_dir()).output()?;

    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8(output.stdout)?.starts_with("Not in a git repository"));
    Ok(())
}
