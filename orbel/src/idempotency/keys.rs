use std::time::Duration;

use axum::response::Response;
use http::StatusCode;
use http::header::{HeaderValue, RETRY_AFTER};
use sea_query::{Expr, ExprTrait, OnConflict, Query};
use time::OffsetDateTime;
use tokio::runtime::Handle;

use super::kept::Kept;
use super::lease::Lease;
use crate::problem::Problem;
use crate::reply::Result;
use crate::storage::{Storage, StorageError};

const TABLE: &str = "idempotency_keys";
const ID: &str = "id";
const FINGERPRINT: &str = "fingerprint";
const OWNER: &str = "owner";
const RESPONSE: &str = "response";
const EXPIRES_AT: &str = "expires_at";

/// The keys that the clients sent, in the table `idempotency_keys`, each with the answer that it got.
///
/// A request first claims its key for the lease: others then see that it runs. Its transaction holds the row to its
/// end, so a request that lasts longer keeps its key, and one that a crash cut short gives it back.
#[derive(Debug, Clone)]
pub(crate) struct Keys {
    storage: Storage,
    lifetime: Duration,
}

/// A request with its key: the row that keeps its answer, what it asks for, and a mark of its own.
#[derive(Debug, Clone)]
pub(super) struct Attempt {
    pub(super) id: String,
    pub(super) fingerprint: String,
    pub(super) owner: String,
    pub(super) lease: Lease,
}

/// What the table keeps of a key.
#[derive(Debug, sqlx::FromRow)]
struct Row {
    fingerprint: String,
    /// The attempt that has the key, empty once it is answered.
    owner: String,
    /// The answer, empty while the attempt runs.
    response: String,
    expires_at: i64,
}

type Stored<T> = std::result::Result<T, StorageError>;

impl Keys {
    pub(crate) fn new(storage: &Storage, lifetime: Duration) -> Self {
        Self { storage: storage.clone(), lifetime }
    }

    /// Takes the key for the attempt, or gives the answer that it already got. It answers `409` while another attempt
    /// has it, and `422` when it came with another request.
    pub(super) async fn claim(&self, attempt: &Attempt) -> Result<Option<Kept>> {
        let known = self.row(&attempt.id).await?;
        let row = if known.is_some() { known } else { self.take(attempt).await? };
        // No row is left when another attempt has just given the key back.
        let Some(row) = row else { return Err(still_runs(0)) };

        if row.owner == attempt.owner { Ok(None) } else { answered(attempt, &row).map(Some) }
    }

    /// The row of a key that has not expired.
    async fn row(&self, id: &str) -> Stored<Option<Row>> {
        let mut statement = Query::select();
        statement
            .columns([FINGERPRINT, OWNER, RESPONSE, EXPIRES_AT])
            .from(TABLE)
            .and_where(is(id))
            .and_where(expired().not());

        self.storage.first(&statement).await
    }

    /// Adds the row of the attempt unless another one took the key in the meantime, and reads the one that is there.
    async fn take(&self, Attempt { id, fingerprint, owner, lease }: &Attempt) -> Stored<Option<Row>> {
        self.storage.execute(Query::delete().from_table(TABLE).and_where(is(id)).and_where(expired())).await?;
        let mut statement = Query::insert();
        // It panics on another number of values than columns.
        statement
            .into_table(TABLE)
            .columns([ID, FINGERPRINT, OWNER, RESPONSE, EXPIRES_AT])
            .values_panic([id.into(), fingerprint.into(), owner.into(), "".into(), lease.end(now()).into()])
            .on_conflict(OnConflict::column(ID).do_nothing_on([ID]).to_owned());
        self.storage.execute(&statement).await?;

        self.row(id).await
    }

    /// Runs the handler of an attempt that has its key, and keeps its answer in the same transaction: both are stored,
    /// or none is. After an error, a panic or a `5xx`, or when the client leaves, the key is given back.
    pub(super) async fn keep(self, attempt: Attempt, run: impl Future<Output = Response>) -> Result<Response> {
        let mut claim = Claim { keys: self, attempt, is_over: false };
        let ran = claim.keys.run(&claim.attempt, run).await;

        if !ran.as_ref().is_ok_and(|(is_kept, _)| *is_kept) {
            claim.keys.release(&claim.attempt).await;
        }

        claim.is_over = true;
        ran.map(|(_, answer)| answer)
    }

    /// The answer of the handler, and whether it is kept.
    async fn run(&self, attempt: &Attempt, run: impl Future<Output = Response>) -> Result<(bool, Response)> {
        let transaction = self.storage.begin().await?;
        hold(transaction.storage(), attempt).await?;
        let (kept, answer) = transaction.around(async { Kept::of(run.await).await }).await?;
        let Some(kept) = kept else { return Ok((false, answer)) };
        self.store(transaction.storage(), attempt, &kept).await?;
        transaction.commit().await?;

        Ok((true, answer))
    }

    /// Keeps the answer in the row, which has no owner any more.
    async fn store(&self, storage: &Storage, attempt: &Attempt, kept: &Kept) -> Result<()> {
        let response = serde_json::to_string(kept).map_err(Problem::internal)?;
        let lifetime = i64::try_from(self.lifetime.as_secs()).map_err(Problem::internal)?;
        let mut statement = Query::update();
        statement.table(TABLE).and_where(is(&attempt.id)).values([
            (OWNER, "".into()),
            (RESPONSE, response.into()),
            (EXPIRES_AT, now().saturating_add(lifetime).into()),
        ]);

        Ok(storage.execute(&statement).await?)
    }

    /// Gives the key back at once. Without its database, the end of the lease does.
    async fn release(&self, Attempt { id, owner, .. }: &Attempt) {
        let mut statement = Query::delete();
        statement.from_table(TABLE).and_where(is(id)).and_where(Expr::col(OWNER).eq(owner));

        if let Err(error) = self.storage.execute(&statement).await {
            tracing::warn!(%error, "an Idempotency-Key stays taken until the end of its lease");
        }
    }

    /// Reads the table of the keys: without it, each request of a route that needs it would answer `500`.
    pub(crate) async fn check(&self) -> Stored<()> {
        let row: Option<(String,)> = self.storage.first(Query::select().column(ID).from(TABLE).limit(1)).await?;
        drop(row);

        Ok(())
    }

    /// Deletes the keys whose answer is no longer kept.
    pub(crate) async fn delete_expired(&self) -> Stored<()> {
        self.storage.execute(Query::delete().from_table(TABLE).and_where(expired())).await
    }
}

/// The answer that the key of the attempt already got.
fn answered(attempt: &Attempt, row: &Row) -> Result<Kept> {
    if row.fingerprint != attempt.fingerprint {
        let detail = "This Idempotency-Key came with another request: send a new one.";
        return Err(Problem::new(StatusCode::UNPROCESSABLE_ENTITY, detail));
    }

    if row.response.is_empty() {
        return Err(still_runs(row.expires_at.saturating_sub(now())));
    }

    serde_json::from_str(&row.response).map_err(Problem::internal)
}

/// Locks the row until the end of the transaction. It fails when the lease ended before the transaction began, and
/// another attempt has the key.
async fn hold(storage: &Storage, Attempt { id, owner, .. }: &Attempt) -> Result<()> {
    let mut statement = Query::update();
    let later = Expr::col(EXPIRES_AT).add(1);
    statement.table(TABLE).value(EXPIRES_AT, later).and_where(is(id)).and_where(Expr::col(OWNER).eq(owner));
    storage.execute(&statement).await?;
    let mut held = Query::select();
    held.column(OWNER).from(TABLE).and_where(is(id));
    let found: Option<(String,)> = storage.first(&held).await?;

    if found.is_some_and(|(found,)| found == *owner) { Ok(()) } else { Err(still_runs(0)) }
}

/// A key that an attempt has. Dropped before its end, by a panic or a client that leaves, it gives the key back.
struct Claim {
    keys: Keys,
    attempt: Attempt,
    is_over: bool,
}

impl Drop for Claim {
    fn drop(&mut self) {
        if !self.is_over {
            let (keys, attempt) = (self.keys.clone(), self.attempt.clone());

            Handle::current().spawn(async move { keys.release(&attempt).await });
        }
    }
}

/// The `409` of a key that another attempt has, for what is left of its lease, in seconds.
fn still_runs(left: i64) -> Problem {
    let detail = "The first request with this Idempotency-Key still runs. Try again in a moment.";

    Problem::new(StatusCode::CONFLICT, detail).with_header(RETRY_AFTER, HeaderValue::from(Ord::max(left, 1)))
}

fn is(id: &str) -> Expr {
    Expr::col(ID).eq(id)
}

fn expired() -> Expr {
    Expr::col(EXPIRES_AT).lte(now())
}

fn now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}
