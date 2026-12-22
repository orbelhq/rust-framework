use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::task::spawn_blocking;

use super::Upload;
use crate::file::replace;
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
/// let path = uploads.store(Upload::new("Notes.TXT", "Hello"), "notes").await?;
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

    /// Writes the file in a folder, created when it is missing, under a random name, and returns its path from the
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
        spawn_blocking(move || replace(&target, &name, &file.content)).await??;

        Ok(path)
    }
}

fn is_plain(folder: &str) -> bool {
    !folder.is_empty() && folder.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}
