//! `orbel make resource`, in a project laid out as the skeleton is.

use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

use orbel::{Api, App, Config};
use orbel_console::{Console, Outcome};
use serde_json::{Value, json};
use tempfile::TempDir;

type Test = Result<(), Box<dyn Error>>;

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
fn project() -> Result<TempDir, Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("../orbel");
    let manifest = include_str!("project/Cargo.toml.txt").replace("CORE", &core.display().to_string());
    write(&folder, "Cargo.toml", &manifest)?;
    [("src/lib.rs", LIBRARY), ("src/routes.rs", API), ("src/routes/v1.rs", VERSION)]
        .into_iter()
        .try_for_each(|(path, code)| write(&folder, path, code))?;

    Ok(folder)
}

fn write(project: &TempDir, path: &str, code: &str) -> std::io::Result<()> {
    let path = project.path().join(path);
    fs::create_dir_all(path.parent().unwrap_or_else(|| project.path()))?;

    fs::write(path, code)
}

fn read(project: &TempDir, path: &str) -> std::io::Result<String> {
    fs::read_to_string(project.path().join(path))
}

/// The outcome of `orbel make resource` with these arguments in the project.
async fn make(project: &TempDir, arguments: &[&str]) -> Result<Outcome, Box<dyn Error>> {
    let folder = project.path().to_str().ok_or("not a text")?;
    let line = [&["orbel", "make", "resource", "--folder", folder], arguments].concat();

    Ok(Console::new(api).call(Config::default(), &line).await)
}

/// Runs the tests of the project with the crates that this repository has already fetched.
fn cargo_test(project: &TempDir) -> Result<String, Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    fs::copy(root.join("Cargo.lock"), project.path().join("Cargo.lock"))?;
    let mut cargo = Command::new("cargo");
    cargo.args(["test", "--offline"]).current_dir(project.path()).env("CARGO_TARGET_DIR", root.join("target/made"));
    // The coverage of this repository does not measure the project.
    cargo.env_remove("RUSTFLAGS").env_remove("CARGO_ENCODED_RUSTFLAGS").env_remove("LLVM_PROFILE_FILE");
    let done = cargo.output()?;

    Ok(String::from_utf8(done.stdout)? + &String::from_utf8(done.stderr)?)
}

#[tokio::test]
async fn writes_a_domain_that_passes_its_own_tests() -> Test {
    let project = project()?;
    let fields = ["name:string", "price:float", "stock:int", "active:bool", "tags:array", "type:string"];
    let made = make(&project, &[&["ProductLine"], fields.as_slice()].concat()).await?;
    let tested = cargo_test(&project)?;

    assert_eq!(made.errors, "");
    assert!(made.output.ends_with("create the table: orbel make migration create_product_lines.\n"));
    assert!(tested.contains("3 passed"), "{tested}");
    Ok(())
}

#[tokio::test]
async fn lists_the_files_that_it_writes() -> Test {
    let made = make(&project()?, &["Category", "name:string", "--json"]).await?;
    let files = ["src/categories.rs", "src/categories/application.rs", "src/categories/interface.rs"];
    let files = [files.as_slice(), &["src/routes/categories.rs", "tests/categories.rs"]].concat();
    let expected = json!({ "files": files, "routes": "/v1/categories" });

    assert_eq!(serde_json::from_str::<Value>(&made.output)?, expected);
    Ok(())
}

#[tokio::test]
async fn adds_each_domain_to_the_version() -> Test {
    let project = project()?;
    make(&project, &["Category", "name:string"]).await?;
    make(&project, &["Address", "lines:array"]).await?;
    let version: String = read(&project, "src/routes/v1.rs")?.split_whitespace().collect();

    assert!(read(&project, "src/lib.rs")?.contains("mod addresses;\nmod categories;\nmod routes;\n"));
    assert!(read(&project, "src/routes.rs")?.starts_with("mod addresses;\nmod categories;\nmod v1;\n"));
    assert!(version.contains(".merge(super::categories::routes(storage)).merge(super::addresses::routes(storage))}"));
    Ok(())
}

#[tokio::test]
async fn refuses_a_name_that_the_code_cannot_carry() -> Test {
    let project = project()?;
    let models = ["product", "Page", "OrderItem", "Equipment", "Crate", "AModelWhoseNameIsLongerThanTheLimit"];
    let fields = ["name", "name:text", "Name:string", "id:int", "data:string", "self:string"];
    let lines = models.map(|model| [model, "name:string"]).into_iter().chain(fields.map(|field| ["Product", field]));

    for line in lines {
        assert_eq!(make(&project, &line).await?.code, 2, "{line:?}");
    }

    Ok(())
}

#[tokio::test]
async fn never_writes_over_a_file() -> Test {
    let project = project()?;
    write(&project, "tests/products.rs", "// Mine.\n")?;
    let refused = make(&project, &["Product", "name:string"]).await?;
    let twice = make(&project, &["Price", "amount:int", "amount:float"]).await?;

    assert_eq!(refused.errors, "tests/products.rs already exists.\n");
    assert_eq!(twice.errors, "Two fields have the same name.\n");
    assert!(!project.path().join("src/products.rs").exists());
    Ok(())
}

/// What the command says, and writes, when a file of the project holds this instead.
async fn made_with(path: &str, code: &str) -> Result<(String, bool), Box<dyn Error>> {
    let project = project()?;
    write(&project, path, code)?;
    let refused = make(&project, &["Product", "name:string"]).await?;

    Ok((refused.errors, project.path().join("src/products.rs").exists()))
}

#[tokio::test]
async fn writes_nothing_in_a_project_laid_out_otherwise() -> Test {
    let unnamed = made_with("Cargo.toml", "[package]\n").await?;
    let empty = made_with("src/routes/v1.rs", "const ROUTES: u8 = 1;\n\nfn routes() {}\n").await?;
    let folder = tempfile::tempdir()?;
    let nothing = make(&folder, &["Product", "name:string"]).await?;

    assert_eq!(unnamed, (String::from("Cargo.toml names no package.\n"), false));
    assert_eq!(empty, (String::from("No function `routes` that ends with its router.\n"), false));
    assert!(nothing.errors.starts_with("Cargo.toml: "));
    Ok(())
}

#[tokio::test]
async fn says_when_the_files_are_not_formatted() -> Test {
    let (errors, written) = made_with("Cargo.toml", "[package]\nname = \"app\"\nedition = \"1\"\n").await?;

    assert!(errors.starts_with("Files written, not formatted: "));
    assert!(written);
    Ok(())
}
