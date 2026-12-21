# Changelog

All notable changes to this project are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `App`, `Router` and `Api`: versions by path or `Accept-Version`, nested routers with their own state and middlewares,
  `404`, `405` with `Allow`, `HEAD`, `OPTIONS`, `GET /health`. A route that can never answer is a `RouteError` at start.
- Handlers as async functions of a state and up to three extractors: `Path`, `Query`, `Body`, `Paging`, `Target`,
  `Precondition`, or your own `FromRequest`.
- `#[derive(Input)]` and `#[derive(Choice)]`: typed fields with the rules `email`, `url`, `min`, `max`, `Patch<T>` for a
  field that a client may clear, and a `422` with every wrong field.
- `Resource`, `Created`, `Page` (`Page::cut` cuts it out of a list in memory), `NoContent`, and errors as RFC 9457
  problem details with `Problem`.
- `ETag`, `304` and `412`, a request id, safe default headers.
- `Middleware`, `Cors` and `Throttle`; the client address behind `TRUSTED_PROXIES`.
- `Config` from `.env` and the environment; `Api::run` with timeouts and a graceful stop; logs through `tracing`.
- `Storage` and `Table<T>`: the models of the application in JSON files under `STORAGE_PATH`, enough to prototype without
  a database, with `find`, `find_many`, `create`, `update`, `delete`, and `select()` with filters, a sort and pages. A
  missing model answers `404`. A `Choice` gives its name, to sort by, and `Patch` is written by serde.
- `Cache`: JSON values kept for a while in the files of `CACHE_PATH`, with `remember`; `Api::run` prunes it every 15
  minutes. An `io::Error` answers `500`.
- `Sessions` starts, finds, rotates and ends sessions, of which the cache holds only a hash, for `SESSION_LIFETIME`
  seconds. `Router::require_session` answers `401` without `Authorization: Bearer <token>`, and the handler takes a
  `Session<T>`. With `SESSION_COOKIE=true`, a browser sends the cookie `__Host-orbel_session` instead, with
  `X-CSRF-Token` on a request that changes something. They replace `Token` and `Bearer`.
- `Reply::with_header` adds a header to any answer, such as `Set-Cookie`.
- An OpenAPI 3.1 document written from the types of the handlers: `Api::openapi`, and `GET /openapi.json` in debug. The
  JSON of an answer derives `schemars::JsonSchema`; `APP_NAME` and `APP_VERSION` name the API, `Router::summary` says what a
  route does.
- `Router::mcp` makes a route a tool of `POST /mcp`, for AI agents: the Model Context Protocol 2026-07-28, and the
  clients of the versions from 2025-03-26.
- Feature `sqlx`: an error of the database answers `500`, or `503` with `Retry-After` when no connection is free.
  `DATABASE_URL` is a `Secret`, which no log shows; `Paging` gives the `LIMIT` and `OFFSET` of a query.
- `orbel::testing::Client`, requests without a server.
- Workspace with the crate `orbel`, the checker `orbel-check` and `cargo xtask`.
- Strict rules: cyclomatic complexity 3, 8 statements, 20 lines, nesting 1, 2 constructor parameters, no vague
  name, no lint suppression, private modules below the crate root, application layer without HTTP, pinned
  configuration.
- `cargo xtask check`: rustfmt, strict rules, clippy, rustdoc, tests with 100 % line coverage, doctests and
  cargo audit; the same command in the git hooks and in CI.
