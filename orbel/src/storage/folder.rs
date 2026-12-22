use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Mutex, OwnedRwLockWriteGuard, RwLock};
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use super::StorageError;
use super::records::Result;
use crate::file::{found, lock, replace, replace_all, share, try_write};

/// The lock of the folder: a transaction has it alone, and the changes outside of one share it. No table
/// has a lock of this name: theirs end in `.lock`.
const LOCK: &str = ".transaction";
/// How long a change waits for the transactions of this process, as with `SQLite`.
const WAIT: Duration = Duration::from_secs(5);

/// The folder of the JSON tables, that the clones of its storage share.
#[derive(Debug, Clone)]
pub struct JsonFolder {
    path: Arc<Path>,
    /// The lock of this process: a change waits here, rather than keep a thread that the transaction of another request
    /// needs to end.
    changes: Arc<RwLock<()>>,
}

impl JsonFolder {
    pub(super) fn new(path: Arc<Path>) -> Self {
        Self { path, changes: Arc::default() }
    }

    /// Tries to create a file.
    pub(super) async fn ping(&self) -> Result<()> {
        let path = Arc::clone(&self.path);

        blocking(move || Ok(try_write(&path)?)).await
    }

    /// Reads the files, once `reading` is free.
    pub(super) async fn read<R: Send + 'static>(
        &self,
        reading: &Arc<Mutex<()>>,
        work: impl FnOnce(&mut dyn Files) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        let path = Arc::clone(&self.path);
        let reading = Arc::clone(reading).lock_owned().await;
        let read = move || {
            // The work holds it until its end, even when the client leaves before.
            let _reading = reading;

            work(&mut &*path)
        };

        blocking(read).await
    }

    /// Changes the file of a table while no one else does, in this process or another.
    pub(super) async fn change<R: Send + 'static>(
        &self,
        table: &'static str,
        work: impl FnOnce(&mut dyn Files) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        let path = Arc::clone(&self.path);
        let changes = in_time(Arc::clone(&self.changes).read_owned()).await?;
        let change = move || {
            // Held until the end of the work too.
            let _held = (changes, share(&path, LOCK)?, lock(&path, &format!("{table}.lock"))?);

            work(&mut &*path)
        };

        blocking(change).await
    }

    /// Starts a transaction, once no change is under way.
    pub(super) async fn begin(&self) -> Result<Staged> {
        let path = Arc::clone(&self.path);
        let changes = in_time(Arc::clone(&self.changes).write_owned()).await?;
        let begin = move || {
            let folder = lock(&path, LOCK)?;

            Ok(Staged { path, changed: BTreeMap::new(), _held: (folder, changes) })
        };

        blocking(begin).await
    }
}

/// The lock, unless the transactions keep it too long: a change that waits for the transaction around it would never
/// end.
async fn in_time<L: Send>(lock: impl Future<Output = L> + Send) -> Result<L> {
    timeout(WAIT, lock).await.map_err(|elapsed| StorageError::Unavailable(elapsed.into()))
}

/// Runs a work that waits for the disk apart from the threads that answer the requests.
pub(super) async fn blocking<R: Send + 'static>(work: impl FnOnce() -> Result<R> + Send + 'static) -> Result<R> {
    spawn_blocking(work).await.map_err(io::Error::from)?
}

/// The files that hold the tables, by name.
pub(super) trait Files {
    /// The content of a file, `None` when it does not exist yet.
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>>;
    fn write(&mut self, name: &str, content: Vec<u8>) -> io::Result<()>;
}

/// Those of a folder.
impl Files for &Path {
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        found(fs::read(self.join(name)))
    }

    fn write(&mut self, name: &str, content: Vec<u8>) -> io::Result<()> {
        replace(self, name, &content)
    }
}

/// Those of a transaction, which keeps what it changes until its commit, and the locks until its end.
#[derive(Debug)]
pub(super) struct Staged {
    path: Arc<Path>,
    changed: BTreeMap<String, Vec<u8>>,
    _held: (File, OwnedRwLockWriteGuard<()>),
}

impl Staged {
    /// Writes the files that changed.
    pub(super) async fn commit(self) -> Result<()> {
        // The locks go with it, and are released once the files are there.
        blocking(move || {
            let Self { path, changed, _held } = self;

            Ok(replace_all(&path, changed)?)
        })
        .await
    }
}

impl Files for Staged {
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        self.changed.get(name).map_or_else(|| (&*self.path).read(name), |content| Ok(Some(content.clone())))
    }

    fn write(&mut self, name: &str, content: Vec<u8>) -> io::Result<()> {
        self.changed.insert(name.to_owned(), content);

        Ok(())
    }
}
