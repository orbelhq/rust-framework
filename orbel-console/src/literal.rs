use serde_json::{Map, Number, Value};

/// A longer list, or a longer text, would be over the limit of a line.
const WIDEST: usize = 50;

/// The value as the code of `json!` in a project, whose limits and lints it passes.
pub(crate) fn literal(value: &Value) -> String {
    match value {
        Value::Array(elements) => format!("[{}]", listed(elements.iter().map(literal))),
        Value::Object(members) => format!("{{{}}}", object(members)),
        _ => plain(value),
    }
}

fn plain(value: &Value) -> String {
    let text = value.as_str().map(text);

    text.or_else(|| value.as_number().map(number)).unwrap_or_else(|| value.to_string())
}

fn object(members: &Map<String, Value>) -> String {
    listed(members.iter().map(|(name, value)| format!("{}: {}", text(name), literal(value))))
}

/// The parts on one line, or each on its own when they are long: `cargo fmt` does not cut the lines of an attribute.
fn listed(parts: impl Iterator<Item = String>) -> String {
    let parts: Vec<String> = parts.collect();
    let line = parts.join(", ");
    let lines = || format!("\n{}", parts.join(",\n")).replace('\n', "\n    ") + "\n";

    if line.len() <= WIDEST { line } else { lines() }
}

/// The text between quotes, a long one on several lines, which end with the `\` that joins them.
fn text(text: &str) -> String {
    let lines = text.chars().map(escaped).fold(Vec::new(), cut);
    // Rust skips the spaces that start a line.
    let lines = lines.join("\\\n").replace("\\\n ", "\\\n\\u{20}");

    format!("\"{lines}\"")
}

/// The lines with one more letter, on a new line when the last one is full.
fn cut(mut lines: Vec<String>, letter: String) -> Vec<String> {
    match lines.last_mut().filter(|line| line.len() + letter.len() <= WIDEST) {
        Some(line) => line.push_str(&letter),
        None => lines.push(letter),
    }

    lines
}

/// The letter, or its code when nobody could read it, such as a control character.
fn escaped(letter: char) -> String {
    if letter == '\'' { letter.to_string() } else { letter.escape_debug().to_string() }
}

/// `33_612_345_678_i64`: with the separators that clippy asks for, and its type when it is not an `i32`.
fn number(value: &Number) -> String {
    let text = value.to_string();
    let (sign, digits) = text.strip_prefix('-').map_or(("", text.as_str()), |digits| ("-", digits));
    let (digits, power) = digits.find('e').map_or((digits, ""), |place| digits.split_at(place));

    [sign, &separated(digits), power, suffix(value)].concat()
}

fn separated(digits: &str) -> String {
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));

    if whole.len().max(fraction.len()) <= 5 {
        return digits.to_owned();
    }

    let whole = grouped(whole, whole.len() % 3);

    if fraction.is_empty() { whole } else { format!("{whole}.{}", grouped(fraction, 0)) }
}

/// The digits by groups of three, the first one having `first` digits.
fn grouped(digits: &str, first: usize) -> String {
    digits.char_indices().flat_map(|(place, digit)| separator(place, first).into_iter().chain([digit])).collect()
}

fn separator(place: usize, first: usize) -> Option<char> {
    (place > 0 && place % 3 == first).then_some('_')
}

fn suffix(value: &Number) -> &'static str {
    let small = value.as_i64().is_some_and(|whole| i32::try_from(whole).is_ok());
    let types = [(value.is_f64() || small, ""), (value.is_i64(), "_i64")];

    types.iter().find_map(|(fits, suffix)| fits.then_some(*suffix)).unwrap_or("_u64")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::literal;

    #[test]
    fn writes_a_number_as_clippy_asks() {
        let values = [
            (json!(-12345), "-12345"),
            (json!(-1_234_567), "-1_234_567"),
            (json!(33_612_345_678_i64), "33_612_345_678_i64"),
            (json!(u64::MAX), "18_446_744_073_709_551_615_u64"),
            (json!(12_345.678_901), "12_345.678_901"),
            (json!(1.234_567_89e300), "1.234_567_89e+300"),
        ];

        for (value, code) in values {
            assert_eq!(literal(&value), code);
        }
    }

    #[test]
    fn writes_a_text_and_a_list_that_a_reader_can_check() {
        let long = "a".repeat(50) + " b";

        assert_eq!(literal(&json!([1, { "a": null, "b": "c" }])), "[1, {\"a\": null, \"b\": \"c\"}]");
        assert_eq!(literal(&json!("l'\u{e9}t\u{e9} \u{8}\u{200b}")), "\"l'\u{e9}t\u{e9} \\u{8}\\u{200b}\"");
        assert_eq!(literal(&json!(long)), format!("\"{}\\\n\\u{{20}}b\"", "a".repeat(50)));
    }
}
