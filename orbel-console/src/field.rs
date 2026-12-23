use std::str::FromStr;

use heck::ToSnakeCase;
use orbel_check::vague_word;
use serde::Serialize;
use serde_json::{Value, json};

use crate::names::identifier;
use crate::samples::samples;
use crate::schema::{Shape, shape};

/// A line of the code of a domain holds the name three times: a longer one would be cut in several lines.
const LONGEST: usize = 26;

/// A field of a model, written `price:number` in a command.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Field {
    /// Its name in JSON and in the table.
    pub(crate) name: String,
    /// Its name in the code: `r#type` for `type`.
    ident: String,
    /// Whether the client must send it when it creates one.
    required: bool,
    /// Whether the model may have no value for it.
    pub(crate) optional: bool,
    #[serde(flatten)]
    shape: Shape,
    /// Two valid values, as the code of a test writes them.
    samples: [String; 2],
}

/// A property of a JSON Schema.
pub(crate) struct Property<'a> {
    pub(crate) name: &'a str,
    pub(crate) schema: &'a Value,
    pub(crate) required: bool,
}

impl Field {
    pub(crate) fn has_two_samples(&self) -> bool {
        let [first, second] = &self.samples;

        first != second
    }

    /// The type of its column, `None` for a moment, which each database names its own way.
    pub(crate) fn column(&self) -> Option<String> {
        self.shape.column.clone()
    }
}

impl TryFrom<Property<'_>> for Field {
    type Error = String;

    fn try_from(Property { name, schema, required }: Property<'_>) -> Result<Self, String> {
        check(name)?;
        let shape = shape(schema)?;

        Ok(Self {
            name: name.to_owned(),
            ident: identifier(name)?,
            required,
            optional: shape.nullable || !required,
            shape,
            samples: samples(schema)?,
        })
    }
}

impl FromStr for Field {
    type Err = String;

    fn from_str(written: &str) -> Result<Self, String> {
        let (name, word) = written.split_once(':').ok_or("write it as name:string")?;
        let (_, schema) = types().into_iter().find(|(known, _)| *known == word).ok_or_else(unknown)?;

        Self::try_from(Property { name, schema: &schema, required: true })
    }
}

/// The types of a field in a command, as JSON Schema says them.
fn types() -> [(&'static str, Value); 9] {
    [
        ("string", json!({ "type": "string", "minLength": 1, "maxLength": 255 })),
        ("integer", json!({ "type": "integer" })),
        ("number", json!({ "type": "number" })),
        ("boolean", json!({ "type": "boolean" })),
        ("date", json!({ "type": "string", "format": "date" })),
        ("datetime", json!({ "type": "string", "format": "date-time" })),
        ("email", json!({ "type": "string", "format": "email", "maxLength": 254 })),
        ("url", json!({ "type": "string", "format": "uri", "maxLength": 2048 })),
        ("uuid", json!({ "type": "string", "format": "uuid" })),
    ]
}

fn unknown() -> String {
    format!("the types are {}", types().map(|(name, _)| name).join(", "))
}

fn check(name: &str) -> Result<(), String> {
    if !is_written(name) {
        return Err(format!("write its name as price or in_stock, in {LONGEST} letters at most"));
    }

    if is_refused(name) {
        return Err(format!("{name} is given to every model, or too vague"));
    }

    Ok(())
}

fn is_refused(name: &str) -> bool {
    name == "id" || vague_word(name).is_some()
}

fn is_written(name: &str) -> bool {
    name.is_ascii() && name.len() <= LONGEST && name.to_snake_case() == name
}
