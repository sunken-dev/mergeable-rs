# mergeable-rs

Rust port of [mergeable](https://github.com/mergeability/mergeable), the GitHub App that enforces pull request rules.
The design is in `docs/superpowers/specs/2026-11-25-mergeable-rust-migration-design.md`.

## Status

Phase 1: workspace and a black-box behaviour harness that records the JS app's outbound behaviour as goldens.
There is no Rust implementation yet.

## Checks

```sh
cargo xtask ci            # fmt, clippy (-D warnings), tests, cargo-deny, rustdoc (-D warnings)
cargo xtask ci --with-js  # runs the JS/Docker checks once they exist (fails until then)
```

`cargo-deny` is required: `cargo install --locked cargo-deny`.

## License

AGPL-3.0-only, see `LICENSE`.
