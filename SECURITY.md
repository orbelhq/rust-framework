# Security policy

## Supported versions

| Version | Security fixes |
| --- | --- |
| 1.x | Until 2028-12-23 |
| 0.x | No |

See [RELEASES.md](RELEASES.md) for the full support policy.

## Reporting a vulnerability

Do not open a public issue. Report it privately through
[GitHub security advisories](https://github.com/orbelhq/rust-framework/security/advisories/new).
You get an answer within 72 hours. A fix is released, then the advisory is published with credit to you.

## Security model

- `unsafe` is forbidden in every crate (`unsafe_code = "forbid"`).
- No code path may panic on input: `unwrap`, `expect`, `panic!` and indexing that can panic are refused by clippy.
- `cargo audit --deny warnings` runs on every pull request and every week.
