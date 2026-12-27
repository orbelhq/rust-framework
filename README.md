<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/art/orbel-logotype-reverse.svg">
    <img src=".github/art/orbel-logotype.svg" alt="Orbel" width="260">
  </picture>
</p>

<p align="center"><strong>Production APIs, domain by domain.</strong></p>

<p align="center">
  <a href="https://github.com/orbelhq/rust-framework/actions/workflows/ci.yml"><img src="https://github.com/orbelhq/rust-framework/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://crates.io/crates/orbel"><img src="https://img.shields.io/crates/v/orbel" alt="Latest version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License"></a>
</p>

## About Orbel

> **Note:** This repository holds the core of Orbel for Rust. To build an API, start from the skeleton,
> [orbelhq/rust](https://github.com/orbelhq/rust).

Orbel is an open source framework for JSON APIs that are built to run in production. Each business domain is one folder
with a file per role, and `cargo xtask check` holds each file to its role.

You write one line per endpoint and a typed handler; Orbel validates the input, shapes the response, formats every
error and documents the route. An application answers JSON only; the one HTML page, `/docs`, is a
development tool, served in debug only. Orbel follows the same design in PHP, Go, Node.js and Rust, and keeps the
idioms of each language.

In Rust, it stands on [Axum](https://github.com/tokio-rs/axum) and [tower](https://github.com/tower-rs/tower): a handler
is one of Axum, a middleware is a layer of tower.

## Getting Started

You need Git and [rustup](https://rustup.rs), which installs the right version of Rust by itself:

```bash
git clone https://github.com/orbelhq/rust my-api
cd my-api
cp .env.example .env
cargo run
```

Your API answers on http://localhost:8000. To add the crate to a project of yours: `cargo add orbel`.

## A Quick Example

A route is one line of its domain, in `src/users/routes.rs`:

```rust
pub(crate) fn routes(app: &App) -> Routes {
    Routes::new([
        get("/users", handlers::list).summary("List the users"),
        post("/users", handlers::create).summary("Create a user"),
        get("/users/{id}", handlers::show).summary("Show a user"),
    ])
    .with_state(UserService::new(app.storage()))
}
```

An input derives `Deserialize` of [serde](https://serde.rs) and `JsonSchema` of
[schemars](https://graham.cool/schemars). The type of a field says what the client must send, and `#[schemars(...)]`
adds the rules, which the OpenAPI document shows too:

```rust
#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct CreateParams {
    #[schemars(email, length(max = 254))]
    pub(crate) email: String,
    #[schemars(length(min = 1, max = 80))]
    pub(crate) name: String,
}
```

A handler is one of Axum: an async function of up to five extractors. `State` gives it the service of its domain, and
what reads the body comes last.

```rust
pub(crate) async fn create(
    State(service): State<UserService>,
    Json(params): Json<CreateParams>,
) -> Result<Created<UserResponse>> {
    Ok(Created::new(service.create(params).await?.into()))
}
```

`POST /v1/users` answers `201` with `{"data": {...}}` and a `Location` header, an invalid body answers `422` with every
wrong field, and an unknown id `404`, all as RFC 9457 problem details. A `GET` answers an `ETag`: sent back in
`If-Match` on a `PATCH` or a `DELETE` whose handler gives its `Precondition` to the service, it answers `412` when
someone changed the resource in between, so that no client overwrites a change it has not seen.

Nothing lists the domains: Orbel finds them in `src/`, and serves the `routes` that each one exports under `/v1`.
`src/lib.rs` declares their modules, then calls the macro that writes the function `api`:

```rust
mod bootstrap;
mod users;

orbel::project!();
```

`configure`, in `src/bootstrap/app.rs`, holds what the project adds to Orbel, such as the `Throttle`, the migrations and
the seeds. `app.versions(2)` opens `/v2` there: a domain that changes exports `routes_v2`, and any other answers in it as
in version 1.

`api(config).run()` serves it, and `Console::new(api).run()` is the `orbel` command of the project.

## Features

| Feature | What you get |
| --- | --- |
| Routing | A route is a value: `get("/users/{id}", handlers::show)`. Groups with a prefix, their guards and their middlewares, versions by path or `Accept-Version`, `405` with `Allow`, `HEAD`, `OPTIONS`; a wrong route stops the start |
| Input | JSON bodies up to 128 KiB and query strings, read into your types by serde and checked against their JSON Schema, every wrong field at once, `Patch<T>` for a field that can be cleared |
| Uploads | `Form<T>` reads a form of up to 10 MB, whose files are fields of the type `Upload` or `Image`, written to the disk as they arrive; `Uploads` keeps them in `storage/uploads` under random names, finds them and deletes them |
| Answers | `Resource`, `Created`, `Page`, `NoContent`, `Accepted` for work that ends later, `ETag` and `304`, safe headers by default; `.cache(Duration::from_hours(1))` after a `GET` lets a client use its answer without asking again |
| Middlewares | Any layer of tower on the application, a group or a route, your own with `axum::middleware::from_fn`, `cors`, and `Throttle` with the client behind `TRUSTED_PROXIES`; several servers count together with `Throttle::shared` and a `RateCounter` on their store, such as Redis, whose failure answers `503` |
| OpenAPI | The 3.1 document of your routes, written from the types of their handlers: `GET /openapi.json` in debug |
| MCP | `.mcp()` after a route: an AI agent calls it on `POST /mcp`, with the same rules as HTTP. Feature `mcp` |
| Retries | `.idempotent()` runs a `POST` or a `PATCH` once per `Idempotency-Key`: a client that lost the answer sends the request again and gets it. `cargo orbel make migration idempotency` writes its table. Experimental |
| Tables | `Table<T>` keeps a model in SQLite to start, in PostgreSQL or MySQL with `DATABASE_URL` and the feature of its name, with the same code: `find`, `create`, `change`, `delete`, and `select()` with filters, a sort and pages; reads in a replica for a project that sets `DATABASE_READ_URL` |
| Business rules | `StoreError` refuses without a status: refused is a `409`, not found a `404`, a taken value a `422` with its field. `Table::change` applies the rule to the row it holds, so of two requests at once, the second gets what the first stored, and keeps the error of a domain of your own: `Changed::Refused(OrderError::AlreadyPaid)` |
| Transactions | `storage.begin()` gives a `Transaction`, whose tables change together: `commit` stores everything, an error or a drop nothing |
| Documentation | In debug, `GET /docs` shows the routes and tries them, from `GET /openapi.json`. Feature `docs` |
| Compression | JSON and texts of 1 KB or more in gzip, with an `ETag` of their own |
| Versions | `.deprecate(1, "2026-12-20", Some("2027-07-01"))` announces the end of one: headers `Deprecation` and `Sunset` |
| Cache | JSON values in `storage/cache`, shared by every process of the API: `get`, `set`, `remember` |
| Sessions | `Sessions` starts, rotates and ends them, one or all those of an account, stored as hashes; `.require_session()` after a route, whose handler takes `Session<T>`; a cookie with a CSRF token for browsers (`SESSION_COOKIE=true`); several servers share them with `App::session_store`: `DatabaseSessions` in SQLite, PostgreSQL or MySQL, or any store of [tower-sessions](https://docs.rs/tower-sessions), such as Redis |
| Database | Migrations in SQL files, embedded in the binary and applied by `orbel migrate`, one run at a time; your own queries with sqlx; seeds with plausible values; `orbel db reset` to start again while you develop |
| Log | `tracing::info!(id, "user created")` in your code: every line of a request carries its id, method and path; an error of 500 or more is logged with its causes, each request at `ACCESS_LOG_LEVEL`, `debug` by default |
| Server | HTTP/1.1 on Tokio and Hyper, timeouts that `.env` can change (`READ_HEADER_TIMEOUT`, `READ_TIMEOUT`, `WRITE_TIMEOUT`, `SHUTDOWN_TIMEOUT`, in seconds), as many connections as the system allows open files (`ulimit -n`, to raise to 65536 on a server), a graceful stop on `SIGTERM`, `GET /health`, and `GET /ready`, which answers `503` while the database, or what `App::checks` asks, does not, or while the table of the idempotent routes is missing, and says `read_only` while the database refuses the writes |
| Commands | The crate `orbel-console` gives a project its `orbel` command: `serve`, `check`, `up`, `down`, `logs`, `about`, `routes`, `openapi`, `migrate`, `migrate status`, `db seed`, `cache clear`, `cache prune`, `make migration`, `make seed`, `make resource`, `make api`, `version new`, `version deprecate`, `ai install` and `mcp`, each with `--json` |
| Tests | `orbel::testing::Client`: requests without a server, to an API whose tables, cache and uploads last as long as the test |

The features of the crate keep a build to what the project uses: `sqlite`, by default, `postgres`, `mysql`, `mcp` and
`docs`.

Every release is listed in [CHANGELOG.md](CHANGELOG.md).

## Documentation

The guide on [orbelhq.com](https://orbelhq.com) covers PHP and Go today. For Rust, until it is there:

- the [README of the skeleton](https://github.com/orbelhq/rust#readme) is the guide: the forms of a domain,
  the versions of a resource, the retries, the databases, the features and the log;
- its [skills](https://github.com/orbelhq/rust/tree/1.x/.ai/skills) explain each task, step by step, for you and your
  coding agent;
- `cargo doc --open -p orbel` shows the documentation of every public item.

## Requirements

Rust 1.98 or later.

## Versions and Support

Orbel follows [Semantic Versioning](https://semver.org): no version 1.x breaks the API of an earlier one. The default
branch `1.x` holds the current version and `main` the next major one. The support policy is in
[RELEASES.md](RELEASES.md), and the upgrade notes are in [UPGRADE.md](UPGRADE.md).

## Contributing

Thank you for considering contributing to Orbel! The [contribution guide](CONTRIBUTING.md) explains how to set up the
project from your fork and send a change, and [ARCHITECTURE.md](ARCHITECTURE.md) shows where each feature lives.

Questions, bugs and ideas go to the [issues of php-framework](https://github.com/orbelhq/php-framework/issues),
whatever the language.

## Code of Conduct

To keep the Orbel community welcoming to all, please read and respect the
[Code of Conduct](https://github.com/orbelhq/.github/blob/main/CODE_OF_CONDUCT.md).

## Security Vulnerabilities

Please do not open a public issue for a security problem: follow the
[security policy](SECURITY.md).

## License

Orbel is open source software licensed under the [MIT license](LICENSE).
