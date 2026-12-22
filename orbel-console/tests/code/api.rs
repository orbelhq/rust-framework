use std::error::Error;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::project::{Test, orbel, project, read, write};

/// What `make api` says of a document with these paths, in a new project.
async fn made(paths: Value) -> Result<Value, Box<dyn Error>> {
    let project = project()?;

    made_in(&project, &paths).await
}

async fn made_in(project: &TempDir, paths: &Value) -> Result<Value, Box<dyn Error>> {
    write(project, "openapi.json", &json!({ "paths": paths }).to_string())?;
    let document = project.path().join("openapi.json");
    let made = orbel(project, &["make", "api", document.to_str().ok_or("not a text")?, "--json"]).await?;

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
async fn refusal(schema: Value) -> Result<String, Box<dyn Error>> {
    let body = json!({ "properties": { "name": schema } });
    let made = made(json!({ "/v1/people": post(&body) })).await?;

    Ok(made.pointer("/refused/0/reason").and_then(Value::as_str).unwrap_or_default().to_owned())
}

#[tokio::test]
async fn tells_what_became_of_each_collection() -> Test {
    let named = named();
    let empty = post(&json!({ "properties": { "id": { "type": "integer" } } }));
    let paths = json!({
        "/v1/dogs": named, "/v1/dogs/{id}": named, "/v7/cats": named, "/v1/cow": named, "/v1/Cows": named,
        "/v1/pigs": empty, "/v1/ducks": { "get": {} }, "/login": named,
        "/v1/hens": { "post": { "requestBody": { "content": { "image/png": {} } } } },
    });
    let expected = json!({ "created": ["/v1/dogs"], "skipped": [], "refused": [
        { "path": "/v7/cats", "reason": "src/routes/api.rs has no list `V7`: start this version first." },
        { "path": "/v1/cow", "reason": "its path is not the plural of a model, such as product-lines" },
        { "path": "/v1/Cows", "reason": "its path is not the plural of a model, such as product-lines" },
        { "path": "/v1/pigs", "reason": "the body of its POST has no field" },
        { "path": "/v1/hens", "reason": "its POST has no JSON body" },
    ], "missing": ["POST /v1/dogs/{id}", "POST /v7/cats", "POST /v1/cow", "POST /v1/Cows", "POST /v1/pigs",
        "GET /v1/ducks", "POST /login", "POST /v1/hens"],
       "added": ["GET /v1/dogs", "GET /v1/dogs/{id}", "PATCH /v1/dogs/{id}", "DELETE /v1/dogs/{id}"],
       "error": "A domain was refused." });

    assert_eq!(made(paths).await?, expected);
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
    assert_eq!(made.get("error"), Some(&json!("A domain was refused.")));
    Ok(())
}

#[tokio::test]
async fn refuses_a_default_that_no_code_can_hold() -> Test {
    let too_long = "name: its `default` is too long: a text takes 500 characters, a list or an object 50";
    let texts = json!({ "type": "array", "items": { "type": "string" }, "default": ["a".repeat(30), "b".repeat(30)] });
    let options = json!({ "type": "object", "default": { "a".repeat(30): 1, "b".repeat(30): 2 } });
    let schemas = [
        (json!({ "type": "integer", "maximum": 5, "default": 6 }), "name: its `default` breaks its own rules"),
        (json!({ "type": "integer", "default": 2.0 }), "name: its `default` is not written as a value of its type"),
        (json!({ "type": "string", "default": "a".repeat(501) }), too_long),
        (texts, too_long),
        (options, too_long),
    ];

    for (schema, reason) in schemas {
        assert_eq!(refusal(schema).await?, reason);
    }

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
    write(&project, "src/routes/api.rs", "const V1: &[Routes] = &[crate::people::routes];\n")?;
    let document = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/code/openapi.json");
    let made = orbel(&project, &["make", "api", document]).await?;

    assert!(made.output.starts_with("Created: /v1/gauges, /v1/authors\nAlready there: /v1/people\nTo write"));
    assert!(made.output.contains("\nTo write by hand: GET /health\n"), "{}", made.output);
    Ok(())
}

#[tokio::test]
async fn adds_a_domain_to_its_version_alone() -> Test {
    let project = project()?;
    let versions = "const V1: &[Domain] = &[];\nconst V2: &[Domain] = &[crate::cats::routes];\n";
    write(&project, "src/routes/api.rs", versions)?;
    made_in(&project, &json!({ "/v1/dogs": named(), "/v2/pigs": named() })).await?;
    let expected = versions.replace("cats::routes", "cats::routes, crate::pigs::routes");

    assert_eq!(read(&project, "src/routes/api.rs")?, expected.replace("[]", "[crate::dogs::routes]"));
    Ok(())
}

#[tokio::test]
async fn fails_when_it_refuses_a_domain_and_writes_the_others() -> Test {
    let project = project()?;
    write(&project, "openapi.json", &json!({ "paths": { "/v1/dogs": named(), "/v1/cow": named() } }).to_string())?;
    let document = project.path().join("openapi.json");
    let made = orbel(&project, &["make", "api", document.to_str().ok_or("not a text")?]).await?;

    assert_eq!((made.code, made.output.as_str()), (1, ""));
    assert!(made.errors.starts_with("Created: /v1/dogs\nNot created: /v1/cow, its path"), "{}", made.errors);
    assert!(project.path().join("src/dogs.rs").exists());
    Ok(())
}

#[tokio::test]
async fn refuses_a_domain_that_another_version_serves() -> Test {
    let project = project()?;
    let paths = json!({ "/v1/dogs": named(), "/v7/dogs": named() });
    write(&project, "src/dogs.rs", "")?;
    let made = made_in(&project, &paths).await?;
    let expected = json!([
        { "path": "/v1/dogs", "reason": "the domain exists: add crate::dogs::routes to `V1` in src/routes/api.rs" },
        { "path": "/v7/dogs", "reason": "src/routes/api.rs has no list `V7`: start this version first." },
    ]);

    assert_eq!(made.get("refused"), Some(&expected));
    Ok(())
}

#[tokio::test]
async fn needs_an_openapi_document() -> Test {
    let project = project()?;
    let missing = orbel(&project, &["make", "api"]).await?;
    write(&project, "other.json", "{}")?;
    let other = project.path().join("other.json");
    let other = orbel(&project, &["make", "api", other.to_str().ok_or("not a text")?]).await?;

    assert!(missing.errors.starts_with("openapi.json: No such file"));
    assert_eq!(other.errors, "This is no OpenAPI document: it has no `paths`.\n");
    Ok(())
}
