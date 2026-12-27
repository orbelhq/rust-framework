use std::fmt;

use crate::domain::StoreError;

/// What a stored row must pass before it changes, such as the `If-Match` of a request: see
/// [`Precondition::on`](crate::Precondition::on). The default one accepts every row.
pub struct Check<T>(Option<Box<Condition<T>>>);

type Condition<T> = dyn FnOnce(&T) -> Result<(), StoreError> + Send;

impl<T> Check<T> {
    /// A check of the stored row, made while no other change of the row can come.
    pub fn new(condition: impl FnOnce(&T) -> Result<(), StoreError> + Send + 'static) -> Self {
        Self(Some(Box::new(condition)))
    }

    /// Passes the stored row.
    ///
    /// # Errors
    ///
    /// The refusal of the condition.
    pub fn pass(self, stored: &T) -> Result<(), StoreError> {
        self.0.map_or(Ok(()), |condition| condition(stored))
    }
}

impl<T> Default for Check<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> fmt::Debug for Check<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Check").finish_non_exhaustive()
    }
}
