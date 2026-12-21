use std::any::type_name;

use serde::de::value::Error as Unread;
use serde::de::{DeserializeOwned, Deserializer, Error as _, Visitor};
use serde::forward_to_deserialize_any;

/// The name of a model and of its fields, as serde writes them.
#[derive(Debug, Clone, Copy)]
pub(super) struct Shape {
    pub(super) name: &'static str,
    /// Empty when serde does not tell them, as for a struct that flattens another one.
    fields: &'static [&'static str],
}

impl Shape {
    pub(super) fn of<T: DeserializeOwned>() -> Self {
        let mut shape = Self { name: short_name(type_name::<T>()), fields: &[] };
        // Reads no value: a struct says its name and its fields before it asks for the first one.
        drop(T::deserialize(Probe(&mut shape)));
        shape
    }

    pub(super) fn has(&self, field: &str) -> bool {
        self.fields.is_empty() || self.fields.contains(&field)
    }

    /// The name of the table of the model: `order_items` for `OrderItem`.
    pub(super) fn table(&self) -> String {
        plural(&snake_case(self.name))
    }
}

/// Notes the shape of the model that asks it for a value, and gives none.
struct Probe<'shape>(&'shape mut Shape);

impl<'de> Deserializer<'de> for Probe<'_> {
    type Error = Unread;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Unread> {
        Err(Unread::custom("a probe holds no value"))
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Unread> {
        *self.0 = Shape { name, fields };

        self.deserialize_any(visitor)
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option unit unit_struct
        newtype_struct seq tuple tuple_struct map enum identifier ignored_any
    }
}

/// The name of a type without the path of its module.
fn short_name(path: &'static str) -> &'static str {
    path.rsplit("::").next().unwrap_or(path)
}

/// `order_item` for `OrderItem`.
fn snake_case(name: &str) -> String {
    let spaced: String = name.chars().flat_map(|letter| word_break(letter).into_iter().chain([letter])).collect();

    spaced.trim_start_matches('_').to_lowercase()
}

fn word_break(letter: char) -> Option<char> {
    letter.is_uppercase().then_some('_')
}

/// The English plural of a word in lowercase: `users`, `categories`, `addresses`, `days`.
fn plural(word: &str) -> String {
    let stem = word.strip_suffix('y').filter(|stem| stem.ends_with(is_consonant));

    if let Some(stem) = stem {
        return format!("{stem}ies");
    }

    let hisses = ["s", "x", "z", "ch", "sh"].iter().any(|ending| word.ends_with(ending));

    if hisses { format!("{word}es") } else { format!("{word}s") }
}

fn is_consonant(letter: char) -> bool {
    letter.is_ascii_lowercase() && !"aeiou".contains(letter)
}

#[cfg(test)]
mod tests {
    use super::{plural, snake_case};

    #[test]
    fn names_the_table_of_a_model() {
        let words = ["User", "OrderItem", "Category", "Day", "Address", "Box", "Match", "Y"];
        let tables = words.map(|word| plural(&snake_case(word)));

        assert_eq!(tables, ["users", "order_items", "categories", "days", "addresses", "boxes", "matches", "ys"]);
    }
}
