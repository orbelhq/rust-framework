//! The input of a request: serde reads it, and its JSON Schema, the one that the `OpenAPI` document shows, says which
//! fields are wrong.

mod contract;
mod form;
mod nul_character;
mod optional;
mod patch;
mod query;
mod refusal;

use std::any::TypeId;
use std::collections::HashMap;
use std::slice;
use std::sync::Arc;

use http::Extensions;
use jsonschema::ValidationError;
use schemars::JsonSchema;
use serde_json::Value;

use crate::problem::Problem;
use crate::reply::Result;
pub(crate) use contract::Contract;
pub(crate) use form::{Sent, take_file};
pub use patch::Patch;

/// The entries of a list, or the value alone: a keyword of JSON Schema such as `type` takes both.
fn entries(value: &Value) -> &[Value] {
    value.as_array().map_or_else(|| slice::from_ref(value), Vec::as_slice)
}

/// The contracts of the inputs of an API, compiled once at start. Each request carries them.
#[derive(Debug, Clone, Default)]
pub(crate) struct Contracts(HashMap<TypeId, Arc<Contract>>);

impl Contracts {
    /// The contract of `T`, compiled when it is the first time.
    ///
    /// # Errors
    ///
    /// The schema of `T` is not a valid one, for example because of the pattern of a field.
    pub(crate) fn declare<T: JsonSchema + 'static>(
        &mut self,
    ) -> std::result::Result<Arc<Contract>, ValidationError<'static>> {
        let known = self.0.get(&TypeId::of::<T>()).cloned();
        let contract = known.map_or_else(Contract::of::<T>, Ok)?;
        self.0.insert(TypeId::of::<T>(), Arc::clone(&contract));

        Ok(contract)
    }

    /// The schemas of the types that contain themselves, by name: every other one is written where it is used.
    pub(crate) fn definitions(&self) -> impl Iterator<Item = (String, Value)> {
        self.0.values().flat_map(|contract| contract.definitions())
    }

    /// The contract of `T` for a request: compiled there when no route of the API describes `T`, such as in a router of
    /// Axum alone.
    pub(crate) fn find<T: JsonSchema + 'static>(extensions: &Extensions) -> Result<Arc<Contract>> {
        let known = extensions.get::<Arc<Self>>().and_then(|contracts| contracts.0.get(&TypeId::of::<T>()));

        known.map_or_else(Contract::of::<T>, |contract| Ok(Arc::clone(contract))).map_err(Problem::internal)
    }
}
