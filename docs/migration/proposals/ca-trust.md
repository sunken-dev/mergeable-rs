# CA trust store

Status: accepted by the user (2026-11-30: "the difference is accepted by me just document it"); recorded in `docs/migration/divergence-decisions.md`, "User decisions (2026-11-30)".

## Drafted differences-chapter entry

### Which CA certificates outbound HTTPS trusts
- Before (JS, Node 20.20.2): outbound TLS trusts Node's bundled Mozilla root list (`--use-bundled-ca`, the default; 144 roots in the image) plus the certificates in the file named by `NODE_EXTRA_CA_CERTS`, read once at startup.
- After (Rust, reqwest 0.13 with rustls): outbound TLS trusts the operating system's CA store (rustls-platform-verifier 0.7.1: the platform verifier on Apple targets, `rustls-native-certs` on Linux). `NODE_EXTRA_CA_CERTS` is not read.
- Why: rustls-platform-verifier uses `webpki-root-certs` only for `wasm32`; on the targets the project builds, the OS store is the trust source. Verified in the `Cargo.toml` of rustls-platform-verifier 0.7.1 and with `node --help` in image `mergeable-js-sut:6f55264`.
- An empty OS store (an image without the CA bundle) trusts nothing: the app starts, as Node does, logs an error at startup naming the cause, and every HTTPS request fails to verify, where Node would still trust its bundled roots (gatekeeper decision 9 item 6).
- Minimal example: a GitHub Enterprise Server with a private CA. JS: `NODE_EXTRA_CA_CERTS=/certs/corp-ca.pem` makes the connection work. Rust: the same variable has no effect, and the connection fails until the CA is in the OS store.
- Migration path: install the OS CA bundle (`ca-certificates` on Debian-based images). Put extra CAs into the operating system's trust store (for Debian-based images: copy the PEM to `/usr/local/share/ca-certificates/` as `.crt` and run `update-ca-certificates`); the production image installs `ca-certificates`. Drop `NODE_EXTRA_CA_CERTS`. Do not point `SSL_CERT_FILE` at the extra CA alone: `rustls-native-certs` reads that file instead of the OS store, not in addition to it (crate docs, `lib.rs:8-9`), so every other CA would stop being trusted, whereas `NODE_EXTRA_CA_CERTS` adds to Node's roots. Use the OS store, or `SSL_CERT_DIR` with a list that includes the system certificate directory. Not measured until plan 2e.
