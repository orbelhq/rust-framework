use std::str::FromStr;

use heck::ToSnakeCase;
use orbel_check::vague_word;
use serde::Serialize;

use crate::names::identifier;

/// What the code of a field takes from its type.
#[derive(Debug, Clone, Copy, Serialize)]
struct Kind {
    /// The word that names it in a command.
    #[serde(skip)]
    word: &'static str,
    rust: &'static str,
    /// Two values in JSON, for the tests.
    sample: &'static str,
    other: &'static str,
}

const KINDS: [Kind; 5] = [
    Kind { word: "string", rust: "String", sample: "\"First\"", other: "\"Second\"" },
    Kind { word: "int", rust: "i64", sample: "1", other: "2" },
    Kind { word: "float", rust: "f64", sample: "1.5", other: "2.5" },
    Kind { word: "bool", rust: "bool", sample: "true", other: "false" },
    Kind { word: "array", rust: "Vec<String>", sample: "[\"First\"]", other: "[\"Second\"]" },
];

/// A field of a model, written `price:float`.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Field {
    /// Its name in JSON and in the table.
    pub(crate) name: String,
    /// Its name in the code: `r#type` for `type`.
    ident: String,
    #[serde(flatten)]
    kind: Kind,
}

impl FromStr for Field {
    type Err = String;

    fn from_str(written: &str) -> Result<Self, String> {
        let (name, word) = written.split_once(':').ok_or("write it as name:string")?;
        let kind = KINDS.into_iter().find(|kind| kind.word == word);
        let kind = kind.ok_or("the types are string, int, float, bool and array")?;
        check(name)?;

        Ok(Self { name: name.to_owned(), ident: identifier(name)?, kind })
    }
}

fn check(name: &str) -> Result<(), String> {
    if !is_written(name) {
        return Err(String::from("write its name as price or in_stock, in 32 letters at most"));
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
    name.is_ascii() && name.len() <= 32 && name.to_snake_case() == name
}
