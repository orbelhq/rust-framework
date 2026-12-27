# Contributing to Orbel for Rust

Thank you for helping. These rules keep the core small, predictable and easy for humans and AI agents to read.

## Your first contribution

You need no access to the organization: work on your own fork.

```bash
# 1. Fork orbelhq/rust-framework on GitHub, then:
git clone https://github.com/<you>/rust-framework.git && cd rust-framework
git remote add upstream https://github.com/orbelhq/rust-framework.git
git switch -c fix/route-slug upstream/1.x   # one branch per change, from the default branch

# 2. Install the git hooks once, work, then check
cargo xtask hooks
cargo xtask check

# 3. One commit, then open the pull request against 1.x
git commit -m "fix(router): accept dashes in slug parameters"
git push -u origin fix/route-slug
```

Keep your branch up to date with `git fetch upstream && git rebase upstream/1.x`, then
`git push --force-with-lease`. Never merge `1.x` into your branch.

## Before you code

- Read [ARCHITECTURE.md](ARCHITECTURE.md), then [AGENTS.md](AGENTS.md): the limits and what the review refuses.
- Bug: open an issue with a failing example on [orbelhq/php-framework](https://github.com/orbelhq/php-framework/issues),
  the tracker of every Orbel repository, or send a pull request with a failing test and its fix.
- New feature: open an issue titled `RFC: ...` there first. Orbel behaves the same in PHP, Go, Node.js and Rust, so
  describe how the feature reads in each language.

## Definition of done

- `cargo xtask check` passes, with no lint quieted and no pinned file changed. It asks for every line to be covered, and
  the lines for PostgreSQL and MySQL need a server of each: start them and set `TEST_DATABASES` as
  `.github/workflows/ci.yml` does, or leave that part to the CI.
- Tests cover the change, and every line stays covered.
- The tests see the mutants of the lines that you change: `cargo mutants`, as AGENTS.md says, or the CI.
- `CHANGELOG.md` is updated under `Unreleased`, and `UPGRADE.md` when a project has to change its code.
- One commit, following [Conventional Commits](https://www.conventionalcommits.org/). A code owner reviews it, then it is
  merged by squash.
