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

Orbel is an open source framework for JSON APIs. Each business domain is a module of its own, with a façade and
four layers, and `cargo xtask check` refuses the code that crosses them.

You write one line per endpoint and a typed handler; Orbel validates the input, shapes the response, formats every
error and documents the route. An application answers JSON only; the one HTML page, `/docs`, is a
development tool, served in debug only. Orbel follows the same design in PHP, Go, Node.js and Rust, and keeps the
idioms of each language.

In Rust, it stands on [Axum](https://github.com/tokio-rs/axum) and [tower](https://github.com/tower-rs/tower): a handler
is one of Axum, a middleware is a layer of tower.

> **Warning:** Version 0.x is an alpha: its API may still change. It is not ready for production.

## Getting Started

You need Git and [rustup](https://rustup.rs), which installs the right version of Rust by itself:

```bash
git clone https://github.com/orbelhq/rust my-api
cd my-api
cp .env.example .env
cargo run
```

Your API answers on http://localhost:8000. To add the crate to a project of yours, name the pre-release, since Cargo
never picks one by itself: `cargo add orbel@0.1.0-alpha.5`.

## A Quick Example

An input derives `Deserialize` of [serde](https://serde.rs) and `JsonSchema` of
[schemars](https://graham.cool/schemars). The type of a field says what the client must send, and `#[schemars(...)]`
adds the rules, which the OpenAPI document shows too:

```rust
#[derive(Debug, Deserialize, JsonSchema)]
pub struct CreateUser {
    #[schemars(email, length(max = 254))]
    pub email: String,
    #[schemars(length(min = 1, max = 80))]
    pub name: String,
}
```

A handler is one of Axum: an async function of up to four extractors. `State` gives it the state of its router, and what
reads the body comes last. Two extractors can share an argument, when four are not enough:
`(Path(id), precondition): (Path<i64>, Precondition)`.

```rust
async fn create(
    State(users): State<Users>,
    target: Target,
    Json(input): Json<CreateUser>,
) -> Result<Created<UserResponse>> {
    let user = users.create(input).map_err(refusal)?;

    Ok(Created::new(target.member(user.id), user.into()))
}
```

A route is one line, and each version has its own:

```rust
let users = Router::new().get("/users", list).post("/users", create).get("/users/{id}", show).with_state(users);
let api = App::new(Config::load(Path::new(".env"))?)
    .layer(Throttle::new(60, Duration::from_secs(60)))
    .version(1, users)
    .build()?;

api.run().await?;
```

`POST /v1/users` answers `201` with `{"data": {...}}` and a `Location` header, an invalid body answers `422` with every
wrong field, and an unknown path `404`, all as RFC 9457 problem details. A `GET` answers an `ETag`: a handler that gives
its `Precondition` to `Table::try_update` answers `412` when the client changes a version that it has not seen.

## Features

| Feature | What you get |
| --- | --- |
| Routing | Versions by path or `Accept-Version`, nested routers, `405` with `Allow`, `HEAD`, `OPTIONS`; a wrong route stops the start |
| Input | JSON bodies up to 128 KiB and query strings, read into your types by serde and checked against their JSON Schema, every wrong field at once, `Patch<T>` for a field that can be cleared |
| Uploads | `Form<T>` reads a form of up to 10 MB, whose files are fields of the type `Upload` or `Image`, written to the disk as they arrive; `Uploads` keeps them in `storage/uploads` under random names, finds them and deletes them |
| Answers | `Resource`, `Created`, `Page`, `NoContent`, `ETag` and `304`, safe headers by default |
| Middlewares | Any layer of tower, your own with `axum::middleware::from_fn`, `cors`, and `Throttle` with the client behind `TRUSTED_PROXIES`; several servers count together with `Throttle::shared` and a `RateCounter` on their store, such as Redis |
| OpenAPI | The 3.1 document of your routes, written from the types of their handlers: `GET /openapi.json` in debug |
| MCP | `.mcp()` after a route: an AI agent calls it on `POST /mcp`, with the same rules as HTTP |
| Tables | `Table<T>` keeps a model in `storage/data`, a JSON file for each table: `find`, `create`, `update`, `delete`, and `select()` with filters, ranges, a sort, pages, `take` and `count`; `Model::UNIQUE` for the values that no two models share |
| Transactions | `storage.begin()` gives a `Transaction`, whose tables change together: `commit` stores everything, an error or a drop nothing |
| Documentation | In debug, `GET /docs` shows the routes and tries them, from `GET /openapi.json` |
| Compression | JSON and texts of 1 KB or more in gzip, with an `ETag` of their own |
| Versions | `App::deprecate` announces the end of one: headers `Deprecation` and `Sunset` |
| Cache | JSON values in `storage/cache`, shared by every process of the API: `get`, `set`, `remember` |
| Sessions | `Sessions` starts, rotates and ends them, one or all those of an account, stored as hashes; `.require_session()` after a route, whose handler takes `Session<T>`; a cookie with a CSRF token for browsers (`SESSION_COOKIE=true`); several servers share them with `Config::session_store`: `DatabaseSessions` in SQLite, PostgreSQL or MySQL, or any store of [tower-sessions](https://docs.rs/tower-sessions), such as Redis |
| Database | `STORAGE_DRIVER=database` moves the tables to the SQLite, PostgreSQL or MySQL of `DATABASE_URL`, with the same code; migrations and your own queries with sqlx |
| Log | `tracing::info!(id, "user created")` in your code: every line of a request carries its id, method and path; an error of 500 or more is logged with its causes, each request at `LOG_LEVEL=debug` |
| Server | HTTP/1.1 on Tokio and Hyper, timeouts, a graceful stop on `SIGTERM`, `GET /health`, and `GET /ready` with `App::ready` |
| Commands | The crate `orbel-console` gives a project its `orbel` command: `routes`, `openapi`, `migrate`, `migrate status`, `make migration`, `make resource`, `make api`, `version new`, `version deprecate`, `ai install`, `mcp`, `db seed`, `cache clear`, `cache prune`, each with `--json` |
| Tests | `orbel::testing::Client`: requests without a server |

Every release is listed in [CHANGELOG.md](CHANGELOG.md).

## Documentation

The guide on [orbelhq.com](https://orbelhq.com) covers PHP and Go today; the one for Rust is not written yet. Until
then:

- the [README of the skeleton](https://github.com/orbelhq/rust#readme) shows how to add a domain, use a database and find a
  bug with the log;
- its [skills](https://github.com/orbelhq/rust/tree/0.x/.ai/skills) explain each task, step by step, for you and your
  coding agent;
- `cargo doc --open -p orbel` shows the documentation of every public item.

## Requirements

Rust 1.97 or later.

## Versions and Support

Orbel follows [Semantic Versioning](https://semver.org); before 1.0, a minor version may break the API. The default
branch is `0.x`. [UPGRADE.md](UPGRADE.md) says what to change for each version, and [RELEASES.md](RELEASES.md) how one is
released.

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
