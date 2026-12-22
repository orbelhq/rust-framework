# AGENTS.md — Orbel Rust core

The single source of rules for every agent and every human. `CLAUDE.md`, `.github/copilot-instructions.md` and
`.cursor/rules/project.mdc` only point here: never copy a rule into them.

This is the core of the Orbel framework for Rust: the library crate `orbel` and the
checker `orbel-check`.
Application code never lives here: it lives in a project started from the skeleton `orbelhq/rust`, whose
`cargo xtask check` runs the same `orbel-check`.

Work starts from the branch of the version, `0.x`, and pull requests target it. Add a module only when a task asks for
it: no placeholder, no empty layer.

## Verify

| Task | Command |
| --- | --- |
| Everything, before declaring a task done | `cargo xtask check` |
| Format, strict rules and clippy (the pre-commit hook) | `cargo xtask fast` |
| The strict rules alone | `cargo xtask strict` |
| Install the git hooks (pre-commit: `fast`; pre-push: `check`) | `cargo xtask hooks` |
| Format | `cargo fmt --all` |

`cargo xtask check` runs, in order and stopping at the first failure: `cargo fmt --check`, the strict rules,
`cargo clippy --all-targets --all-features -- -D warnings`, `cargo doc` with warnings denied, the tests through
`cargo llvm-cov` with 100 % line coverage, the doctests, and `cargo audit --deny warnings`. CI runs the same command.
`cargo-llvm-cov` 0.9.4 and `cargo-audit` 0.23.0 must be installed (`cargo install --locked ...`). A task is finished
only when `cargo xtask check` passes. The 100 % includes the lines of PostgreSQL and MySQL: without the two servers that
`TEST_DATABASES` names, as in `.github/workflows/ci.yml`, the coverage step fails on these lines alone. A step you could
not run is reported as not run, with its cause, never as passed.

## Limits (blocking)

| Rule | Limit | Checked by |
| --- | --- | --- |
| Cyclomatic complexity of a function | 3 | strict rules |
| Statements of a function, closures included | 8 | strict rules |
| Lines between the braces of a function | 20 | strict rules, clippy `too_many_lines` |
| Nesting of blocks, closures included | 1 | strict rules |
| Parameters of a constructor (an associated function without `self` that returns `Self`) | 2 | strict rules |
| Parameters of any function, `self` included | 4 | clippy `too_many_arguments` |
| Vague names (`data`, `item(s)`, `temp`, `tmp`, `helper(s)`, `manager(s)`, `util(s)`, `foo`, `bar`, `baz`), as a whole name or a word of one, `data2` too | 0 | strict rules, clippy `disallowed_names` |
| Lines of a file / characters of a line | 300 / 120 | strict rules, rustfmt |
| `#[allow]`, `#[expect]`, `#[warn]`, `#[ignore]`, `#[path]`, `#[rustfmt::skip]`, `#[coverage]`, also inside `cfg_attr` or written `r#allow`; an example marked `ignore` | 0 | strict rules |
| A `cfg` on anything but `test`, `feature`, `unix`, `windows` and `target_os`; `not(test)`, `not(feature = "...")`, an empty `any()` or `all()` | 0 | strict rules |
| `macro_rules!`, `include!`, also imported under another name (the rules cannot read inside them) | 0 | strict rules |
| `unsafe` | 0 | rustc `unsafe_code = "forbid"` |
| `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `unreachable!`, `dbg!`, `print!`, an index or a slice that can panic | 0 | clippy |

- Complexity: 1, plus 1 for each `if`, `else if`, `while`, `for`, `loop`, `let ... else`, `&&`, `||` and match
  guard, plus the arms of a `match` minus one. `?` does not count. A closure counts in its function,
  the arguments and the blocks of a macro call too. Each closure of a constant is measured on its own.
- Nesting: `if`, `match`, loops, closures and bare, `async`, `const` and `unsafe` blocks each open a level. An
  `else if` continues its `if`; the braces of a closure or of a match arm do not open a second level.
- A function nested in another is measured on its own. Names that a trait imposes (`type Item`, `fn next`) are
  not checked.
- The limits hold for tests too. Tests return `Result` and use `?`; they never `unwrap`.
- The pinned files are part of the rules: `clippy.toml`, `rustfmt.toml`, `rust-toolchain.toml`, `.cargo/config.toml`,
  `xtask/src/main.rs` and the `[workspace.lints]` table must equal their copy in `orbel-check/config/`, and every
  package of the repository is in the workspace, sets `[lints] workspace = true` and nothing else, builds `.rs` files
  only, and skips no test: a template or a fixture of a manifest has another name, such as `Cargo.toml.jinja`. The
  `orbel` crates have the version of `orbel-check`, and no `[patch]` or `[replace]` takes their place. No other file of
  settings of these tools is in the repository, at any depth, nor a `.cargo/audit.toml`, which quiets an advisory.
- Who can change `Cargo.toml`, the xtask or a workflow can turn the check off: `CODEOWNERS` and the protection of the
  branch keep these changes for the owner. The check runs on one platform: it neither lints nor tests the code of
  another one.

## Never (blocking: `cargo xtask check`)

- Quiet a lint, skip a test or loosen a pinned file, whatever the justification: fix the cause.
- Keep an unused item, import or dependency (rustc `unused`, `unreachable_pub`), or hide it as `_legacy`.

## Never (review)

These cannot be checked by a tool; the reviewer refuses the pull request.

- Claim a file, symbol, API, CVE, metric or command you did not observe in the repository or a real tool output.
- Weaken, delete or mock away a test so that it passes, or remove a security or quality requirement to simplify.
- Change `orbel-check` to accept code it refused, unless the owner of the repository asked for that rule change.
- Keep dead code, an unreachable branch or commented-out code.
- Add a speculative abstraction, a factory, an empty layer, a trait with one implementation, or a feature that
  the task did not ask for.
- Write code whose only purpose is to quiet a rule (a branch moved into a combinator to hide it, a helper that
  only splits a function in two).

Known blind spots of the tools, left to review: what a macro call holds that is neither an expression nor a block, the
limits in doctests, branches inside combinators (`map_or`, `and_then`), a branch on the line of another one, which the
coverage counts as covered, a test that asserts nothing, a `let _outcome` that drops an error, an index of a map,
another name for a thing of an outer layer, the code of a git submodule, a condition that no platform meets, and what a
module of a domain beside its four layers uses.

## Parity

The cores of all languages share one design: the same responsibilities, modules and boundaries, the same names for
the same concepts, the same behaviour, a public API in the same spirit. [The table of the cores](https://github.com/orbelhq/.github/blob/main/parity/cores.md)
says where each one keeps each concept.

- A version differs only where an idiom, the official tools or the style guide of its language require it; the table
  names that reason (`idiom:`). Any other difference is a drift to fix (`gap:`), never a choice.
- A new module, or a new role for one, enters the table first. Blocking, in CI (`Parity`): a file that no concept
  holds, or a file of the table that is missing. In review: behaviour, names and public API, which no tool compares.
- Share the concept, write native Rust: never translate the code of another core.

## Architecture

- Each module is a folder or a file under `src/` whose façade is its own file: `http.rs` declares its private
  submodules (`mod router;`) and re-exports by name what others may use (`pub use router::Router;`). Only a crate
  root (`lib.rs`, `main.rs`) declares a `pub mod`; a public glob re-export (`pub use x::*`) is refused.
- A module uses another only through that façade. rustc enforces it: a private submodule cannot be named from
  outside its parent.
- A domain of an application has a façade and four layers: `interface` (HTTP: handlers, responses) calls `application`
  (use cases, inputs), which calls `infrastructure` (the access to its table); each may use `domain` (the model), which
  uses none and holds what several share. A layer cannot name one that it does not call, nor the façade; only
  `interface` names `http`, `hyper`, `axum`, `tower` or what is of HTTP in `orbel`, such as `Problem`; only
  `infrastructure` names `sqlx`, except inside an attribute such as `#[derive(sqlx::FromRow)]`. `orbel-check` refuses
  the rest. The façade joins them.
- Files use `name.rs` next to `name/`, never `mod.rs` (clippy `mod_module_files`).
- Dependencies are explicit: a function receives what it uses. No global mutable state.

### Modules of `orbel`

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

`orbel-console` is the `orbel` command of a project: `command.rs` declares the lines that clap reads, `console.rs` runs
them, and `output.rs` prints each result as a text or as JSON. `resource.rs` fills `templates/` to write a domain, whose
names come from `names.rs` and `field.rs`, and `edit.rs` declares it in the project; `version.rs` starts and ends the
versions. `api.rs` reads the domains of an OpenAPI document: `document.rs` finds them, `schema.rs` gives the code of a
field, `samples.rs` its examples, `default.rs` its default, `literal.rs` writes a value of the document as Rust code,
and `operations.rs` compares its operations with those of the domains. `mcp.rs` serves the commands that describe the
API to an agent, with the official SDK `rmcp`; `ai.rs` installs the skills of the project. It uses only what `orbel`
makes public. A template follows the skeleton: its code must pass `cargo xtask check` there.

A request goes through: request id and log span, `GET /health` and `GET /ready`, the client address, the version, the
layers of the app, the router of Axum, the layers of the route, its extractors in order, the handler, the `ETag`, the
default headers.

- HTTP belongs to Axum, tower and tower-http: use what they bring before you write a part of it, and never a trait of
  Orbel where they have one.

- A mistake in the declaration of a route is a `RouteError` of `App::build`, at start, never an error of a request.
- What an extractor reads or an answer holds, its `describe` says in the OpenAPI document: change both together.
- An input derives `Deserialize` and `JsonSchema`, never a trait of Orbel. Its rules are attributes of `schemars`, so
  that the check and the OpenAPI document cannot differ; a rule that JSON Schema cannot write is a type that checks
  itself, with `#[serde(try_from = "...")]`. One rule holds for every text and is in no schema: no NUL character, which
  `PostgreSQL` cannot keep.
- A line that only an integration test runs in part, and a unit test in part, counts as missed: cover the whole function
  in one of them.

## Code

- Rust idioms first: errors are values (`Result`, `?`), types make invalid states impossible, borrowing before
  cloning. Split a function by what it decides (a table, a predicate, a step with a name), never into one-call
  wrappers.
- Names say the role: `pending`, `session_token`, `routes_by_shape`, never a vague word.
- Comments: a doc comment on every public item (rustc `missing_docs`), in one or two sentences that say what the
  code cannot. No comment that repeats the code.
- Critical paths (routing, parsing, binding, middleware, serialization) keep the best complexity: no allocation per
  request that a precomputation removes, no quadratic loop. State the complexity in the doc comment when it
  matters.
- Security by default: limits on every size read from a client, no client value in a path, a query or a header
  without validation, errors that reach the client never leak internals.
- Every line is covered by behaviour tests. A system failure is reached through what the code already takes (a
  folder, a listener), never through a hook added for tests.

## Contract

- The wire contract is shared by every core and owned by none: statuses, headers (`X-CSRF-Token`), RFC 9457
  problem details, the `{"data": ..., "meta": ...}` shapes and the security defaults follow the RFCs. A Rust field
  never takes the vague name `data`: it takes its role and `#[serde(rename = "data")]`.
- The code is native Rust: the style of the API, the spelling of names, validation, error handling. The reference of a
  behaviour is the standard, never another core.
- Code, comments and messages in English. Commits follow Conventional Commits; a pull request holds exactly one
  commit (the `Single commit` check) and is merged by squash after the review of a code owner.

## Before you hand back

1. Reread your diff: over-engineering, dead code, useless comments, vague names, a layer crossed.
2. Check the parity: a change of a module, a concept or a behaviour matches the other cores and their table, or a
   named idiom explains the difference.
3. Run `cargo xtask check` and read its whole output.
4. Fix each failure at its cause, without disabling a rule or changing a test to pass.
5. Report facts: what you verified, what failed, and what you could not run, with the reason.
