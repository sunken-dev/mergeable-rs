# mergeable-rs

Rust port of [mergeable](https://github.com/mergeability/mergeable), the GitHub App that enforces pull request rules.
The design is in `docs/superpowers/specs/2026-11-25-mergeable-rust-migration-design.md`.

## Status

Phase 1 is done: a workspace and a black-box behaviour harness that records the JS app's outbound behaviour as goldens.
Phase 2a is done on the `phase2a-rust-foundation` branch: the Rust crates, configuration, the HTTP layer with Node parity, the GitHub client, the webhook endpoint, the rate-limit and `/metrics` endpoints, and a Rust SUT in the harness with the ratchet `harness/port-passing.txt`.
Plans 2b to 2e follow.

## Checks

```sh
cargo xtask ci            # fmt, clippy (-D warnings), tests, cargo-deny, rustdoc (-D warnings), traceability
cargo xtask ci --with-js  # also builds the JS SUT image and runs the Docker tests, the JS scenario tests, record --check (twice)
                          # and corpora --check (needs Docker and the submodule; --jobs N runs N scenarios at a time)
MERGEABLE_SUT=js cargo test -p harness --test scenarios
                          # every scenario against the JS SUT, compared with its golden (needs the JS image); 4 at a time,
                          # MERGEABLE_JOBS=N or -- --test-threads N changes that (libtest-mimic ignores RUST_TEST_THREADS)
cargo xtask ci --with-rust
                          # also builds the Rust SUT image and runs its Docker tests and the ratchet's scenarios
                          # (harness/port-passing.txt) against it; --jobs N as for --with-js
MERGEABLE_SUT=rust cargo test -p harness --test scenarios
                          # the ratchet's scenarios against the Rust SUT; -- --include-ignored runs the others too
cargo xtask port-status   # every scenario against the existing Rust SUT image: unlisted ones that pass, listed ones that fail
cargo xtask rust-image    # builds the Rust SUT image (mergeable-rust-sut:dev, test-hooks feature; needs Docker)
cargo xtask coverage      # JS coverage gate: every uncovered reference line or branch is justified (needs the JS image)
cargo xtask traceability  # TRACEABILITY.md and doc-coverage.md map every JS test case and doc page
```

`cargo-deny` is required: `cargo install --locked cargo-deny`.
The tests read the pinned reference: run `git submodule update --init` after cloning.
Run one Docker-based check at a time: every SUT container gets its own internal network, so two harness runs at once (say `ci --with-js` beside `ci --with-rust`) can exhaust Docker's default address pools and fail to create networks. Widen `default-address-pools` in the Docker daemon configuration if runs must overlap.

## License

AGPL-3.0-only, see `LICENSE`.
