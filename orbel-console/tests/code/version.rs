use std::error::Error;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::project::{Test, orbel, project, read, write};

/// The file of the versions of a project whose last one is 3.
const LAST: &str = "/// Version 3 of the API, under `/v3`.
const V3: &[Routes] = &[crate::people::routes];

fn api() {
    app.version(3, served(V3, &context)).build()
}
";

/// The file of the versions, once version 4 has started from version 3.
async fn started() -> Result<String, Box<dyn Error>> {
    let project = project()?;
    write(&project, "src/routes/api.rs", LAST)?;
    let made = orbel(&project, &["version", "new", "--json"]).await?;
    let next = "Change in v4 only what breaks clients; v3 keeps working.";
    let expected = json!({ "files": ["src/routes/api.rs"], "next": next });

    assert_eq!(serde_json::from_str::<Value>(&made.output)?, expected);
    Ok(read(&project, "src/routes/api.rs")?)
}

#[tokio::test]
async fn starts_from_the_last_version() -> Test {
    let versions = started().await?;
    let compact: String = versions.split_whitespace().collect();
    let list = "/// Version 4 of the API, under `/v4`.\nconst V4: &[Routes] = &[crate::people::routes];\n";

    assert!(versions.contains(&format!("\n\n{list}")), "{versions}");
    assert!(compact.contains("app.version(3,served(V3,&context)).version(4,served(V4,&context)).build()"));
    Ok(())
}

/// The file of the versions, once this line has deprecated version 1.
async fn deprecated(project: &TempDir, line: &[&str]) -> Result<String, Box<dyn Error>> {
    let made = orbel(project, &[&["version", "deprecate", "1"], line].concat()).await?;

    assert!(made.output.contains("Every v1 response now carries the header Deprecation"), "{made:?}");
    Ok(read(project, "src/routes/api.rs")?)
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
    let project = project()?;
    write(&project, "src/routes/api.rs", "fn api() {}\n")?;
    let refused = orbel(&project, &["version", "new"]).await?;

    assert_eq!(refused.errors, "src/routes/api.rs has no list `V1`: there is no version to start from.\n");
    Ok(())
}
