use std::sync::Arc;

use http::Uri;
use http::uri::Scheme;
use jsonschema::{ValidationError, Validator};
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::form::{Sent, with_files};
use super::optional::refuse_null;
use super::{nul_character, query, refusal};
use crate::reply::Result;
use crate::upload::Upload;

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
        let options = jsonschema::options()
            .should_validate_formats(true)
            .with_format("uri", is_web_url)
            .with_format("email", is_email);
        let validator = options.build(&schema)?;

        Ok(Arc::new(Self { schema, validator }))
    }

    /// The JSON Schema of the input, as the `OpenAPI` document shows it.
    pub(crate) fn described(&self) -> Value {
        let mut schema = self.schema.clone();
        schema.as_object_mut().into_iter().for_each(|members| drop(members.shift_remove("components")));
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
        let mut form = Value::Object(members);
        self.check(&form)?;
        refer(&mut form, sent.files.keys());

        let (input, left) = with_files(sent.files, || typed(form));

        input.and_then(|input| self.all_taken(input, &left))
    }

    /// The input, or the 422 of the first of these files whose field is one of the input, which did not take it.
    fn all_taken<T>(&self, input: T, left: &[String]) -> Result<T> {
        let mut fields = self.schema.pointer("/properties").and_then(Value::as_object).into_iter().flat_map(Map::keys);
        let misplaced = fields.find(|field| left.contains(field));

        misplaced.map_or(Ok(input), |name| Err(refusal::of_file(name)))
    }

    /// Answers the 422 with every field that breaks the schema, up to [`refusal::MAX_ERRORS`], or with the first text
    /// that holds a NUL character: not every storage can keep one.
    fn check(&self, sent: &Value) -> Result<()> {
        let errors: Vec<ValidationError<'_>> = self.validator.iter_errors(sent).take(refusal::MAX_ERRORS).collect();

        if !errors.is_empty() {
            return Err(refusal::of_schema(&self.schema, &errors));
        }

        nul_character::place(sent).map_or(Ok(()), |place| Err(refusal::of_nul(&place)))
    }
}

/// Puts in the form what [`Upload`] reads in the place of each file.
fn refer<'form>(form: &mut Value, files: impl Iterator<Item = &'form String>) {
    let references = files.map(|name| (name.clone(), Upload::reference(name)));

    if let Value::Object(members) = form {
        members.extend(references);
    }
}

/// The value as its Rust type, or the 422 of the first field that the type refuses.
fn typed<T: DeserializeOwned>(sent: Value) -> Result<T> {
    serde_path_to_error::deserialize(sent).map_err(|error| refusal::of_type(&error))
}

/// Tells whether the text is an address that a mail server of the Internet can have: without a name, nor quotes, on a
/// domain with a dot.
fn is_email(text: &str) -> bool {
    let (user, domain) = text.split_once('@').unwrap_or_default();
    let (names, last) = domain.rsplit_once('.').unwrap_or_default();

    user.split('.').all(is_atom)
        && names.split('.').chain([last]).all(is_label)
        && last.starts_with(|letter: char| letter.is_ascii_alphabetic())
}

/// A part of the user of an address, between two dots (RFC 5322 §3.2.3).
fn is_atom(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~".contains(&byte))
}

/// A part of a domain, between two dots.
fn is_label(text: &str) -> bool {
    let is_whole = !text.is_empty() && !text.starts_with('-') && !text.ends_with('-');

    is_whole && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// Tells whether the text is an absolute `http` or `https` URL: another scheme, such as `javascript`, is a danger in
/// the link of a page.
fn is_web_url(text: &str) -> bool {
    let url = text.parse::<Uri>().unwrap_or_default();
    let web = [Some(&Scheme::HTTP), Some(&Scheme::HTTPS)].contains(&url.scheme());

    web && url.host().is_some_and(|host| !host.is_empty())
}
