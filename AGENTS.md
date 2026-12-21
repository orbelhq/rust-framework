# AGENTS.md — Orbel Rust core

The single source of rules for every agent and every human. `CLAUDE.md`, `.github/copilot-instructions.md` and
`.cursor/rules/project.mdc` only point here: never copy a rule into them.

This is the core of the Orbel framework for Rust: the library crate `orbel` and the checker `orbel-check`.
Application code never lives here: it lives in a project started from the skeleton `orbelhq/rust`, whose
`cargo xtask check` runs the same `orbel-check`.

The crate `orbel` has no public API yet. Add a module only when a task asks for it: no placeholder, no empty layer.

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
only when `cargo xtask check` passes; a step you could not run is reported as not run, with its cause, never as
passed.

## Limits (blocking)

| Rule | Limit | Checked by |
| --- | --- | --- |
| Cyclomatic complexity of a function | 3 | strict rules |
| Statements of a function, closures included | 8 | strict rules |
| Lines between the braces of a function | 20 | strict rules, clippy `too_many_lines` |
| Nesting of blocks, closures included | 1 | strict rules |
| Parameters of a constructor (an associated function without `self` that returns `Self`) | 2 | strict rules |
| Parameters of any function, `self` included | 4 | clippy `too_many_arguments` |
| Vague names (`data`, `item(s)`, `temp`, `tmp`, `helper(s)`, `manager(s)`, `util(s)`, `foo`, `bar`, `baz`), as a whole name or a word of one | 0 | strict rules, clippy `disallowed_names` |
| Lines of a file / characters of a line | 300 / 120 | strict rules, rustfmt |
| `#[allow]`, `#[expect]`, `#[warn]`, `#[ignore]`, `#[path]`, also inside `cfg_attr` | 0 | strict rules |
| `macro_rules!`, `include!` (the rules cannot read inside them) | 0 | strict rules |
| `unsafe` | 0 | rustc `unsafe_code = "forbid"` |
| `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `unreachable!`, `dbg!`, `print!`, indexing that can panic | 0 | clippy |

- Complexity: 1, plus 1 for each `if`, `else if`, `while`, `for`, `loop`, `let ... else`, `&&`, `||` and match
  guard, plus the arms of a `match` minus one. `?` does not count. A closure counts in its function.
- Nesting: `if`, `match`, loops, closures and bare, `async`, `const` and `unsafe` blocks each open a level. An
  `else if` continues its `if`; the braces of a closure or of a match arm do not open a second level.
- A function nested in another is measured on its own. Names that a trait imposes (`type Item`, `fn next`) are
  not checked.
- The limits hold for tests too. Tests return `Result` and use `?`; they never `unwrap`.
- The pinned files are part of the rules: `clippy.toml`, `rustfmt.toml`, `rust-toolchain.toml`,
  `.cargo/config.toml` and the `[workspace.lints]` table must equal their copy in `orbel-check/config/`, and every
  package sets `[lints] workspace = true` and nothing else.

## Never (blocking: `cargo xtask check`)

- Quiet a lint, skip a test or loosen a pinned file, whatever the justification: fix the cause.
- Keep an unused item, import or dependency (rustc `unused`, `unreachable_pub`).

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

Known blind spots of the tools, left to review: the content of macro calls (`vec![...]`, `assert!(...)`),
doctests, and branches inside combinators (`map_or`, `and_then`).

## Architecture

- Each module is a folder or a file under `src/` whose façade is its own file: `http.rs` declares its private
  submodules (`mod router;`) and re-exports by name what others may use (`pub use router::Router;`). Only a crate
  root (`lib.rs`, `main.rs`) declares a `pub mod`; a public glob re-export (`pub use x::*`) is refused.
- A module uses another only through that façade. rustc enforces it: a private submodule cannot be named from
  outside its parent.
- A domain of an application has two layers: `interface` (HTTP: routes, requests, responses) calls `application`
  (models, use cases), never the reverse. Files under `application` cannot name `interface`, `http`, `hyper`,
  `axum` or `tower`.
- Files use `name.rs` next to `name/`, never `mod.rs` (clippy `mod_module_files`).
- Dependencies are explicit: a function receives what it uses. No global mutable state.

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
- Everything else is native Rust: API, names, errors, validation. Never port code from another core or cite it as
  a reference.
- Code, comments and messages in English. Commits follow Conventional Commits; a pull request holds exactly one
  commit (the `Single commit` check) and is merged by squash after the review of a code owner.

## Before you hand back

1. Reread your diff: over-engineering, dead code, useless comments, vague names, a layer crossed.
2. Run `cargo xtask check` and read its whole output.
3. Fix each failure at its cause, without disabling a rule or changing a test to pass.
4. Report facts: what you verified, what failed, and what you could not run, with the reason.
