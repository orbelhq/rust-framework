use syn::{Attribute, Expr, Lit, Meta};

use crate::condition;
use crate::syntax::{attribute_words, last_name};

/// Attributes that quiet a lint, skip a test, the format or the coverage, or move a module out of sight.
const SUPPRESSIONS: [&str; 7] = ["allow", "expect", "warn", "ignore", "path", "skip", "coverage"];

/// Why an attribute is refused, one message for each reason.
pub(super) fn refusals(attribute: &Attribute) -> Vec<String> {
    let word = attribute_words(&attribute.meta).into_iter().find(|word| SUPPRESSIONS.contains(&word.as_str()));
    let quiet = word.map(|word| format!("the attribute `{word}` is refused: fix the cause instead"));
    let hidden =
        condition::hides(attribute).then(|| String::from("a condition that can hide code from the check is refused"));
    let skipped = skips_an_example(&attribute.meta)
        .then(|| String::from("an example marked `ignore` is refused: it is a test that never runs"));

    [quiet, hidden, skipped].into_iter().flatten().collect()
}

/// Tells whether a line of documentation starts an example that is not built.
fn skips_an_example(meta: &Meta) -> bool {
    let text = match meta {
        Meta::NameValue(pair) if last_name(&pair.path) == "doc" => text(&pair.value),
        _ => String::new(),
    };

    text.lines()
        .filter_map(language)
        .flat_map(|language| language.split([',', ' ']))
        .any(|word| word.starts_with("ignore"))
}

fn text(value: &Expr) -> String {
    match value {
        Expr::Lit(literal) if let Lit::Str(text) = &literal.lit => text.value(),
        _ => String::new(),
    }
}

/// What follows the mark that starts an example.
fn language(line: &str) -> Option<&str> {
    let line = line.trim_start_matches([' ', '*', '>']);
    let language = line.strip_prefix("```").or_else(|| line.strip_prefix("~~~"))?;

    Some(language.trim_start_matches(['`', '~', ' ']))
}
