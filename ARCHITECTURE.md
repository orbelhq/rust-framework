# Architecture

This page says how the core is organised: what a request goes through, what each module holds and where to extend it.
The rules that a change follows are in [AGENTS.md](AGENTS.md).

The workspace has three published crates, and `xtask`, which only calls the second one:

| Crate | Holds | Used by |
| --- | --- | --- |
| `orbel` | The framework: the routes, the inputs, the answers, the storage, the sessions | The API of a project |
| `orbel-check` | The strict rules and the tasks of `cargo xtask` | This repository and each project |
| `orbel-console` | The `orbel` command of a project | The binary `orbel` of a project |

`orbel-console` uses only what `orbel` makes public, and the list of vague names of `orbel-check`.

## The life of a request

`App::build` checks the routes, writes the OpenAPI document and puts the layers around the router, once, at start. A
request then goes from the top to the bottom, and its answer back up:

```text
Api::run (server.rs)               the connection: timeouts, graceful stop; each request has the address of its client
└─ finished (outgoing.rs)          X-Request-Id, the span and the line of the log; on the answer: nosniff,
   │                               Content-Security-Policy, Referrer-Policy, Cache-Control, Vary, gzip (gzip.rs)
   ├─ GET /health, GET /ready      answered here, whatever the host (app.rs)
   ├─ identified (client.rs)       ClientIp, read behind TRUSTED_PROXIES
   ├─ versioned (version.rs)       Accept-Version: 1 makes /users the path /v1/users, unless /users is a route
   └─ App::around (app.rs)
      ├─ CatchPanicLayer           a panic is a 500
      ├─ limited (extract.rs)      sets the most bytes of a body
      ├─ own_hosts_only            the Host against APP_HOSTS: 421 (middleware/hosts.rs)
      ├─ App::layer                the middlewares of the project, such as cors and Throttle, the last one first
      └─ the router of Axum        404, 405 with Allow, 204 to OPTIONS (router.rs)
         ├─ Router::layer, require_session (401, 403), the headers of a version that ends (deprecation.rs)
         ├─ answer (conditional.rs)   on a GET: the ETag, and 304 to a matching If-None-Match
         ├─ the extractors         in the order of the arguments: 400, 401, 404, 408, 413, 415 or 422, each a Problem
         └─ the handler            its answer, or a Problem; a Precondition gives the 412 of an If-Match
```

`POST /mcp` is a route like the others. The call of a tool becomes a request that goes through `App::around` again, with
the headers of the agent, so that the middlewares and the guards of a route protect its tool too.

An error is a `Problem`, written as `application/problem+json`. A status of 500 or more is logged with its causes, which
the client reads only in debug.

## Modules of `orbel`

| File of `orbel/src/` | Holds |
| --- | --- |
| `app.rs`, `api.rs` | `App`, which declares the versions and the middlewares; `Api`, the whole as one service of tower |
| `server.rs` | `Api::run` and `Api::serve`: `axum-server` with the timeouts that `axum::serve` cannot set, and a graceful stop |
| `router.rs`, `router/route.rs`, `router/paths.rs`, `version.rs` | `Router<S>`: the routes of Axum with what describes them, the check of their paths, `Accept-Version` |
| `handler.rs`, `extract.rs` | What describes a handler of Axum of up to four extractors; `Path`, `Query`, `Json`, `Form`, `Paging`, `Target`, whose rejections are a `Problem` |
| `input.rs` | The contract of an input: its JSON Schema, compiled at start, the text of a query string as JSON, the messages of the `422`; the form that serde reads with its files; `Patch<T>` |
| `reply.rs`, `page.rs`, `problem.rs` | `Resource`, `Created`, `Page`, `NoContent`, and the errors as `Problem` |
| `conditional.rs`, `outgoing.rs` | `ETag`, `304`, `Precondition`; the layers of tower-http around every request: id, log, headers |
| `gzip.rs`, `deprecation.rs`, `docs.rs` | The compression of tower-http and the tag of a compressed body; the headers of a version that ends; the page of `/docs`, which comes from the Go core |
| `middleware.rs` | `cors` on tower-http, `Throttle` and its `RateCounter`, in memory unless servers share one, the `Host` names that the API answers |
| `config.rs`, `client.rs` | `Config` from `.env` and the environment, whose `Variables` hold the settings of the project; `ClientIp`, behind the trusted proxies |
| `openapi.rs` | `Operation`, which the `Describe` of each argument and answer fills in, and the document of the routes |
| `mcp.rs` | `POST /mcp`: the versions of the protocol, the tools read from the OpenAPI document, the request of a call |
| `storage.rs` | `Storage`: JSON files or a `Database`, by `STORAGE_DRIVER`; `Table<T>`, `Model` and `Selection`, the same on both. `Records` is what each kind of storage does: `json.rs` in memory, `sql.rs` with the statements of sea-query; `Engine` is what differs between the databases; `columns.rs` refuses a field that has no column. `Transaction` puts what its tables work on in a `Slot`, where a call that succeeds puts it back: `folder.rs` keeps the changes of JSON files until the commit, `connection.rs` shares the transaction of a database |
| `file.rs` | The files that the cache, the tables and the uploads write, each replaced whole |
| `upload.rs` | `Upload` and `Image`, the files of a form; `Uploads`, the folder that keeps them |
| `cache.rs` | `Cache`: one file for each key, written apart then renamed |
| `session.rs`, `token.rs` | `Sessions` in files of their own, or in a `SessionStore` of tower-sessions that several servers share, such as `DatabaseSessions`, `Session<T>` as an argument of a handler, the guard of `Router::require_session`; the application keeps its own users and passwords |
| `database.rs` | `Database`: the pool of sqlx that `DATABASE_URL` names, its migrations, and the answer to its errors |
| `testing.rs` | `Client`: requests without a server |

## Modules of `orbel-check`

| File of `orbel-check/src/` | Holds |
| --- | --- |
| `task.rs`, `command.rs` | The tasks of `cargo xtask` and their steps, each a command, whose environment cannot quiet a lint |
| `strict.rs`, `files.rs`, `violation.rs` | The strict rules on every file that git knows, and what they print |
| `source.rs`, `source/`, `condition.rs` | The walk through the syntax tree of a Rust file: `rules.rs` says what is refused, `attributes.rs` which attributes, `condition.rs` which `cfg` |
| `meter.rs`, `expansion.rs`, `syntax.rs` | The complexity, the statements, the lines and the nesting of a function; the code that a macro call holds; what a signature or a path is |
| `names.rs`, `layer.rs` | The vague names; the four layers of a domain, and what each may name |
| `pins.rs`, `manifest.rs`, `versions.rs` | The files that must equal their copy in `orbel-check/config/`; what a `Cargo.toml` loosens; the versions of the `orbel` crates |

## Modules of `orbel-console`

| File of `orbel-console/src/` | Holds |
| --- | --- |
| `command.rs`, `console.rs`, `output.rs` | The lines that clap reads, what runs them, and each result as a text or as JSON |
| `inspect.rs`, `mcp.rs` | The routes and the OpenAPI document, printed, or served to an agent with the official SDK `rmcp` |
| `resource.rs`, `names.rs`, `field.rs` | `make resource`: `templates/` filled to write a domain, its names and its fields |
| `api.rs`, `document.rs`, `operations.rs` | `make api`: the domains of an OpenAPI document, and its operations compared with theirs |
| `schema.rs`, `samples.rs`, `default.rs`, `literal.rs` | The code of a field of the document, its examples, its default, and a value written as Rust code |
| `version.rs`, `migration.rs`, `ai.rs` | The start and the end of a version, the next migration, the skills of the project |
| `project.rs`, `edit.rs`, `calls.rs` | The files of the project, read, written and laid out; the lines that declare a domain; a call such as `.version(1, ...)` found in its code |

A template follows the skeleton: its code must pass `cargo xtask check` there.

## Where to extend

| To add | Change | Test in |
| --- | --- | --- |
| A rule of an input | Nothing here: an attribute of `schemars`, or a type of the project with `#[serde(try_from = "...")]` | The project |
| A message of the `422` | `input/refusal.rs` | `orbel/tests/input.rs` |
| An extractor or an answer | A type with the trait of Axum, and `Describe` (`openapi/native.rs`), which writes it in the OpenAPI document. Those of the core are in `extract.rs`, `extract/`, `reply.rs` and `page.rs` | `orbel/tests/handlers.rs`, `orbel/tests/openapi.rs` |
| A middleware | A layer of tower, given to `App::layer` or `Router::layer`. One of the core is in `middleware/` | `orbel/tests/middleware.rs` |
| A setting | `config.rs`; a setting of a project alone is read with `Config::variables` | `orbel/tests/config.rs` |
| A database | An `Engine` (`storage/engine.rs`) and the scheme of its address (`database.rs`) | `orbel/tests/databases.rs`, on a real server |
| A store of the sessions or of the counts, shared by several servers | Nothing here: a `SessionStore` given to `Config::session_store`, a `RateCounter` given to `Throttle::shared` | The project |
| A command | A variant in `command.rs`, run by `console.rs`, whose result is an `Output` | `orbel-console/tests/commands.rs` |
| What `make resource` writes | `orbel-console/templates/`, after the skeleton | `orbel-console/tests/code/`, which checks the code written as a project does |
| A strict rule | `source/rules.rs`, or `pins.rs` for a file of settings, and its line in AGENTS.md | `orbel-check/src/source/tests.rs`, with code to refuse and code to accept |
| A module | An issue titled `RFC: ...` first, then the table of the parity, and a line in this page | |
