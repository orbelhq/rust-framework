# Changelog

All notable changes to this project are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `app.versions(2)` opens the versions of the API, 1 alone without it. A domain answers in version 2 with the `routes_v2`
  that it exports, or else as in version 1. `orbel routes` names the entries whose version is not open, `pending` in its
  JSON.
- The crate `orbel-macros`, which holds the macro `orbel::project!()`. A project names only `orbel`.

### Changed

- **Breaking:** Orbel finds the domains in `src/`: `src/bootstrap/routes.rs` is gone. `orbel::project!()`, in `src/lib.rs`,
  writes the function `api`, and `src/bootstrap/app.rs` has a function `configure` for what the project adds. A domain with
  handlers that exports no `routes`, or an entry that names no version, such as `routes_v1`, does not compile. See
  [UPGRADE.md](UPGRADE.md#from-1x-to-20).
- **Breaking:** the layer of a domain that faces the client is `interfaces`, no longer `http`. The strict rules refuse the
  former folder.
- **Breaking:** `orbel version new` writes `.versions(2)` in `src/bootstrap/app.rs`, in place of a copy of the domains, and
  `orbel make resource` serves its domain from version 1. `orbel make api` opens the version of each path that it reads,
  where every other domain answers too, and refuses one under `/v0`.
- **Breaking:** the strict rules refuse every domain in `src/bootstrap/`, but its errors and its `webhooks`: the routes of a
  domain without a version are given by this function.

## [1.7.0] - 2026-12-27

### Changed

- Rust 1.98 or later is required, and the strict rules pin Rust 1.98.1. Its Clippy also refuses the `async` of a method of
  a trait that awaits nothing. `UPGRADE.md` tells what to change.

### Fixed

- A project no longer fails to compile on macOS 27, with the error `mis-aligned LINKEDIT`: Rust 1.97 could write
  libraries that this system refuses.

## [1.6.1] - 2026-12-26

### Fixed

- With SQLite, the writes wait in the order in which they came, and no longer hold a connection meanwhile. Under many
  writes at once, one could wait for seconds behind those that came later, then answer `503`, and the reads waited with
  them.

## [1.6.0] - 2026-12-26

### Changed

- The strict rules follow what a name is in the end, through an import, a renamed crate, a glob, another export or a
  macro, and refuse the storage wherever a layer has none. They now refuse:
  - `app.storage()` outside `routes`, `jobs`, `module` and `src/bootstrap/`, and there any other use than to give it to
    what opens the tables, such as `app.storage().pool()`;
  - every crate that is a database driver, or that depends on one, in place of `sqlx` alone;
  - what leads to the tables, such as a class of queries, in the files that call the service, and in another domain;
  - a service that gives its table or its pool, by a visible field, an answer, a function that it takes, or a `Deref`;
  - a method of a port, such as `orders.find(id)`, in the layer `http`, which calls a use case;
  - the storage in the file of a model, and a domain in `src/bootstrap/`, but its errors, outside the list of the domains.

  [UPGRADE.md](UPGRADE.md) says what to move.

### Fixed

- Two `cargo orbel make` commands at once, such as `make migration`, that choose the same new file no longer overwrite each
  other: one writes it, and the other fails.

## [1.5.2] - 2026-12-25

### Fixed

- When the program that read both outputs of the API ended, such as `collector` in `app 2>&1 | collector`, a request that
  writes in the log got no answer, and the API no longer stopped on a `SIGTERM`. The lines are now lost, and the API goes
  on.

## [1.5.1] - 2026-12-25

### Fixed

- When PostgreSQL or MySQL froze, or when the network lost it, a request that had begun a statement waited for its answer
  until `WRITE_TIMEOUT`, 60 seconds, and held its connection. The API now gives up 5 seconds after `DATABASE_TIMEOUT`,
  which only the server applied until now, and answers `503`. This covers the tables, the transactions, the sessions and
  the idempotent routes, not a query of `Storage::pool` or `Transaction::connection`, nor a server whose address has a
  `statement_timeout` of its own.
- On PostgreSQL, one `-- no-transaction` migration, even applied long ago, removed the limit of 5 seconds from the wait of
  every migration for its table, and the queries of this table waited behind it. Only `CREATE INDEX CONCURRENTLY`, `DROP` and
  `REINDEX` alike, now waits without a limit.

## [1.5.0] - 2026-12-25

### Added

- `Model::COLUMNS` names the columns that a model reads, and `orbel make resource` writes it. A migration can then add a
  column, or remove one that the model does not name, while the API runs. Without it, a model reads every column as
  before, and such a migration makes the queries already prepared fail once for each open connection: a `500` on a change
  in PostgreSQL, a `404` for a row that exists in SQLite.
- `GET /ready` adds `"database":"read_only"` to its answer while the database refuses the writes. The log has a line when
  that begins and ends.
- `Throttle::check`, for `App::checks`, tells whether a shared counter counts: `GET /ready` answers `503` while it does
  not, even for the limit of one route.

### Fixed

- After a failover that leaves the connections of the old server open, the API kept them for 30 minutes and answered
  `500` to every write. A connection to a server that only reads is now closed after its use, once it is a second old, and
  a write that such a server refuses gets a `503` with `Retry-After`. In MySQL, `read_only` tells it,
  whatever the account may do.
- On PostgreSQL, servers that migrated at once stopped a `CREATE INDEX CONCURRENTLY` with a `deadlock detected`, which
  left an invalid index. They now wait for their turn without a statement.

## [1.4.0] - 2026-12-24

### Added

- `DATABASE_READ_URL`, optional, names a replica of the database, a PostgreSQL or a MySQL server.
  `Table::new(&app.storage().replica())` reads it, for a list or a report that may miss the last changes. Nothing goes
  there by itself, the replica refuses a write, and it reads in the transaction of the request when there is one.
  Without the setting, the same code reads `DATABASE_URL`. A replica that is down answers `503` on the routes that read
  it, and leaves `GET /ready` at `200`.

## [1.3.0] - 2026-12-24

### Added

- `Api::run`, and `orbel cache prune`, delete the expired rows of the `DatabaseSessions` given to `App::session_store`
  too: a task of the project that did it can go.

### Changed

- `GET /ready` checks once for the calls that wait together. The checks have 5 seconds together, `503` beyond: a call
  that comes during one waits for the next, 10 seconds at most.
- On PostgreSQL, a migration that waits for 5 seconds for a table that a transaction holds fails, instead of stopping
  every query of this table with it: run it again. `SET LOCAL lock_timeout = 0` starts one that has to wait. None has
  this limit when one of them is `-- no-transaction`.

### Fixed

- When a store given to `App::session_store` fails, such as a database that is down, a request with a session and a
  sign-in answer `503` instead of `500`.

## [1.2.0] - 2026-12-24

### Added

- `DATABASE_TIMEOUT`, 30 seconds by default: PostgreSQL stops a statement that runs for longer, MySQL a `SELECT` and the
  wait for a row that another transaction holds, MariaDB both, and the request answers `503`. `0` sets no limit, a limit
  in `DATABASE_URL` wins, and a migration has none. See [UPGRADE.md](UPGRADE.md).

### Changed

- The request that a counter given to `Throttle::shared` cannot count answers `503` instead of `500`. So does one whose
  counter takes more than 5 seconds, or gives 0.

### Fixed

- The connection of a request that left while its statement ran is closed after 2 seconds, and another one takes its
  place: a few slow statements no longer stop the whole API, nor does a network that loses the connections of a server
  in silence. PostgreSQL runs at most twice `DATABASE_MAX_CONNECTIONS` statements meanwhile, with `DATABASE_TIMEOUT`.
- A handler that reads the body from the `Request` is held to the limit of its route, 128 KiB or `max_body`: the body
  ends with an error beyond it.
- The expired sessions and idempotency keys are deleted a thousand at a time: on MySQL and SQLite, one statement for them
  all held the writes of the table until its end.

## [1.1.0] - 2026-12-24

### Added

- `orbel db reset` erases the whole database, on SQLite, PostgreSQL and MySQL, then applies the migrations again:
  `orbel db seed` fills it afresh. It runs with `APP_ENV=local`, `development` or `testing` only, and `production` is the
  default. `Pool::erase` does it in code, and `Config::is_development` tells whether `APP_ENV` is one of the three.
- `orbel make seed orders` writes `src/database/seeds/orders.rs`, declares its module in `src/lib.rs` and adds
  `.seeds(seeds::orders)` in `src/bootstrap/app.rs`.

### Changed

- The seeds are declared in `src/bootstrap/app.rs`, with the migrations, rather than among the routes. A project that
  calls `.seeds(...)` in `src/bootstrap/routes.rs` still works.

## [1.0.0] - 2026-12-23

The first stable version: no version 1.x breaks its public API. [RELEASES.md](RELEASES.md) says what the API holds and how
long a version gets fixes. The code is the one of 0.1.0-alpha.10.

## [0.1.0-alpha.10] - 2026-12-23

### Changed

- **Breaking:** the migrations of a project are in `src/database/migrations/`, beside its seeds: one folder holds the
  database. `orbel make migration`, `make resource` and `make api` write there. See [UPGRADE.md](UPGRADE.md).

## [0.1.0-alpha.9] - 2026-12-23

### Changed

- A `Problem` is logged once the middlewares have run, and no longer where it becomes an answer: one whose client left, or
  that a middleware replaces with another answer, is not logged.
- The error that an agent gets from a tool has the `instance` of the request too.

## [0.1.0-alpha.8] - 2026-12-23

### Added

- A handler takes up to five extractors, each one an argument of its own.

### Changed

- **Breaking:** the check counts each element of a tuple as a parameter: a tuple no longer hides one from the limit of
  three.
- The check no longer counts the extractors of a handler as parameters, nor the lines of a function that only lists
  routes. `clippy.toml`, a pinned file, leaves both limits to the strict rules.
- The check takes a `macro_rules!` that it can read, outside the domains: one that takes expressions and names, and writes
  statements without a repetition. Each of its rules is measured as a function.
- `page` goes up to 1000000000, `+1` and `01` are no pages, and the last `page` of a repeated key counts, as for the other
  parameters. `Paging::new` refuses a number beyond `Paging::MAX_NUMBER`.
- An email address has a domain with a dot: `ada@localhost` is refused, and so is `Ada <ada@example.com>`.
- The OpenAPI document reads as the ones of the other languages: `3.1.0`, the scheme `Session` and the schema `PageMeta`,
  the `400` of a route with a body and the `404` of one with a path parameter, and no `tags`.

### Fixed

- A space around a number of a query string, `?age=+36`, is refused.
- A body of `/mcp` that is not JSON, or no message, gets the error of the protocol. The `id` of a message is a text or an
  integer, and a tool call whose path argument is missing gets a result that the agent reads.

### Security

- A request with two `Host` headers answers `400`: a proxy could have checked the other one.
- A path parameter never holds a backslash, nor a `%` that encodes nothing: it answers `404`.

## [0.1.0-alpha.7] - 2026-12-23

### Added

- `get("/rates", list).cache(Duration::from_hours(1))`: a client uses the answer for that time without asking again.
- `Accepted::new(job).location(...).retry_after(...)`: `202` for work that ends later.
- `Precondition::expected`: the version that `If-Match` names, for a use case that compares it itself.
- `cargo orbel make migration idempotency` writes the table of the idempotent routes for the database of the project.
- `READ_HEADER_TIMEOUT`, `READ_TIMEOUT`, `WRITE_TIMEOUT` and `SHUTDOWN_TIMEOUT`, in seconds: how long the server waits for
  a client, for a handler, and for the requests in flight once it stops.
- `instance` in every problem: `urn:orbel:request:` and the id of the request, which the log has too.
- `Table::change` keeps the error of its rule: `Changed::Refused(OrderError)`, or `Changed::Store(StoreError)`. A domain
  that imports nothing of Orbel gets its own error back from the row that is locked.
- `Route::idempotency_lease` sets how long a key stays taken after its process was killed, a minute by default.
- `GET /ready` answers `503` while the table of the idempotent routes is missing.
- `Idempotent-Replayed: true` on an answer that an `Idempotency-Key` already got.
- `App::checks(ping_queue)`: what the API needs besides its database. The server does not start without it, and
  `GET /ready` answers `503`.
- `ACCESS_LOG_LEVEL` and `Config::access_log_level`, `debug` unless they are set: the level of the line that each request
  writes in the log.
- `Accept-Patch` on `OPTIONS` and on a `405`, for a path with a `PATCH`, and on the `415` of one that reads a form.
- `OPTIONS *`, and a target that is a whole URL, `GET http://api.example.com/v1/users`: its host counts, not the header.
- `Problem::unauthorized` takes the challenge of a `401`, and `Problem::with_detail` the sentence for the client.
- `Client::request(method, path).header(name, value).json(&body).send()` sends one request of a test with headers of its
  own.
- The compiler says what the handler of a route needs when a function cannot be one, such as `schemars::JsonSchema` on
  its input: a route takes a `RouteHandler`, which every function that was a handler is.
- `Model::resource` names a row in the `404` that a client reads: the name of the type in words, unless the model gives
  another one.
- The features of `orbel`: `sqlite`, by default, `postgres`, `mysql`, `mcp` and `docs`. `orbel-console` has the first
  four.
- The check keeps the `application` layer of a domain from `tokio`, `Cache` and `Uploads`, which a port of the domain
  reaches, and the `domain` layer from `core::net`, the clocks of `std::time` and `crate::bootstrap`. The `domain` layer
  may derive `thiserror::Error`.
- The check takes a `cfg(not(feature = "..."))` on a trait or an `impl` that holds nothing: what an optional dependency
  asks of a type.

### Changed

- **Breaking:** `DomainError` is called `StoreError`: it is the error of the tables and of a flat domain, not that of a
  domain in layers.
- **Breaking:** `Table::change` answers a `Changed<E>`, whose `E` is the error of the rule.
- **Breaking:** an API with an idempotent route does not start without the table `idempotency_keys`.
- **Breaking:** a route with a `Precondition` whose handler never compares the `If-Match` sent answers a logged `500`: call
  `check`, `on`, `version` or `expected`.
- **Breaking:** a version of an aggregate that ends with `-gzip` is refused: it is the end of a compressed tag.
- **Breaking:** a write without a `Precondition` answers `412` to an `If-None-Match` too: a `PUT` with `If-None-Match: *`
  wrote over the resource that it asked to leave alone.
- **Breaking:** the check refuses the storage and a domain in `src/bootstrap/middleware/`, and reads `self::super` as
  `super`.
- **Breaking:** the check refuses `std::env`, `std::fs`, `std::net`, `std::os`, `std::process` and `std::thread` in the
  `application` layer, and `core::net` as `std::net`.
- **Breaking:** a handler that takes more than `WRITE_TIMEOUT`, 60 seconds, answers `503`, and its transaction is rolled
  back.
- **Breaking:** a body whose `Content-Type` names another charset than UTF-8 answers `415`, and is not decoded.
- The `503` of `GET /ready` says `The storage is not ready.`: its database does not answer, or misses a table.
- The `409` of a request that still runs says in `Retry-After` what is left of its lease, instead of `1`.
- **Breaking:** PostgreSQL, MySQL, `Route::mcp` with `POST /mcp`, `GET /docs` and `orbel mcp` each need their feature. With
  SQLite alone, the core builds 284 crates, where it built 324.
- **Breaking:** a `401` without `WWW-Authenticate` and a `405` without `Allow` become a logged `500`, whoever answers them
  (RFC 9110).
- **Breaking:** the requests of a test fail with `Box<dyn Error + Send + Sync>`, no longer `Box<dyn Error>`.
- **Breaking:** the `404` of a table says `No user has the id 42.`, where it showed the name of the table, and
  `StoreError::NotFound` holds that `resource`, a `String`, instead of its `table`.
- **Breaking:** `DatabaseUrlError` is an enum, which tells a malformed address from one whose feature is missing, and
  `ConfigError::Database` holds it.

### Fixed

- `?page=` is a parameter left out, not a wrong number.
- A short text says `Vary: Accept-Encoding` as a long one does, and so does a `304`: a cache could give the short version
  to every client.
- `Allow` names `OPTIONS`, which every path answers.
- The `200` of a `POST` or of a `DELETE` has the `ETag` that its handler gives with `Versioned`, or none: it could get the
  digest of its body, as a `PUT` and a `PATCH` do.
- A line of the log says its request with `LOG_LEVEL=warn` and `error` too: it had neither its id nor its path.
- The tests of a project run on MySQL 9.7, which has no `SHA1` function.
- A client that takes nothing of its answer no longer holds its connection without end.

## [0.1.0-alpha.6] - 2026-12-23

An application is written another way, simpler, and the same one in every language of Orbel. [UPGRADE.md](UPGRADE.md)
gives the replacement of each name, setting and command.

### Added

- A route is a value: `get("/users/{id}", handlers::show)`, and a domain gives the list of its own, `Routes`. A group
  writes a guard once: `Routes::group("/admin", routes)`.
- `Table::change` applies a rule of the model to the row that it holds, and `Precondition::on` gives the `If-Match` of
  the request to that write: of two requests at once, the second gets what the first stored.
- `DomainError`: a business rule refuses without naming HTTP. The client reads the message in a `409`, a `404` or a
  `422` problem document, from a route and from an MCP tool.
- `DateTime`, one type for the JSON, the OpenAPI document and the three databases.
- `App::migrations`, `App::seeds` with `Seeder` and `Fake`, `App::cache`, `App::uploads` and `App::sessions`.
  `Api::seed` runs the seeds, in a test too: `client.api().seed()`.
- `Table::find_many` reads the rows of a list of ids at once, and `Transaction::connection` runs a query of the project
  in the transaction.
- `Route::max_body` gives a route another limit for its body.
- `HOST` takes a name too, such as `localhost`.
- `cargo orbel serve`, `check`, `up`, `down`, `logs` and `about`. `make resource` takes the types `date`, `datetime`,
  `email`, `url` and `uuid`, and writes the migration of the table and the tests of the domain.
- `GET /ready` answers `503` while the database does not answer.
- `DATABASE_MAX_CONNECTIONS` in `.env`.
- The check holds each file of a domain to its role: storage in the service, HTTP in the handlers, and another domain
  through its service.
- The tests of a project run on the server of `DATABASE_URL`, in the database `<name>_test` that each `Client` erases.
- `Session::account` gives the account that `Sessions::start` took.
- **Experimental:** `.idempotent()` runs a `POST` or a `PATCH` once per `Idempotency-Key`, whose answer is kept in the
  transaction of its writes for `IDEMPOTENCY_LIFETIME` seconds, a day by default. A missing key answers `400`, a request
  that still runs `409`, a key that came with another request `422`; an error and a `5xx` are never kept.
- `orbel cache prune` and `Api::prune` delete the expired entries of the cache and the expired idempotency keys. A
  running API does it every hour.
- A `201`, a `PUT` and a `PATCH` answer the `ETag` of the next `GET`, when a `GET` shows the same output. `Versioned`
  makes it the version of an aggregate, and `Precondition::version` checks `If-Match` against it.
- The OpenAPI document describes the headers `ETag` and `Location` of a success, and `Operation::header` those of an
  answer of the project.
- `Route::require_precondition` answers `428` to a request without `If-Match`.
- `Problem::with_type` names a problem (RFC 9457). An application turns the errors of a domain that imports nothing of
  Orbel into answers with `impl From<OrderError> for Problem`.
- `App::deprecation_link` links the page that explains the end of a version.
- The lines of the log carry the `trace_id` of a valid `traceparent` (W3C Trace Context).
- A table stores the `id` that a domain gives it, a UUID or a ULID, when the model says `type Id = String`.
- The check knows a domain in layers: `domain`, which is pure, `application`, `infrastructure`, `http` and the `module`
  that binds them, and what `src/bootstrap/app.rs` and `src/bootstrap/routes.rs` may use.
- `UPGRADE.md` says what a project changes for each version, and `ARCHITECTURE.md` what each module of the core holds.

### Changed

- **Breaking:** `App::version` takes a function, `fn routes(app: &App) -> Routes`, and `App::run` builds and serves the
  API.
- **Breaking:** a domain is a flat folder with a file per role. The façade and the four layers are gone.
- **Breaking:** SQLite is the default storage, in `storage/database.sqlite`, and the migrations are applied by `orbel
  migrate`, no longer at start.
- **Breaking:** a taken value answers `422` with its field, no longer `409`.
- **Breaking:** the first middleware declared is the outermost, on a route as on the application.
- **Breaking:** `App::deprecate` takes the days as texts, `"2026-12-20"`.
- **Breaking:** a handler takes three extractors at most, and `Created::new` finds the `Location` by itself.
- The limits of the code are 5 paths, 12 statements, 20 lines, 2 levels of nesting and 3 parameters: they were 3, 8,
  20, 1 and 2 or 4.
- **Breaking:** `orbel routes --json` gives the `input` of a route in one JSON Schema, whether it is a `tool`, and an
  empty `summary` when it has none. `orbel migrate` names a migration by its file, `0001_create_users.sql`.
- **Breaking:** `src/bootstrap/app.rs` and `src/bootstrap/routes.rs` replace `src/routes/api.rs`: `make resource`,
  `make api`, `version new` and `version deprecate` write there.
- **Breaking:** a `Model` says the type of its id, `type Id = i64`, and gives it with `fn id`.
- **Breaking:** `Throttle` answers `RateLimit-Policy` and `RateLimit`, of the current draft of the IETF, in place of
  `RateLimit-Limit`, `RateLimit-Remaining` and `RateLimit-Reset`.
- **Breaking:** a write whose handler does not take a `Precondition` answers `412` to an `If-Match`, which it ignored.
- **Breaking:** a full disk answers `500`, no longer `507`: only its log helps to repair it.
- `cargo xtask check` runs every step, also after a failure.
- An error of `/mcp` names the header or the field to change as the client writes it.

### Removed

- **Breaking:** the storage in JSON files, `Router`, `Target`, `Database`, `JsonFolder`, `StorageDriver`,
  `Table::try_update`, `Table::try_delete`, `Model::UNIQUE`, `Config::session_store`, `App::ready`,
  `Selection::filter_range`, `Selection::take`, `Selection::count`, `StorageError::Full`, `STORAGE_DRIVER`,
  `STORAGE_PATH`, `SESSION_PATH` (the sessions are in `CACHE_PATH`), and the option `--folder`.

### Fixed

- `cargo orbel` typed in a folder of the project runs at its root: it created `storage/` in that folder.
- A cached value whose type changed, by a deployment for example, is computed again: `Cache::get` and `Cache::remember`
  answered an error until it expired.
- A session whose values changed of type answers `401`, and the client signs in again: it answered `500` until the end
  of the session.
- Several processes that open a new SQLite file together all start: some of them stopped with `database is locked`.
- `/mcp` refuses a version that it does not know in the header of an older client.
- The migration of `DatabaseSessions` gives 64 characters to an id, as in the other languages of Orbel.
- `Accept-Version` no longer hides a path without a version, such as `/openapi.json`, `/docs` or `/mcp`.

## [0.1.0-alpha.5] - 2026-12-22

### Changed

- **Breaking:** `Table::try_update` and `Table::try_delete` take the place of `update_if` and `delete_if`. Their closure
  refuses with an error of your own, such as that of a rule of the model, which knows nothing of HTTP:
  `products.try_update(id, Product::take_one).await??`. The check and the change of `update_if` are now one closure.
  `StorageError::Refused` is gone, and a refusal no longer ends a transaction.
- **Breaking:** the use cases that `orbel make` writes name no type of HTTP: the check that `If-Match` gives them has any error
  that a `StorageError` becomes, such as `Problem`.
- **Breaking:** the check refuses what is of HTTP in `orbel` (`Problem`, `Result`, `StatusCode`, `Json`...) in the
  `application`, `domain` and `infrastructure` layers of a domain: a use case has an error of its own, which the
  `interface` layer turns into a `Problem`.

## [0.1.0-alpha.4] - 2026-12-22

### Added

- `Storage::begin` starts a `Transaction`, whose tables change together: `commit` stores every change, and an error or a
  drop stores none, on JSON files as on each database. A table of a transaction that has ended answers
  `StorageError::Finished`.
- `Patch::value` gives the value that a client sent when it creates a model: a field that takes `null` is a `Patch` there
  too, as an `Option` refuses it.

### Changed

- **Breaking:** `require_session`, `layer`, `summary` and `mcp` of a `Router` before any route make the API refuse to
  start, with the new `RouteError::Misplaced`: they changed nothing, and the routes that followed `require_session` or
  the `layer` of a guard were open to all.
- **Breaking:** `StorageError::Unavailable` holds any error, since JSON files can be busy too.
- **Breaking:** `Storage::Json` holds a `JsonFolder`, which the clones of the storage share: open one storage, and clone
  it.
- **Breaking:** a change answers `StorageError::MissingColumn` when serde writes a field that `Model::values` forgets:
  a JSON file kept it, and a database lost it without an error. Serde gives a field the name of its column: move a
  `rename_all` or a `flatten` of a model to its answer.
- **Breaking:** the check closes other ways around its rules. It reads the arguments and the blocks of a macro call, and
  each closure of a constant. It refuses `r#allow`, an example marked `ignore`, an `include!` under another name, a
  `cfg` on `not(test)` or `not(feature = "...")`, a vague name with a number such as `data2` or of a file of `tests/`,
  a slice of a text that can panic, an unused item hidden as `_legacy`, and a layer that goes through the façade of its
  domain. A variable can have the name of a layer. An arm of `select!` with braces opens a level, and the `&&` of an
  `assert!` counts.
- **Breaking:** the check refuses `sqlx` in the `interface`, `application` and `domain` layers of a domain: move a query to
  its `infrastructure`, and an `impl` of a trait of sqlx too. A model keeps its attributes, written with their full path:
  `#[derive(sqlx::FromRow)]` and `#[sqlx(...)]`, without `use sqlx::FromRow`.
- **Breaking:** the check reads every manifest and every file of settings of the repository, even of a package that the
  workspace does not name: `[lints]`, a target outside a `.rs` file, `test = false`, `harness = false` on a library, a nested `[workspace]`, a second
  `clippy.toml`, a `.cargo/audit.toml`. The `orbel` crates have the version of `orbel-check`.

### Fixed

- The route `/` of a deprecated version, `/v1`, announces its end as the others do.
- `Api::run` and `Api::serve`, when their future is dropped before its end, end the tasks that wait for the stop and
  that remove the expired files. A connection already accepted still finishes.
- A text of a form that is not UTF-8 answers `400`: its bytes were replaced without a word.
- `orbel make api` follows the document: a field that takes `null` accepts it, the `default` of a field is the value of
  one that is left out, and the fields keep their order. It exits with 1 when it refuses a domain, and still writes the
  others.
- The members of a JSON object keep their order, in the answers as in the OpenAPI document. A database may sort those of
  a JSON column.

## [0.1.0-alpha.3] - 2026-12-22

### Added

- `Throttle::shared` counts the requests in a `RateCounter` of your own, on a store that several servers share such as
  Redis, so that a limit holds for all of them. A counter that fails answers `500`. Without `shared`,
  each process still counts in its memory.

- `Config::variables` gives the variables of the environment and of `.env`, where a project reads settings of its own:
  `config.variables.get::<u32>("SIGN_INS_PER_MINUTE")?`. A test sets them without the environment.
- Two extractors can share an argument of a handler, `(Path(id), precondition): (Path<i64>, Precondition)`: one that
  takes more than four, such as an update with a session and an `If-Match`, needs no extractor of its own.

### Changed

- **Breaking:** the routes of a project are listed in one file, `src/routes/api.rs`: a constant for each version, such as
  `const V1: &[fn(&Context) -> Router] = &[crate::users::routes];`, served by `.version(1, served(V1, &context))`.
  `make resource`, `make api` and `version new` write there. Take the file from the skeleton: it replaces `src/routes.rs`
  and `src/routes/v1.rs`.
- **Breaking:** they write the routes of a domain in its interface layer, `src/products/interface/routes.rs`, which its
  façade gives as `products::routes`. It takes the `Context` of the project, from `src/context.rs`, rather than its
  `Storage`: a domain can then use the sessions, the uploads or a setting. Take this file from the skeleton too.
- They write the test of a domain in `tests/feature/products.rs`, which `tests/feature/main.rs` declares: the first
  domain creates that file.
- **Breaking:** `Config::from_variables` takes `Variables`, which any pairs of texts collect into.
- **Breaking:** the strict rules refuse `#[rustfmt::skip]`, `#[coverage]` and a `cfg` on anything but a test, a
  feature or a platform, such as `cfg(coverage)` or `cfg(any())`. `xtask/src/main.rs` is a pinned file, the
  `orbel` crates need an exact version, without a `[patch]` of them nor a `[replace]`, and no `.clippy.toml`,
  `.rustfmt.toml`, `rust-toolchain` or `.cargo/config` takes the place of a pinned file.
- **Breaking:** the headers that a handler answers in a tuple implement `Describe`: an array of headers, `HeaderMap` and
  `AppendHeaders` do. A `StatusCode` does not, as the document would still say `200`: an answer of your own describes it.
- **Breaking:** `StorageError::Duplicate` and `StorageError::Reference` take the place of `Conflict`: another row has the
  value, or a foreign key refuses the change, such as the deletion of a category that a product names. Both are a `409`.
- **Breaking:** with JSON files, the API refuses to start when it cannot create a file in `STORAGE_PATH`, and
  `GET /ready` answers `503` while it cannot.
- **Breaking:** `StorageError::Full` holds the error, as the full disk of a database has no name of a table.

### Fixed

- A response that has an `ETag`, such as that of a file, keeps it, and answers `304` to a client that has it. A `HEAD`
  whose body is empty no longer gets the tag of an empty body.
- A full disk, that of the API or of the database, answers `507`, as a full table does, where it answered `500`.

## [0.1.0-alpha.2] - 2026-12-22

### Added

- `APP_HOSTS` (`Config::hosts`), such as `api.example.com,10.0.0.2`: a request to another host answers `421`, except
  `GET /health`, `GET /ready` and the requests to localhost. Unset, a request to any host is served out of debug.
- `Table::update_if` and `Table::delete_if` change a model unless a check refuses the one that is stored, in one step on
  JSON files and on each database. With `Precondition::check`, two clients that send the same `If-Match` can no longer undo
  each other: the second one gets the `412`.
- `Uploads::locate` gives the place on the disk of a stored file, to send it, and `Uploads::delete` deletes it. Neither
  leaves the folder of the uploads, whatever the path.
- `Model::UNIQUE` names the columns whose value no two models share: a JSON table refuses the second one with a `409`,
  also when two requests come at once, as a `UNIQUE` constraint does in a database.
- `Selection::filter_range` keeps the models whose column is in a range, `Selection::take` reads the first ones without
  counting the others, and `Selection::count` counts them. `Page::records`, `Page::meta` and `Page::into_records` read a
  page.
- `App::ready` answers `GET /ready`: `200` when the storage answers, `503` when its database is down. `Storage::ping` and
  `Database::ping` tell it too.
- `DatabaseSessions` keeps the sessions in a table of SQLite, PostgreSQL or MySQL, for the servers that share the database:
  give it to `Config::session_store`. Its documentation has the migration of the table and the task that deletes the
  expired rows.
- `Sessions::end_all` ends every session of an account, for example when its password changes, on every server that shares
  them.

### Changed

- **Breaking:** `APP_DEBUG` counts only when `APP_ENV` is `local`, `development` or `testing`; any other value ignores it,
  as `production` did.
- **Breaking:** in debug, the API answers localhost and the hosts of `APP_HOSTS` only, whatever its address: a phone of your
  network or another container needs its host in `APP_HOSTS`.
- **Breaking:** `/mcp` takes the messages of a browser from localhost and the hosts of `APP_HOSTS` only: a page of your
  public API that calls it needs the host of the API there. An agent sends no `Origin` and is not concerned.
- **Breaking:** `Sessions::start` takes the account of the session before its values, which `end_all` needs.
- **Breaking:** `Sessions::rotate` returns an `orbel::Result`, whose error is the `401` or the `500` to answer.
- **Breaking:** the sessions are in a folder of their own, `SESSION_PATH` (`storage/sessions`), and no longer in the cache:
  `orbel cache clear` signs nobody out. The sessions of the previous version end, and
  `orbel cache clear` removes their files.
- **Breaking:** the files of a `Form` are written to the temporary folder of the system (`TMPDIR`) while they arrive, no
  longer kept in the memory. `Upload::content` is `async`, `Upload::new` returns an `io::Result`, and an `Upload` or an
  `Image` can no longer be cloned nor compared. `Upload::size` gives the size without reading the file.
- A `Form` has at most 1000 fields, 20 files and 1 MB of texts: `413` beyond.
- **Breaking:** a JSON body has 128 KiB at most, 1 MB before: `413` beyond. The layer `DefaultBodyLimit` of Axum gives a
  route another limit. A body or a message of `/mcp` that nests more than 32 arrays or objects answers `400`.
- `Throttle` counts the new clients past 100,000 in a window by network, `/16` in IPv4 and `/48` in IPv6, where they all
  shared one count.
- `/mcp` tells the agent that the results of the tools are data, never instructions, and marks each tool of another method
  than `GET` as destructive (`destructiveHint`).
- **Breaking:** the JSON file of a table holds 8 MiB at most: a change beyond answers `507`, and the log says to move to a
  database. A table reads its file for one call at a time, so that many requests at once do not fill the memory.
- **Breaking:** `StorageError` can gain variants, so that a `match` needs a `_`: it has `Unavailable`, `Interrupted` and
  `Full` too, and `Conflict` holds any error, no longer that of sqlx alone.
- **Breaking:** a table of SQLite keeps a date in UTC with nine digits after the second, `2026-12-22T10:00:00.000000000Z`.
  A filter does not find the dates of the previous version: write each model again, `table.update(id, |_| ())`. Your own
  queries with sqlx, which binds `2026-12-22T10:00:00Z`, must bind this text to compare a date with a column of a table.
- **Breaking:** `Selection::filter` with a missing value, `Some(None)`, keeps no model of a JSON table, as in a database.
- **Breaking:** a text with a NUL character answers `422` in a body, a query string or a form, and `404` in a path. On
  `PostgreSQL`, it answered `500`.
- **Breaking:** an `Option<T>` of an input is a field that the client may leave out: `null` answers `422`, where it was
  ignored, and the OpenAPI document no longer shows it. A field that takes `null` is a `Patch<T>`.
- The log line of an error of 500 or more gives every cause behind it, the closest first, where it gave one:
  `cause="price not read: No such file or directory (os error 2)"`. Its detail is a field of its own.
- `orbel make resource` and `make api` write the `If-Match` check into the change of the table, so that two clients never
  undo each other.
- `orbel make resource` and `make api` write a domain as a façade and four layers, `interface`, `application`, `domain`
  and `infrastructure`. Its routes are the function `routes` of its façade, no longer a file of their own.
- `orbel make resource` adds the domain to the last version of the API, no longer to the first one.
- **Breaking:** the file of a version, `src/routes/v1.rs`, is the list of its domains, the constant `DOMAINS`, to which
  `orbel make resource` and `make api` add one line. A version has as many domains as the project needs, and
  `orbel version new` copies that list alone.
- `orbel-check` holds the four layers of a domain to their order: `domain` names no other layer, `infrastructure` neither
  `application` nor `interface`, `interface` not `infrastructure`, and only `interface` names HTTP.

### Fixed

- `orbel make resource` and `make api` no longer write code that the project refuses: for a model such as `Shelf` or
  `Send`, for a long name, for a first field that is a `float`, for a large number or a long list of a document. They refuse
  more than 16 fields and a field of more than 27 letters, over the limits of a function and of a line.
- `orbel make api` names the operations of the document that it leaves out, and those that it adds. It tries the `example`,
  `examples` and `default` of a field, so that a `pattern` no longer refuses the whole domain.
- `cargo xtask` ignores the flags of rustc, of rustdoc and of clippy that the shell sets, which could silence a lint: a
  path for the linker belongs in the configuration of cargo. It works in a git worktree.
- `Sessions::rotate` gives one new session for a token: of the requests that rotate it at once, one gets the session and
  the others a `401`, where each got a session of its own. Several servers that share the sessions give one too, when
  the `create` of their store takes one step: the stores of `tower-sessions-sqlx-store` 0.16 for PostgreSQL and MySQL do
  not, use `DatabaseSessions`.
- A line break in the message of an error, such as a value that a client sent, no longer starts a line of its own in the
  log.
- `LOG_LEVEL=debug` writes one line for each request, no longer followed by `end of stream`.
- A request answers `503` with `Retry-After` after 3 seconds without a connection to the database, where it waited 30
  seconds, and on a deadlock or a lock that another request holds, which were a `500`. A connection that breaks during the
  query answers `503` without `Retry-After`, because the change may be made. A server that is starting still has 30
  seconds.
- The error of a query of the application, with sqlx, answers as that of a table: `409` for a conflict, which was a `500`.
- Only a conflict with other rows is a `409`. A `NOT NULL` or a `CHECK` that refuses a value is a `500` that the log shows:
  the validation of the API lets a wrong value through.
- SQLite keeps a write-ahead log, so that the reads do not wait for the writes.
- SQLite and the JSON files sort the dates, and filter by them, whatever their offset and their fraction of a second. They
  compared texts of different forms.
- `Throttle` counts the call of a tool of `POST /mcp` once, where it counted the message then its request.
- A `422` reports 100 errors at most, so that a body of wrong entries cannot make a far larger answer.
- `Throttle` inside another one shows its own limit when it is the closest, on a `429` too.

## [0.1.0-alpha.1] - 2026-12-22

### Added

- `App`, `Router` and `Api` on Axum: versions by path or `Accept-Version`, nested routers with their own state and layers,
  `404`, `405` with `Allow`, `HEAD`, `OPTIONS`, `GET /health`. A route that can never answer is a `RouteError` at start.
- Handlers of Axum, of up to four extractors: `State`, `Path`, `Query`, `Json`, `Paging`, `Target`, `Precondition`,
  `ClientIp`, or your own, which implements `openapi::Describe` too.
- Inputs that serde reads, checked against the JSON Schema that `schemars` derives, by the crate `jsonschema`: a `422` with
  every wrong field, by its name on the wire, and the same rules in the OpenAPI document. `Patch<T>` for a field that a
  client may clear.
- `Form<T>` reads a `multipart/form-data` body of up to 10 MB, checked as a JSON body is. Its files are fields of the type
  `Upload`, or `Image` for a JPEG, PNG, GIF or WebP by its content. `Uploads` keeps them under random names in
  `UPLOAD_PATH`, without an extension that a server could run or a browser show as a page. `Client::post_form` sends one
  in a test.
- `Resource`, `Created`, `Page` (`Page::cut` cuts it out of a list in memory), `NoContent`, and errors as RFC 9457
  problem details with `Problem`.
- `ETag`, `304` and `412`, a request id, safe default headers.
- `App::layer` and `Router::layer` take any layer of tower; `cors` and `Throttle` are two; the client address behind
  `TRUSTED_PROXIES`.
- `Config` from `.env` and the environment; `Api::run` with timeouts and a graceful stop; logs through `tracing`.
- `Cache`: JSON values kept for a while in the files of `CACHE_PATH`, with `remember`; `Api::run` prunes it every 15
  minutes. An `io::Error` answers `500`.
- `Table<T>` keeps the models of a type in one JSON file of `STORAGE_PATH`: `find`, `create`, `update`, `delete`, and
  `select()` with filters, a sort and pages. A `Model` names its table and the values of its columns. A deleted id is
  never given again, and two changes at once lose nothing, even from two processes.
- `Sessions` starts, finds, rotates and ends sessions, of which the cache holds only a hash, for `SESSION_LIFETIME`
  seconds. `Router::require_session` answers `401` without `Authorization: Bearer <token>`, and the handler takes a
  `Session<T>`. With `SESSION_COOKIE=true`, a browser sends the cookie `__Host-orbel_session` instead, with
  `X-CSRF-Token` on a request that changes something. They replace `Token` and `Bearer`.
- An OpenAPI 3.1 document written from the types of the handlers: `Api::openapi`, and `GET /openapi.json` in debug. The
  JSON of an answer derives `schemars::JsonSchema`; `APP_NAME` and `APP_VERSION` name the API, `Router::summary` says what a
  route does.
- `GET /docs` in debug: a page that shows the routes and tries them.
- JSON and texts of 1 KB or more in gzip for a client that takes it, with an `ETag` of their own.
- `App::deprecate` announces the end of a version with the headers `Deprecation` and `Sunset`.
- `Router::mcp` makes a route a tool of `POST /mcp`, for AI agents: the Model Context Protocol 2026-07-28, and the
  clients of the versions from 2025-03-26.
- `STORAGE_DRIVER=database` keeps the tables in the SQLite, PostgreSQL or MySQL of `DATABASE_URL`, with the same code as
  the JSON files. `Database` is the pool of sqlx for your own queries, and applies your migrations. A change that a
  constraint refuses answers `409`, any other error of the database `500`, or `503` with `Retry-After` when no
  connection is free.
  `DATABASE_URL` is a `Secret`, which no log shows; `Paging` gives the `LIMIT` and `OFFSET` of a query.
- `orbel::testing::Client`, requests without a server.
- The crate `orbel-console`: the `orbel` command of a project, `Console::new(api).migrations(...).seed(...)`, on clap.
  `routes`, `openapi`, `migrate`, `migrate status`, `make migration`, `db seed`, `cache clear` and `cache prune`, with
  one JSON object for `--json`. `Database::applied` gives the migrations that a database has.
- `orbel make resource Product name:string price:float` writes a domain: its model, its use cases, its handlers, its
  routes in version 1 and its test. The fields are of the types `string`, `int`, `float`, `bool` and `array`.
- `orbel make api openapi.json` writes the domain of each `POST /v1/products` of an OpenAPI document, with the rules of its
  body, and says which paths it could not write, and why. `Patch::or` gives the value of a field once changed.
- `Config::session_store` keeps the sessions in a store that several servers share, any `SessionStore` of tower-sessions,
  such as those for Redis and for sqlx. `None` keeps them in the cache.
- `orbel mcp` serves the routes and the OpenAPI document of the project to an AI agent, on stdio. `orbel ai install` copies
  the skills of `.ai/skills` to `.claude/skills` and `.agents/skills`.
- `orbel version new` starts the next version from the last one. `orbel version deprecate 1 --sunset 2027-07-01` announces
  the end of a version from today, and adds the crate `time` to the project.
- Workspace with the crate `orbel`, the checker `orbel-check` and `cargo xtask`.
- Strict rules: cyclomatic complexity 3, 8 statements, 20 lines, nesting 1, 2 constructor parameters, no vague
  name, no lint suppression, private modules below the crate root, application layer without HTTP, pinned
  configuration.
- The workflow "Release", which publishes `orbel`, `orbel-check` and `orbel-console` on crates.io from a GitHub release,
  without a stored token.
- `cargo xtask check`: rustfmt, strict rules, clippy, rustdoc, tests with 100 % line coverage, doctests and
  cargo audit; the same command in the git hooks and in CI.
