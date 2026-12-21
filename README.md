# Orbel for Rust

The core of Orbel, a micro-framework for JSON APIs, in Rust. Orbel also exists in PHP and Go; every core speaks the
same HTTP contract and keeps the idioms of its language.

This repository holds the rules, the checker and the tooling. The crate `orbel` has no public API yet.

| Path | Holds |
| --- | --- |
| `orbel/` | The library crate `orbel` |
| `orbel-check/` | The strict rules and the tasks of `cargo xtask`, shared with the skeleton `orbelhq/rust` |
| `xtask/` | `cargo xtask <task>` |

```bash
cargo xtask hooks   # once: git runs the checks before each commit and push
cargo xtask check   # everything, as CI runs it
```

Rules for contributors and coding agents: [AGENTS.md](AGENTS.md). How to contribute: [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT, see [LICENSE](LICENSE).
