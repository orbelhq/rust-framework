//! The answers while the store of the sessions is down, and the deletion of what expired in it.

use std::error::Error;
use std::sync::Arc;

use async_trait::async_trait;
use orbel::testing::Client;
use orbel::{
    App, Config, DatabaseSessions, NoContent, Pool, Problem, Resource, Routes, Session, SessionStore, Sessions, State,
    StatusCode, Storage, get, post,
};
use serde_json::json;
use tempfile::TempDir;
use tower_sessions_core::session::{Id, Record};
use tower_sessions_core::session_store;

use crate::table;

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// The table of the core behind a store of the project.
#[derive(Debug)]
struct Wrapped(Arc<DatabaseSessions>);

#[async_trait]
impl SessionStore for Wrapped {
    async fn save(&self, record: &Record) -> session_store::Result<()> {
        self.0.save(record).await
    }

    async fn load(&self, id: &Id) -> session_store::Result<Option<Record>> {
        self.0.load(id).await
    }

    async fn delete(&self, id: &Id) -> session_store::Result<()> {
        self.0.delete(id).await
    }
}

async fn sign_in(State(sessions): State<Sessions>) -> orbel::Result<NoContent> {
    sessions.start("1", String::from("Ada")).await?;

    Ok(NoContent)
}

async fn pay() -> NoContent {
    NoContent
}

async fn me(session: Session<String>) -> Resource<String> {
    Resource(session.values)
}

/// An API that keeps its sessions in a table, which its storage reads too.
struct Server {
    client: Client,
    sessions: Sessions,
    storage: Storage,
}

fn address(folder: &TempDir) -> String {
    format!("sqlite:{}", folder.path().join("api.sqlite").display())
}

fn serve(folder: &TempDir, storage: &Storage, store: impl SessionStore) -> Outcome<Server> {
    let config = Config { cache_path: folder.path().join("cache"), ..Config::default() };
    let app = App::new(config).session_store(store).routes(|app| {
        let routes = [post("/sessions", sign_in), get("/me", me).summary("Who am I").mcp().require_session()];
        Routes::new(routes).with_state(app.sessions())
    });

    Ok(Server { sessions: app.sessions(), client: Client::of(app.build()?), storage: storage.clone() })
}

/// A server whose store is the table of the core.
async fn server(folder: &TempDir) -> Outcome<Server> {
    table::open(&address(folder)).await?;
    let storage = table::storage(&address(folder))?;

    serve(folder, &storage, DatabaseSessions::new(&storage))
}

fn signed(server: &Server, session: &Session<String>) -> Outcome<Client> {
    let authorization = format!("Bearer {}", session.token());

    Ok(server.client.clone().with_header("authorization".parse()?, authorization.parse()?))
}

async fn close(storage: &Storage) -> Outcome<()> {
    let Pool::Sqlite(pool) = storage.pool()? else { return Err("not SQLite".into()) };
    pool.close().await;

    Ok(())
}

#[tokio::test]
async fn answers_503_while_the_store_is_down() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let session = server.sessions.start("1", String::from("Ada")).await?;
    let client = signed(&server, &session)?;
    close(&server.storage).await?;

    let me = client.get("/me").await?;
    assert_eq!(me.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(me.at("/detail")?, "The sessions cannot be reached. Try again in a moment.");
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    assert_eq!(client.post("/mcp", &list).await?.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(client.post("/sessions", &json!({})).await?.status(), StatusCode::SERVICE_UNAVAILABLE);
    Ok(())
}

/// The status of a change of the sessions that fails.
fn refusal<T>(changed: Result<T, impl Into<Problem>>) -> Option<StatusCode> {
    changed.err().map(|error| error.into().status())
}

#[tokio::test]
async fn asks_to_retry_a_change_of_the_sessions_while_the_store_is_down() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let Server { sessions, storage, .. } = server(&folder).await?;
    let session = sessions.start("1", String::from("Ada")).await?;
    close(&storage).await?;

    let refusals = [
        refusal(sessions.end(&session).await),
        refusal(sessions.end_all("1").await),
        refusal(sessions.rotate(session).await),
    ];
    assert_eq!(refusals, [Some(StatusCode::SERVICE_UNAVAILABLE); 3]);
    Ok(())
}

async fn run(storage: &Storage, statement: &'static str) -> Outcome<()> {
    let Pool::Sqlite(pool) = storage.pool()? else { return Err("not SQLite".into()) };
    sqlx::query(statement).execute(pool).await?;

    Ok(())
}

#[tokio::test]
async fn answers_500_to_a_session_that_the_store_damaged() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let session = server.sessions.start("1", String::from("Ada")).await?;
    run(&server.storage, "UPDATE sessions SET content = 'no JSON'").await?;

    assert_eq!(signed(&server, &session)?.get("/me").await?.status(), StatusCode::INTERNAL_SERVER_ERROR);
    Ok(())
}

async fn count(storage: &Storage, statement: &'static str) -> Outcome<i64> {
    let Pool::Sqlite(pool) = storage.pool()? else { return Err("not SQLite".into()) };

    Ok(sqlx::query_scalar(statement).fetch_one(pool).await?)
}

/// The sessions left by a prune, of an expired one and another one.
async fn left(server: &Server) -> Outcome<i64> {
    server.sessions.start("1", String::from("Ada")).await?;
    run(&server.storage, "INSERT INTO sessions VALUES ('old', '{}', 1)").await?;
    server.client.api().prune().await?;

    count(&server.storage, "SELECT COUNT(*) FROM sessions").await
}

#[tokio::test]
async fn prunes_the_expired_sessions_of_its_own_table() -> Outcome<()> {
    let folder = tempfile::tempdir()?;

    assert_eq!(left(&server(&folder).await?).await?, 1);
    Ok(())
}

#[tokio::test]
async fn leaves_the_sessions_of_another_store_to_it() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let Server { storage, .. } = server(&folder).await?;
    let wrapped = serve(&folder, &storage, Wrapped(Arc::new(DatabaseSessions::new(&storage))))?;

    assert_eq!(left(&wrapped).await?, 2);
    Ok(())
}

#[tokio::test]
async fn says_that_the_sessions_cannot_be_pruned() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    close(&server.storage).await?;

    assert!(server.client.api().prune().await.is_err());
    Ok(())
}

#[tokio::test]
async fn prunes_the_expired_answers_when_the_sessions_cannot_be() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let config = Config { database_url: address(&folder).parse()?, ..Config::default() };
    let app = App::new(Config { cache_path: folder.path().join("cache"), ..config });
    let storage = app.storage().clone();
    run(&storage, "CREATE TABLE idempotency_keys (id VARCHAR(64) PRIMARY KEY, expires_at BIGINT)").await?;
    run(&storage, "INSERT INTO idempotency_keys VALUES ('old', 1)").await?;

    let app = app.session_store(DatabaseSessions::new(&storage));
    let api = app.routes(|_| Routes::new([post("/payments", pay).idempotent()])).build()?;
    // The table of the sessions is missing.
    assert!(api.prune().await.is_err());
    assert_eq!(count(&storage, "SELECT COUNT(*) FROM idempotency_keys").await?, 0);
    Ok(())
}
