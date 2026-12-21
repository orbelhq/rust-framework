# Changelog

All notable changes to this project are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Workspace with the crate `orbel` (no public API yet), the checker `orbel-check` and `cargo xtask`.
- Strict rules: cyclomatic complexity 3, 8 statements, 20 lines, nesting 1, 2 constructor parameters, no vague
  name, no lint suppression, private modules below the crate root, application layer without HTTP, pinned
  configuration.
- `cargo xtask check`: rustfmt, strict rules, clippy, rustdoc, tests with 100 % line coverage, doctests and
  cargo audit; the same command in the git hooks and in CI.
