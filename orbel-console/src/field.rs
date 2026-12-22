use std::str::FromStr;

use heck::ToSnakeCase;
use orbel_check::vague_word;
use serde::Serialize;
use serde_json::{Value, json};

use crate::default::{DefaultValue, default_value};
use crate::names::identifier;
use crate::samples::samples;
use crate::schema::{Shape, shape};

/// A line of the code of a domain holds the name three times: a longer one would be cut in several lines.
const LONGEST: usize = 27;

/// A field of a model, written `price:float` in a command.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Field {
    /// Its name in JSON and in the table.
    pub(crate) name: String,
    /// Its name in the code: `r#type` for `type`.
    ident: String,
    /// Whether the client must send it when it creates one.
    required: bool,
    /// Whether the model may have no value for it.
    optional: bool,
    /// Its value when the client leaves it out.
    default: Option<DefaultValue>,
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

impl TryFrom<Property<'_>> for Field {
    type Error = String;

    fn try_from(Property { name, schema, required }: Property<'_>) -> Result<Self, String> {
        check(name)?;
        let (shape, default) = (shape(schema)?, default_value(schema)?);

        Ok(Self {
            name: name.to_owned(),
            ident: identifier(name)?,
            required,
            optional: shape.nullable || !(required || default.is_some()),
            default,
            shape,
            samples: samples(schema)?,
        })
    }
}

impl FromStr for Field {
    type Err = String;

    fn from_str(written: &str) -> Result<Self, String> {
        let (name, word) = written.split_once(':').ok_or("write it as name:string")?;
        let types = [
            ("string", json!({ "type": "string", "minLength": 1, "maxLength": 255 })),
            ("int", json!({ "type": "integer" })),
            ("float", json!({ "type": "number" })),
            ("bool", json!({ "type": "boolean" })),
            ("array", json!({ "type": "array", "items": { "type": "string" } })),
        ];
        let schema = types.iter().find_map(|(known, schema)| (*known == word).then_some(schema));
        let schema = schema.ok_or("the types are string, int, float, bool and array")?;

        Self::try_from(Property { name, schema, required: true })
    }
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
