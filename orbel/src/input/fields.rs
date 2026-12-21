use std::collections::HashMap;

use http::StatusCode;
use serde_json::{Map, Value};

use super::Input;
use super::field::Field;
use super::rule::Rule;
use super::slot::Slot;
use crate::problem::Problem;

/// What the client sent for one field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sent {
    /// A member of the JSON body.
    Json(Value),
    /// The values of a parameter of the query string, in order.
    Texts(Vec<String>),
}

impl Sent {
    pub(super) fn read<T: Field>(self) -> Option<T> {
        match self {
            Self::Json(value) => T::from_json(value),
            Self::Texts(texts) => T::from_texts(&texts),
        }
    }
}

/// The fields that a request sent, and the errors of those already taken.
#[derive(Debug, Default)]
pub struct Fields {
    sent: HashMap<String, Sent>,
    errors: Map<String, Value>,
}

impl Fields {
    pub(crate) fn from_json(body: Map<String, Value>) -> Self {
        Self::from_sent(body.into_iter().map(|(name, value)| (name, Sent::Json(value))).collect())
    }

    /// The parameters of a query string. An empty one, `?name=`, was not sent.
    pub(crate) fn from_query(query: &str) -> Self {
        let mut parameters: HashMap<String, Vec<String>> = HashMap::new();

        for (name, text) in form_urlencoded::parse(query.as_bytes()).filter(|(_, text)| !text.is_empty()) {
            parameters.entry(name.into_owned()).or_default().push(text.into_owned());
        }

        Self::from_sent(parameters.into_iter().map(|(name, texts)| (name, Sent::Texts(texts))).collect())
    }

    fn from_sent(sent: HashMap<String, Sent>) -> Self {
        Self { sent, errors: Map::new() }
    }

    /// Takes the field `name` and checks it against its rules: `None` when it is wrong, with its errors kept for the
    /// answer.
    pub fn take<T: Slot>(&mut self, name: &str, rules: &[Rule<T::Value>]) -> Option<T> {
        let filled = T::fill(self.sent.remove(name), rules);

        for message in filled.as_ref().err().into_iter().flatten() {
            self.refuse(name, message);
        }

        filled.ok()
    }

    /// Adds an error to a field, for a rule that several fields share:
    /// `fields.refuse("ends_at", "must be after starts_at")`.
    pub fn refuse(&mut self, name: &str, message: &str) {
        let errors = self.errors.entry(name).or_insert_with(|| Value::Array(Vec::new()));

        errors.as_array_mut().into_iter().for_each(|list| list.push(format!("The {name} field {message}.").into()));
    }

    /// Reads the whole input, or the 422 with every wrong field.
    pub(crate) fn read<T: Input>(mut self) -> Result<T, Problem> {
        let input = T::read(&mut self).filter(|_| self.errors.is_empty());

        input.ok_or_else(|| {
            Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "The request is invalid.")
                .with_extension("errors", self.errors)
        })
    }
}
