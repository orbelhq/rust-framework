use std::error::Error;

use serde_json::{Value, json};

use crate::project::{Test, orbel, project, write};

/// What `make api` says of a document with these paths, in a new project.
async fn made(paths: Value) -> Result<Value, Box<dyn Error>> {
    let project = project()?;
    write(&project, "openapi.json", &json!({ "paths": paths }).to_string())?;
    let document = project.path().join("openapi.json");
    let made = orbel(&project, &["make", "api", document.to_str().ok_or("not a text")?, "--json"]).await?;

    Ok(serde_json::from_str(&made.output)?)
}

/// A `POST` whose JSON body has this schema.
fn post(schema: &Value) -> Value {
    json!({ "post": { "requestBody": { "content": { "application/json": { "schema": schema } } } } })
}

/// Why no domain comes from a body whose field `name` has this schema.
async fn refusal(schema: Value) -> Result<String, Box<dyn Error>> {
    let body = json!({ "properties": { "name": schema } });
    let made = made(json!({ "/v1/people": post(&body) })).await?;

    Ok(made.pointer("/refused/0/reason").and_then(Value::as_str).unwrap_or_default().to_owned())
}

#[tokio::test]
async fn tells_what_became_of_each_collection() -> Test {
    let named = post(&json!({ "properties": { "name": { "type": "string" } } }));
    let empty = post(&json!({ "properties": { "id": { "type": "integer" } } }));
    let paths = json!({
        "/v1/dogs": named, "/v1/dogs/{id}": named, "/v7/cats": named, "/v1/cow": named, "/v1/Cows": named,
        "/v1/pigs": empty, "/v1/hens": { "post": {} }, "/v1/ducks": { "get": {} }, "/login": named,
    });
    let expected = json!({ "created": ["/v1/dogs"], "skipped": [], "refused": [
        { "path": "/v1/Cows", "reason": "its path is not the plural of a model, such as product-lines" },
        { "path": "/v1/cow", "reason": "its path is not the plural of a model, such as product-lines" },
        { "path": "/v1/hens", "reason": "its POST has no JSON body" },
        { "path": "/v1/pigs", "reason": "the body of its POST has no field" },
        { "path": "/v7/cats", "reason": "src/routes/v7.rs: No such file or directory (os error 2)." },
    ] });

    assert_eq!(made(paths).await?, expected);
    Ok(())
}

#[tokio::test]
async fn refuses_a_field_that_no_code_can_hold() -> Test {
    let schemas = [
        (json!({ "type": ["string", "integer"] }), "name: its schema must have one type"),
        (json!({ "type": "file" }), "name: the type \"file\" is not known"),
        (json!({ "type": "array" }), "name: its list has no `items`"),
        (json!({ "type": "string", "pattern": "^[0-9]{4}$" }), "name: no example fits its rules"),
        (json!({ "type": "string", "enum": ["\u{8}"] }), "name: its `enum` cannot be written in Rust"),
        (json!({ "$ref": "#/nothing" }), "#/nothing is not in the document, or refers to itself"),
    ];

    for (schema, reason) in schemas {
        assert_eq!(refusal(schema).await?, reason);
    }

    assert!(refusal(json!({ "type": "string", "minLength": "one" })).await?.starts_with("name: "));
    Ok(())
}

#[tokio::test]
async fn leaves_a_domain_that_exists() -> Test {
    let project = project()?;
    write(&project, "src/people.rs", "")?;
    let document = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/code/openapi.json");
    let made = orbel(&project, &["make", "api", document]).await?;

    assert!(made.output.starts_with("Created: nothing\nAlready there: /v1/people\nNot created: /v1/product, "));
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
