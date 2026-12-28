# Contributing to Orbel

Thank you for helping. This guide is for the core of Orbel for Rust.

## How to Help

- **Share a need or an idea.** Open an [issue](https://github.com/orbelhq/php-framework/issues). Start from the problem,
  and give an example of an API that meets it.
- **Report a bug.** Open an issue too, with the smallest example that shows it.
- **Send a change.** Open an issue before you write the code, so that we agree on the design first.
  The [shared guide](https://github.com/orbelhq/.github/blob/main/CONTRIBUTING.md#send-a-change) then gives the steps,
  from your fork to the merge.

All issues go to php-framework, whatever the language. For a security problem, never open a public issue: follow the
[security policy](https://github.com/orbelhq/rust-framework/security/policy).

## Core, Package or Project?

Three questions decide where a feature goes:

1. Does almost every API need it, whatever its business?
2. Is it independent of the choices of a product?
3. Is it dangerous or hard to write yourself?

Three times yes, it goes in the core, turned off until a project needs it. If it is hard but only some projects need it,
it goes in an official package. If it depends on the product, it stays in the project.

PHP comes first. A new feature is built and tested there, then added to Go, Rust, Node.js and Kotlin. The same tests run
on the five languages.

## What We Expect from the Code

- **The style of Rust.** The [API Guidelines](https://rust-lang.github.io/api-guidelines/naming.html), with rustfmt, a
  strict Clippy and cargo-audit. No warning is silenced.
- **The simplest form.** Three parameters at most, short functions, and no useless layer.
- **No magic.** You can follow a request from its route to the database by reading the code.
- **The standard library first,** then a recognized library, then our own code.
- **The test before the code,** and it fails first.
- **No local exception.** A rule that gets in the way is changed for everyone, never bypassed.

## Commits

- One pull request holds one change, in one commit that follows
  [Conventional Commits](https://www.conventionalcommits.org).
- Everyone who takes part follows the
  [Code of Conduct](https://github.com/orbelhq/.github/blob/main/CODE_OF_CONDUCT.md).
