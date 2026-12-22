use std::error::Error;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::project::{Test, orbel, project, read, write};

const LAST: &str = "/// Version 3 of the API, under `/v3`.\nfn routes() {}\n";

/// The file of the versions of a project whose last one is 3, once version 4 has started.
async fn started(project: &TempDir) -> Result<String, Box<dyn Error>> {
    write(project, "src/routes/v3.rs", LAST)?;
    write(project, "src/routes.rs", "mod v3;\n\nfn api() {\n    app.version(3, v3::routes(1)).build()\n}\n")?;
    let made = orbel(project, &["version", "new", "--json"]).await?;
    let next = "Change in src/routes/v4.rs only what breaks clients; v3 keeps working.";
    let expected = json!({ "files": ["src/routes/v4.rs", "src/routes.rs"], "next": next });

    assert_eq!(serde_json::from_str::<Value>(&made.output)?, expected);
    Ok(read(project, "src/routes.rs")?)
}

#[tokio::test]
async fn starts_from_the_last_version() -> Test {
    let project = project()?;
    let versions = started(&project).await?;
    let compact: String = versions.split_whitespace().collect();

    assert_eq!(read(&project, "src/routes/v4.rs")?, LAST.replace('3', "4"));
    assert!(versions.starts_with("mod v3;\nmod v4;\n"));
    assert!(compact.contains("app.version(3,v3::routes(1)).version(4,v4::routes(1)).build()"));
    Ok(())
}

/// The file of the versions, once this line has deprecated version 1.
async fn deprecated(project: &TempDir, line: &[&str]) -> Result<String, Box<dyn Error>> {
    let made = orbel(project, &[&["version", "deprecate", "1"], line].concat()).await?;

    assert!(made.output.contains("Every v1 response now carries the header Deprecation"), "{made:?}");
    Ok(read(project, "src/routes.rs")?)
}

#[tokio::test]
async fn announces_the_end_of_a_version_once() -> Test {
    let project = project()?;
    let dated = deprecated(&project, &["--sunset", "9999-07-01"]).await?;
    let undated = deprecated(&project, &[]).await?;

    assert!(dated.contains("Some(time::macros::date!(9999 - 07 - 01))"));
    assert_eq!((undated.matches(".deprecate(1, ").count(), undated.contains("9999")), (1, false));
    assert!(read(&project, "Cargo.toml")?.contains("\ntime = "));
    Ok(())
}

#[tokio::test]
async fn refuses_what_is_no_version_and_no_date() -> Test {
    let project = project()?;
    let lines =
        [(["2", "9999-01-01"], 1), (["1", "2020-01-01"], 1), (["1", "9999-02-30"], 2), (["one", "9999-01-01"], 2)];

    for ([version, sunset], code) in lines {
        let refused = orbel(&project, &["version", "deprecate", version, "--sunset", sunset]).await?;

        assert_eq!(refused.code, code, "{refused:?}");
    }

    Ok(())
}

#[tokio::test]
async fn needs_a_version_to_start_from() -> Test {
    let refused = orbel(&tempfile::tempdir()?, &["version", "new"]).await?;

    assert_eq!(refused.errors, "No src/routes/v1.rs: there is no version to start from.\n");
    Ok(())
}
