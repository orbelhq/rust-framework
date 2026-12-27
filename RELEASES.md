# Releases

The crates `orbel`, `orbel-macros`, `orbel-check` and `orbel-console` have one version, which the skeleton
(`orbelhq/rust`) follows in its major and minor numbers. They follow [Semantic Versioning](https://semver.org).

## Version numbers

| Change | What it holds |
| --- | --- |
| Patch (`1.2.3`) | Bug and security fixes only, never a breaking change |
| Minor (`1.3.0`) | New features, no breaking change of the public API |
| Major (`2.0.0`) | Breaking changes |

The public API is every item that `cargo doc` shows for `orbel` and `orbel-console`, and the behaviour it documents. The
crates that it shows, such as Axum, are part of it: a version of one of them that breaks its API waits for a major version
of Orbel. The strict rules of `orbel-check` may refuse more code in a minor version, never in a patch.

## Branches

| Branch | Role | Receives |
| --- | --- | --- |
| `1.x` (default) | The current version: every 1.x release is tagged from it | Features, fixes, deprecations |
| `main` | The next major version | Breaking changes planned for the next major |
| `0.x` | The pre-releases, no longer supported | Nothing |

## Support

| Line | Bug fixes | Security fixes |
| --- | --- | --- |
| 0.x | No longer supported | No longer supported |
| 1.x (released 2026-12-23) | Until 2028-06-23 | Until 2028-12-23 |
| Each next major | 18 months | 2 years |

The supported Rust version is the one of `rust-version` in `Cargo.toml`. A minor version may raise it.

## Deprecations

1. A public name or behaviour is deprecated in a minor release, never removed in it.
2. The deprecated name keeps working; its attribute `#[deprecated]` names the replacement.
3. The deprecation is listed in `CHANGELOG.md` and in the `UPGRADE.md` of the next major.
4. It is removed in the next major.

## Release a version

1. In a pull request to `1.x`, move the `Unreleased` section of `CHANGELOG.md` under the new version and its date. In
   `Cargo.toml`, set it as the `version` of the workspace and, after its `=`, of its own crates in
   `[workspace.dependencies]`, then run `cargo update --workspace`. `UPGRADE.md` has a section for the version when a
   project has to change its code.
2. Once it is merged and its CI is green, publish a GitHub release with a new tag `vX.Y.Z` on the merged commit. Mark a
   version such as `1.1.0-beta.1` as a pre-release: Cargo never picks one unless a project asks for it.
3. The workflow "Release" copies the section of `CHANGELOG.md` into the release, then builds and publishes the crates.
4. Release the skeleton once its `Cargo.toml` requires the new core.

A version on crates.io stays for ever: it can be yanked, never replaced.

## Who can publish

crates.io trusts the file `release.yml` of this repository (trusted publishing). No token is stored: the workflow gets
one that expires after 30 minutes. The ruleset `tags.json` keeps the `v*` tags for the administrators.

crates.io only trusts a workflow for a crate that exists. For a new crate, an owner publishes its first version from a
computer (`cargo login`, then `cargo publish --workspace`), then adds the trusted publisher in the settings of the crate:
owner `orbelhq`, repository `rust-framework`, workflow `release.yml`.
