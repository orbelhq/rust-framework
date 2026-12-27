/// Words that say nothing of a role: refused as a name and as a word of one.
const VAGUE_WORDS: [&str; 14] = [
    "data", "item", "items", "temp", "tmp", "helper", "helpers", "manager", "managers", "util", "utils", "foo", "bar",
    "baz",
];

/// The vague word of `name`, if it has one: `user_data`, `UserData` and `USER_DATA` all give `data`.
#[must_use]
pub fn vague_word(name: &str) -> Option<&'static str> {
    let snake = snake_case(name.trim_start_matches("r#"));
    // A number after a vague word, as in `data2`, says no more.
    let words: Vec<&str> = snake.split('_').map(|word| word.trim_end_matches(char::is_numeric)).collect();

    VAGUE_WORDS.into_iter().find(|vague| words.contains(vague))
}

/// `name` in lower snake case: a capital letter starts a word, unless the whole name is in capitals.
fn snake_case(name: &str) -> String {
    if !name.chars().any(char::is_lowercase) {
        return name.to_lowercase();
    }

    name.chars().flat_map(|letter| word_break(letter).into_iter().chain(letter.to_lowercase())).collect()
}

/// An underscore before a capital letter.
fn word_break(letter: char) -> Option<char> {
    letter.is_uppercase().then_some('_')
}

#[cfg(test)]
mod tests {
    use super::vague_word;

    #[test]
    fn finds_a_vague_word_in_every_case() {
        assert_eq!(vague_word("data"), Some("data"));
        assert_eq!(vague_word("user_items"), Some("items"));
        assert_eq!(vague_word("SessionManager"), Some("manager"));
        assert_eq!(vague_word("MAX_TEMP"), Some("temp"));
        assert_eq!(vague_word("r#foo"), Some("foo"));
        assert_eq!(vague_word("data2"), Some("data"));
    }

    #[test]
    fn accepts_a_word_that_only_contains_a_vague_one() {
        assert_eq!(vague_word("database"), None);
        assert_eq!(vague_word("Metadata"), None);
        assert_eq!(vague_word("barrier"), None);
        assert_eq!(vague_word("HTTPServer"), None);
    }
}
