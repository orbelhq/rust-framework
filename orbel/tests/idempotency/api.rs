//! An API whose payments are written once, and the databases that keep its keys.

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use orbel::testing::{Answer, Client};
use orbel::{
    App, Config, Created, Json, Model, Paging, Path, Pool, Problem, Resource, Result, Routes, State, StatusCode,
    Storage, StoreError, Table, Timeouts, Values, header, patch, post,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::raw_sql;
use tempfile::TempDir;
use tokio::sync::Notify;

pub(crate) type Outcome<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

#[derive(Debug, Clone, Serialize, JsonSchema, sqlx::FromRow)]
pub(crate) struct Payment {
    id: i64,
    cents: i64,
}

impl Model for Payment {
    type Id = i64;

    const TABLE: &'static str = "payments";

    fn id(&self) -> &i64 {
        &self.id
    }

    fn values(&self) -> Values {
        vec![("cents", self.cents.into())]
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
struct PaymentParams {
    cents: i64,
}

/// What the handlers share: the tables, the number of times that one ran, and what a slow one waits for.
#[derive(Debug, Clone)]
pub(crate) struct Payments {
    pub(crate) storage: Storage,
    runs: Arc<AtomicUsize>,
    pub(crate) started: Arc<Notify>,
    pub(crate) go_on: Arc<Notify>,
}

impl Payments {
    pub(crate) fn new(storage: &Storage) -> Self {
        Self { storage: storage.clone(), runs: Arc::default(), started: Arc::default(), go_on: Arc::default() }
    }

    pub(crate) fn runs(&self) -> usize {
        self.runs.load(Ordering::Relaxed)
    }

    pub(crate) fn ran(&self) -> usize {
        self.runs.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub(crate) async fn add(&self, cents: i64) -> std::result::Result<Payment, StoreError> {
        Table::new(&self.storage).create(Payment { id: 0, cents }).await
    }

    /// The number of rows.
    pub(crate) async fn total(&self) -> Outcome<u64> {
        Ok(Table::<Payment>::new(&self.storage).select().paginate(Paging::default()).await?.meta().total)
    }
}

/// The number of cents says how the handler ends, after it has written its row.
async fn pay(State(payments): State<Payments>, Json(params): Json<PaymentParams>) -> Result<Created<Payment>> {
    payments.ran();
    let payment = payments.add(params.cents).await?;

    match params.cents {
        0 => Err(Problem::new(StatusCode::CONFLICT, "The account is closed.")),
        -1 => Err(Problem::internal("the bank is down")),
        -2 => std::panic::resume_unwind(Box::new("a bug")),
        _ => Ok(Created::new(payment)),
    }
}

async fn change(State(payments): State<Payments>, Path(id): Path<i64>) -> Resource<Value> {
    Resource(json!([id, payments.ran()]))
}

/// Writes a row, tells that it has started, then waits.
async fn wait(State(payments): State<Payments>) -> Result<Resource<i64>> {
    let payment = payments.add(5).await?;
    payments.started.notify_one();
    payments.go_on.notified().await;

    Ok(Resource(payment.cents))
}

pub(crate) fn routes(payments: Payments) -> Routes {
    Routes::new([
        post("/payments", pay).idempotent(),
        patch("/payments/{id}", change).idempotent(),
        patch("/versions/{id}", change).idempotent(),
        post("/slow", wait).idempotent(),
        post("/leased", wait).idempotency_lease(Duration::from_secs(40)),
    ])
    .with_state(payments)
}

/// An API with a database in a folder, which it deletes with it.
pub(crate) struct Bank {
    pub(crate) client: Client,
    pub(crate) payments: Payments,
    _folder: TempDir,
}

impl Bank {
    /// The API in a file of `SQLite`.
    pub(crate) async fn open() -> Outcome<Self> {
        Self::with(|_, payments| routes(payments)).await
    }

    pub(crate) async fn with(routes: impl FnOnce(&App, Payments) -> Routes) -> Outcome<Self> {
        Self::within(Timeouts::default(), routes).await
    }

    /// The API in a file of `SQLite`, with these timeouts.
    pub(crate) async fn within(timeouts: Timeouts, routes: impl FnOnce(&App, Payments) -> Routes) -> Outcome<Self> {
        let folder = tempfile::tempdir()?;
        let database_url = format!("sqlite:{}", folder.path().join("api.sqlite").display()).parse()?;
        let config = Config { database_url, cache_path: folder.path().join("cache"), timeouts, ..Config::default() };

        Self::of(config, folder, routes).await
    }

    /// The API in the database of a server.
    pub(crate) async fn at(url: &str, routes: impl FnOnce(Payments) -> Routes) -> Outcome<Self> {
        let config = Config { database_url: url.parse()?, ..Config::default() };

        Self::of(config, tempfile::tempdir()?, |_, payments| routes(payments)).await
    }

    async fn of(config: Config, folder: TempDir, routes: impl FnOnce(&App, Payments) -> Routes) -> Outcome<Self> {
        let app = App::new(config);
        create_tables(app.storage()).await?;
        let payments = Payments::new(app.storage());
        let shared = payments.clone();
        let client = Client::of(app.routes(|app| routes(app, shared)).build()?);

        Ok(Self { client, payments, _folder: folder })
    }

    /// The answer to a payment that this key names.
    pub(crate) async fn pay(&self, key: &str, cents: i64) -> Outcome<Answer> {
        let client = with_key(&self.client, key)?;

        client.post("/payments", &json!({ "cents": cents })).await
    }
}

pub(crate) fn with_key(client: &Client, key: &str) -> Outcome<Client> {
    with(client, "idempotency-key", key)
}

pub(crate) fn with(client: &Client, name: &'static str, value: &str) -> Outcome<Client> {
    Ok(client.clone().with_header(header::HeaderName::from_static(name), value.parse()?))
}

/// The tables, empty, with the types that each database asks for.
pub(crate) async fn create_tables(storage: &Storage) -> Outcome<()> {
    let (id, response) = match storage.pool()? {
        Pool::Sqlite(_) => ("INTEGER PRIMARY KEY AUTOINCREMENT", "TEXT"),
        Pool::Postgres(_) => ("BIGSERIAL PRIMARY KEY", "TEXT"),
        Pool::MySql(_) => ("BIGINT AUTO_INCREMENT PRIMARY KEY", "MEDIUMTEXT"),
    };

    run(
        storage,
        &format!(
            "DROP TABLE IF EXISTS payments; DROP TABLE IF EXISTS idempotency_keys; CREATE TABLE payments (id {id}, \
             cents BIGINT NOT NULL); CREATE TABLE idempotency_keys (id VARCHAR(64) PRIMARY KEY, fingerprint \
             VARCHAR(64) NOT NULL, owner VARCHAR(32) NOT NULL, response {response} NOT NULL, expires_at BIGINT NOT \
             NULL); CREATE INDEX idempotency_keys_expires_at ON idempotency_keys (expires_at)"
        ),
    )
    .await
}

pub(crate) async fn run(storage: &Storage, sql: &str) -> Outcome<()> {
    let sql = raw_sql(sqlx::AssertSqlSafe(sql.to_owned()));

    match storage.pool()? {
        Pool::Sqlite(pool) => sql.execute(pool).await.map(drop),
        Pool::Postgres(pool) => sql.execute(pool).await.map(drop),
        Pool::MySql(pool) => sql.execute(pool).await.map(drop),
    }?;
    Ok(())
}

/// The answer to a payment whose key a stopped request gives back in a task of its own: `409` until then.
pub(crate) async fn once_given_back(client: &Client) -> Outcome<StatusCode> {
    loop {
        let status = client.post("/slow", &()).await?.status();

        if status != StatusCode::CONFLICT {
            return Ok(status);
        }

        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
