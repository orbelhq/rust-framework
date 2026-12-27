use serde_json::{Map, Value};

use crate::field::{Field, Property};
use crate::names::{Names, model_at};
use crate::resource::Resource;

/// A collection of an `OpenAPI` document that a `POST` fills, such as `/v1/products`.
pub(crate) struct Collection<'a> {
    /// Its path in the document.
    pub(crate) written: &'a str,
    version: u32,
    path: &'a str,
    post: &'a Value,
}

/// The collections of the document.
pub(crate) fn collections(document: &Value) -> Vec<Collection<'_>> {
    let paths = document.get("paths").and_then(Value::as_object).into_iter().flatten();

    paths.filter_map(|(written, methods)| collection(written, methods.get("post")?)).collect()
}

fn collection<'a>(written: &'a str, post: &'a Value) -> Option<Collection<'a>> {
    let (version, path) = written.strip_prefix("/v")?.split_once('/')?;
    let version = version.parse().ok()?;

    (!path.contains(['/', '{'])).then_some(Collection { written, version, path, post })
}

/// The domain of a collection, or why no code can hold it.
pub(crate) fn resource(document: &Value, of: &Collection<'_>) -> Result<Resource, String> {
    let names: Names = model_at(of.path).parse()?;

    if names.path != of.path {
        return Err(String::from("its path is not the plural of a model, such as product-lines"));
    }

    if of.version == 0 {
        return Err(String::from("its version is not 1 or later"));
    }

    let fields = fields(&body(document, of.post)?)?;

    Ok(Resource { names, fields, version: of.version })
}

/// The schema of the JSON body, with every part that it refers to in its place.
fn body(document: &Value, post: &Value) -> Result<Value, String> {
    let sent = inlined(document, post.get("requestBody").unwrap_or(&Value::Null), &[])?;

    sent.pointer("/content/application~1json/schema").cloned().ok_or_else(|| String::from("its POST has no JSON body"))
}

/// The fields of the body, but the id, which the table gives.
fn fields(body: &Value) -> Result<Vec<Field>, String> {
    let properties = body.get("properties").and_then(Value::as_object).into_iter().flatten();
    let fields = properties.filter(|(name, _)| *name != "id").map(|(name, schema)| field(body, name, schema));
    let fields = fields.collect::<Result<Vec<_>, _>>()?;

    if fields.is_empty() { Err(String::from("the body of its POST has no field")) } else { Ok(fields) }
}

fn field(body: &Value, name: &str, schema: &Value) -> Result<Field, String> {
    let required = body.get("required").and_then(Value::as_array);
    let required = required.is_some_and(|names| names.contains(&Value::from(name)));

    Field::try_from(Property { name, schema, required }).map_err(|reason| format!("{name}: {reason}"))
}

fn inlined(document: &Value, part: &Value, within: &[&str]) -> Result<Value, String> {
    match part {
        Value::Object(members) => object(document, members, within),
        Value::Array(parts) => list(document, parts, within),
        plain => Ok(plain.clone()),
    }
}

fn list(document: &Value, parts: &[Value], within: &[&str]) -> Result<Value, String> {
    parts.iter().map(|part| inlined(document, part, within)).collect()
}

fn object(document: &Value, members: &Map<String, Value>, within: &[&str]) -> Result<Value, String> {
    if let Some(pointer) = members.get("$ref").and_then(Value::as_str) {
        return referred(document, pointer, within);
    }

    members.iter().map(|(name, part)| Ok((name.clone(), inlined(document, part, within)?))).collect()
}

fn referred(document: &Value, pointer: &str, within: &[&str]) -> Result<Value, String> {
    let part = pointer.strip_prefix('#').and_then(|pointer| document.pointer(pointer));
    let part = part.filter(|_| !within.contains(&pointer));
    let part = part.ok_or_else(|| format!("{pointer} is not in the document, or refers to itself"))?;

    inlined(document, part, &[within, &[pointer]].concat())
}
