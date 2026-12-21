use std::path::PathBuf;
use std::{env, fs, io, process};

/// An empty folder of the system temporary folder, outside any git repository, that only this test uses.
pub(crate) fn folder(name: &str) -> io::Result<PathBuf> {
    let folder = env::temp_dir().join(format!("orbel-check-{}-{name}", process::id()));
    fs::create_dir_all(&folder)?;

    Ok(folder)
}

/// The root of this repository.
pub(crate) fn repository() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
}
