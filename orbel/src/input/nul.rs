use serde_json::Value;

/// The character that `PostgreSQL` cannot keep in a text.
const NUL: char = '\0';

/// The place of the first text that holds a NUL character, such as `.seats[1].row`: that of a value, or of the name of
/// a member. It reads the whole input once, and allocates only for the place it finds.
pub(super) fn place(value: &Value) -> Option<String> {
    match value {
        Value::Array(entries) => entries.iter().enumerate().find_map(entry),
        Value::Object(members) => members.iter().find_map(member),
        _ => value.as_str().and_then(here),
    }
}

/// The empty place of a text that holds the character itself.
fn here(text: &str) -> Option<String> {
    text.contains(NUL).then(String::new)
}

fn entry((index, value): (usize, &Value)) -> Option<String> {
    place(value).map(|inside| format!("[{index}]{inside}"))
}

fn member((name, value): (&String, &Value)) -> Option<String> {
    here(name).or_else(|| place(value)).map(|inside| format!(".{name}{inside}"))
}
