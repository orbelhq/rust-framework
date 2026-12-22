use std::collections::HashMap;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use time::OffsetDateTime;
use tower_sessions_core::SessionStore;
use tower_sessions_core::session::{Id, Record};
use tower_sessions_core::session_store::{Error, Result};

use crate::cache::Cache;

/// The sessions in files that work as those of a cache, in a folder of their own, for the processes of one server.
#[derive(Debug)]
pub(super) struct CachedSessions(pub(super) Cache);

#[async_trait]
impl SessionStore for CachedSessions {
    /// Keeps a new record, under another id when its own is taken: of the calls made at once with an id, one keeps it.
    async fn create(&self, record: &mut Record) -> Result<()> {
        let added = self.0.add(&key(&record.id), &kept(record), lifetime(record)).await;

        if added.map_err(|error| failure(&error))? {
            return Ok(());
        }

        record.id = Id::default();
        self.save(record).await
    }

    async fn save(&self, record: &Record) -> Result<()> {
        self.0.set(&key(&record.id), &kept(record), lifetime(record)).await.map_err(|error| failure(&error))
    }

    async fn load(&self, id: &Id) -> Result<Option<Record>> {
        let kept = self.0.get(&key(id)).await.map_err(|error| failure(&error))?;

        Ok(kept.map(|(values, expiry_date)| Record { id: *id, data: values, expiry_date }))
    }

    async fn delete(&self, id: &Id) -> Result<()> {
        self.0.delete(&key(id)).await.map_err(|error| failure(&error))
    }
}

/// The record without its id, of 128 bits, that a JSON value cannot hold: the key has it.
const fn kept(record: &Record) -> (&HashMap<String, Value>, OffsetDateTime) {
    (&record.data, record.expiry_date)
}

fn lifetime(record: &Record) -> Duration {
    Duration::try_from(record.expiry_date - OffsetDateTime::now_utc()).unwrap_or_default()
}

fn key(id: &Id) -> String {
    format!("session.{id}")
}

fn failure(error: &std::io::Error) -> Error {
    Error::Backend(error.to_string())
}
