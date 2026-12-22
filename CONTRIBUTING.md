# Contributing to Orbel for Rust

These rules keep the core small, predictable and easy for humans and AI agents to read.

```bash
git switch -c fix/route-slug origin/0.x   # one branch per change
cargo xtask hooks                          # once
cargo xtask check                          # before each push; the pre-push hook runs it too
git commit -s -m "fix(router): accept dashes in slug parameters"
```

## Before you code

- Read [AGENTS.md](AGENTS.md): the limits, the architecture and what the review refuses.
- Bug: open an issue with a failing example, or send a pull request with a failing test and its fix.
- New feature: open an issue titled `RFC: ...` first. Orbel behaves the same in PHP, Go and Rust, so describe how
  the feature reads in Rust.

## Definition of done

- `cargo xtask check` passes, with no lint quieted and no pinned file changed. The CI also runs the tables on PostgreSQL
  and MySQL; to do it on your computer, set `TEST_DATABASES` as `.github/workflows/ci.yml` does.
- Tests cover the change, and every line stays covered.
- `CHANGELOG.md` is updated under `Unreleased`.
- One commit, following [Conventional Commits](https://www.conventionalcommits.org/). A code owner reviews it, then
  it is merged by squash.
