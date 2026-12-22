use std::sync::Arc;

use http::Uri;
use http::uri::Scheme;
use jsonschema::{ValidationError, Validator};
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::Deserializer;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::form::{Node, Sent};
use super::optional::refuse_null;
use super::{nul, query, refusal};
use crate::reply::Result;

/// The schema of an input, ready to check a request.
#[derive(Debug)]
pub(crate) struct Contract {
    schema: Value,
    validator: Validator,
}

impl Contract {
    pub(super) fn of<T: JsonSchema>() -> std::result::Result<Arc<Self>, ValidationError<'static>> {
        let settings = SchemaSettings::draft2020_12().with(|settings| {
            settings.inline_subschemas = true;
            settings.definitions_path = "/components/schemas".into();
        });
        // The generator transforms the definitions, not the schema of the type itself.
        let mut generator = settings.with_transform(refuse_null).into_generator();
        let mut schema = generator.subschema_for::<T>();
        refuse_null(&mut schema);
        schema.insert("components".into(), json!({ "schemas": generator.take_definitions(true) }));

        Self::compiled(schema.to_value())
    }

    /// The contract of a schema, where a type that contains itself refers to its definition.
    fn compiled(schema: Value) -> std::result::Result<Arc<Self>, ValidationError<'static>> {
        let options = jsonschema::options().should_validate_formats(true).with_format("uri", is_web_url);
        let validator = options.build(&schema)?;

        Ok(Arc::new(Self { schema, validator }))
    }

    /// The JSON Schema of the input, as the `OpenAPI` document shows it.
    pub(crate) fn described(&self) -> Value {
        let mut schema = self.schema.clone();
        schema.as_object_mut().into_iter().for_each(|members| drop(members.remove("components")));
        schema
    }

    /// The schemas of the types that contain themselves, which the document keeps in its components.
    pub(super) fn definitions(&self) -> impl Iterator<Item = (String, Value)> {
        let definitions = self.schema.pointer("/components/schemas").and_then(Value::as_object);

        definitions.cloned().into_iter().flatten()
    }

    /// Reads the members of a JSON body, or answers the 422 of [`check`](Self::check).
    pub(crate) fn read<T: DeserializeOwned>(&self, sent: Map<String, Value>) -> Result<T> {
        let sent = Value::Object(sent);
        self.check(&sent)?;

        typed(sent)
    }

    /// Reads the parameters of a query string, or answers the 422 of [`check`](Self::check).
    pub(crate) fn read_query<T: DeserializeOwned>(&self, text: &str) -> Result<T> {
        let sent = form_urlencoded::parse(text.as_bytes()).into_owned();

        self.read(query::members(sent, &self.schema))
    }

    /// Reads the texts and the files of a form, or answers the 422 of [`check`](Self::check).
    pub(crate) fn read_form<T: DeserializeOwned>(&self, sent: Sent) -> Result<T> {
        let mut members = query::members(sent.texts.into_iter(), &self.schema);
        // For the schema, a file is a text: only its presence counts there.
        members.extend(sent.files.keys().map(|name| (name.clone(), Value::from(""))));
        let checked = Value::Object(members);
        self.check(&checked)?;

        typed(Node::of(&checked, sent.files))
    }

    /// Answers the 422 with every field that breaks the schema, up to [`refusal::MAX_ERRORS`], or with the first text
    /// that holds a NUL character: not every storage can keep one.
    fn check(&self, sent: &Value) -> Result<()> {
        let errors: Vec<ValidationError<'_>> = self.validator.iter_errors(sent).take(refusal::MAX_ERRORS).collect();

        if !errors.is_empty() {
            return Err(refusal::of_schema(&self.schema, &errors));
        }

        nul::place(sent).map_or(Ok(()), |place| Err(refusal::of_nul(&place)))
    }
}

/// The value as its Rust type, or the 422 of the first field that the type refuses.
fn typed<'de, T: DeserializeOwned>(sent: impl Deserializer<'de, Error = serde_json::Error>) -> Result<T> {
    serde_path_to_error::deserialize(sent).map_err(|error| refusal::of_type(&error))
}

/// Tells whether the text is an absolute `http` or `https` URL: another scheme, such as `javascript`, is a danger in
/// the link of a page.
fn is_web_url(text: &str) -> bool {
    let url = text.parse::<Uri>().unwrap_or_default();
    let web = [Some(&Scheme::HTTP), Some(&Scheme::HTTPS)].contains(&url.scheme());

    web && url.host().is_some_and(|host| !host.is_empty())
}
