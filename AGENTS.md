# AGENTS.md — Orbel Rust core

The single source of rules for every agent and every human. `CLAUDE.md`, `.github/copilot-instructions.md` and
`.cursor/rules/project.mdc` only point here: never copy a rule into them.

This is the core of the Orbel framework for Rust: the library crate `orbel`, its macro in `orbel-macros`, the
checker `orbel-check` and `orbel-console`, the command of a project.
Application code never lives here: it lives in a project started from the skeleton `orbelhq/rust`, whose
`cargo xtask check` runs the same `orbel-check`.

Work starts from the branch of the version, `1.x`, and pull requests target it. Add a module only when a task asks for
it: no placeholder, no empty layer.

## Verify

| Task | Command |
| --- | --- |
| Everything, before declaring a task done | `cargo xtask check` |
| Format, strict rules and clippy (the pre-commit hook) | `cargo xtask fast` |
| The strict rules alone | `cargo xtask strict` |
| Install the git hooks (pre-commit: `fast`; pre-push: `check`) | `cargo xtask hooks` |
| Format | `cargo fmt --all` |

`cargo xtask check` runs every step, also after a failure, and ends with `1` if one failed: `cargo fmt --check`, the
strict rules, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo doc` with warnings denied, the tests
through `cargo llvm-cov` with 100 % line coverage, the doctests, and `cargo audit --deny warnings`. CI runs the same
command. The tests need every feature: the ones of a crate alone run with `cargo test -p orbel --all-features`.
`cargo-llvm-cov` 0.9.4 and `cargo-audit` 0.23.0 must be installed (`cargo install --locked ...`). A task is finished
only when `cargo xtask check` passes. The 100 % includes the lines of PostgreSQL and MySQL: without the two servers that
`TEST_DATABASES` names, as in `.github/workflows/ci.yml`, the coverage step fails on these lines alone. A step you could
not run is reported as not run, with its cause, never as passed.

On a pull request, the job `Skeleton` of the CI runs `cargo xtask fast` and the tests of
[`orbelhq/rust`](https://github.com/orbelhq/rust) and of its examples with this core. A change that breaks them comes
with a branch of the same name there. So does each pull request after it, until the skeleton follows the new version of
the core: its default branch still speaks to the last one published.

On a pull request, the CI also refuses:

- a copy of 5 lines and 70 tokens in the code of the crates (`Duplication`, with jscpd): `npm ci --prefix tools/jscpd`,
  then the command of `.github/workflows/ci.yml`;
- tests that miss more than 15 % of the mutants of the lines changed (`Mutation`, with cargo-mutants 27.1.0):
  `git diff origin/1.x...HEAD > /tmp/changes.diff`, then `cargo mutants --in-diff /tmp/changes.diff`, with the two
  servers above.

## Limits (blocking)

| Rule | Limit | Checked by |
| --- | --- | --- |
| Cyclomatic complexity of a function | 5 | strict rules |
| Statements of a function, closures included | 12 | strict rules |
| Lines between the braces of a function, but for one that only lists routes | 20 | strict rules |
| Nesting of blocks, closures included | 2 | strict rules |
| Parameters of a function or a constructor, beside `self` and the extractors of a handler | 3 | strict rules |
| Uses of a file of a domain or of `src/bootstrap/` against its role: a table outside its service, by any name or by what leads to it, HTTP in its service, the handlers of another domain | 0 | strict rules |
| Vague names (`data`, `item(s)`, `temp`, `tmp`, `helper(s)`, `manager(s)`, `util(s)`, `foo`, `bar`, `baz`), as a whole name or a word of one, `data2` too | 0 | strict rules, clippy `disallowed_names` |
| Lines of a file / characters of a line | 300 / 120 | strict rules, rustfmt |
| `#[allow]`, `#[expect]`, `#[warn]`, `#[ignore]`, `#[path]`, `#[rustfmt::skip]`, `#[coverage]`, also inside `cfg_attr` or written `r#allow`; an example marked `ignore` | 0 | strict rules |
| A `cfg` on anything but `test`, `feature`, `unix`, `windows` and `target_os`; `not(test)`, an empty `any()` or `all()`, and `not(feature = "...")` but on a trait or an `impl` that holds nothing | 0 | strict rules |
| `include!`, also imported under another name, and a `macro_rules!` in a domain or that the rules cannot read | 0 | strict rules |
| `unsafe` | 0 | rustc `unsafe_code = "forbid"` |
| `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `unreachable!`, `dbg!`, `print!`, an index or a slice that can panic | 0 | clippy |

- Complexity: 1, plus 1 for each `if`, `else if`, `while`, `for`, `loop`, `let ... else`, `&&`, `||` and match
  guard, plus the arms of a `match` minus one. `?` does not count. A closure counts in its function,
  the arguments and the blocks of a macro call too. Each closure of a constant is measured on its own.
- Nesting: `if`, `match`, loops, closures and bare, `async`, `const` and `unsafe` blocks each open a level. An
  `else if` continues its `if`; the braces of a closure or of a match arm do not open a second level.
- Parameters: each element of a tuple is one, so that a tuple hides none. In an `async fn` without `self`, what Axum
  gives is none: `State`, `Path`, `Query`, `Paging`, `Precondition`, `Session`, `ClientIp`, `Extension`, `HeaderMap`,
  `Json`, `Form`, `Request` and `Next`, taken by value. An extractor of the project counts.
- Lines: a function that answers `Routes` by one expression, without a branch, a closure or a block, is a list. Its
  lines do not count, those of any other function do.
- A `macro_rules!` serves where neither a function nor a trait can, such as a `match` whose cases depend on features.
  Each of its rules is measured as a function, where `$name` is read as a name. It takes expressions and names only, and
  writes statements, without a repetition; no `$name` is in an attribute, nor the name of a macro that it calls.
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
- Quiet a mutant, by `mutants::skip` or in `.cargo/mutants.toml`: write the test that sees it, or simplify the code.
- Keep dead code, an unreachable branch or commented-out code.
- Add a speculative abstraction, a factory, an empty layer, a trait with one implementation, or a feature that
  the task did not ask for.
- Write code whose only purpose is to quiet a rule (a branch moved into a combinator to hide it, a helper that
  only splits a function in two).

Known blind spots of the tools, left to review: what a macro call holds that is neither an expression nor a block, the
limits in doctests, a tuple under the name of a type or inside another type, a type of the project that has the name of
an extractor, branches inside combinators (`map_or`, `and_then`), a branch on the line of another one, which the
coverage counts as covered, a test that asserts nothing, a `let _outcome` that drops an error, an index of a map,
a query in the seeds or in a file of `src/` that no domain holds, a crate of the workspace that wraps the storage, the
code of a git submodule, and a condition that no platform meets.

## Parity

The cores of all languages share one design: the same responsibilities, modules and boundaries, the same names for the
same concepts, the same behaviour, a public API in the same spirit. [The table of the
cores](https://github.com/orbelhq/.github/blob/main/parity/cores.md) says where each one keeps each concept.

- A version differs only where an idiom, the official tools or the style guide of its language require it; the table
  names that reason (`idiom:`). Any other difference is a drift to fix (`gap:`), never a choice.
- A new module, or a new role for one, enters the table first. Blocking, in CI (`Parity`): a file that no concept
  holds, or a file of the table that is missing. In review: behaviour, names and public API, which no tool compares.
- Share the concept, write native Rust: never translate the code of another core.

## Architecture

Read [ARCHITECTURE.md](ARCHITECTURE.md) before your first change, and keep it true. The rules are here.

- Each module is a file under `src/`, with its private submodules in the folder of its name: `storage.rs` declares
  `mod table;` and re-exports by name what others may use (`pub use table::Table;`). Only a crate root (`lib.rs`,
  `main.rs`) declares a `pub mod`; a public glob re-export (`pub use x::*`) is refused.
- A module uses another only through that file. rustc enforces it: a private submodule cannot be named from outside its
  parent.
- A domain of an application is one flat folder with a file for each role, `routes`, `handlers`, `params`, `response`,
  `service` and the model, and `src/users.rs` exports what the others use. `orbel-check` holds each file to its role:
  only `routes` and `handlers` know HTTP, only the service and the files that it adds open a table, `routes` and `jobs`
  give it the storage and do nothing else with it, the service gives no table, and a domain uses another one through its
  service, the params that it takes and its model.
- A domain may have layers instead: `domain`, which is pure (the standard library without its input, its output and its
  clocks, and `thiserror`, which only derives), `application`, which reaches the system by the ports of the domain,
  `infrastructure`, which queries the tables, `interfaces`, which calls the use cases and never a port, and `module.rs`,
  which binds them.
  `src/bootstrap/` names no domain, but for its `webhooks`, routes out of every version, and its errors. The same check
  holds them.
- `orbel::project!()` finds the domains of a project in `src/`, when its crate is compiled: one with handlers and no
  entry, or an entry that names no version, stops the build. The cases of `orbel/tests/domains.json` are those of every
  language ([contract](https://github.com/orbelhq/.github/blob/main/contract/domains.json)).
- Files use `name.rs` next to `name/`, never `mod.rs` (clippy `mod_module_files`).
- Dependencies are explicit: a function receives what it uses. No global mutable state.
- HTTP belongs to Axum, tower and tower-http: use what they bring before you write a part of it, and never a trait of
  Orbel where they have one.
- A mistake in the declaration of a route is a `RouteError` of `App::build`, at start, never an error of a request.
- The core never writes a rule that the database holds: `UNIQUE` and `FOREIGN KEY` refuse, and the core gives their
  refusal its answer. A check on a row runs while the row is held.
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

1. Reread your diff: over-engineering, dead code, useless comments, vague names, a role crossed.
2. Check the parity: a change of a module, a concept or a behaviour matches the other cores and their table, or a
   named idiom explains the difference.
3. Run `cargo xtask check` and read its whole output.
4. Fix each failure at its cause, without disabling a rule or changing a test to pass.
5. Report facts: what you verified, what failed, and what you could not run, with the reason.
