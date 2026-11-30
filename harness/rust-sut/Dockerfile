# Rust system under test: the workspace's `mergeable` binary with the
# test-hooks feature, for the harness only. Build with `cargo xtask rust-image`
# (context: repository root). The cache mounts keep the cargo registry and the
# target directory between builds, so a rebuild compiles only what changed.
# The build stage uses the MSRV toolchain (rust-version in Cargo.toml) on
# purpose and is bumped together with rust-version.
FROM rust:1.100.0-slim-bookworm@sha256:bb875b0f8ce726053e259034848c471840e96bfe591fd52556178ae9a05e6126 AS build
WORKDIR /build
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/build/target \
    cargo build --release --locked -p mergeable-server --features test-hooks \
    && cp target/release/mergeable /usr/local/bin/mergeable

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
# The OS CA store the port trusts for HTTPS (user decision 2026-11-30, divergence-decisions.md),
# as the production image installs it.
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/bin/mergeable /usr/local/bin/mergeable
WORKDIR /app
EXPOSE 3000
ENTRYPOINT ["/usr/local/bin/mergeable"]
