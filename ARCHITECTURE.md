# Architecture

This page says how the core is organised: what a request goes through, what each module holds and where to extend it.
The rules that a change follows are in [AGENTS.md](AGENTS.md).

The workspace has four published crates, and `xtask`, which only calls `orbel-check`:

| Crate | Holds | Used by |
| --- | --- | --- |
| `orbel` | The framework: the routes, the inputs, the answers, the storage, the sessions | The API of a project |
| `orbel-macros` | `project!`, the macro that finds the domains of a project | `orbel`, which gives it to a project |
| `orbel-check` | The strict rules and the tasks of `cargo xtask` | This repository and each project |
| `orbel-console` | The `orbel` command of a project | The binary `orbel` of a project |

`orbel-console` uses only what `orbel` makes public, and the list of vague names of `orbel-check`.

## The life of a request

`App::build` checks the routes, writes the OpenAPI document and puts the layers around the router, once, at start. A
request then goes from the top to the bottom, and its answer back up:

```text
Api::run (server.rs)               the connection: timeouts, graceful stop; each request has the address of its client
└─ finished (outgoing.rs)          X-Request-Id, the span and the line of the log; on the answer: nosniff,
   │                               Content-Security-Policy, Referrer-Policy, Cache-Control, Vary, gzip (gzip.rs); a
   │                               problem is logged and finished; 503 when WRITE_TIMEOUT ends before the handler
   ├─ GET /health, GET /ready      answered here, whatever the host; 503 while the database, or a check, does not (health.rs)
   ├─ GET /docs, GET /openapi.json answered here, in debug only (docs.rs); /docs with the feature `docs`
   ├─ identified (client.rs)       ClientIp, read behind TRUSTED_PROXIES
   ├─ versioned (version.rs)       Accept-Version: 1 makes /users the path /v1/users, unless /users is a route
   ├─ explained (problem.rs)       a 401 without WWW-Authenticate, or a 405 without Allow, is a 500
   └─ App::around (app.rs)
      ├─ CatchPanicLayer           a panic is a 500
      ├─ limited (extract.rs)      sets the most bytes of a body
      ├─ own_hosts_only            the Host against APP_HOSTS: 421 (middleware/hosts.rs)
      ├─ App::layer                the middlewares of the project, such as cors and Throttle, the first one outermost
      ├─ POST /mcp                 a tool call goes on as the request of its route (mcp.rs), with the feature `mcp`
      └─ the router of Axum        404, 405 with Allow, 204 to OPTIONS, HEAD from the GET (router.rs)
         ├─ the layers of the route   those of its groups, then its own; require_session (401, 403); the headers of a
         │                            version that ends (deprecation.rs)
         ├─ answer (conditional.rs)   on a GET: the ETag, and 304 to a matching If-None-Match; on a write: 412 when
         │                            the handler takes no Precondition, 428 when the route requires If-Match, a
         │                            logged 500 when the handler takes one and never compares the If-Match
         ├─ once (idempotency.rs)     on a route that is idempotent: 400 without a key, or the answer that it got
         ├─ the extractors         in the order of the arguments: 400, 401, 404, 408, 413, 415 or 422, each a Problem
         └─ the handler            its answer, or a Problem; a refusal of `StoreError` is a 409, a 404 or a 422, and a
                                   Precondition checks the If-Match on the row that the service holds: 412
```

The middlewares of `App::layer` run once for a message of `POST /mcp`; those of a group and of a route also run for each
call of a tool, with the headers of the agent: guard a part of the API with its group.

The features `sqlite`, `postgres` and `mysql` each bring the variants of `Pool`, `Connection` and what is behind them. One
derive of `sqlx::FromRow` reads the rows of all three: the bound of `Model` asks for those of the enabled ones
(`storage/row.rs`), where the trait of a missing feature is empty. `build.rs` refuses a build without any.

An error is a `Problem`, written as `application/problem+json`. One layer outside the middlewares finishes it (`reported`
in `problem.rs`): it logs a status of 500 or more with its causes, which the client reads only in debug, and adds the
`instance`. The endpoint of MCP, which keeps only the body of an answer, does the same for each tool. A middleware that
answers something else in place of an error logs it itself.

## A request sent twice

A route with `.idempotent()` keeps its answers in the table `idempotency_keys` (`idempotency/keys.rs`), inside its layers
and its session: a client is signed in before it gets an answer kept for it. The row is named by a hash of the account of
the session (or else of the `Actor`, or of `Authorization`), the method, the path and the key.

1. The claim stores the row, committed at once, for a lease of 60 seconds, or that of the route: the same request answers
   `409`, with what is left of the lease in `Retry-After`.
2. The handler runs in a transaction that holds the row. The answer is written there, beside what the handler writes: a
   crash leaves both or none.
3. An error or a `5xx` rolls all of it back and gives the key up. After a crash, the end of the lease does.

The transaction is in a `task_local` of Tokio (`storage/current.rs`): a table that was opened when the application started
writes in the transaction of the request that uses it. A task that the handler spawns does not see it, and writes
outside. A handler that outlasts its lease still holds its row: another request waits for it on the lock, then reads its
answer.

An answer sent again says `Idempotent-Replayed: true`. `App::run` reads the table before it serves, and fails without it, and
`GET /ready` answers `503` (`health.rs`): `cargo orbel make migration idempotency` writes it.

## The time that a request may take

| Setting | Seconds | What ends |
| --- | --- | --- |
| `READ_HEADER_TIMEOUT` | 10 | A connection whose client sends no whole headers, or no next request: Hyper has one timer for both |
| `READ_TIMEOUT` | 60 | The wait for a body: `408` |
| `WRITE_TIMEOUT` | 60 | A handler, dropped with its transaction: `503`; then the connection of a client that takes nothing of its answer |
| `SHUTDOWN_TIMEOUT` | 10 | The requests in flight once the API stops |

## The writes of SQLite

A file of SQLite takes one write at a time, and its lock keeps no order: each write that waits asks again now and then,
so one could wait for seconds behind those that came later, then answer `503`. The writes of a `Storage` wait in the
order in which they came (`storage/turns.rs`), a change alone as a `Transaction` does. Each takes its turn, then its
connection: the reads find one while writes wait. After 5 seconds, a write answers `503` with `Retry-After`. The turn
passes on with the end of the transaction, whatever ends it.

Another process, and a change made on `storage.pool()`, are not in this order: they meet at the lock of the file, that
SQLite waits for. PostgreSQL and MySQL lock rows, and have no turns.

## Modules of `orbel`

| File of `orbel/src/` | Holds |
| --- | --- |
| `app.rs`, `api.rs` | `App`, which declares the versions, the middlewares, the migrations and the seeds; `Api`, the whole as one service of tower |
| `domains.rs` | `App::versions`, which opens the versions, and `App::domains`, which serves each `Domain` in them |
| `server.rs`, `health.rs` | `Api::run` and `Api::serve`: `axum-server` with the timeouts that `axum::serve` cannot set, a graceful stop, and the log on the standard output; `/health` and `/ready` |
| `router.rs`, `router/`, `version.rs` | `Routes<S>`, a list of `Route<S>` that `get`, `post`... write, and its groups; the check of their paths, whose types are those of the handler; `Accept-Version` |
| `handler.rs`, `extract.rs` | `RouteHandler`, a handler of Axum of up to five extractors that Orbel describes, with what the compiler says of any other function; `Path`, `Query`, `Json`, `Form`, `Paging`, whose rejections are a `Problem` |
| `input.rs` | The contract of an input: its JSON Schema, compiled at start, the text of a query string as JSON, the messages of the `422`; the form that serde reads with its files; `Patch<T>` |
| `reply.rs`, `reply/`, `page.rs`, `problem.rs` | `Resource`, `Created`, `Accepted`, `Page`, `NoContent`, and the errors as `Problem` |
| `domain.rs` | `StoreError`, the refusals of a table or of a flat domain, which know nothing of HTTP: refused, not found, taken; `Changed<E>`, which keeps the error of a rule apart |
| `conditional.rs`, `conditional/tag.rs`, `outgoing.rs` | `ETag`, `304`, `Precondition`, the tags; the layers of tower-http around every request: id, log, headers |
| `idempotency.rs`, `idempotency/` | The routes that run once for each `Idempotency-Key`: `received.rs` reads the request, `keys.rs` claims its row for a `lease.rs`, `kept.rs` is the answer kept; `Actor` |
| `gzip.rs`, `deprecation.rs`, `docs.rs` | The compression of tower-http and the tag of a compressed body; the headers of a version that ends; the page of `/docs`, which comes from the Go core |
| `middleware.rs` | `cors` on tower-http, `Throttle` and its `RateCounter`, in memory unless servers share one, the `Host` names that the API answers |
| `config.rs`, `config/`, `client.rs` | `Config` from `.env` and the environment, whose `Variables` hold the settings of the project, and its `Timeouts`; `ClientIp`, behind the trusted proxies |
| `openapi.rs` | `Operation`, which the `Describe` of each argument and answer fills in, and the document of the routes; `described.rs` reads the input of a route from it |
| `mcp.rs` | `POST /mcp`: the versions of the protocol, the tools read from the OpenAPI document, the request of a call |
| `database.rs`, `date_time.rs` | `DatabaseUrl`, and the `Pool` of sqlx of SQLite, PostgreSQL or MySQL with its migrations; `DateTime`, the same moment in the JSON and in each of them |
| `storage.rs` | `Storage`, the tables of the database, and `replica()`, the same ones read on the `DATABASE_READ_URL`; `Table<T>`, `Model`, `Selection` and `Transaction`. `records.rs` and `sql.rs` run the statements that sea-query writes in `statements.rs`; `Engine` is what differs between the databases; `error.rs` tells their refusals apart; `connection.rs` shares the connection of a transaction. `Check` is what a row held passes before it changes; `Seeder` and `Fake` fill the tables for `db seed` |
| `file.rs` | The files that the cache and the uploads write, each replaced whole |
| `upload.rs` | `Upload` and `Image`, the files of a form; `Uploads`, the folder that keeps them |
| `cache.rs` | `Cache`: one file for each key, written apart then renamed |
| `session.rs`, `token.rs` | `Sessions` in the cache, or in a `SessionStore` of tower-sessions that several servers share, such as `DatabaseSessions`, `Session<T>` as an argument of a handler, the guard of `require_session`; the application keeps its own users and passwords |
| `testing.rs` | `Client`: requests without a server, to an API whose SQLite database, cache and uploads last as long as the test |

## Modules of `orbel-macros`

| File of `orbel-macros/src/` | Holds |
| --- | --- |
| `project.rs` | The function `api` that `project!` writes, for the domains that `src/` holds |
| `domain.rs` | The entries that a domain exports, by version, and what it refuses |

## Modules of `orbel-check`

| File of `orbel-check/src/` | Holds |
| --- | --- |
| `task.rs`, `command.rs` | The tasks of `cargo xtask` and their steps, each a command, whose environment cannot quiet a lint |
| `strict.rs`, `files.rs`, `violation.rs` | The strict rules on every file that git knows, and what they print |
| `source.rs`, `source/`, `condition.rs` | The walk through the syntax tree of a Rust file: `rules.rs` says what is refused, `attributes.rs` which attributes, `condition.rs` which `cfg` |
| `meter.rs`, `signature.rs`, `expansion.rs`, `macros.rs`, `syntax.rs` | The complexity, the statements, the lines and the nesting of a function; its parameters, without the extractors of a handler, and whether it lists routes; the code that a macro call or a `macro_rules!` holds; what a path is |
| `names.rs`, `place.rs`, `role.rs` | The vague names; the place of a file in its project; the role of each file of a domain, flat or in layers, and of `src/bootstrap/`, and what it may name |
| `project.rs`, `outline.rs`, `outline/`, `scope.rs`, `crates.rs` | The code of `src/` as a whole: the items of each file and what they name; what a name is in the end, through the imports; the crates, and those that reach a database |
| `storage.rs`, `leads.rs`, `held.rs`, `held/`, `exposed.rs` | What is storage; what leads to the tables, and the ports on them; what a file does with a value that reaches them; what a service gives of its own |
| `pins.rs`, `manifest.rs`, `versions.rs` | The files that must equal their copy in `orbel-check/config/`; what a `Cargo.toml` loosens; the versions of the `orbel` crates |

## Modules of `orbel-console`

| File of `orbel-console/src/` | Holds |
| --- | --- |
| `command.rs`, `console.rs`, `output.rs` | The lines that clap reads, what runs them, and each result as a text or as JSON |
| `inspect.rs`, `mcp.rs` | `about`, the routes and the OpenAPI document, printed, or served to an agent with the official SDK `rmcp` |
| `process.rs`, `ai.rs` | The checks and the containers of the project; its skills |
| `migration.rs`, `dialect.rs` | `migrate`, `migrate status` and `make migration`; what the SQL of each database writes its own way |
| `resource.rs`, `names.rs`, `field.rs` | `make resource`: `templates/` filled to write a domain and its migration, its names and its fields |
| `api.rs`, `document.rs` | `make api`: a domain for each resource of an OpenAPI document |
| `schema.rs`, `samples.rs`, `literal.rs` | The code of a field of the document, its examples, and a value written as Rust code |
| `version.rs` | The start and the end of a version |
| `project.rs`, `edit.rs` | The files of the project, read, written and laid out; the lines that declare a domain or open a version |

A template follows the skeleton: its code must pass `cargo xtask check` there.

## Where to extend

| To add | Change | Test in |
| --- | --- | --- |
| A rule of an input | Nothing here: an attribute of `schemars`, or a type of the project with `#[serde(try_from = "...")]` | The project |
| A message of the `422` | `input/refusal.rs` | `orbel/tests/input.rs` |
| An extractor or an answer | A type with the trait of Axum, and `Describe` (`openapi/native.rs`), which writes it in the OpenAPI document. Those of the core are in `extract.rs`, `extract/`, `reply.rs` and `page.rs` | `orbel/tests/handlers.rs`, `orbel/tests/openapi.rs` |
| A middleware | A layer of tower, given to `App::layer`, to a group or to a route with `layer`. One of the core is in `middleware/` | `orbel/tests/middleware.rs` |
| A setting | `config.rs`; a setting of a project alone is read in `Config::variables` | `orbel/tests/config.rs` |
| A database | An `Engine` (`storage/engine.rs`), the scheme of its address (`database.rs`) and its `Dialect` (`orbel-console/src/dialect.rs`) | `orbel/tests/databases.rs`, on a real server |
| A store of the sessions or of the counts, shared by several servers | Nothing here: a `SessionStore` given to `App::session_store`, a `RateCounter` given to `Throttle::shared` | The project |
| A command | A variant in `command.rs`, run by `console.rs`, whose result is an `Output` | `orbel-console/tests/commands.rs` |
| What `make resource` writes | `orbel-console/templates/`, after the skeleton | `orbel-console/tests/code/`, which checks the code written as a project does |
| A strict rule | `source/rules.rs`, or `pins.rs` for a file of settings, and its line in AGENTS.md | `orbel-check/src/source/tests.rs`, with code to refuse and code to accept |
| A module | An issue titled `RFC: ...` first, then the table of the parity, and a line in this page | |
