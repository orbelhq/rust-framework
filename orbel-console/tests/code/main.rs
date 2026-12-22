//! The commands that write the code of a project laid out as the skeleton is.

mod ai;
mod api;
mod project;
mod resource;
mod version;

use crate::project::{Test, cargo_test, orbel, project};

const LINES: [&[&str]; 4] = [
    &[
        "make",
        "resource",
        "ProductLine",
        "name:string",
        "price:float",
        "stock:int",
        "on:bool",
        "tags:array",
        "type:string",
    ],
    &["make", "api", concat!(env!("CARGO_MANIFEST_DIR"), "/tests/code/openapi.json")],
    &["version", "new"],
    &["version", "deprecate", "1", "--sunset", "9999-01-01"],
];

#[tokio::test]
async fn writes_code_that_compiles_and_passes_its_tests() -> Test {
    let project = project()?;

    for line in LINES {
        let made = orbel(&project, line).await?;

        assert_eq!((made.code, made.errors.as_str()), (0, ""));
    }

    let tested = cargo_test(&project)?;

    // Three tests for each domain.
    assert_eq!(tested.matches("3 passed").count(), 2, "{tested}");
    Ok(())
}
