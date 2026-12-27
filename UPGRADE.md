# Upgrade guide

Each version that requires a change in your code has a section here, newest first. The complete list of what changed is
in [CHANGELOG.md](CHANGELOG.md).

The crates move together: write the new version after the `=` of
`orbel`, `orbel-check` and `orbel-console` in `Cargo.toml`, run `cargo update -p orbel -p orbel-check -p orbel-console`,
then `cargo xtask check`, which names most of the lines to change.

## From 1.x to 2.0

Orbel finds the domains itself: a module of `src/` that exports `routes` is served.

1. Delete `src/bootstrap/routes.rs`.
2. In `src/bootstrap/app.rs`, replace the function `app` by `configure`, which receives the `App` and adds to it.
3. In `src/bootstrap.rs`, keep `mod app;` and write `pub(crate) use app::configure;`.
4. In `src/lib.rs`, replace `pub use bootstrap::api;` by `orbel::project!();`, which writes the function `api`.
5. In `build.rs`, watch the whole code, `cargo::rerun-if-changed=src`: Cargo then sees a domain that `src/lib.rs` does not
   declare.

```rust
// 1.x, src/bootstrap/routes.rs
pub fn api(config: Config) -> App {
    app(config)
        .version(1, users::routes)
        .version(1, orders::routes)
        .version(2, users::routes_v2)
        .version(2, orders::routes)
        .routes(payments::routes)
}

// 2.0, src/bootstrap/app.rs
pub(crate) fn configure(app: App) -> App {
    app.versions(2)
        .layer(Throttle::new(60, Duration::from_mins(1)))
        .migrations(sqlx::migrate!("src/database/migrations"))
        .routes(payments::webhooks)
}
```

- `.versions(2)` opens versions 1 and 2. A project with version 1 alone does not write it.
- In version 2, a domain answers with the `routes_v2` that it exports, or else as in version 1. One that must leave version
  2 has a `routes_v2` without a route.
- A domain that 1.x listed in version 2 only renames its `routes` to `routes_v2`: it would answer under `/v1` too.
- A second domain for version 2, such as `src/users_v2.rs`, moves to `src/users/`, whose `routes.rs` gains `routes_v2`: a
  module that exports `routes` is served from version 1.
- The domains answer in the alphabetical order of their names, which is that of the documentation.
- Rename the function of the routes without a version to `webhooks`: `routes` is served under each version.
- `App::version` stays, for an API whose domains have no folder, such as that of a test.

In a domain in layers, the folder `http` is now `interfaces`, the name that it has in every language. A flat domain changes
nothing, nor do the paths of the API.

1. Rename `src/<domain>/http.rs` to `interfaces.rs`, and the folder `src/<domain>/http/` to `interfaces/`.
2. Write `mod interfaces;` in `src/<domain>.rs`, and `interfaces` in every path that named `http`: `super::http`,
   `crate::<domain>::http`.

The strict rules refuse the former name in a domain in layers, whose files would leave the rules of the layers. Inside a layer, such
as `infrastructure/http.rs` for the client of another API, it is free.

## From 1.6.1 to 1.7.0

Rust 1.98 or later is required: write `1.98.1` in `rust-toolchain.toml`, `1.98` in the `rust-version` of each `Cargo.toml`,
and give the image of the `Dockerfile` the same version, `rust:1.98.1-slim-trixie`, with its digest. rustup installs it at
the next command.

Clippy now refuses the `async` of a method of a trait that awaits nothing, such as an extractor that only reads a header.
Give its answer ready, `ready` being that of `std::future`:

```rust
fn from_request_parts(parts: &mut Parts, _: &S) -> impl Future<Output = Result<Self, Problem>> {
    ready(Ok(Self(parts.headers.get("accept-language").cloned())))
}
```

## From 1.5.2 to 1.6.0

`cargo xtask check` names each line that reaches the storage from a layer that has none. Move the code, not the name:

- A query in a handler, a job, a route or `src/bootstrap/` goes to a method of the service, `UserService::new(app.storage())`
  in `routes` and `jobs`. In a domain with layers, it goes to the adapter, and `module.rs` gives it the storage.
- A query beside its model goes to a file of its own, such as `src/users/rows.rs`, which the service uses.
- A service that gives its `Table` or its pool answers the model in its place, by a method for each need.
- A handler of the layer `http` that calls a port calls a use case of `application` instead.
- A middleware reads no table: a counter on one, such as that of `Throttle::shared`, has a file of its own in `src/`, and
  `src/bootstrap/app.rs` builds it with the storage.

## From 1.5.0 to 1.5.1

On MySQL, whose server limits a `SELECT` alone, a write of a table that runs for 5 seconds more than `DATABASE_TIMEOUT` now
answers `503` too, in a request or out of one: raise `DATABASE_TIMEOUT` if one needs it. Nothing changes in the code.

## From 1.4.0 to 1.5.0

Name the columns of each model, but the id, under its `TABLE`, so that a migration can add one while the API runs:
`const COLUMNS: &'static [&'static str] = &["email", "active"];`.

When a counter is shared, add its limit to the checks of `GET /ready`, `app.checks(move || login.clone().check())`: an
API does not start while one of its checks fails. Nothing else changes in the code.

## From 1.1.0 to 1.2.0

A handler that reads a body of more than 128 KiB from the `Request` gives its size to its route, `.max_body(20 << 20)`:
the body ends with an error beyond it. Nothing else changes in the code. On PostgreSQL and MySQL:

- A route whose SQL runs for more than 30 seconds sets `DATABASE_TIMEOUT`, in seconds, or `0` for no limit.
- Behind a PgBouncer, which refuses the parameters that it does not know, set `DATABASE_TIMEOUT=0` and give
  `statement_timeout` to the role in PostgreSQL, or add `options` to `ignore_startup_parameters`, which drops the limit.
- After slow statements or a broken network, an API may hold up to twice `DATABASE_MAX_CONNECTIONS` in the server for the
  time of `DATABASE_TIMEOUT`: keep that many under its `max_connections`. Without a limit, and for a write in MySQL,
  nothing bounds them.
- A write that its client left goes on in MySQL, which limits a `SELECT` alone: a route that writes for long is
  `idempotent`.

## From 0.1.0-alpha.10 to 1.0.0

Nothing to change in the code.

## From 0.1.0-alpha.9 to 0.1.0-alpha.10

- Move the migrations beside the seeds: `git mv database/migrations src/database/migrations`. Then write
  `sqlx::migrate!("src/database/migrations")` in `src/bootstrap/app.rs`, and the same folder in `build.rs`. A
  database keeps the migrations that it has: their names and their contents do not change.

## From 0.1.0-alpha.7 to 0.1.0-alpha.8

- Copy the new `clippy.toml` of the skeleton: the strict rules alone count the lines and the parameters of a function.
- Each element of a tuple is a parameter: a function of more than three groups what goes together in a type. The
  extractors of a handler do not count: write `Path(id): Path<i64>, precondition: Precondition` in place of
  `(Path(id), precondition): (Path<i64>, Precondition)`, which still compiles.
- A client that was generated from the OpenAPI document finds the scheme `Session` instead
  of `bearer`, `PageMeta` instead of `Meta`, and no `tags`.
- An email address without a dot in its domain is refused.

## From 0.1.0-alpha.6 to 0.1.0-alpha.7

- An API with an idempotent route needs its table before it starts: `cargo orbel make migration idempotency`, then
  `cargo orbel migrate`. A project that has written the migration keeps it.
- A handler that takes a `Precondition` compares it: `check`, `on` or `version`, or `expected` when the use case does it.
  To ignore `If-Match`, take the argument out: the route then answers `412` to it.
- `Config` has a field `timeouts`. A handler that needs more than 60 seconds sets `WRITE_TIMEOUT`, or better answers
  `Accepted` and goes on after its answer.
- A use case in `application/` that read a file or a variable gets it from its `infrastructure`, or as an argument.
- A client that sends its JSON in another charset than UTF-8 converts it first.
- A `Config` written field by field, without `..Config::default()`, gives `access_log_level` too.
- A test that compares a whole problem document has one member more, `instance`, and one that compares `Allow` or `Vary`
  reads `OPTIONS` and `accept-encoding` there.
- `DomainError` is called `StoreError`: replace the name everywhere.
- `Table::change` answers a `Changed<E>`, whose `E` is the error of the rule. A flat domain writes
  `Ok(table.change(id, rule).await?)`; the adapter of a domain in layers matches `Changed::Refused`, its own error, and
  `Changed::Store`. A rule written as a closure names its error: it ends with `Ok::<(), StoreError>(())`, or calls a
  method of the model that answers one.

### Features

A project builds what it uses. SQLite is there by default; the rest is a feature, in the `Cargo.toml` of the project:

```toml
orbel = { version = "=0.1.0-alpha.7", features = ["postgres", "docs", "mcp"] }
orbel-console = { version = "=0.1.0-alpha.7", features = ["postgres", "mcp"] }
```

| To use | Enable |
| --- | --- |
| `DATABASE_URL=postgres://...` or `mysql://...` | `postgres` or `mysql`, in both crates; `default-features = false` leaves SQLite out |
| `.mcp()` on a route, and `POST /mcp` | `mcp` of `orbel` |
| `GET /docs` in debug | `docs` of `orbel`; `GET /openapi.json` needs none |
| `cargo orbel mcp` | `mcp` of `orbel-console` |

A `match` on `Pool` or on `Connection` names the databases of the enabled features only.

### Layers

A use case in `application/` that names `tokio`, `Cache` or `Uploads` calls a port of its domain, that `infrastructure/`
implements. A type of `domain/` that names `core::net`, `crate::bootstrap`, or `SystemTime` or `Instant` of `std::time`
receives from its caller a value that only computes, such as a `Duration` since 1970 or a date of its own. Its
error may derive `thiserror::Error`.

### Answers and tests

- Write `Problem::unauthorized(HeaderValue::from_static("Bearer"))` for a `401`: without a challenge, the API answers a
  `500` that the log explains. So does a `401` of a layer that gives none, such as the bearer check of tower-http, and a
  `405` of your own without `Allow`.
- `DatabaseUrlError` is an enum, and `ConfigError` has the case `Database`: a `match` on either names them.
- `StoreError::NotFound { table, id }` is written `StoreError::NotFound { resource, id }`, whose `resource` is a
  `String`.
- A test of a `404` reads `No user has the id 42.`. Write `fn resource() -> String` in the `impl Model` of a type whose
  name says how it is stored, such as `OrderRow`.
- A test returns `Result<(), Box<dyn Error + Send + Sync>>`.

## From 0.1.0-alpha.5 to 0.1.0-alpha.6

An application is written another way, simpler, and the same one in every language of Orbel. The former names have no
alias: start from the [skeleton](https://github.com/orbelhq/rust) of this version, then move your domains into it one
by one. `cargo orbel make resource` writes a domain to compare with. The JSON that your clients read keeps its shape,
but a taken value answers `422` with its field instead of `409`.

### A domain is flat

`src/users/{interface,application,domain,infrastructure}` become one folder with a file per role:

| Before | After |
| --- | --- |
| `src/users.rs`, the façade | `src/users.rs`, which exports `routes`, and the service and the model when another domain uses them |
| `interface/routes.rs` | `routes.rs`, `pub(crate) fn routes(app: &App) -> Routes` |
| `interface/handlers.rs`, `interface/response.rs` | `handlers.rs`, `response.rs` |
| `application/`: inputs and use cases | `params.rs` and `service.rs`, which other domains call |
| `infrastructure/` | A `Table<User>` in the service |
| `domain/user.rs` and its error | `user.rs`, whose rules return a `DomainError` |

`src/context.rs` goes away: a service opens its tables from `app.storage()`, and the cache, the uploads and the
sessions come from `app.cache()`, `app.uploads()` and `app.sessions()`.

A domain with many rules may have layers instead: `domain`, `application`, `infrastructure`, `http` and `module.rs`. Its
`domain` imports nothing of Orbel, and `impl From<OrderError> for Problem`, in `http`, answers its errors.

### Routes

`src/bootstrap/` replaces `src/routes/api.rs`: `app.rs` holds what every version shares, the middlewares and the
migrations, and `routes.rs` the versions, their domains and the seeds, in `pub fn api(config: Config) -> App`.

| Before | After |
| --- | --- |
| `Router::new().get("/users", list).post("/users", create)` | `Routes::new([get("/users", list), post("/users", create)])` |
| `.nest("/admin", router)` | `.group("/admin", routes)` |
| `.merge(router)` | A second `.version(1, products::routes)`, or `.group("", routes)` |
| `.require_session()`, `.layer(...)`, `.summary(...)`, `.mcp()` after a route | The same, on the route itself; `require_session` and `layer` on `Routes` hold for the whole list |
| `App::version(1, router)` | `App::version(1, users::routes)`, a function that receives the application |
| `App::deprecate(1, date!(2026 - 12 - 20), Some(...))` | `App::deprecate(1, "2026-12-20", Some("2027-07-01"))` |
| `api.build()?.run()` | `app.run()`, which also writes the log: remove `tracing_subscriber` from `main.rs` |
| `.layer(DefaultBodyLimit::max(1 << 20))` | `.max_body(1 << 20)` |
| `App::ready(&storage)` | Nothing: `/ready` asks the database by itself |
| `Config::session_store` | `App::session_store(store)` |
| `Created::new(target.member(user.id), user)` | `Created::new(user)`, whose `Location` is the path of the request and the `id` of the answer; `Created::at` takes another one |

The middlewares of the application, of a group and of a route all run in the order of their declaration: the first one
is the outermost.

Three answers change for the clients:

- `Throttle` writes `RateLimit-Policy: "60-per-60s";q=60;w=60` and `RateLimit: "60-per-60s";a=59;w=42`, in place of
  `RateLimit-Limit`, `RateLimit-Remaining` and `RateLimit-Reset`.
- An `If-Match` on a write whose handler takes no `Precondition` answers `412`: it was ignored.
- A `201`, a `PUT` and a `PATCH` carry the `ETag` of the resource, when a `GET` shows the same output.

A handler takes three extractors at most. Two of them can share an argument, `(Path<i64>, Precondition)`.

### Storage

JSON files are no longer a storage: SQLite is the default, in `storage/database.sqlite`, and `STORAGE_DRIVER`,
`STORAGE_PATH` and `SESSION_PATH` are gone. `DATABASE_URL` names PostgreSQL or MySQL. Write a migration for each table
that lived in `storage/data`, give them to `App::migrations(sqlx::migrate!("database/migrations"))`, and apply them
with `cargo orbel migrate`: the API no longer does it at start.

| Before | After |
| --- | --- |
| `Storage::open(&config).await?`, `Storage::json(folder)` | `app.storage()` |
| `Database` | `Pool`, from `app.storage().pool()?` |
| `table.find(id).await?`, an `Option` | The model, or `DomainError::NotFound`, which answers `404` |
| `table.try_update(id, rule).await??` | `table.change(id, rule).await?`, whose rule returns a `DomainError` |
| `table.try_delete(id, allow).await??` | `table.delete(id, check).await?`, with a `Check<T>` |
| `precondition.check(stored)` given to the use case | `precondition.on(UserResponse::from)`, a `Check<User>` that the use case passes to the row it holds |
| `select().filter_range(...)`, `.take(10)`, `.count()` | `paginate(paging)`, `find_many(ids)`, or your own query on `app.storage().pool()?` |
| `Model::id_mut` | `type Id = i64;` and `fn id(&self) -> &i64`. With `type Id = String`, the domain gives the id, such as a UUID |
| `Model::UNIQUE` | Nothing: a `UNIQUE` constraint of the migration names the taken field |
| An error of your own for each domain, and its status | `DomainError::refused("...")`, `NotFound`, `Taken` |

### Commands and tests

- `src/bin/orbel.rs` is `Console::new(api).run().await`, and `.cargo/config.toml` lets you write `cargo orbel routes`.
  The option `--folder` is gone.
- A seed is `pub async fn users(seeder: &mut Seeder) -> Result<(), DomainError>`, given to `App::seeds`:
  `seeder.add("users", 20, |fake, number| ...)` creates each row through the service. A test runs them with
  `client.api().seed()`.
- `Client::new(api).await?` gives each test an API of its own, whose tables the migrations created.
  With SQLite they are in memory. When `DATABASE_URL` names a server, they are in `shop_test` beside `shop`: create this
  database once. A test drops its `Client` before it makes another one.
  `Client::of` takes an `Api` that you built.
- `cargo xtask check` allows 5 paths, 12 statements, 2 levels of nesting and 3 parameters, constructors included and
  `self` not counted. It runs every step, also after a failure.

## From 0.1.0-alpha.4 to 0.1.0-alpha.5

`Table::try_update` and `Table::try_delete` replace `update_if` and `delete_if`, and refuse with an error of your own.
The closure of `try_update` checks the model and changes it. The first `?` is an error of the storage, the second one
is the refusal:

```rust
// Before
products.update_if(id, |product| in_stock(product), |product| product.stock -= 1).await?

// After: `Product::take_one` is the rule of the model, and returns a `Result`
products.try_update(id, Product::take_one).await??
```

A use case that `orbel make` wrote takes `allow: impl FnOnce(&Product) -> orbel::Result<()>`. Give it an error `E`: the
handler, which gives `precondition.check(stored)`, does not change.

```rust
pub(crate) async fn update<E: From<StorageError> + Send + 'static>(
    &self,
    id: i64,
    input: UpdateProduct,
    allow: impl FnOnce(&Product) -> Result<(), E> + Send + 'static,
) -> Result<Option<Product>, E> {
    let change = |stored: &mut Product| {
        allow(stored)?;
        *stored = input.applied_to(stored.clone());
        Ok(())
    };

    self.0.try_update(id, change).await?
}
```

`delete` takes the same `E` and `allow`, returns `Result<bool, E>`, and ends with `self.0.try_delete(id, allow).await?`.

`StorageError::Refused` is gone: remove its arm from your `match`. A refusal no longer ends a transaction: return the
error, or drop the transaction, when it must store nothing.

`cargo xtask check` refuses what is of HTTP in `orbel`, such as `Problem`, `Result` or `StatusCode`, in the
`application`, `domain` and `infrastructure` layers. Give the use cases of the domain an error of their own, an enum
with a `From<StorageError>`, and write `impl From<ThatError> for Problem` in `interface`, which chooses each status. The
domain `users` of the [skeleton](https://github.com/orbelhq/rust) shows it.

## From 0.1.0-alpha.3 to 0.1.0-alpha.4

- The API refuses to start with `RouteError::Misplaced` when `require_session`, `layer`, `summary` or `mcp` comes before
  the routes of its router: write it after the routes that it is for. Those that followed `require_session` were open to
  all.
- Open one `Storage` and clone it: `Storage::Json` holds a `JsonFolder`, which its clones share.
- A field that serde writes and that `Model::values` forgets answers `StorageError::MissingColumn`: add it to `values`.
  Move a `rename_all` or a `flatten` of a model to its answer.
- `cargo xtask check` refuses `sqlx` outside the `infrastructure` layer: move the queries there. A model keeps its
  attributes, with their full path: `#[derive(sqlx::FromRow)]`, without the `use`.
- It also reads every manifest of the repository and the code that a macro call holds, and refuses other ways around its
  rules, which [CHANGELOG.md](CHANGELOG.md) lists. Fix what it names: no setting turns these rules off.
- `StorageError::Unavailable` holds any error, no longer that of sqlx alone.

## From 0.1.0-alpha.2 to 0.1.0-alpha.3

- `src/routes/api.rs` lists the domains of each version, and replaces `src/routes.rs` and `src/routes/v1.rs`. Take it
  from the [skeleton](https://github.com/orbelhq/rust), with `src/context.rs`. The routes of a domain move to
  `src/<domain>/interface/routes.rs`, a function that takes the `Context` and that the façade of the domain gives.
- `StorageError::Duplicate` and `StorageError::Reference` replace `Conflict`: another row has the value, or a foreign key
  refuses the change. Both are still a `409`. `StorageError::Full` holds the error.
- `Config::from_variables` takes `Variables`, which any pairs of texts collect into.
- An answer such as `(StatusCode, Json<T>)` no longer compiles as that of a handler, since the OpenAPI document would
  say `200`: return `Created`, `NoContent`, or a type of your own that implements `Describe`.
- `xtask/src/main.rs` is a pinned file: take it from the skeleton. The `orbel` crates need an exact version, without
  `[patch]` nor `[replace]`. `#[rustfmt::skip]`, `#[coverage]` and a `cfg` on anything but a test, a feature or a
  platform are refused.
- With JSON files, the API refuses to start when it cannot create a file in `STORAGE_PATH`: give it the right to write.

A project older than 0.1.0-alpha.2 starts again from the skeleton: its domains had another layout.
