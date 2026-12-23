# Releases

The crates `orbel`, `orbel-check` and `orbel-console` have one version, which the skeleton (`orbelhq/rust`) follows in its
major and minor numbers. They follow [Semantic Versioning](https://semver.org); before 1.0, a minor version may break
the API.

## Release a version

1. In a pull request to `0.x`, move the `Unreleased` section of `CHANGELOG.md` under the new version and its date. In
   `Cargo.toml`, set it as the `version` of the workspace and, after its `=`, of its own crates in
   `[workspace.dependencies]`, then run `cargo update --workspace`. `UPGRADE.md` has a section for the version when a
   project has to change its code.
2. Once it is merged and its CI is green, publish a GitHub release with a new tag `vX.Y.Z` on the merged commit. Mark a
   version such as `0.2.0-beta.1` as a pre-release: Cargo never picks one unless a project asks for it.
3. The workflow "Release" copies the section of `CHANGELOG.md` into the release, then builds and publishes the crates.
4. Release the skeleton once its `Cargo.toml` requires the new core.

A version on crates.io stays for ever: it can be yanked, never replaced.

## Who can publish

crates.io trusts the file `release.yml` of this repository (trusted publishing). No token is stored: the workflow gets
one that expires after 30 minutes. The ruleset `tags.json` keeps the `v*` tags for the administrators.

crates.io only trusts a workflow for a crate that exists. For a new crate, an owner publishes its first version from a
computer (`cargo login`, then `cargo publish --workspace`), then adds the trusted publisher in the settings of the crate:
owner `orbelhq`, repository `rust-framework`, workflow `release.yml`.
