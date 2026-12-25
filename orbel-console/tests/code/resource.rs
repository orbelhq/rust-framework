use std::error::Error;

use orbel::{App, Config};
use orbel_console::{Console, Outcome};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::project::{Test, orbel, project, read, write};

async fn make(project: &TempDir, arguments: &[&str]) -> Outcome {
    orbel(project, &[&["make", "resource"], arguments].concat()).await
}

#[tokio::test]
async fn lists_the_files_that_it_writes() -> Test {
    let project = project()?;
    let made = make(&project, &["ProductLine", "name:string", "--json"]).await;
    let domain = ["routes", "handlers", "params", "response", "service", "product_line"];
    let domain = domain.map(|file| format!("src/product_lines/{file}.rs"));
    let others = [
        "tests/feature/product_lines.rs",
        "src/database/migrations/0001_create_product_lines.sql",
        "src/lib.rs",
        "src/bootstrap/routes.rs",
        "tests/feature/main.rs",
    ];
    let files = [&[String::from("src/product_lines.rs")], domain.as_slice(), &others.map(String::from)].concat();
    let expected = json!({ "files": files, "next": "Create its table: cargo orbel migrate" });

    assert_eq!(serde_json::from_str::<Value>(&made.output)?, expected);
    Ok(())
}

#[tokio::test]
async fn creates_the_table_of_the_domain() -> Test {
    let project = project()?;
    make(&project, &["Order", "name:string", "at:datetime", "day:date", "page:url", "total:number"]).await;
    let expected = "-- create_orders: applied once by `orbel migrate`, in a transaction.
CREATE TABLE orders (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    \"name\" VARCHAR(255) NOT NULL,
    \"at\" TIMESTAMP NOT NULL,
    \"day\" VARCHAR(10) NOT NULL,
    \"page\" TEXT NOT NULL,
    \"total\" DOUBLE PRECISION NOT NULL
);
";

    assert_eq!(read(&project, "src/database/migrations/0001_create_orders.sql")?, expected);
    let model = read(&project, "src/orders/order.rs")?;
    assert!(model.contains(r#"= &["name", "at", "day", "page", "total"];"#), "{model}");
    Ok(())
}

#[tokio::test]
async fn writes_the_sql_of_the_database_of_the_project() -> Test {
    let servers = [
        ("mysql://localhost/api", "id BIGINT AUTO_INCREMENT PRIMARY KEY,\n    `at` DATETIME(6) NOT NULL\n"),
        (
            "postgres://localhost/api",
            "id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,\n    \"at\" TIMESTAMPTZ NOT NULL\n",
        ),
    ];

    for (address, columns) in servers {
        let project = project()?;
        let config = Config { database_url: address.parse()?, ..Config::default() };
        let line = ["make", "resource", "Visit", "at:datetime"];
        let made = Console::new(App::new).call(project.path(), config, &line).await;

        assert_eq!(made.code, 0, "{made:?}");
        assert!(read(&project, "src/database/migrations/0001_create_visits.sql")?.contains(columns));
    }

    Ok(())
}

#[tokio::test]
async fn adds_each_domain_to_the_last_version() -> Test {
    let project = project()?;
    make(&project, &["Category", "name:string"]).await;
    make(&project, &["Address", "city:string"]).await;
    let api = read(&project, "src/bootstrap/routes.rs")?;

    assert!(read(&project, "src/lib.rs")?.contains("mod addresses;\nmod bootstrap;\nmod categories;\n"));
    assert!(api.contains("\n\nuse crate::addresses;\nuse crate::categories;\n\nuse super::app::app;\n"), "{api}");
    assert!(api.contains("    app(config).version(1, categories::routes).version(1, addresses::routes)\n}"), "{api}");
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
        "Route",
        "Datum",
        "Service",
        "AModelWhoseNameIsLongerThanTheLimit",
    ];
    let fields = ["name", "name:text", "Name:string", "id:integer", "data:string", "self:string"];
    let lines = models.map(|model| [model, "name:string"]).into_iter().chain(fields.map(|field| ["Product", field]));

    for line in lines {
        assert_eq!(make(&project, &line).await.code, 2, "{line:?}");
    }

    Ok(())
}

#[tokio::test]
async fn never_writes_over_a_file() -> Test {
    let project = project()?;
    write(&project, "tests/feature/products.rs", "// Mine.\n")?;
    let refused = make(&project, &["Product", "name:string"]).await;
    let twice = make(&project, &["Price", "amount:integer", "amount:number"]).await;

    assert_eq!(refused.errors, "tests/feature/products.rs already exists.\n");
    assert_eq!(twice.errors, "Two fields have the same name.\n");
    assert!(!project.path().join("src/products.rs").exists());
    Ok(())
}

#[tokio::test]
async fn refuses_more_fields_than_a_function_can_hold() -> Test {
    let fields: Vec<String> = ('a'..='q').map(|letter| format!("{letter}_size:integer")).collect();
    let line = [vec!["Price"], fields.iter().map(String::as_str).collect()].concat();
    let refused = make(&project()?, &line).await;

    assert_eq!(refused.errors, "16 fields at most: put the others in a domain of their own.\n");
    Ok(())
}

/// What the command says, and writes, when a file of the project holds this instead.
async fn made_with(path: &str, code: &str) -> Result<(String, bool), Box<dyn Error + Send + Sync>> {
    let project = project()?;
    write(&project, path, code)?;
    let refused = make(&project, &["Product", "name:string"]).await;

    Ok((refused.errors, project.path().join("src/products.rs").exists()))
}

#[tokio::test]
async fn writes_nothing_in_a_project_laid_out_otherwise() -> Test {
    let unnamed = made_with("Cargo.toml", "[package]\n").await?;
    let otherwise = made_with("src/bootstrap/routes.rs", "fn app() { api(1) }\nfn api() { app(1); }\n").await?;
    let nothing = make(&tempfile::tempdir()?, &["Product", "name:string"]).await;

    assert_eq!(unnamed, (String::from("Cargo.toml names no package.\n"), false));
    assert_eq!(
        otherwise,
        (String::from("src/bootstrap/routes.rs declares no API: its function `api` returns the `App`.\n"), false)
    );
    assert!(nothing.errors.starts_with("src/bootstrap/routes.rs: No such file"));
    Ok(())
}

#[tokio::test]
async fn says_when_the_files_are_not_formatted() -> Test {
    let (errors, written) = made_with("Cargo.toml", "[package]\nname = \"app\"\nedition = \"1\"\n").await?;

    assert!(errors.starts_with("`cargo fmt` failed: "));
    assert!(written);
    Ok(())
}
