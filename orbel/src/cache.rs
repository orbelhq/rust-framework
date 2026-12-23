mod entry;
mod folder;

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::task::spawn_blocking;

use entry::Entry;
use folder::Folder;

/// Values kept for a while in files, one for each key, under `CACHE_PATH`: every process of the API shares them.
///
/// The folder is created at the first [`set`](Self::set). Every value may go at any time, by [`clear`](Self::clear)
/// for example: keep nothing here that cannot be computed again.
///
/// ```
/// use std::time::Duration;
///
/// use orbel::{Cache, Config};
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> std::io::Result<()> {
/// # let folder = tempfile::tempdir()?;
/// # let config = Config { cache_path: folder.path().into(), ..Config::default() };
/// let cache = Cache::new(config.cache_path);
/// let hour = Duration::from_hours(1);
/// let total: u64 = cache.remember("total", hour, async || Ok::<_, std::io::Error>(42)).await?;
///
/// assert_eq!(total, 42);
/// assert_eq!(cache.get("total").await?, Some(42));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Cache(Folder);

impl Cache {
    /// The cache of this folder.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(Folder::new(path.into()))
    }

    /// The value of the key: `None` when it is missing, expired, damaged, or of another type, such as the one that it
    /// had before a deployment.
    ///
    /// # Errors
    ///
    /// When its file cannot be read.
    pub async fn get<T: DeserializeOwned>(&self, key: &str) -> io::Result<Option<T>> {
        let entry = self.blocking(key, |folder, key| folder.read(&key)).await?;
        let live = entry.filter(Entry::is_live);

        Ok(live.and_then(|entry| serde_json::from_value(entry.value).ok()))
    }

    /// Keeps the value under the key for `lifetime`, or for ever with `None`.
    ///
    /// # Errors
    ///
    /// When the value cannot be written as JSON, or its file cannot be written.
    pub async fn set<T: Serialize + Sync>(
        &self,
        key: &str,
        value: &T,
        lifetime: impl Into<Option<Duration>> + Send,
    ) -> io::Result<()> {
        let entry = Entry::new(serde_json::to_value(value)?, lifetime.into());

        self.blocking(key, move |folder, key| folder.write(&key, &entry)).await
    }

    /// Keeps the value as [`set`](Self::set) does, unless the key has one, even expired: of the calls made at once, one
    /// gets `true`.
    pub(crate) async fn add<T: Serialize + Sync>(&self, key: &str, value: &T, lifetime: Duration) -> io::Result<bool> {
        let entry = Entry::new(serde_json::to_value(value)?, Some(lifetime));

        self.blocking(key, move |folder, key| folder.add(&key, &entry)).await
    }

    /// Forgets the key, if it is there.
    ///
    /// # Errors
    ///
    /// When its file cannot be removed.
    pub async fn delete(&self, key: &str) -> io::Result<()> {
        self.blocking(key, |folder, key| folder.remove(&key)).await
    }

    /// The value of the key, or else that of `compute`, kept for `lifetime`.
    ///
    /// Two calls at once on a missing key both compute it, and the last one to finish stays.
    ///
    /// # Errors
    ///
    /// The error of `compute`, or that of [`get`](Self::get) and [`set`](Self::set).
    pub async fn remember<T, E>(
        &self,
        key: &str,
        lifetime: impl Into<Option<Duration>> + Send,
        compute: impl AsyncFnOnce() -> Result<T, E>,
    ) -> Result<T, E>
    where
        T: Serialize + DeserializeOwned + Sync,
        E: From<io::Error>,
    {
        if let Some(known) = self.get(key).await? {
            return Ok(known);
        }

        let value = compute().await?;
        self.set(key, &value, lifetime).await?;
        Ok(value)
    }

    /// Forgets every key. Only the files that the cache wrote are removed.
    ///
    /// # Errors
    ///
    /// When the folder cannot be read, or a file cannot be removed.
    pub async fn clear(&self) -> io::Result<()> {
        self.blocking("", |folder, _| folder.clear()).await
    }

    /// Removes the expired and damaged entries, which would stay on the disk otherwise.
    /// [`Api::prune`](crate::Api::prune) calls it.
    ///
    /// # Errors
    ///
    /// When the folder cannot be read, or a file cannot be removed.
    pub async fn prune(&self) -> io::Result<()> {
        self.blocking("", |folder, _| folder.prune()).await
    }

    /// Runs the work on the files of the cache apart from the threads that answer the requests.
    async fn blocking<T: Send + 'static>(
        &self,
        key: &str,
        work: impl FnOnce(Folder, String) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        let (folder, key) = (self.0.clone(), key.to_owned());

        spawn_blocking(move || work(folder, key)).await?
    }
}
