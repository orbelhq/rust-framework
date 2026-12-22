//! What a JSON table refuses, as a database does, and what it costs.

use std::error::Error;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::sleep;
use std::time::Duration;

use futures_util::future::try_join_all;
use orbel::{Model, Problem, StatusCode, Storage, StorageError, Table, Values};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

type Test = Result<(), Box<dyn Error>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
struct Account {
    id: i64,
    email: String,
    phone: Option<String>,
}

impl Model for Account {
    const TABLE: &'static str = "accounts";
    const UNIQUE: &'static [&'static str] = &["email", "phone"];

    fn id_mut(&mut self) -> &mut i64 {
        &mut self.id
    }

    fn values(&self) -> Values {
        vec![("email", self.email.clone().into()), ("phone", self.phone.clone().into())]
    }
}

fn account(email: &str, phone: Option<&str>) -> Account {
    Account { id: 0, email: email.into(), phone: phone.map(Into::into) }
}

/// A table with the account of Ada.
async fn accounts() -> Result<(TempDir, Table<Account>), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let accounts = Table::new(&Storage::json(folder.path()));
    accounts.create(account("ada@example.com", Some("+33 1"))).await?;

    Ok((folder, accounts))
}

fn status<T>(result: Result<T, StorageError>) -> Option<StatusCode> {
    result.err().map(|error| Problem::from(error).status())
}

#[tokio::test]
async fn refuses_a_value_that_another_model_has() -> Test {
    let (_folder, accounts) = accounts().await?;
    let refused = accounts.create(account("ada@example.com", None)).await.err().ok_or("no error")?;
    assert_eq!(refused.to_string(), "another model of `accounts` has this `email`");
    assert_eq!(status(accounts.create(account("alan@example.com", Some("+33 1"))).await), Some(StatusCode::CONFLICT));

    accounts.create(account("alan@example.com", None)).await?;
    accounts.create(account("grace@example.com", None)).await?;
    assert_eq!(accounts.select().count().await?, 3);
    Ok(())
}

#[tokio::test]
async fn refuses_a_change_to_a_value_that_another_model_has() -> Test {
    let (_folder, accounts) = accounts().await?;
    let alan = accounts.create(account("alan@example.com", None)).await?;
    let taken = accounts.update(alan.id, |alan| alan.email = "ada@example.com".into()).await;
    assert_eq!((status(taken), accounts.find(alan.id).await?), (Some(StatusCode::CONFLICT), Some(alan.clone())));

    // It keeps its own value, and the value of a deleted model is free.
    accounts.update(alan.id, |alan| alan.phone = Some("+33 2".into())).await?;
    accounts.delete(alan.id).await?;
    assert_eq!(accounts.create(account("alan@example.com", Some("+33 2"))).await?.id, 3);
    Ok(())
}

#[tokio::test]
async fn gives_a_value_to_one_of_the_requests_at_once() -> Test {
    let (_folder, accounts) = accounts().await?;
    let create = || accounts.create(account("alan@example.com", None));
    let created = tokio::join!(create(), create(), create(), create());

    assert_eq!(<[_; 4]>::from(created).into_iter().flatten().count(), 1);
    Ok(())
}

#[tokio::test]
async fn refuses_a_change_that_makes_the_file_too_large() -> Test {
    let (_folder, accounts) = accounts().await?;
    let name = "a".repeat(8 * 1024 * 1024);
    let refused = accounts.update(1, move |ada| ada.email = name).await;
    assert!(refused.as_ref().is_err_and(|error| error.to_string().contains("STORAGE_DRIVER=database")));
    assert_eq!(status(refused), Some(StatusCode::INSUFFICIENT_STORAGE));
    Ok(())
}

#[tokio::test]
async fn reads_and_empties_a_file_that_is_too_large() -> Test {
    let (folder, accounts) = accounts().await?;
    let file = folder.path().join("accounts.json");
    let padded = format!("{}{}", fs::read_to_string(&file)?, " ".repeat(8 * 1024 * 1024));
    fs::write(&file, padded)?;
    assert!(accounts.find(1).await?.is_some() && accounts.delete(1).await?);
    Ok(())
}

static READING: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

/// It counts the reads that see it at once.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
struct Slow {
    id: i64,
}

impl Model for Slow {
    const TABLE: &'static str = "slow";
    const UNIQUE: &'static [&'static str] = &["name"];

    fn id_mut(&mut self) -> &mut i64 {
        &mut self.id
    }

    fn values(&self) -> Values {
        MOST.fetch_max(READING.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        sleep(Duration::from_millis(5));
        READING.fetch_sub(1, Ordering::SeqCst);

        Vec::new()
    }
}

#[tokio::test]
async fn reads_a_table_for_one_call_at_a_time() -> Test {
    let folder = tempfile::tempdir()?;
    fs::write(folder.path().join("slow.json"), r#"{"1": {"id": 1}}"#)?;
    let slow = Table::<Slow>::new(&Storage::json(folder.path()));
    let found = try_join_all((0..8).map(|_| slow.find(1))).await?;

    assert_eq!((found.iter().flatten().count(), MOST.load(Ordering::SeqCst)), (8, 1));
    // It has no column for its unique name, a mistake of the code. Another test would disturb the count of the reads.
    assert!(matches!(slow.create(Slow { id: 0 }).await, Err(StorageError::UnknownColumn { column: "name", .. })));
    Ok(())
}
