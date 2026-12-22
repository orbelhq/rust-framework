# Changelog

All notable changes to this project are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `APP_HOSTS` (`Config::hosts`), such as `api.example.com,10.0.0.2`: a request to another host answers `421`, except
  `GET /health` and the requests to localhost. Unset, a request to any host is served out of debug.
- `Table::update_if` and `Table::delete_if` change a model unless a check refuses the one that is stored, in one step on
  JSON files and on each database. With `Precondition::check`, two clients that send the same `If-Match` can no longer undo
  each other: the second one gets the `412`.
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
- **Breaking:** a text with a NUL character answers `422` in a body, a query string or a form, and `404` in a path. On
  `PostgreSQL`, it answered `500`.
- **Breaking:** an `Option<T>` of an input is a field that the client may leave out: `null` answers `422`, where it was
  ignored, and the OpenAPI document no longer shows it. A field that takes `null` is a `Patch<T>`.
- The log line of an error of 500 or more gives every cause behind it, the closest first, where it gave one:
  `cause="price not read: No such file or directory (os error 2)"`. Its detail is a field of its own.
- `orbel make resource` and `make api` write a domain as a façade and four layers, `interface`, `application`, `domain`
  and `infrastructure`, and its routes as a function of the file of the version, `src/routes/v1.rs`, no longer as a file
  of their own.
- `orbel-check` holds the four layers of a domain to their order: `domain` names no other layer, `infrastructure` neither
  `application` nor `interface`, `interface` not `infrastructure`, and only `interface` names HTTP.

### Fixed

- A line break in the message of an error, such as a value that a client sent, no longer starts a line of its own in the
  log.
- `LOG_LEVEL=debug` writes one line for each request, no longer followed by `end of stream`.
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
