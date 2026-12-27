use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::task::spawn_blocking;

use super::Upload;
use crate::file::{copy, found};
use crate::token;

/// The files that the clients sent, in the folders of `UPLOAD_PATH`.
///
/// ```
/// use orbel::{Config, Upload, Uploads};
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> std::io::Result<()> {
/// # let folder = tempfile::tempdir()?;
/// # let config = Config { upload_path: folder.path().into(), ..Config::default() };
/// let uploads = Uploads::new(config.upload_path);
/// let path = uploads.store(Upload::new("Notes.TXT", "Hello")?, "notes").await?;
///
/// assert!(path.starts_with("uploads/notes/") && path.ends_with(".txt"));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Uploads(Arc<Path>);

impl Uploads {
    /// The files kept under this path.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into().into())
    }

    /// Copies the file to a folder, created when it is missing, under a random name, and returns its path from the
    /// storage folder: `uploads/avatars/9f2c….png`.
    ///
    /// The name that the client gave is never used. The extension is that of the content for an image, a sound or a
    /// video, and that of the name otherwise, when no server could run it and no browser show it as a page.
    ///
    /// # Errors
    ///
    /// When the name of the folder is not made of lowercase letters, digits and underscores, or the file cannot be
    /// written.
    pub async fn store(&self, file: Upload, folder: &str) -> io::Result<String> {
        if !is_plain(folder) {
            return Err(io::Error::new(ErrorKind::InvalidInput, format!("{folder:?} is not a valid folder name")));
        }

        let extension = file.extension().map(|extension| format!(".{extension}")).unwrap_or_default();
        let name = token::random()? + &extension;
        let (path, target) = (format!("uploads/{folder}/{name}"), self.0.join(folder));
        spawn_blocking(move || copy(&file.file, &target, &name)).await??;

        Ok(path)
    }

    /// Where the file of a path that [`store`](Self::store) returned is on the disk, to send it: `None` for any other
    /// path, so that no text of a client reaches another file. The file may be missing.
    ///
    /// Check first that the client may read it. `ServeFile` of tower-http sends it: add the header
    /// `Content-Disposition: attachment` yourself to a file that is no image.
    #[must_use]
    pub fn locate(&self, path: &str) -> Option<PathBuf> {
        let (folder, name) = path.strip_prefix("uploads/")?.split_once('/')?;
        let (random, extension) = name.split_once('.').unwrap_or((name, "bin"));
        let is_stored = [folder, random, extension].into_iter().all(is_plain);

        is_stored.then(|| self.0.join(folder).join(name))
    }

    /// Deletes the file of a path that [`store`](Self::store) returned, and tells whether there was one: when its model
    /// is deleted, or takes another file.
    ///
    /// # Errors
    ///
    /// When the file exists and cannot be deleted.
    pub async fn delete(&self, path: &str) -> io::Result<bool> {
        let Some(file) = self.locate(path) else { return Ok(false) };

        Ok(found(tokio::fs::remove_file(file).await)?.is_some())
    }
}

/// Whether the name has lowercase letters, digits and underscores only: it never leaves its folder.
fn is_plain(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}
