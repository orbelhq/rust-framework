//! The cache, in a folder of its own for each test.

use std::error::Error;
use std::time::Duration;
use std::{fs, io};

use orbel::{App, Cache, Config, Problem, StatusCode};
use tempfile::TempDir;
use tokio::time::timeout;

type Test = Result<(), Box<dyn Error + Send + Sync>>;

const HOUR: Duration = Duration::from_hours(1);

fn cache() -> io::Result<(TempDir, Cache)> {
    let folder = tempfile::tempdir()?;
    let cache = Cache::new(folder.path().join("cache"));

    Ok((folder, cache))
}

/// The files of the cache.
fn files(folder: &TempDir) -> io::Result<Vec<fs::DirEntry>> {
    fs::read_dir(folder.path().join("cache"))?.collect()
}

#[tokio::test]
async fn keeps_a_value_until_it_expires() -> Test {
    let (_folder, cache) = cache()?;
    cache.set("kept", &["Ada"], HOUR).await?;
    cache.set("for ever", &1, None).await?;
    cache.set("over", &2, Duration::ZERO).await?;

    assert_eq!(cache.get("kept").await?, Some(vec![String::from("Ada")]));
    assert_eq!(cache.get("for ever").await?, Some(1));
    assert_eq!(cache.get::<u8>("over").await?, None);
    Ok(())
}

#[tokio::test]
async fn forgets_a_key() -> Test {
    let (_folder, cache) = cache()?;
    cache.set("user", &1, None).await?;
    cache.delete("user").await?;
    cache.delete("user").await?;

    assert_eq!(cache.get::<u8>("user").await?, None);
    Ok(())
}

/// The value cached as `total`, or else the outcome of its computation.
async fn total(cache: &Cache, computed: io::Result<u8>) -> Result<u8, Problem> {
    cache.remember("total", HOUR, async || Ok(computed?)).await
}

#[tokio::test]
async fn computes_a_missing_value_once() -> Test {
    let (_folder, cache) = cache()?;
    let failed = total(&cache, Err(io::Error::other("down"))).await.err();

    assert_eq!(failed.map(|problem| problem.status()), Some(StatusCode::INTERNAL_SERVER_ERROR));
    assert_eq!(total(&cache, Ok(1)).await.ok(), Some(1));
    assert_eq!(total(&cache, Ok(2)).await.ok(), Some(1));
    Ok(())
}

#[tokio::test]
async fn computes_again_a_value_whose_type_changed() -> Test {
    let (_folder, cache) = cache()?;
    cache.set("total", &"Ada", None).await?;

    assert_eq!(cache.get::<u8>("total").await?, None);
    assert_eq!(cache.remember("total", HOUR, async || Ok::<_, io::Error>(7)).await?, 7);
    assert_eq!(cache.get("total").await?, Some(7));
    Ok(())
}

#[tokio::test]
async fn prunes_the_expired_and_damaged_entries() -> Test {
    let (folder, cache) = cache()?;
    cache.set("damaged", &1, None).await?;
    fs::write(files(&folder)?.first().ok_or("no file")?.path(), "{")?;
    cache.set("over", &1, Duration::ZERO).await?;
    cache.set("kept", &1, HOUR).await?;
    cache.prune().await?;

    assert_eq!((files(&folder)?.len(), cache.get("kept").await?), (1, Some(1)));
    Ok(())
}

#[tokio::test]
async fn reads_a_damaged_entry_as_a_missing_one() -> Test {
    let (folder, cache) = cache()?;
    cache.prune().await?;
    cache.set("damaged", &1, None).await?;
    fs::write(files(&folder)?.first().ok_or("no file")?.path(), "{")?;

    assert_eq!(cache.get::<u8>("damaged").await?, None);
    Ok(())
}

#[tokio::test]
async fn clears_its_own_files_only() -> Test {
    let (folder, cache) = cache()?;
    cache.set("user", &1, None).await?;
    fs::write(folder.path().join("cache/settings.json"), "{}")?;
    cache.clear().await?;

    assert_eq!(files(&folder)?.first().map(fs::DirEntry::file_name), Some("settings.json".into()));
    assert_eq!(files(&folder)?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn fails_when_its_folder_is_a_file() -> Test {
    let folder = tempfile::tempdir()?;
    fs::write(folder.path().join("cache"), "")?;
    let cache = Cache::new(folder.path().join("cache"));

    assert!(cache.set("user", &1, None).await.is_err());
    assert!(cache.get::<u8>("user").await.is_err());
    assert!(cache.clear().await.is_err());
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn keeps_its_files_for_the_api_alone() -> Test {
    use std::os::unix::fs::PermissionsExt;

    let (folder, cache) = cache()?;
    cache.set("user", &1, None).await?;
    let of_folder = fs::metadata(folder.path().join("cache"))?.permissions().mode();
    let of_file = files(&folder)?.first().ok_or("no file")?.metadata()?.permissions().mode();

    assert_eq!((of_folder & 0o777, of_file & 0o777), (0o700, 0o600));
    Ok(())
}

/// A cache that is no folder does not stop the API that deletes its expired entries.
#[tokio::test]
async fn serves_when_it_cannot_delete_what_expired() -> Test {
    let file = tempfile::NamedTempFile::new()?;
    let database_url = "sqlite::memory:".parse()?;
    let config =
        Config { address: "127.0.0.1:0".parse()?, cache_path: file.path().into(), database_url, ..Config::default() };

    assert!(timeout(Duration::from_millis(300), App::new(config).run()).await.is_err());
    Ok(())
}
