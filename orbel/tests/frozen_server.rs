//! A server that stops answering while its connections stay open, as one whose disk or machine freezes.

use std::error::Error;
use std::net::SocketAddr;
use std::time::Duration;

use futures_util::TryFutureExt;
use orbel::{Config, Model, Problem, StatusCode, Storage, StorageError, StoreError, Table, Values};
use sqlx::raw_sql;
use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::timeout;

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// More than `DATABASE_TIMEOUT`, here a second, and the 5 seconds that the server has to stop a statement.
const LATE: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, sqlx::FromRow)]
struct Freeze {
    id: i64,
    name: String,
}

impl Model for Freeze {
    type Id = i64;

    const TABLE: &'static str = "freezes";
    const COLUMNS: &'static [&'static str] = &["name"];

    fn id(&self) -> &i64 {
        &self.id
    }

    fn values(&self) -> Values {
        vec![("name", self.name.clone().into())]
    }
}

/// The addresses of the servers that `TEST_DATABASES` names, as in `databases.rs`. Without it, a test checks nothing.
fn servers() -> Vec<String> {
    let named = std::env::var("TEST_DATABASES").unwrap_or_default();

    named.split_whitespace().filter_map(|server| Some(server.split_once('=')?.1.to_owned())).collect()
}

fn open(url: &str) -> Outcome<Storage> {
    let variables = [("DATABASE_TIMEOUT", "1"), ("DATABASE_URL", url)];

    Ok(Storage::new(&Config::from_variables(&variables.into_iter().collect())?))
}

/// Passes on what goes to a server and back, until it freezes: the connections stay open then, without an answer.
async fn pass_on(listener: TcpListener, server: String, frozen: watch::Receiver<bool>) -> std::io::Result<()> {
    loop {
        let (client, server) = (listener.accept().await?.0, TcpStream::connect(&server).await?);
        tokio::spawn(until_frozen(client, server, frozen.clone()));
    }
}

async fn until_frozen(mut client: TcpStream, mut server: TcpStream, mut frozen: watch::Receiver<bool>) {
    let is_frozen = tokio::select! {
        _ = copy_bidirectional(&mut client, &mut server) => false,
        froze = frozen.wait_for(|frozen| *frozen) => froze.is_ok(),
    };

    if is_frozen {
        std::future::pending::<()>().await;
    }
}

/// The storage of the server behind an address that can freeze.
async fn behind(url: &str, frozen: &watch::Sender<bool>) -> Outcome<Storage> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address: SocketAddr = listener.local_addr()?;
    let (account, place) = url.split_once('@').ok_or("an address without a user")?;
    let (server, database) = place.split_once('/').ok_or("an address without a database")?;
    tokio::spawn(pass_on(listener, server.to_owned(), frozen.subscribe()));

    open(&format!("{account}@{address}/{database}"))
}

async fn new_table(storage: &Storage, url: &str) -> Outcome<()> {
    let id = if url.starts_with("postgres") { "BIGSERIAL PRIMARY KEY" } else { "BIGINT AUTO_INCREMENT PRIMARY KEY" };
    let sql = sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS freezes; CREATE TABLE freezes (id {id}, name TEXT)"));

    match storage.pool()? {
        orbel::Pool::Postgres(pool) => raw_sql(sql).execute(pool).await.map(drop)?,
        orbel::Pool::MySql(pool) => raw_sql(sql).execute(pool).await.map(drop)?,
        orbel::Pool::Sqlite(_) => return Err("not a server".into()),
    }

    Ok(())
}

/// The status of a call that the server never answers.
async fn status<T>(call: impl Future<Output = Result<T, StoreError>>) -> Outcome<StatusCode> {
    let error = timeout(LATE, call).await?.err().ok_or("the server answers")?;

    Ok(Problem::from(error).status())
}

/// Reads, writes and commits, each in a transaction that began before the server froze.
async fn stops_waiting(url: &str) -> Outcome<()> {
    let (frozen, _) = watch::channel(false);
    let storage = behind(url, &frozen).await?;
    new_table(&storage, url).await?;
    let [read, written, committed] = [storage.begin().await?, storage.begin().await?, storage.begin().await?];
    let [reads, writes] = [&read, &written].map(|transaction| Table::<Freeze>::new(transaction.storage()));
    let ice = writes.create(Freeze { id: 0, name: String::from("ice") }).await?;
    frozen.send(true)?;

    let answers =
        tokio::try_join!(status(reads.find(1)), status(writes.create(ice)), status(committed.commit().err_into()))?;

    assert_eq!(<[StatusCode; 3]>::from(answers), [StatusCode::SERVICE_UNAVAILABLE; 3]);
    assert!(matches!(written.commit().await, Err(StorageError::Finished)));
    Ok(())
}

#[tokio::test]
async fn stops_waiting_for_a_server_that_froze() -> Outcome<()> {
    for url in servers() {
        stops_waiting(&url).await?;
    }

    Ok(())
}
