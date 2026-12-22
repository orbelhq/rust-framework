use std::collections::HashMap;

use serde::de::value::MapDeserializer;
use serde::de::{Deserializer, IntoDeserializer, Visitor};
use serde::forward_to_deserialize_any;
use serde_json::{Error, Value};

use crate::upload::Upload;

/// What a client sent in a form, by the names of the fields.
#[derive(Debug, Default)]
pub(crate) struct Sent {
    pub(crate) texts: Vec<(String, String)>,
    /// The last file of each field.
    pub(crate) files: HashMap<String, Upload>,
}

/// A form that serde reads: JSON cannot hold the bytes of its files.
#[derive(Debug)]
pub(super) enum Node {
    Json(Value),
    Bytes(Vec<u8>),
    Members(HashMap<String, Self>),
}

impl Node {
    /// The form of these texts, already typed, and of its files.
    pub(super) fn of(texts: &Value, files: HashMap<String, Upload>) -> Self {
        let texts =
            texts.as_object().cloned().unwrap_or_default().into_iter().map(|(name, text)| (name, Self::Json(text)));
        let files = files.into_iter().map(|(name, file)| (name, Self::from(file)));

        Self::Members(texts.chain(files).collect())
    }

    /// The JSON of the node, `null` for a file.
    fn into_json(self) -> Value {
        if let Self::Json(value) = self { value } else { Value::Null }
    }
}

/// A file as the members that [`Upload`] reads.
impl From<Upload> for Node {
    fn from(file: Upload) -> Self {
        let name = (String::from("name"), Self::Json(file.name.into()));

        Self::Members(HashMap::from([name, (String::from("content"), Self::Bytes(file.content))]))
    }
}

impl IntoDeserializer<'_, Error> for Node {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self {
        self
    }
}

impl<'de> Deserializer<'de> for Node {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self {
            Self::Json(value) => value.deserialize_any(visitor),
            Self::Bytes(content) => visitor.visit_byte_buf(content),
            Self::Members(members) => visitor.visit_map(MapDeserializer::new(members.into_iter())),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if matches!(self, Self::Json(Value::Null)) { visitor.visit_none() } else { visitor.visit_some(self) }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.into_json().deserialize_enum(name, variants, visitor)
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf unit unit_struct seq tuple
        tuple_struct map struct identifier ignored_any
    }
}
