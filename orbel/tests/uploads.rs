//! The files that the API keeps, found and deleted by the path that it saved.

use std::error::Error;
use std::fs;

use orbel::{Upload, Uploads};

type Test = Result<(), Box<dyn Error + Send + Sync>>;

/// Paths that `store` never returns, some of which lead out of the folder.
const OTHERS: [&str; 12] = [
    "",
    "secret",
    "/etc/passwd",
    "uploads/secret",
    "uploads//secret",
    "uploads/../secret",
    "uploads/a/..",
    "uploads/a/../../secret",
    "uploads/a/b/c",
    "uploads/a/.env",
    "uploads/a/b.",
    "uploads/a\\b/c",
];

#[tokio::test]
async fn finds_and_deletes_a_stored_file() -> Test {
    let folder = tempfile::tempdir()?;
    let uploads = Uploads::new(folder.path());

    for name in ["notes.txt", "notes"] {
        let path = uploads.store(Upload::new(name, "Hello")?, "notes").await?;
        let file = uploads.locate(&path).ok_or("not found")?;

        assert_eq!(fs::read_to_string(&file)?, "Hello");
        assert_eq!((uploads.delete(&path).await?, uploads.delete(&path).await?), (true, false));
    }

    Ok(())
}

#[tokio::test]
async fn finds_no_file_out_of_the_uploads() -> Test {
    let folder = tempfile::tempdir()?;
    let secret = folder.path().join("secret");
    let uploads = Uploads::new(folder.path().join("uploads"));
    fs::write(&secret, "")?;

    for path in OTHERS {
        assert_eq!((uploads.locate(path), uploads.delete(path).await?), (None, false), "{path}");
    }

    assert!(secret.exists());
    Ok(())
}
