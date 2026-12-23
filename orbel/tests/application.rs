//! An API as a project writes it: its routes, migrations and seeds, and a client that has nothing to set up.

use std::error::Error;
use std::time::Duration;

use orbel::header::{ETAG, IF_MATCH, IF_NONE_MATCH};
use orbel::testing::Client;
use orbel::{
    App, Check, Config, Created, DomainError, Json, Model, NoContent, Paging, Path, Precondition, Resource, Result,
    Routes, Seeder, State, StatusCode, Storage, Table, Values, delete, get, post, put,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

type Outcome<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Debug, Clone, sqlx::FromRow)]
struct Member {
    id: i64,
    name: String,
    email: String,
}

impl Model for Member {
    const TABLE: &'static str = "members";

    fn values(&self) -> Values {
        vec![("name", self.name.clone().into()), ("email", self.email.clone().into())]
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
struct MemberParams {
    name: String,
    #[schemars(email)]
    email: String,
}

#[derive(Debug, Serialize, JsonSchema)]
struct MemberResponse {
    id: i64,
    name: String,
}

impl From<Member> for MemberResponse {
    fn from(member: Member) -> Self {
        Self { id: member.id, name: member.name }
    }
}

#[derive(Debug, Clone)]
struct MemberService {
    table: Table<Member>,
}

impl MemberService {
    fn new(storage: &Storage) -> Self {
        Self { table: Table::new(storage) }
    }

    async fn create(&self, MemberParams { name, email }: MemberParams) -> std::result::Result<Member, DomainError> {
        self.table.create(Member { id: 0, name, email }).await
    }

    /// Refuses to remove the last member.
    async fn remove(&self, id: i64, check: Check<Member>) -> std::result::Result<(), DomainError> {
        if self.table.select().paginate(Paging::default()).await?.meta().total == 1 {
            return Err(DomainError::refused("The last member stays."));
        }

        self.table.delete(id, check).await
    }

    async fn rename(&self, id: i64, name: String, check: Check<Member>) -> std::result::Result<Member, DomainError> {
        self.table
            .change(id, |member| {
                check.pass(member)?;
                member.name = name;
                Ok(())
            })
            .await
    }
}

async fn create(
    State(members): State<MemberService>,
    Json(params): Json<MemberParams>,
) -> Result<Created<MemberResponse>> {
    Ok(Created::new(members.create(params).await?.into()))
}

async fn show(State(members): State<MemberService>, Path(id): Path<i64>) -> Result<Resource<MemberResponse>> {
    Ok(Resource(members.table.find(id).await?.into()))
}

async fn update(
    State(members): State<MemberService>,
    (Path(id), precondition): (Path<i64>, Precondition),
    Json(params): Json<MemberParams>,
) -> Result<Resource<MemberResponse>> {
    let member = members.rename(id, params.name, precondition.on(MemberResponse::from)).await?;

    Ok(Resource(member.into()))
}

async fn remove(
    State(members): State<MemberService>,
    Path(id): Path<i64>,
    precondition: Precondition,
) -> Result<NoContent> {
    members.remove(id, precondition.on(MemberResponse::from)).await?;

    Ok(NoContent)
}

fn routes(app: &App) -> Routes {
    let member = Routes::new([get("", show), put("", update), delete("", remove)]);

    Routes::new([post("/members", create)]).group("/members/{id}", member).with_state(MemberService::new(app.storage()))
}

async fn seed(seeder: &mut Seeder) -> std::result::Result<(), DomainError> {
    let members = MemberService::new(seeder.storage());

    seeder
        .add("members", 3, |fake, number| {
            members.create(MemberParams { name: fake.name(), email: format!("member{number}@example.com") })
        })
        .await
}

fn api(config: Config) -> App {
    App::new(config).version(1, routes).migrations(sqlx::migrate!("tests/migrations/members")).seeds(seed)
}

/// A client of the API that has the member of the id 1.
async fn client() -> Outcome<Client> {
    let client = Client::new(api).await?;
    let created = client.post("/v1/members", &ada()).await?;

    assert_eq!((created.status(), created.header("location")), (StatusCode::CREATED, Some("/v1/members/1")));
    Ok(client)
}

fn ada() -> Value {
    json!({ "name": "Ada", "email": "ada@example.com" })
}

#[tokio::test]
async fn keeps_a_resource_for_a_client_with_nothing_to_set_up() -> Outcome<()> {
    let client = client().await?;
    let shown = client.get("/v1/members/1").await?;
    let taken = client.post("/v1/members/", &ada()).await?;

    assert_eq!(shown.at("/data")?, json!({ "id": 1, "name": "Ada" }));
    assert_eq!(client.get("/v1/members/2").await?.at("/detail")?, "Nothing in members has the id 2.");
    assert_eq!(taken.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(taken.at("/errors")?, json!({ "email": ["The email field is already taken."] }));
    // Another client has a database of its own.
    assert_eq!(Client::new(api).await?.get("/v1/members/1").await?.status(), StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn answers_the_refusal_of_a_rule() -> Outcome<()> {
    let refused = client().await?.delete("/v1/members/1").await?;

    assert_eq!((refused.status(), refused.at("/detail")?), (StatusCode::CONFLICT, json!("The last member stays.")));
    Ok(())
}

#[tokio::test]
async fn changes_the_version_that_the_client_read() -> Outcome<()> {
    let client = client().await?;
    let tag = client.get("/v1/members/1").await?.header(ETAG.as_str()).unwrap_or_default().to_owned();
    let read = client.clone().with_header(IF_MATCH, tag.parse()?);
    let grace = json!({ "name": "Grace", "email": "ada@example.com" });

    assert_eq!(read.put("/v1/members/1", &grace).await?.at("/data/name")?, "Grace");
    // Its version is now an old one.
    let refused = read.put("/v1/members/1", &grace).await?;
    assert_eq!(refused.status(), StatusCode::PRECONDITION_FAILED);
    assert_eq!(refused.at("/detail")?, "If-Match does not name the current version: read the resource again.");
    Ok(())
}

#[tokio::test]
async fn deletes_what_the_client_does_not_know_yet() -> Outcome<()> {
    let client = client().await?;
    client.post("/v1/members", &json!({ "name": "Alan", "email": "alan@example.com" })).await?;
    let any = client.clone().with_header(IF_NONE_MATCH, "*".parse()?);
    assert_eq!(any.delete("/v1/members/1").await?.status(), StatusCode::PRECONDITION_FAILED);
    assert_eq!(client.delete("/v1/members/1").await?.status(), StatusCode::NO_CONTENT);
    Ok(())
}

/// The API on a database in memory, with its tables.
async fn migrated(app: App) -> Outcome<App> {
    app.migrate().await?;

    Ok(app)
}

fn in_memory() -> Outcome<Config> {
    Ok(Config { database_url: "sqlite::memory:".parse()?, ..Config::default() })
}

#[tokio::test]
async fn fills_the_tables_with_the_seeds() -> Outcome<()> {
    let app = migrated(api(in_memory()?)).await?;
    let members = Table::<Member>::new(app.storage());

    assert_eq!(app.seed().await?, [(String::from("members"), 3)]);
    assert_eq!(members.find(3).await?.email, "member3@example.com");
    // The same seeds twice: the first row is refused, and none is added.
    assert!(matches!(app.seed().await, Err(DomainError::Taken("email"))));
    assert_eq!(members.select().paginate(Paging::default()).await?.meta().total, 3);
    assert_eq!(app.migrator().map(|migrations| migrations.iter().count()), Some(1));
    Ok(())
}

#[tokio::test]
async fn gives_its_parts_to_the_services() -> Outcome<()> {
    let folder = tempfile::tempdir()?;
    let config = Config { cache_path: folder.path().into(), name: String::from("Members"), ..in_memory()? };
    let app = App::new(config);
    app.cache().set("greeting", &"hello", Duration::from_mins(1)).await?;

    assert_eq!(app.config().name, "Members");
    assert_eq!(app.cache().get::<String>("greeting").await?.as_deref(), Some("hello"));
    assert!(!app.uploads().delete("missing.png").await?);
    Ok(())
}

#[tokio::test]
async fn has_no_table_to_make_without_migrations() -> Outcome<()> {
    let app = migrated(App::new(in_memory()?)).await?;

    assert!(app.migrator().is_none());
    assert!(app.seed().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn lists_its_routes() -> Outcome<()> {
    let api = api(in_memory()?).build()?;
    let listed = api.endpoints().iter().map(|endpoint| (endpoint.method.as_str(), endpoint.path.as_str()));

    assert_eq!(
        listed.collect::<Vec<_>>(),
        [
            ("POST", "/v1/members"),
            ("GET", "/v1/members/{id}"),
            ("PUT", "/v1/members/{id}"),
            ("DELETE", "/v1/members/{id}")
        ]
    );
    assert!(api.endpoints().iter().all(|endpoint| endpoint.handler.starts_with("application::")));
    Ok(())
}
