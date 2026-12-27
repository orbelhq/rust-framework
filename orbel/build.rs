//! Refuses a build without a database, in a sentence rather than in the errors of the types that it would lack.

use std::env;
use std::process::ExitCode;

const DATABASES: [&str; 3] = ["CARGO_FEATURE_SQLITE", "CARGO_FEATURE_POSTGRES", "CARGO_FEATURE_MYSQL"];

fn main() -> ExitCode {
    println!("cargo::rerun-if-changed=build.rs");

    if DATABASES.iter().any(|feature| env::var_os(feature).is_some()) {
        return ExitCode::SUCCESS;
    }

    println!("cargo::error=orbel needs a database: enable one of its features `sqlite`, `postgres` and `mysql`");
    ExitCode::FAILURE
}
