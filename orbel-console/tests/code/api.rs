use std::error::Error;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::project::{Test, orbel, project, read, write};

/// What `make api` says of a document with these paths, in a new project.
async fn made(paths: Value) -> Result<Value, Box<dyn Error + Send + Sync>> {
    let project = project()?;

    made_in(&project, &paths).await
}

async fn made_in(project: &TempDir, paths: &Value) -> Result<Value, Box<dyn Error + Send + Sync>> {
    write(project, "openapi.json", &json!({ "paths": paths }).to_string())?;
    let made = orbel(project, &["make", "api", "--json"]).await;

    Ok(serde_json::from_str(&made.output)?)
}

/// A `POST` whose JSON body has this schema.
fn post(schema: &Value) -> Value {
    json!({ "post": { "requestBody": { "content": { "application/json": { "schema": schema } } } } })
}

/// A `POST` whose body has a name.
fn named() -> Value {
    post(&json!({ "properties": { "name": { "type": "string" } } }))
}

/// Why no domain comes from a body whose field `name` has this schema.
async fn refusal(schema: Value) -> Result<String, Box<dyn Error + Send + Sync>> {
    let body = json!({ "properties": { "name": schema } });
    let made = made(json!({ "/v1/people": post(&body) })).await?;

    Ok(made.pointer("/refused/0/reason").and_then(Value::as_str).unwrap_or_default().to_owned())
}

#[tokio::test]
async fn tells_what_became_of_each_collection() -> Test {
    let named = named();
    let empty = post(&json!({ "properties": { "id": { "type": "integer" } } }));
    let paths = json!({
        "/v1/dogs": named, "/v1/dogs/{id}": named, "/v1/cow": named, "/v1/Cows": named,
        "/v1/pigs": empty, "/v1/ducks": { "get": {} }, "/login": named,
        "/v1/hens": { "post": { "requestBody": { "content": { "image/png": {} } } } },
    });
    let made = made(paths).await?;
    let expected = json!([
        { "path": "/v1/cow", "reason": "its path is not the plural of a model, such as product-lines" },
        { "path": "/v1/Cows", "reason": "its path is not the plural of a model, such as product-lines" },
        { "path": "/v1/pigs", "reason": "the body of its POST has no field" },
        { "path": "/v1/hens", "reason": "its POST has no JSON body" },
    ]);

    assert_eq!(made.pointer("/files/0"), Some(&json!("src/dogs.rs")));
    assert_eq!(made.get("skipped"), Some(&json!([])));
    assert_eq!(made.get("refused"), Some(&expected));
    Ok(())
}

#[tokio::test]
async fn refuses_a_field_that_no_code_can_hold() -> Test {
    let schemas = [
        (json!({ "type": ["string", "integer"] }), "name: its schema must have one type"),
        (json!({ "type": "file" }), "name: the type \"file\" is not known"),
        (json!({ "type": "array" }), "name: its list has no `items`"),
        (
            json!({ "type": "string", "pattern": "^[0-9]{4}$" }),
            "name: no value tried fits both its rules and a line of the test, 50 characters: give it such an `example`",
        ),
        (json!({ "$ref": "#/nothing" }), "#/nothing is not in the document, or refers to itself"),
    ];

    for (schema, reason) in schemas {
        assert_eq!(refusal(schema).await?, reason);
    }

    assert!(refusal(json!({ "type": "string", "minLength": "one" })).await?.starts_with("name: "));
    Ok(())
}

#[tokio::test]
async fn refuses_a_body_that_contains_itself() -> Test {
    let itself = "#/paths/~1v1~1trees/post/requestBody/content/application~1json/schema";
    let tree = json!({ "properties": { "parent": { "$ref": itself } } });
    let made = made(json!({ "/v1/trees": post(&tree) })).await?;
    let reason = format!("{itself} is not in the document, or refers to itself");

    assert_eq!(made.pointer("/refused/0/reason"), Some(&json!(reason)));
    Ok(())
}

#[tokio::test]
async fn tries_the_values_that_the_document_gives() -> Test {
    let pattern = json!({ "type": "string", "pattern": "^[0-9]{4}$" });

    for (name, value) in [("example", json!("2026")), ("default", json!("2026")), ("examples", json!(["2026"]))] {
        let mut schema = pattern.clone();
        schema.as_object_mut().ok_or("no object")?.insert(name.into(), value);
        assert_eq!(refusal(schema).await?, "", "{name}");
    }

    Ok(())
}

#[tokio::test]
async fn leaves_a_domain_that_exists() -> Test {
    let project = project()?;
    write(&project, "src/people.rs", "")?;
    write(&project, "openapi.json", include_str!("openapi.json"))?;
    let made = orbel(&project, &["make", "api"]).await;

    assert!(made.output.starts_with("Written: src/gauges.rs\n"), "{made:?}");
    assert!(made.output.ends_with("Create its table: cargo orbel migrate\nAlready there: /v1/people\n"), "{made:?}");
    Ok(())
}

#[tokio::test]
async fn adds_each_domain_to_its_version() -> Test {
    let project = project()?;
    made_in(&project, &json!({ "/v2/pigs": named(), "/v1/dogs": named(), "/v2/cats": named() })).await?;
    let app = read(&project, "src/bootstrap/app.rs")?;

    assert_eq!(app.matches(".versions(2)").count(), 1, "{app}");
    assert!(read(&project, "src/pigs.rs")?.ends_with("pub(crate) use routes::routes_v2;\n"));
    assert!(read(&project, "src/cats/routes.rs")?.contains("fn routes_v2(app: &App) -> Routes {"));
    assert!(read(&project, "src/dogs.rs")?.ends_with("pub(crate) use routes::routes;\n"));
    Ok(())
}

#[tokio::test]
async fn fails_when_it_refuses_a_domain_and_writes_the_others() -> Test {
    let project = project()?;
    write(
        &project,
        "openapi.json",
        &json!({ "paths": { "/v0/pigs": named(), "/v1/dogs": named(), "/v1/cow": named() } }).to_string(),
    )?;
    let made = orbel(&project, &["make", "api"]).await;

    assert_eq!((made.code, made.output.as_str()), (1, ""));
    assert!(made.errors.contains("\nNot written: /v1/cow: its path is not the plural"), "{}", made.errors);
    assert!(made.errors.contains("\nNot written: /v0/pigs: its version is not 1 or later"), "{}", made.errors);
    assert!(project.path().join("src/dogs.rs").exists());
    Ok(())
}

#[tokio::test]
async fn tells_that_there_is_nothing_to_write() -> Test {
    let project = project()?;
    write(&project, "openapi.json", &json!({ "paths": { "/v1/cow": named() } }).to_string())?;
    let refused = orbel(&project, &["make", "api"]).await;
    write(&project, "src/bootstrap/app.rs", "fn app() { configure(1) }\nfn configure() { app(1); }\n")?;
    let broken = made_in(&project, &json!({ "/v2/dogs": named() })).await?;

    assert!(refused.errors.starts_with("Not written: /v1/cow: "), "{refused:?}");
    assert!(broken.pointer("/refused/0/reason").is_some_and(|reason| reason.to_string().contains("declares no API")));
    Ok(())
}

#[tokio::test]
async fn needs_an_openapi_document() -> Test {
    let project = project()?;
    let missing = orbel(&project, &["make", "api"]).await;
    write(&project, "other.json", "{}")?;
    let other = orbel(&project, &["make", "api", "other.json"]).await;

    assert!(missing.errors.contains("openapi.json: No such file"));
    assert_eq!(other.errors, "This is no OpenAPI document: it has no `paths`.\n");
    Ok(())
}
