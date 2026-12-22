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
    let layers = ["interface", "application", "domain", "infrastructure"];
    let layers = layers.map(|layer| format!("src/categories/{layer}.rs"));
    let files =
        [&[String::from("src/categories.rs")], layers.as_slice(), &[String::from("tests/feature/categories.rs")]]
            .concat();
    let expected = json!({ "files": files, "routes": "/v1/categories" });

    assert_eq!(serde_json::from_str::<Value>(&made.output)?, expected);
    Ok(())
}

#[tokio::test]
async fn adds_each_domain_to_the_version() -> Test {
    let project = project()?;
    make(&project, &["Category", "name:string"]).await?;
    make(&project, &["Address", "lines:array"]).await?;
    let version = read(&project, "src/routes/v1.rs")?;

    assert!(version.contains("= &[categories_routes, addresses_routes];\n"), "{version}");
    assert!(version.contains("\nfn addresses_routes(storage: &Storage) -> Router {\n"), "{version}");
    Ok(())
}

#[tokio::test]
async fn declares_each_domain_and_its_test() -> Test {
    let project = project()?;
    make(&project, &["Category", "name:string"]).await?;
    make(&project, &["Address", "lines:array"]).await?;

    assert!(read(&project, "src/lib.rs")?.contains("mod addresses;\nmod categories;\nmod routes;\n"));
    assert!(read(&project, "tests/feature/main.rs")?.ends_with("\n\nmod addresses;\nmod categories;\n"));
    Ok(())
}

#[tokio::test]
async fn refuses_a_name_that_the_code_cannot_carry() -> Test {
    let project = project()?;
    let models = [
        "product",
        "Page",
        "OrderItem",
        "Equipment",
        "Self",
        "Send",
        "Datum",
        "Migration",
        "AModelWhoseNameIsLongerThanTheLimit",
    ];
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
    write(&project, "tests/feature/products.rs", "// Mine.\n")?;
    let refused = make(&project, &["Product", "name:string"]).await?;
    let twice = make(&project, &["Price", "amount:int", "amount:float"]).await?;

    assert_eq!(refused.errors, "tests/feature/products.rs already exists.\n");
    assert_eq!(twice.errors, "Two fields have the same name.\n");
    assert!(!project.path().join("src/products.rs").exists());
    Ok(())
}

#[tokio::test]
async fn refuses_more_fields_than_a_function_can_hold() -> Test {
    let fields: Vec<String> = ('a'..='q').map(|letter| format!("{letter}_size:int")).collect();
    let line = [vec!["Price"], fields.iter().map(String::as_str).collect()].concat();
    let refused = make(&project()?, &line).await?;

    assert_eq!(refused.errors, "16 fields at most: put the others in a domain of their own.\n");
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
    let empty = made_with("src/routes/v1.rs", "const ROUTES: &[u8] = &[];\n\nfn routes() {}\n").await?;
    let folder = tempfile::tempdir()?;
    let nothing = make(&folder, &["Product", "name:string"]).await?;

    assert_eq!(unnamed, (String::from("Cargo.toml names no package.\n"), false));
    assert_eq!(empty, (String::from("No constant `DOMAINS` that lists the routes of the domains.\n"), false));
    assert_eq!(nothing.errors, "No src/routes/v1.rs: there is no version to start from.\n");
    Ok(())
}

#[tokio::test]
async fn keeps_the_routes_that_the_version_has() -> Test {
    let code = "const DOMAINS: &[u8] = &[];\n\nfn products_routes() {}\n";
    let taken = made_with("src/routes/v1.rs", code).await?;

    assert_eq!(taken, (String::from("The version has `products_routes` already.\n"), false));
    Ok(())
}

#[tokio::test]
async fn says_when_the_files_are_not_formatted() -> Test {
    let (errors, written) = made_with("Cargo.toml", "[package]\nname = \"app\"\nedition = \"1\"\n").await?;

    assert!(errors.starts_with("`cargo fmt` failed: "));
    assert!(written);
    Ok(())
}
