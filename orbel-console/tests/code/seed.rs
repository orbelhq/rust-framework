use serde_json::{Value, json};

use crate::project::{Test, orbel, project, read, write};

#[tokio::test]
async fn writes_the_seed_and_the_line_that_runs_it() -> Test {
    let project = project()?;
    let made = orbel(&project, &["make", "seed", "orders", "--json"]).await;
    let files = ["src/database/seeds/orders.rs", "src/lib.rs", "src/bootstrap/app.rs"];
    let expected = json!({ "files": files, "next": "Write its rows, then add them: cargo orbel db seed" });

    assert_eq!(serde_json::from_str::<Value>(&made.output)?, expected);
    assert!(read(&project, "src/lib.rs")?.contains("mod bootstrap;\n\nmod database {\n    pub(crate) mod seeds {\n"));
    assert!(read(&project, "src/bootstrap/app.rs")?.contains("use crate::database::seeds;\n"));
    Ok(())
}

#[tokio::test]
async fn runs_each_seed_after_the_others() -> Test {
    let project = project()?;
    orbel(&project, &["make", "seed", "users"]).await;
    let made = orbel(&project, &["make", "seed", "orders"]).await;
    let app = read(&project, "src/bootstrap/app.rs")?;
    let library = read(&project, "src/lib.rs")?;

    assert_eq!(made.output.lines().count(), 4, "{made:?}");
    assert!(app.contains(".seeds(seeds::users).seeds(seeds::orders)\n"), "{app}");
    assert_eq!(app.matches("use crate::database::seeds;").count(), 1);
    assert!(
        library.contains("        mod orders;\n        mod users;\n\n        pub(crate) use orders::orders;\n"),
        "{library}"
    );
    assert!(library.contains("        pub(crate) use users::users;\n    }\n}\n"), "{library}");
    Ok(())
}

#[tokio::test]
async fn imports_the_seeds_after_what_the_project_imports() -> Test {
    let configure = "pub(crate) fn configure(app: App) -> App {\n    app\n}\n";
    let imports = [
        ("use crate::kernel::Hits;\n\n", "use crate::database::seeds;\nuse crate::kernel::Hits;\n\npub"),
        ("", "use crate::database::seeds;\n\npub"),
    ];

    for (written, expected) in imports {
        let project = project()?;
        write(&project, "src/bootstrap/app.rs", &format!("{written}{configure}"))?;
        orbel(&project, &["make", "seed", "users"]).await;
        let app = read(&project, "src/bootstrap/app.rs")?;

        assert!(app.starts_with(expected), "{app}");
    }

    Ok(())
}

#[tokio::test]
async fn writes_nothing_that_it_cannot_finish() -> Test {
    let cases = [
        ("src/database/seeds/orders.rs", "", "src/database/seeds/orders.rs already exists."),
        ("src/lib.rs", "mod database {}\n", "src/lib.rs has a `mod database` without `mod seeds { ... }` in it."),
        (
            "src/bootstrap/app.rs",
            "",
            "src/bootstrap/app.rs declares no API: its function `configure` returns the `App`.",
        ),
    ];

    for (path, code, refusal) in cases {
        let project = project()?;
        write(&project, path, code)?;
        let made = orbel(&project, &["make", "seed", "orders"]).await;

        assert_eq!((made.code, made.errors.trim_end()), (1, refusal));
        assert_eq!(read(&project, path)?, code);
    }

    Ok(())
}

#[tokio::test]
async fn refuses_what_is_no_name_of_rows() -> Test {
    let project = project()?;

    for name in ["", "Orders", "../orders", "1st", "type", "items"] {
        let made = orbel(&project, &["make", "seed", name]).await;

        assert_eq!((made.code, made.errors), (1, format!("{name:?} is not a name of rows such as orders.\n")));
    }

    Ok(())
}
