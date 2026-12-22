use schemars::Schema;
use schemars::transform::transform_subschemas;
use serde_json::{Value, json};

/// The mark of a property that takes `null`, which no schema shows.
pub(super) const NULLABLE: &str = "x-orbel-nullable";

/// Refuses `null` in each property that has no mark: an `Option<T>` is a field that the client may leave out, and only
/// a [`Patch`](super::Patch) is one that it may clear.
pub(super) fn refuse_null(schema: &mut Schema) {
    let properties = schema.get_mut("properties").and_then(Value::as_object_mut).into_iter().flatten();

    properties.filter_map(|(_, property)| property.try_into().ok()).for_each(settle);
    transform_subschemas(&mut refuse_null, schema);
}

fn settle(property: &mut Schema) {
    if property.as_object_mut().and_then(|members| members.shift_remove(NULLABLE)).is_some() {
        return;
    }

    // How each keyword that lists what a value may be says `null`.
    for (keyword, null) in [("type", json!("null")), ("enum", json!(null)), ("anyOf", json!({ "type": "null" }))] {
        remove_choice(property.get_mut(keyword), &null);
    }

    name_only_type(property);
}

fn remove_choice(choices: Option<&mut Value>, removed: &Value) {
    let Some(choices) = choices.and_then(Value::as_array_mut) else { return };

    choices.retain(|choice| choice != removed);
}

/// Writes `"type": ["string"]` as `"type": "string"`.
fn name_only_type(property: &mut Schema) {
    if let Some([only]) = property.get("type").and_then(Value::as_array).map(Vec::as_slice) {
        let only = only.clone();
        property.insert(String::from("type"), only);
    }
}

#[cfg(test)]
mod tests {
    use schemars::json_schema;

    use super::refuse_null;

    #[test]
    fn keeps_a_choice_that_is_the_word_null() {
        let mut schema =
            json_schema!({ "properties": { "word": { "type": ["string", "null"], "enum": ["null", "x", null] } } });
        refuse_null(&mut schema);

        assert_eq!(schema, json_schema!({ "properties": { "word": { "type": "string", "enum": ["null", "x"] } } }));
    }
}
