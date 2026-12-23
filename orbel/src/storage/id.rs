use std::fmt::Display;
use std::hash::Hash;

use sea_query::Value;

/// The id of a [`Model`](crate::Model): an `i64` that the database increments, or a `String` that the model gives, such
/// as a UUID.
pub trait Id: Clone + Eq + Hash + Display + Into<Value> + Send + Sync + 'static {
    /// The value to insert, `None` when the database gives it.
    fn given(&self) -> Option<Value>;
}

impl Id for i64 {
    fn given(&self) -> Option<Value> {
        None
    }
}

impl Id for String {
    fn given(&self) -> Option<Value> {
        Some(self.clone().into())
    }
}
