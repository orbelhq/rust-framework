//! The commands that write the code of a project laid out as the skeleton is.

mod ai;
mod api;
mod project;
mod resource;
mod seed;
mod version;

use std::error::Error;
use std::process::ExitCode;

use tempfile::TempDir;

use crate::project::{Test, cargo, git, orbel, project, write};

/// The longest name that a model can have.
const LONGEST: &str = "InternationalShippingContainer";

const LINES: [&[&str]; 8] = [
    &["make", "resource", "Shelf", "width:number"],
    &["make", "resource", "ProductLine", "name:string", "price:number", "on:boolean", "type:string", "order:integer"],
    &["make", "resource", "Event", "starts_at:datetime", "day:date", "contact:email", "page:url", "reference:uuid"],
    &["make", "api", "openapi.json"],
    &["make", "seed", "shelves"],
    &["make", "seed", "product_lines"],
    &["version", "new"],
    &["version", "deprecate", "1", "--sunset", "9999-01-01"],
];

/// As many fields as a model can have, with the longest names, which share neither their start nor their end.
fn fields() -> Vec<String> {
    let types = ["string", "integer", "number", "boolean", "datetime"].into_iter().cycle();
    let names = ('a'..='h')
        .map(|letter| [format!("known_before_the_sale_of_{letter}"), format!("{letter}_returned_after_the_sales")]);

    names.flatten().zip(types).map(|(name, kind)| format!("{name}:{kind}")).collect()
}

/// A project in git with domains of every kind, one of them as large as it can be.
async fn filled() -> Result<TempDir, Box<dyn Error + Send + Sync>> {
    let (project, fields) = (project()?, fields());
    write(&project, "openapi.json", include_str!("openapi.json"))?;
    let largest = [vec!["make", "resource", LONGEST], fields.iter().map(String::as_str).collect()].concat();

    for line in LINES.iter().chain([&largest.as_slice()]) {
        let made = orbel(&project, line).await;

        assert_eq!((made.code, made.errors.as_str()), (0, ""));
    }

    write(&project, "tests/document.rs", include_str!("authors.rs.txt"))?;
    git(&project, &["init", "--quiet"])?;
    Ok(project)
}

#[tokio::test]
async fn writes_code_that_passes_the_checks_of_the_project() -> Test {
    let project = filled().await?;
    let (passed, tested) = cargo(&project, &["test", "--offline"])?;
    let (clean, linted) = cargo(&project, &["clippy", "--offline", "--all-targets", "--", "-D", "warnings"])?;

    assert!(passed, "{tested}");
    // Five tests for each of the seven domains, and for the document.
    assert!(tested.contains("ok. 35 passed") && tested.contains("ok. 3 passed"), "{tested}");
    assert!(clean, "{linted}");
    assert_eq!(orbel_check::run(project.path(), Some("strict")), ExitCode::SUCCESS);
    Ok(())
}
