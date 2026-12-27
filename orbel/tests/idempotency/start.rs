//! What the start of an API with an idempotent route needs.

use std::io;
use std::net::{SocketAddr, TcpListener};

use orbel::{App, Config, NoContent, Routes, post};
use tempfile::TempDir;

use crate::api::{Outcome, create_tables};

async fn pay() -> NoContent {
    NoContent
}

fn app(folder: &TempDir, address: SocketAddr) -> Outcome<App> {
    let database_url = format!("sqlite:{}", folder.path().join("api.sqlite").display()).parse()?;
    let config = Config { database_url, address, cache_path: folder.path().join("cache"), ..Config::default() };

    Ok(App::new(config).routes(|_| Routes::new([post("/payments", pay).idempotent()])))
}

#[tokio::test]
async fn needs_the_table_of_the_keys() -> Outcome<()> {
    let (folder, taken) = (tempfile::tempdir()?, TcpListener::bind("127.0.0.1:0")?);
    let address = taken.local_addr()?;
    let refused = app(&folder, address)?.run().await.err().ok_or("started")?.to_string();
    let reason = "the route `POST /payments` is idempotent and needs the table `idempotency_keys`: cargo orbel make \
                  migration idempotency, then cargo orbel migrate (";
    assert!(refused.starts_with(reason), "{refused}");

    let ready = app(&folder, address)?;
    create_tables(ready.storage()).await?;
    // The address is only asked once the table is there.
    let error = ready.run().await.err().ok_or("started")?;
    assert_eq!(error.downcast_ref::<io::Error>().map(io::Error::kind), Some(io::ErrorKind::AddrInUse));
    Ok(())
}
