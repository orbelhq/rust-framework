use std::error::Error;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::project::{Test, orbel, project, read, write};

/// The routes of a project whose last version is 3.
const LAST: &str = r#"use orbel::App;

use crate::{orders, people};

pub fn api(config: Config) -> App {
    App::new(config)
        .version(2, people::routes)
        .deprecate(2, "2026-01-01", None)
        .version(3, people::routes)
        .version(3, orders::routes)
        .migrations(sqlx::migrate!("src/database/migrations"))
}
"#;

/// A project with these routes.
fn with_routes(code: &str) -> Result<TempDir, Box<dyn Error + Send + Sync>> {
    let project = project()?;
    write(&project, "src/bootstrap/routes.rs", code)?;

    Ok(project)
}

/// The routes of the project, on one line.
fn compact(project: &TempDir) -> std::io::Result<String> {
    Ok(read(project, "src/bootstrap/routes.rs")?.split_whitespace().collect())
}

#[tokio::test]
async fn starts_from_the_last_version() -> Test {
    let project = with_routes(LAST)?;
    let made = orbel(&project, &["version", "new", "--json"]).await;
    let next = "Change in v4 only what breaks clients; v3 keeps working.";
    let started = ".version(3,orders::routes).version(4,people::routes).version(4,orders::routes).migrations(";

    assert_eq!(
        serde_json::from_str::<Value>(&made.output)?,
        json!({ "files": ["src/bootstrap/routes.rs"], "next": next })
    );
    assert!(compact(&project)?.contains(started));
    Ok(())
}

#[tokio::test]
async fn announces_the_end_of_a_version() -> Test {
    let project = with_routes(LAST)?;
    let made = orbel(&project, &["version", "deprecate", "3", "--sunset", "9999-07-01"]).await;

    assert!(made.output.contains("Every v3 response now carries the header Deprecation and Sunset 9999-07-01."));
    assert!(compact(&project)?.contains(r#".version(3,orders::routes).deprecate(3,"20"#));
    assert!(compact(&project)?.contains(r#"Some("9999-07-01")).migrations("#));
    Ok(())
}

#[tokio::test]
async fn announces_a_deprecation_without_an_end() -> Test {
    let project = with_routes(LAST)?;
    let made = orbel(&project, &["version", "deprecate", "3"]).await;

    assert!(made.output.contains("Every v3 response now carries the header Deprecation."), "{made:?}");
    assert!(compact(&project)?.contains(r#"",None).migrations("#));
    Ok(())
}

/// Its clients have read the first date.
#[tokio::test]
async fn keeps_the_day_of_an_announcement() -> Test {
    let project = with_routes(LAST)?;
    let made = orbel(&project, &["version", "deprecate", "2", "--sunset", "9999-07-01"]).await;

    assert_eq!(made.code, 0, "{made:?}");
    assert!(
        compact(&project)?
            .contains(r#".version(2,people::routes).deprecate(2,"2026-01-01",Some("9999-07-01")).version(3"#)
    );
    Ok(())
}

#[tokio::test]
async fn refuses_what_is_no_version_and_no_date() -> Test {
    let project = with_routes(LAST)?;
    let lines =
        [(["7", "9999-01-01"], 1), (["3", "2020-01-01"], 1), (["3", "9999-02-30"], 2), (["one", "9999-01-01"], 2)];

    for ([version, sunset], code) in lines {
        let refused = orbel(&project, &["version", "deprecate", version, "--sunset", sunset]).await;

        assert_eq!(refused.code, code, "{refused:?}");
    }

    Ok(())
}

#[tokio::test]
async fn needs_a_version_to_start_from() -> Test {
    let refused = orbel(&project()?, &["version", "new"]).await;

    assert_eq!(refused.errors, "src/bootstrap/routes.rs has no `.version(1, ...)` to start from.\n");
    Ok(())
}
