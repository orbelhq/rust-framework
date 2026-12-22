//! `cargo xtask <task>`: runs a verification task of `orbel-check` at the root of the repository.

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    orbel_check::run(Path::new("."), std::env::args().nth(1).as_deref())
}
