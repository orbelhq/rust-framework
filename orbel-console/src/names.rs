use std::str::FromStr;

use heck::{ToKebabCase, ToSnakeCase, ToUpperCamelCase};
use orbel_check::vague_word;
use pluralizer::pluralize;
use serde::Serialize;
use syn::Ident;

/// The names that the code of a domain already holds.
const TAKEN: [&str; 32] = [
    "Created",
    "Deserialize",
    "FnOnce",
    "From",
    "Input",
    "Json",
    "JsonSchema",
    "Migration",
    "Model",
    "NoContent",
    "Option",
    "Page",
    "Paging",
    "Patch",
    "Path",
    "Precondition",
    "Problem",
    "Resource",
    "Result",
    "Router",
    "Self",
    "Send",
    "Serialize",
    "State",
    "StatusCode",
    "Storage",
    "StorageError",
    "String",
    "Table",
    "Target",
    "Value",
    "Vec",
];

/// A longer name would push the code past the limits of the project.
const LONGEST: usize = 32;

/// The names that the code of a domain takes from its model, such as `ProductLine`.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Names {
    /// The type of one: `ProductLine`.
    model: String,
    /// The type of its use cases: `ProductLines`.
    models: String,
    /// Its module and its table: `product_lines`.
    pub(crate) module: String,
    /// Its path in a URL: `product-lines`.
    pub(crate) path: String,
    /// The words of one: `product line`.
    singular: String,
    /// One, in a sentence: `a product line`.
    one: String,
    /// Several, in a sentence: `product lines`.
    many: String,
}

impl FromStr for Names {
    type Err = String;

    fn from_str(model: &str) -> Result<Self, String> {
        check(model)?;
        let name = model.to_snake_case();
        let module = plural(&name)?;
        let singular = name.replace('_', " ");

        Ok(Self {
            model: model.to_owned(),
            models: module.to_upper_camel_case(),
            path: module.to_kebab_case(),
            one: format!("{} {singular}", article(&singular)),
            many: module.replace('_', " "),
            module,
            singular,
        })
    }
}

fn check(model: &str) -> Result<(), String> {
    if !is_written(model) {
        return Err(format!(
            "write it as Product or ProductLine, in {LONGEST} letters at most, counting one more between two words"
        ));
    }

    if is_refused(model) {
        return Err(String::from("the framework has this name, or it is too vague: say what it is in your domain"));
    }

    Ok(())
}

fn is_refused(model: &str) -> bool {
    TAKEN.contains(&model) || vague_word(model).is_some() || vague_word(&pluralize(model, 2, false)).is_some()
}

fn is_written(model: &str) -> bool {
    model.is_ascii() && model.to_snake_case().len() <= LONGEST && model.to_upper_camel_case() == model
}

/// The model of a path: `ProductLine` for `product-lines`.
pub(crate) fn model_at(path: &str) -> String {
    let name = path.to_snake_case();
    let (before, last) = name.split_at(last_word(&name));

    (before.to_owned() + &pluralize(last, 1, false)).to_upper_camel_case()
}

/// Where the last word of the name starts.
fn last_word(name: &str) -> usize {
    name.rfind('_').map_or(0, |underscore| underscore + 1)
}

/// The plural of the last word of the name: `product_lines` for `product_line`.
fn plural(name: &str) -> Result<String, String> {
    let (before, last) = name.split_at(last_word(name));
    let several = pluralize(last, 2, false);

    if several == last {
        Err(format!("{last} has no plural to name the table"))
    } else {
        Ok(before.to_owned() + &several)
    }
}

fn article(noun: &str) -> &'static str {
    if noun.starts_with(['a', 'e', 'i', 'o']) { "an" } else { "a" }
}

/// The name as Rust code writes it: `r#type` for `type`.
pub(crate) fn identifier(name: &str) -> Result<String, String> {
    let raw = format!("r#{name}");
    let written = [name, &raw].into_iter().find(|written| syn::parse_str::<Ident>(written).is_ok());

    written.map(str::to_owned).ok_or_else(|| format!("Rust cannot give the name {name:?}"))
}
