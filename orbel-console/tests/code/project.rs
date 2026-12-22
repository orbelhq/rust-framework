use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use orbel::{Api, App, Config};
use orbel_console::{Console, Outcome};
use tempfile::TempDir;

pub(crate) type Test = Result<(), Box<dyn Error>>;

const LIBRARY: &str = "//! An API.\n\nmod routes;\n\npub use routes::api;\n";

const API: &str = r"mod v1;

use orbel::{Api, App, Config, Storage};

/// The API.
///
/// # Errors
///
/// When the tables cannot be opened.
pub async fn api(config: Config) -> Result<Api, Box<dyn std::error::Error>> {
    let storage = Storage::open(&config).await?;

    Ok(App::new(config).version(1, v1::routes(&storage)).build()?)
}
";

const VERSION: &str = "use orbel::{Router, Storage};

pub(super) fn routes(storage: &Storage) -> Router {
    Router::new()
}
";

async fn api(config: Config) -> Result<Api, Box<dyn Error>> {
    Ok(App::new(config).build()?)
}

/// A project named `my-api`, with the dependencies that the code of a domain needs.
pub(crate) fn project() -> Result<TempDir, Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("../orbel");
    let manifest = include_str!("Cargo.toml.txt").replace("CORE", &core.display().to_string());
    write(&folder, "Cargo.toml", &manifest)?;
    [("src/lib.rs", LIBRARY), ("src/routes.rs", API), ("src/routes/v1.rs", VERSION)]
        .into_iter()
        .try_for_each(|(path, code)| write(&folder, path, code))?;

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

/// Runs the tests of the project with the crates that this repository has already fetched.
pub(crate) fn cargo_test(project: &TempDir) -> Result<String, Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    fs::copy(root.join("Cargo.lock"), project.path().join("Cargo.lock"))?;
    let mut cargo = Command::new("cargo");
    cargo.args(["test", "--offline"]).current_dir(project.path()).env("CARGO_TARGET_DIR", root.join("target/made"));
    // The coverage of this repository does not measure the project.
    cargo.env_remove("RUSTFLAGS").env_remove("CARGO_ENCODED_RUSTFLAGS").env_remove("LLVM_PROFILE_FILE");
    let done = cargo.output()?;

    Ok(String::from_utf8(done.stdout)? + &String::from_utf8(done.stderr)?)
}
