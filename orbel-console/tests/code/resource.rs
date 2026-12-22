use std::error::Error;

use orbel_console::Outcome;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::project::{Test, orbel, project, read, write};

async fn make(project: &TempDir, arguments: &[&str]) -> Result<Outcome, Box<dyn Error>> {
    orbel(project, &[&["make", "resource"], arguments].concat()).await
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

    assert!(errors.starts_with("`cargo fmt` failed: "));
    assert!(written);
    Ok(())
}
