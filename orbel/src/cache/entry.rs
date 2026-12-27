use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a file of the cache holds.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Entry {
    /// When it ends, in milliseconds since the Unix epoch: never when it is missing.
    expires: Option<u128>,
    pub(super) value: Value,
}

impl Entry {
    /// A value that ends after `lifetime`, or never.
    pub(super) fn new(value: Value, lifetime: Option<Duration>) -> Self {
        Self { expires: lifetime.map(|lifetime| now().saturating_add(lifetime.as_millis())), value }
    }

    pub(super) fn is_live(&self) -> bool {
        self.expires.is_none_or(|end| now() < end)
    }
}

fn now() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis()
}
