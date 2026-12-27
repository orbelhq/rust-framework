use std::error::Error;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::project::{Test, orbel, project, read, write};

/// What a project whose last version is 3 adds.
const LAST: &str = r#"use orbel::App;

pub(crate) fn configure(app: App) -> App {
    app.versions(3)
        .deprecate(2, "2026-01-01", None)
        .migrations(sqlx::migrate!("src/database/migrations"))
}
"#;

/// A project that adds this.
fn with_app(code: &str) -> Result<TempDir, Box<dyn Error + Send + Sync>> {
    let project = project()?;
    write(&project, "src/bootstrap/app.rs", code)?;

    Ok(project)
}

/// What the project adds, on one line.
fn compact(project: &TempDir) -> std::io::Result<String> {
    Ok(read(project, "src/bootstrap/app.rs")?.split_whitespace().collect())
}

#[tokio::test]
async fn opens_the_next_version() -> Test {
    let project = with_app(LAST)?;
    let made = orbel(&project, &["version", "new", "--json"]).await;
    let next = "v4 answers as v3: export `routes_v4` from a domain that changes. v3 keeps working.";

    assert_eq!(
        serde_json::from_str::<Value>(&made.output)?,
        json!({ "files": ["src/bootstrap/app.rs"], "next": next })
    );
    assert!(compact(&project)?.contains(r#"{app.versions(4).deprecate(2,"2026-01-01",None).migrations("#));
    Ok(())
}

#[tokio::test]
async fn opens_a_second_version() -> Test {
    let project = project()?;
    let made = orbel(&project, &["version", "new"]).await;

    assert!(made.output.contains("v2 answers as v1"), "{made:?}");
    assert!(compact(&project)?.ends_with(r#"migrations")).versions(2)}"#));
    Ok(())
}

/// A version is open before a line names it.
#[tokio::test]
async fn opens_a_version_before_the_line_that_ends_another_one() -> Test {
    let project = project()?;
    orbel(&project, &["version", "deprecate", "1"]).await;
    let made = orbel(&project, &["version", "new"]).await;

    assert_eq!(made.code, 0, "{made:?}");
    assert!(compact(&project)?.contains(r#".versions(2).deprecate(1,"20"#));
    Ok(())
}

#[tokio::test]
async fn announces_the_end_of_a_version() -> Test {
    let project = with_app(LAST)?;
    let made = orbel(&project, &["version", "deprecate", "3", "--sunset", "9999-07-01"]).await;

    assert!(made.output.contains("Every v3 response now carries the header Deprecation and Sunset 9999-07-01."));
    assert!(compact(&project)?.contains(r#"migrations")).deprecate(3,"20"#));
    assert!(compact(&project)?.ends_with(r#"Some("9999-07-01"),)}"#));
    Ok(())
}

#[tokio::test]
async fn announces_a_deprecation_without_an_end() -> Test {
    let project = with_app(LAST)?;
    let made = orbel(&project, &["version", "deprecate", "3"]).await;

    assert!(made.output.contains("Every v3 response now carries the header Deprecation."), "{made:?}");
    assert!(compact(&project)?.ends_with(r#"",None,)}"#));
    Ok(())
}

/// Its clients have read the first date.
#[tokio::test]
async fn keeps_the_day_of_an_announcement() -> Test {
    let project = with_app(LAST)?;
    let made = orbel(&project, &["version", "deprecate", "2", "--sunset", "9999-07-01"]).await;
    let app = compact(&project)?;

    assert_eq!(made.code, 0, "{made:?}");
    assert_eq!(app.matches(".deprecate(").count(), 1, "{app}");
    assert!(app.contains(r#".deprecate(2,"2026-01-01",Some("9999-07-01"))"#), "{app}");
    Ok(())
}

#[tokio::test]
async fn refuses_what_is_no_version_and_no_date() -> Test {
    let project = with_app(LAST)?;
    let lines = [
        (["0", "9999-01-01"], 1),
        (["4", "9999-01-01"], 1),
        (["3", "2020-01-01"], 1),
        (["3", "9999-02-30"], 2),
        (["one", "9999-01-01"], 2),
    ];

    for ([version, sunset], code) in lines {
        let refused = orbel(&project, &["version", "deprecate", version, "--sunset", sunset]).await;

        assert_eq!(refused.code, code, "{refused:?}");
    }

    Ok(())
}

#[tokio::test]
async fn needs_the_function_that_configures_the_api() -> Test {
    let refused = orbel(&with_app("")?, &["version", "new"]).await;

    assert_eq!(refused.errors, "src/bootstrap/app.rs declares no API: its function `configure` returns the `App`.\n");
    Ok(())
}
