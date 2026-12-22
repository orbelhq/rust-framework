use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::{Command, ExitStatus};

use orbel::{Api, App, Config};
use orbel_console::{Console, Outcome};
use tempfile::TempDir;

pub(crate) type Test = Result<(), Box<dyn Error>>;

/// The lints of every project, which `orbel-check` pins with the first files.
const LINTS: &str = include_str!("../../../orbel-check/config/lints.toml");

const FILES: [(&str, &str); 8] = [
    ("clippy.toml", include_str!("../../../orbel-check/config/clippy-config.toml")),
    ("rustfmt.toml", include_str!("../../../orbel-check/config/rustfmt-config.toml")),
    ("rust-toolchain.toml", include_str!("../../../orbel-check/config/toolchain.toml")),
    (".cargo/config.toml", include_str!("../../../orbel-check/config/cargo-config.toml")),
    ("xtask/src/main.rs", include_str!("../../../orbel-check/config/xtask.rs")),
    ("src/lib.rs", LIBRARY),
    ("src/context.rs", CONTEXT),
    ("src/routes/api.rs", API),
];

const LIBRARY: &str =
    "//! An API.\n\nmod context;\n\nmod routes {\n    pub(crate) mod api;\n}\n\npub use routes::api::api;\n";

const CONTEXT: &str = "use orbel::{Config, Storage};

/// What the domains are built from.
#[derive(Debug)]
pub(crate) struct Context {
    pub(crate) config: Config,
    pub(crate) storage: Storage,
}
";

const API: &str = r"use orbel::{Api, App, Config, Router, Storage};

use crate::context::Context;

/// Version 1 of the API, under `/v1`: the routes of each domain, one line each.
const V1: &[fn(&Context) -> Router] = &[];

/// The API.
///
/// # Errors
///
/// When the tables cannot be opened.
pub async fn api(config: Config) -> Result<Api, Box<dyn std::error::Error>> {
    let storage = Storage::open(&config).await?;
    let context = Context { config, storage };

    Ok(App::new(context.config.clone()).version(1, served(V1, &context)).build()?)
}

/// The routes of the domains of a version.
fn served(domains: &[fn(&Context) -> Router], context: &Context) -> Router {
    domains.iter().fold(Router::new(), |router, routes| router.merge(routes(context)))
}
";

async fn api(config: Config) -> Result<Api, Box<dyn Error>> {
    Ok(App::new(config).build()?)
}

/// A project named `my-api`, with the dependencies that the code of a domain needs.
pub(crate) fn project() -> Result<TempDir, Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("../orbel");
    let manifest = include_str!("Cargo.toml.txt").replace("=VERSION", concat!("=", env!("CARGO_PKG_VERSION")));
    let manifest = manifest.replace("CORE", &core.display().to_string());
    write(&folder, "Cargo.toml", &(manifest + &LINTS.replace("\n[", "\n[workspace.lints.")))?;
    FILES.into_iter().try_for_each(|(path, code)| write(&folder, path, code))?;

    Ok(folder)
}

pub(crate) fn write(project: &TempDir, path: &str, code: &str) -> std::io::Result<()> {
    let path = project.path().join(path);
    fs::create_dir_all(path.parent().unwrap_or_else(|| project.path()))?;

    fs::write(path, code)
}

pub(crate) fn read(project: &TempDir, path: &str) -> std::io::Result<String> {
    fs::read_to_string(project.path().join(path))
}

/// The outcome of the `orbel` command of the project for this line.
pub(crate) async fn orbel(project: &TempDir, line: &[&str]) -> Result<Outcome, Box<dyn Error>> {
    let folder = project.path().to_str().ok_or("not a text")?;
    let line = [&["orbel"], line, &["--folder", folder]].concat();

    Ok(Console::new(api).call(Config::default(), &line).await)
}

/// Whether cargo succeeds in the project, and what it says, with the crates that this repository has already fetched.
pub(crate) fn cargo(project: &TempDir, line: &[&str]) -> Result<(bool, String), Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    fs::copy(root.join("Cargo.lock"), project.path().join("Cargo.lock"))?;
    let mut cargo = Command::new("cargo");
    cargo.args(line).current_dir(project.path()).env("CARGO_TARGET_DIR", root.join("target/made"));
    // The coverage of this repository does not measure the project.
    cargo.env_remove("RUSTFLAGS").env_remove("CARGO_ENCODED_RUSTFLAGS").env_remove("RUSTC_WRAPPER");
    let done = cargo.output()?;

    Ok((done.status.success(), String::from_utf8(done.stdout)? + &String::from_utf8(done.stderr)?))
}

pub(crate) fn git(project: &TempDir, line: &[&str]) -> std::io::Result<ExitStatus> {
    Command::new("git").args(line).current_dir(project.path()).env_remove("GIT_DIR").status()
}
