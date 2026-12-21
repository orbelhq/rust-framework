use serde_json::{Map, Value, json};

use super::Input;
use super::field::Field;
use super::rule::Rule;
use super::slot::Slot;

/// The JSON Schema of an input, which its fields fill in.
#[derive(Debug, Default)]
pub struct Shape {
    properties: Map<String, Value>,
    required: Vec<String>,
}

impl Shape {
    pub(crate) fn of<T: Input>() -> Self {
        let mut shape = Self::default();
        T::describe(&mut shape);
        shape
    }

    /// Adds the field `name`, with the type, the presence and the rules that
    /// [`Fields::take`](super::Fields::take) checks.
    pub fn field<T: Slot>(&mut self, name: &str, rules: &[Rule<T::Value>]) {
        let mut schema = T::Value::schema();

        for (keyword, value) in rules.iter().map(Rule::keyword) {
            schema.insert(keyword.to_owned(), value);
        }

        self.required.extend(T::REQUIRED.then(|| name.to_owned()));
        self.properties.insert(name.to_owned(), T::presence(schema));
    }

    /// The schema of a JSON body.
    pub(crate) fn into_body(self) -> Value {
        json!({ "type": "object", "properties": self.properties, "required": self.required })
    }

    /// The parameters of a query string, one for each field.
    pub(crate) fn into_query(self) -> impl Iterator<Item = Value> {
        let Self { properties, required } = self;

        properties.into_iter().map(move |(name, schema)| {
            json!({ "required": required.contains(&name), "name": name, "in": "query", "schema": schema })
        })
    }
}
