# Phase 2a — Rust Foundation and Runtime Surface Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use subagent-driven-development (recommended) or executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Rust `mergeable` binary that runs as a SUT in the phase-1 harness, in the same isolated Docker topology as the JS app, and passes every `runtime/*` scenario (ping, webhook endpoint, rate-limit endpoint, metrics), guarded by a ratchet of scenarios the port must keep passing.

**Architecture:** Three new crates. `mergeable-core` has the domain code; in 2a it holds only the clock. `mergeable-github` is a thin reqwest GitHub client covering App auth, installation tokens, Octokit's headers and errors. `mergeable-server` builds the `mergeable` binary: env config, axum routes and webhook verification. The harness gets a `RustSut` that starts a test image of the binary through the existing relay, network and identity machinery. A ratchet file lists the scenarios the port must pass. Every other scenario still runs, as an ignored test.

**Tech Stack:** Rust stable (edition 2024), tokio, axum 0.8, reqwest 0.13 (rustls), jsonwebtoken 12, hmac 0.13 + sha2, serde/serde_json, jiff, tracing + tracing-subscriber, thiserror/anyhow, wiremock (tests). Docker test image: multi-stage `rust:*-slim-bookworm` to `debian:bookworm-slim`, both pinned by digest.

**Spec:** `docs/superpowers/specs/2026-11-25-mergeable-rust-migration-design.md`. This plan implements part of §6 (as amended by Task 1) and carries from `docs/migration/phase2-carries.md`. The phase-1 plan `docs/superpowers/plans/2026-11-26-phase1-harness.md` defines the harness this plan extends.

## Phase 2 roadmap (one plan each, written when the previous one is done)

- **2a (this plan):** design corrections, crates, Rust SUT in the harness, ratchet, and the runtime surface: `/ping`, the webhook endpoint, `/github-ratelimit` and `/metrics`.
- **2b:** event routing, config and settings loading (both YAML dialects, BUG-061), versions and transformers, caches (memory and Redis), plus the `configuration/`, `settings/`, `cache/` and `mergeable/` scenarios.
- **2c:** rule engine, filters, validators, options and annotations: the `filters/`, `validators/` and `flex/` scenarios, and the regex, glob and date corpora.
- **2d:** actions, interceptors, the crash policy (decision 2), Jira, the scheduler with the advancing test clock, and the `actions/`, `interceptors/`, `scheduler/` and `github/` scenarios.
- **2e:** the `docs/` scenarios still open, diff-fuzz `Side::Port` plus its grammar extension and the scheduled fuzz job, the mdBook port, the differences chapter, the production image, helm and compose, and the exit criteria (§6.5) leading to tag `parity-2.17.3`.

## Global Constraints

- Parity until the tag: every golden is the spec. The JS behaviour is copied, bugs included (`BUGS.md`). The scenario goldens are the source of exact status codes and bodies; never hand-edit an `expected:` block.
- Run no real external systems. Production-shaped defaults (`api.github.com`) are tested only against wiremock or by asserting on constructed URLs, never by connecting.
- Rust SUT isolation equals JS SUT isolation: an `--internal` Docker network, with all traffic through the relay (`harness/src/docker.rs`). Test `rust_sut_cannot_reach_internet`.
- The `test-hooks` cargo feature is the only way `MERGEABLE_TEST_NOW` is honoured. The feature is off by default and only the harness test image enables it (design §5.3).
- GitHub client: a thin reqwest client with its own serde models; no octocrab (user decision, `phase2-carries.md` "Design corrections").
- Every request to GitHub sends Octokit's exact `accept: application/vnd.github.v3+json` (or the endpoint-specific media type a golden shows) and `content-type: application/json; charset=utf-8` on requests with a body (`phase2-carries.md` "Header strings").
- The Rust GitHub client retries and throttles like production JS (`@octokit/plugin-retry`, `@octokit/plugin-throttling` and Probot's rate-limit handlers, as installed in image `mergeable-js-sut:6f55264`). A test-mode switch, honoured only with the `test-hooks` feature, turns both off the way `harness/js-sut/run.cjs` does for JS. This is ruling 2a-R1 below.
- Before adding a crate: check crates.io for the latest version, maintenance and archive status; record the check in the commit body. Add it to `[workspace.dependencies]`.
- Lints: workspace lints apply to every new crate (`[lints] workspace = true`). `missing_docs` applies to the public API of the library crates. CI passes `-D warnings`.
- Errors: `thiserror` in the library crates, `anyhow` only in `main.rs` and in the harness/xtask. Logging uses `tracing` and is not part of the contract.
- No `serde_json::Value` in typed paths, except the webhook payload and the schemaless lookups named in design §6.1.
- Any behaviour difference from a golden goes to the divergence gatekeeper (design §7.1) first. Nothing is added to the ratchet with a known mismatch.
- Commits: small and single-concern, with an imperative subject (`Add ...`, `Check ...`). No LLM attribution. Read messages with `git -c log.showSignature=false`.
- Each task ends with a pair-reviewer checkpoint (design §7.2), as in the phase-1 plan's Global Constraints.
- Check commands:
  - `cargo xtask ci`: no Docker.
  - `cargo xtask ci --with-rust` (new, Task 5): builds the Rust test image and runs the ratchet.
  - `cargo xtask ci --with-js`: unchanged.

## Rulings this plan makes (recorded here, open to correction)

- **2a-R1, retries and throttling now (user decision 2026-11-29: "if the retries exist now do it now").** Production JS retries and throttles today, so the port does too:
  - retry: up to 3 retries on status >= 400 except 400, 401, 403, 404, 422 and 451, with plugin-retry's delays;
  - primary rate limit (a 403 with `x-ratelimit-remaining: 0` or a `RATE_LIMITED` body error): up to 3 retries, one second after `x-ratelimit-reset`, as plugin-throttling 8.2.0 with Probot's `onRateLimit` (`retryCount <= 2`) does; a 429 is no rate limit to plugin-throttling and is retried by plugin-retry like a 5xx, `retry-after` unread; a secondary rate limit is not retried (measured in `mergeable-js-sut:6f55264`);
  - throttling: the write/comment spacing of plugin-throttling's Bottleneck groups.
  Exact numbers are read from the image and cited. The harness runs the port with the switch on (`MERGEABLE_TEST_DISABLE_RETRY=true`, honoured only with the `test-hooks` feature), so goldens stay comparable; this closes the carry "Retry and throttling". Cost if wrong: one task (Task 7) that phase 3 would otherwise do.
- **2a-R2, the Rust SUT runs in Docker (user decision 2026-11-29).** It uses a test image built from the workspace, not a host process.
  - Why: it reuses the relay, the identity check, the `ListenDrops` check and `--internal` isolation unchanged, and avoids macOS/Linux binary differences.
  - Cost: an image build of a few minutes before a Rust scenario run. BuildKit cache mounts keep incremental builds short.
- **2a-R3, ratchet over expected-fail (user decision 2026-11-29).** `harness/port-passing.txt` lists the scenario-id prefixes the port must pass. Unlisted scenarios run as ignored tests.
  - Phase 2 exit (design §6.5) requires the file to say `*`, meaning every scenario.
- **2a-R4, `/metrics` from a maintained crate (user decision 2026-11-29: "as it's not business related if no rust crate is compatible use one that has different formatting").** Task 10 does not hand-write a renderer. It tries maintained crates that emit prom-client's Prometheus 0.0.4 text format first (the tikv `prometheus` crate's `TextEncoder`, its maintenance status checked on crates.io; `prometheus-client`'s text output) and uses the first compatible one. "Compatible" means the rendered body equals the golden after the existing normalization `RULES`. Only if none is compatible does Task 10 use `prometheus-client` (or the closest maintained crate) with a new normalization rule `metrics_exposition`, which compares parsed samples (family names, types, HELP texts, label sets, bucket bounds and values) and needs a gatekeeper approval before it lands and a differences-chapter entry (plan 2e). Cost if wrong: scrapers that parse prom-client's layout strictly; Prometheus itself reads both.

## Review Focus

1. **Webhook headers in unusual shapes.** Header names in mixed case, a duplicated `x-hub-signature-256`, or a signature with no `sha256=` scheme each give the golden's status and body, never a 500 or a panic. Owner: Task 8, tests `mixed_case_headers_are_accepted`, `duplicate_signature_header_answers_like_probot`.
2. **A non-ASCII or very large webhook body.** HMAC verification works on the raw bytes, not on re-serialized JSON. A body over 25 MB gives Probot's limit behaviour as Task 8 records it in a new scenario, not a hang. Owner: Task 8, tests `signature_is_checked_on_raw_bytes` and `oversized_body_answers_like_probot`.
3. **`PRIVATE_KEY` with literal `\n` sequences, or a PKCS#8 key instead of PKCS#1.** `PRIVATE_KEY` accepts escaped newlines, base64 and a single-line PEM, but only with the PKCS#1 `BEGIN RSA PRIVATE KEY` header, as `@probot/get-private-key` does; a PKCS#8 key goes through `PRIVATE_KEY_PATH`. A key with valid markers but an unusable body starts, and fails at the first JWT (Task 6), as in Probot. Owner: Task 3, tests `escaped_newlines_in_private_key_are_accepted`, `pkcs8_private_key_is_accepted`, `private_key_env_without_rsa_markers_is_rejected_like_probot`, `private_key_with_valid_markers_and_garbage_body_is_accepted`.
4. **`GHE_HOST` given with a scheme or a trailing slash.** Probot 13 interpolates `GHE_HOST` verbatim (read from its source in the image), so `GHE_HOST=https://ghe.example/` gives `https://https://ghe.example//api/v3`; the port copies the string, doubled scheme included, and later tasks join paths by concatenation as Octokit does. Owner: Task 3, test `ghe_host_forms_match_probot`.
5. **An installation id path segment that is not a number.** `/github-ratelimit/abc` and `/github-ratelimit/-1` give the JS response, recorded as new scenarios in Task 9. Owner: Task 9.

---

## File Structure

```
crates/mergeable-core/src/lib.rs           crate docs; pub mod clock
crates/mergeable-core/src/clock.rs         Clock trait, SystemClock, FixedClock (feature test-hooks)
crates/mergeable-github/src/lib.rs         pub use client::{GitHub, Installation}, error::Error
crates/mergeable-github/src/client.rs      base URL, app JWT, installation tokens, request helpers, Octokit headers
crates/mergeable-github/src/error.rs       Error (status, message, url) with Octokit's Display text
crates/mergeable-server/src/main.rs        binary `mergeable`: config from env, tracing, serve
crates/mergeable-server/src/config.rs      Config::from_env (typed, Probot + mergeable variables)
crates/mergeable-server/src/app.rs         axum Router assembly, express-style 404
crates/mergeable-server/src/webhook.rs     POST /api/github/webhooks: headers, HMAC, Probot error bodies
crates/mergeable-server/src/ratelimit.rs   GET /github-ratelimit/:installationId
crates/mergeable-server/src/metrics.rs     request metrics middleware, ratelimit gauges (crate chosen in Task 10 Step 1)
crates/mergeable-github/src/retry.rs       retry, rate-limit and throttle layer; test-mode switch
harness/rust-sut/Dockerfile                test image: cargo build --features test-hooks
harness/port-passing.txt                   ratchet: scenario-id prefixes the port must pass
harness/src/sut.rs                         RustSut; shared container start for JsSut and RustSut
harness/tests/scenarios.rs                 Rust arm: ratchet → test, else ignored; image must exist
xtask/src/rust_image.rs                    cargo xtask rust-image
xtask/src/main.rs                          ci --with-rust; port-status
.github/workflows/ci.yml                   job harness-rust
docs/superpowers/specs/…-design.md         §2, §5.3, §5.6, §6.1, §6.2, §6.5 amendments (Task 1)
```

---

### Task 1: Design amendments

**Files:**
- Modify: `docs/superpowers/specs/2026-11-25-mergeable-rust-migration-design.md` (header `amended` date; §2; §5.3; §5.6; §6.1; §6.2; §6.5)
- Modify: `docs/migration/phase2-carries.md` (mark the three design corrections done; Task 11 adds commit ids)

- [ ] **Step 1: Make the amendments**
  - §6.1 `mergeable-github`: replace "(octocrab)" with "thin reqwest client with its own serde models (octocrab's typed models depend on chrono, RUSTSEC-2026-0543)".
  - §6.1 Probot surface: remove the webhook proxy from scope. Add: "`WEBHOOK_PROXY_URL` is accepted and ignored; use an external webhook proxy" (gatekeeper ruling D).
  - §6.2: change the GitHub row to `reqwest` + `jsonwebtoken`, and the Metrics row to "a maintained crate emitting prom-client's text format; if none matches, `prometheus-client` with parsed-sample comparison, gatekeeper-approved (phase-2a plan `docs/superpowers/plans/2026-11-29-phase2a-rust-foundation.md`, ruling 2a-R4)".
  - Replace the §6.2 YAML row with the two dialects: js-yaml 3.14.1 for the pull-request, organisation and settings files, and js-yaml 4.1.0 via Probot's config plugin for the default-branch config. The `yaml` and `yaml-probot` corpora are the spec (BUG-061).
  - §5.6: the Rust SUT runs from a test image in the same relay topology (phase-2a plan `docs/superpowers/plans/2026-11-29-phase2a-rust-foundation.md`, ruling 2a-R2). `harness/port-passing.txt` is the ratchet: the scenario ids or prefixes listed in it must pass against the Rust SUT, and unlisted scenarios run as ignored tests (ruling 2a-R3 of the same plan).
  - §6.5: exit requires `harness/port-passing.txt` to read `*`.
  - §2 non-goals: the retry/throttle line becomes: the Rust app retries and throttles like production JS; the harness turns both off on both sides, so that traffic stays excluded from comparison (phase-2a plan `docs/superpowers/plans/2026-11-29-phase2a-rust-foundation.md`, ruling 2a-R1).
  - §5.3: the cargo feature is `test-hooks` (clock and the retry switch), never in the production image or default builds.
  - Bump the `amended` date.
- [ ] **Step 2: Check** with `cargo xtask ci`. Expected: OK. The traceability check reads no design text, so this is a docs-only sanity run.
- [ ] **Step 3: Commit** `Amend design for the reqwest client, YAML dialects and the Rust SUT`

### Task 2: Crates and the clock

**Files:**
- Create: `crates/mergeable-core/{Cargo.toml,src/lib.rs,src/clock.rs}`, `crates/mergeable-github/{Cargo.toml,src/lib.rs}`, `crates/mergeable-server/{Cargo.toml,src/main.rs}`
- Modify: `Cargo.toml` (members `crates/*`)

**Interfaces:**
- Produces: `mergeable_core::clock::{Clock, SystemClock}`. With `--features test-hooks` it also produces `FixedClock` and `clock_from_env() -> anyhow::Result<Arc<dyn Clock>>`. The `test-hooks` feature of `mergeable-server` forwards to `mergeable-core/test-hooks`.
  - `pub trait Clock: Send + Sync + std::fmt::Debug { fn now(&self) -> jiff::Timestamp; }`
  - Without the feature, `clock_from_env` returns `SystemClock` and never reads `MERGEABLE_TEST_NOW`.
- Binary `mergeable` (package `mergeable-server`, `[[bin]] name = "mergeable"`), version `3.0.0` (design §10).

- [ ] **Step 1: Write the failing tests** in `clock.rs`:
  - `fixed_clock_returns_the_configured_instant`: `FixedClock::parse("2024-01-01T00:00:00Z")?.now()` equals `"2024-01-01T00:00:00Z".parse::<Timestamp>()?` on two calls 10 ms apart.
  - `invalid_test_now_is_rejected`: `FixedClock::parse("nope")` fails with a message containing `MERGEABLE_TEST_NOW`.
  - `system_clock_ignores_test_now_without_feature`: `#[cfg(not(feature = "test-hooks"))]`; with `MERGEABLE_TEST_NOW` set in a child process (`std::process::Command` running the test binary with a filter), `clock_from_env()` is within 5 s of `Timestamp::now()`.
- [ ] **Step 2: Run** `cargo test -p mergeable-core --all-features` and `cargo test -p mergeable-core`. Expected: FAIL, nothing defined yet.
- [ ] **Step 3: Implement.** The crates get `[lints] workspace = true`, `publish = false` and the workspace license. `main.rs` prints nothing yet and exits 0.
- [ ] **Step 4: Run** both test commands, then `cargo xtask ci`. Expected: PASS, and cargo-deny reports no new advisories.
- [ ] **Step 5: Commit** `Add the mergeable crates and the injectable clock`

### Task 3: Configuration from the environment

**Files:**
- Create: `crates/mergeable-server/src/config.rs`
- Modify: `crates/mergeable-server/src/main.rs`

**Interfaces:**
- Produces:
  - `pub struct Config { app_id: u64, private_key: PrivateKey, webhook_secret: String, github_base: Url, port: u16, enable_ratelimit_endpoint: bool, enable_metrics_endpoint: bool, node_env: Option<String>, … }`
  - `Config::from_env(vars: impl Fn(&str) -> Option<String>) -> Result<Config, ConfigError>`
  - Take the variable list from design §6.1. Fields later plans need (`CACHE_*`, `JIRA_*`, scheduler and others) are added by those plans. 2a parses only what its routes use.
- Probot 13 semantics, read from `/app/node_modules/probot` in image `mergeable-js-sut:6f55264` (offline, `docker run --rm --entrypoint cat`). Cite file and line in the code doc comments:
  - `PRIVATE_KEY` or `PRIVATE_KEY_PATH`, with escaped `\n` handling;
  - `GHE_HOST` and `GHE_PROTOCOL` give the base `<proto>://<host>/api/v3`;
  - the default base is `https://api.github.com`;
  - `PORT` defaults to 3000;
  - `ENABLE_*_ENDPOINT` is on only for the exact string `"true"` (index.js:9,14; scenarios `enabled_1_not_enabled`, `enabled_capital_true_not_enabled`).

- [ ] **Step 1: Write the failing tests** (a map-backed `vars` closure; no process env):
  - `ghe_host_forms_match_probot`: each `GHE_HOST` form, including one with a scheme and one with a trailing slash, maps to the string Probot builds, verbatim. Use a table in the test with the Probot source line of each row.
  - `default_base_is_api_github_com`.
  - `escaped_newlines_in_private_key_are_accepted`, `pkcs8_private_key_is_accepted`, `private_key_env_without_rsa_markers_is_rejected_like_probot`, `private_key_with_valid_markers_and_garbage_body_is_accepted`. The keys are generated at test time (`harness::keys`, re-encoded as PKCS#8 with the `rsa` crate); no key material is committed.
  - `endpoint_flags_need_exact_true`: `"true"` gives on; `"TRUE"`, `"1"`, `""` and unset give off.
  - `missing_app_id_is_an_error`: the setup wizard is out of scope (design §2). The error names `APP_ID`.
- [ ] **Step 2: Run** `cargo test -p mergeable-server config`. Expected: FAIL.
- [ ] **Step 3: Implement.** The `PrivateKey` newtype holds a `jsonwebtoken::EncodingKey` and is validated at parse time. Pick jsonwebtoken 12's crypto backend feature from its docs.rs page and say which one in the commit body.
- [ ] **Step 4: Run** the tests, then `cargo xtask ci`. Expected: PASS.
- [ ] **Step 5: Commit** `Read the app configuration from the environment`

### Task 4: HTTP server, `/ping` and express-style 404

**Files:**
- Create: `crates/mergeable-server/src/app.rs`
- Modify: `main.rs` (tokio runtime, tracing subscriber from `LOG_LEVEL`, bind `HOST` (Probot's falsy rule; resolved as Node `listen(port, host)` does) or, without it, `[::]` dual-stack with a `0.0.0.0` fallback; no signal handler, since Probot and mergeable install none and SIGTERM ends the process as in Node)

**Interfaces:**
- Produces: `pub fn router(state: AppState) -> axum::Router`, where `#[derive(Clone)] pub struct AppState { config: Arc<Config>, clock: Arc<dyn Clock> }`; Task 9 adds `github: mergeable_github::GitHub`, Task 10 `metrics: Arc<Metrics>`.
- Behaviour from the goldens `harness/scenarios/runtime/ping/*.yml`:
  - `GET /ping` answers 200 `PONG`.
  - Any unrouted method or path answers 404 with express's finalhandler HTML: `Cannot <METHOD> <path>`, HTML-escaped as finalhandler does (read `finalhandler` in the image for the escaping rules).

- [ ] **Step 1: Write the failing tests** (`tower::ServiceExt::oneshot` on `router`):
  - `ping_returns_pong`.
  - `unrouted_request_gets_express_404`: `POST /ping` and `GET /nope` give the exact golden bodies.
  - `not_found_escapes_the_path`: `GET /<x>` returns finalhandler's escaping.
- [ ] **Step 2: Run** `cargo test -p mergeable-server app`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `Serve /ping and express-style not-found pages`

### Task 4b: Probot's default app routes

`probot run` loads Probot's `defaultApp` (`apps/default.js`, mirrored by `harness/js-sut/run.cjs`), and `server.js` serves `/probot/static/`. Task 4 answers these paths with 404, so no golden covers them yet. Task 4b runs after Task 5: its last step edits `harness/port-passing.txt`, which Task 5 creates (recording against JS needs only the JS image).

**Files:**
- Create: `harness/scenarios/runtime/probot/*.yml` (recorded, never hand-written), `crates/mergeable-server/src/default_app.rs`, the static assets under `crates/mergeable-server/static/` with Probot's license text
- Modify: `crates/mergeable-server/src/app.rs` (routes), `harness/port-passing.txt` (after Task 5), the differences chapter if the gatekeeper rules a difference

- [ ] **Step 1: Record against JS first** with `cargo xtask record`: `GET /` (the redirect to `/probot`), `GET /probot` (the page), `HEAD /probot`, `GET` of one file of each type under `/probot/static/` (read the directory in the image for the types), and `GET` of an unknown static file (express's static 404 or fall-through). Before recording `probot-head.png`, check how the recorder stores a non-UTF-8 body: `expected.rs` keeps a response body as a `String`, so unless a PNG round-trips unchanged, record `robot.svg` and `primer.css` instead and note the PNG decision in the commit body. Review the recorded goldens; do not edit `expected:` blocks.
- [ ] **Step 2: Write the failing tests** from the goldens (`oneshot` on `router`), then **run** `cargo test -p mergeable-server default_app`. Expected: FAIL.
- [ ] **Step 3: Implement.** `defaultApp` reads `package.json` from the working directory (`/app` in the image), so the page shows mergeable's name, description and `pkg.version`, which is 2.17.3 in the JS app. The port renders the name and description from mergeable's `package.json`; the version is a gatekeeper question because the port's crate version is 3.0.0 while the golden shows 2.17.3. Take it to the divergence gatekeeper (design §7.1) before the port's page differs from the golden. Probot's static assets are copied with their license.
- [ ] **Step 4: Run** the tests, then `cargo xtask ci`. Expected: PASS. After Task 5, add `runtime/probot/` to `harness/port-passing.txt`.
- [ ] **Step 5: Commit** `Serve Probot's default app routes`

### Task 5: Rust SUT in the harness, ratchet and CI job

**Files:**
- Create: `harness/rust-sut/Dockerfile`, `harness/port-passing.txt`, `xtask/src/rust_image.rs`
- Modify: `harness/src/sut.rs`, `harness/src/docker.rs` (`RUST_SUT_IMAGE`), `harness/tests/scenarios.rs`, `harness/tests/js_sut_smoke.rs` (or a new `rust_sut_smoke.rs`), `xtask/src/main.rs`, `.github/workflows/ci.yml`, design §6.4: add `cargo xtask ci --with-rust` and job `harness-rust`

**Interfaces:**
- Consumes: `Sut`, `SutEnv::for_js`, `RunningSut`, `docker::start_sut` (`harness/src/sut.rs`, `harness/src/docker.rs`), and `compare(…, Side::Port { undefined })` (`harness/src/compare.rs`).
- Produces:
  - `pub const RUST_SUT_IMAGE: &str = "mergeable-rust-sut:dev"`.
  - `pub struct RustSut`, which implements `Sut` with `HostView::Container`.
  - `SutEnv::for_js` is renamed `SutEnv::for_container`, with the same variables, which both SUTs get. `NODE_ENV` is kept because mergeable reads it.
  - JsSut and RustSut share one private `start_in_container(image, env)`.
  - `harness::run::port_listed(id: &str, ratchet: &str) -> bool`. Each line is an exact scenario id or a prefix ending in `/`. `*` means every scenario. `#` starts a comment.
  - `cargo xtask rust-image` runs `docker build -f harness/rust-sut/Dockerfile -t mergeable-rust-sut:dev .` with BuildKit cache mounts for the cargo registry and `target`.
  - `cargo xtask ci --with-rust` adds three steps: `rust-image`, the Rust docker tests (`cargo test -p harness --test rust_sut_smoke -- --ignored`), and `MERGEABLE_SUT=rust cargo test -p harness --test scenarios`.
  - `cargo xtask port-status` runs the Rust arm with `--include-ignored` and prints the unlisted scenarios that pass and the listed ones that fail.
  - CI job `harness-rust` runs `cargo xtask ci --with-rust --jobs "$(nproc)"`.
- The image builds `cargo build --release --locked -p mergeable-server --features test-hooks` and pins both base images by digest, the same way as `REDIS_IMAGE`. The entrypoint is `/usr/local/bin/mergeable`; the binary needs no shell (`debian:bookworm-slim` still has `/bin/sh`).
- Rust arm in `scenarios.rs`:
  - Fail at once with "run `cargo xtask rust-image` first" when `docker image inspect mergeable-rust-sut:dev` fails. This fixes the carry "Rust arm skips without checking".
  - A listed scenario becomes `Trial::test`. An unlisted one becomes `Trial::test(...).with_ignored_flag(true)`.
  - The comparison is `Side::Port { undefined: scenario.undefined }`.
  - On a mismatch or error, the failure message ends with the last 200 lines of the SUT's logs. This fixes the carry "failure messages lack the SUT's logs". Apply it to the JS arm as well.
- Ratchet content at the end of this task: `runtime/ping/`.

- [ ] **Step 1: Write the failing tests**
  - Unit test `port_listed_matches_ids_prefixes_star_and_comments`.
  - Docker tests (`#[ignore]`, run by `--with-rust`):
    - `rust_sut_cannot_reach_internet`: same probe as `js_sut_cannot_reach_internet`, run from a sidecar container of the relay image that shares the SUT's network namespace (`--network container:<sut>`). The runtime image (`debian:bookworm-slim`) has `/bin/sh`, but the probes run from the sidecar regardless.
    - `rust_sut_answers_ping_through_the_relay`.
    - `rust_sut_uses_the_frozen_clock`: a test-only route is not allowed in the binary. Instead, boot with `MERGEABLE_TEST_NOW=2024-01-01T00:00:00Z` and assert the startup log line `clock: fixed at 2024-01-01T00:00:00Z`, which the binary logs at `info` only with the `test-hooks` feature.
  - Unit test in xtask `ci_with_rust_adds_image_docker_tests_and_scenarios`, next to `ci_runs_the_six_checks_in_order`.
- [ ] **Step 2: Run** `cargo test -p harness port_listed` and `cargo test -p xtask`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo xtask ci --with-rust --jobs 4`. Expected: the three `runtime/ping/` scenarios pass, the rest are ignored, and the docker tests pass. Also run `cargo xtask ci --with-js --jobs 4` once, because `SutEnv` and the start path changed. Expected: unchanged, 0 failed.
- [ ] **Step 5: Commit** in two commits:
  - `Run the Rust app as a harness SUT`: the image, `RustSut`, the docker tests and the log tail.
  - `Add the port ratchet and the harness-rust CI job`.

### Task 6: GitHub client: app JWT, installation tokens, Octokit headers and errors

**Files:**
- Create: `crates/mergeable-github/src/{client.rs,error.rs}`, `crates/mergeable-github/tests/client.rs`

**Interfaces:**
- Produces:
  - `pub struct GitHub` (Clone): `GitHub::new(base: String, app_id: f64, private_key: String, clock: Arc<dyn Clock>) -> Result<GitHub, Error>`, taking `Config`'s `github_base` (paths appended verbatim, as Octokit joins them), `app_id` (a JavaScript number) and the PEM text, which is read when the first app JWT is signed.
  - `GitHub::installation(&self, id: u64) -> Installation`.
  - `Installation::get<T: DeserializeOwned>(&self, path: &str) -> Result<Response<T>, Error>`, where `pub struct Response<T> { pub status: u16, pub headers: HeaderMap, pub body: T }`. Later plans add `post`, `patch`, `put` and `delete` with the same shape.
  - `pub enum Error { Http { status: u16, message: String, url: String }, Transport(String), Decode(String), AppKey(String) }`; `AppKey` carries jsonwebtoken's message when the key cannot sign. `Display` of `Http` is Octokit's `RequestError` message, the response body's `message` (read `@octokit/request-error` in the image for the exact rule).
- Tokens:
  - `POST /app/installations/{id}/access_tokens` with an RS256 app JWT. Use the `iat` and `exp` offsets of Probot's `@octokit/auth-app`, read in the image and cited.
  - The token is minted lazily on the first request (scenario `enabled_true_token_error_returns_installation_error`, notes) and reused per installation while at most 59 minutes old, measured on monotonic time: Probot's LRU token cache has that TTL (`probot/lib/probot.js:31-36`) and never reads `expires_at`. The JWT's `iat` comes from the injected clock.
  - Token request failures surface as `Error::Http` of the token response.
- Headers on every request:
  - `accept: application/vnd.github.v3+json`;
  - `authorization: token <t>` for an installation, `bearer <jwt>` for the app;
  - `user-agent` set (normalized by the harness);
  - `content-type: application/json; charset=utf-8` when there is a body.
- Path parameters are encoded the way Octokit's RFC 6570 expansion does (decision 1). Provide `pub fn expand(template: &str, params: &[(&str, &str)]) -> String` now. Its unit table comes from the decision-1 scenarios' goldens.
- Retries and throttling come in Task 7; this task's client makes exactly one attempt per request.

- [ ] **Step 1: Write the failing tests**, against wiremock:
  - `installation_request_mints_token_once_and_reuses_it`: two GETs make one token POST.
  - `expired_token_is_minted_again`: with paused tokio time moved past 59 minutes after minting, there is a new POST; moving the injected clock alone does not age the token.
  - `app_jwt_has_probot_claims`: decode the received JWT with the public key; check `iss`, `iat` and `exp` against the cited offsets.
  - `octokit_default_headers_are_sent`: exact `accept`, `content-type` (on a POST body) and `authorization`.
  - `http_error_display_matches_octokit`: a 404 `{"message":"Not Found"}` displays as `Not Found`.
  - `expand_encodes_like_octokit`: the table.
- [ ] **Step 2: Run** `cargo test -p mergeable-github`. Expected: FAIL.
- [ ] **Step 3: Implement.** Use reqwest with the `rustls` and `json` features; enable them in `mergeable-github/Cargo.toml` only.
- [ ] **Step 4: Run** the tests and `cargo xtask ci`. Expected: PASS.
- [ ] **Step 5: Commit** `Add the GitHub client with app and installation auth`

### Task 7: Retry, rate-limit handling and throttling with a test-mode switch

**Files:**
- Create: `crates/mergeable-github/src/retry.rs`, `crates/mergeable-github/tests/retry.rs`
- Modify: `crates/mergeable-github/src/client.rs`, `crates/mergeable-server/src/config.rs`, `harness/src/sut.rs` (`SutEnv::for_container` sets `MERGEABLE_TEST_DISABLE_RETRY=true` for the Rust SUT only), the Rust docker tests

**Interfaces:**
- Produces: `pub struct RetryPolicy { pub enabled: bool }` passed to `GitHub::new` (signature gains `policy: RetryPolicy`); `Config` gains `retry: RetryPolicy`. `MERGEABLE_TEST_DISABLE_RETRY=true` sets `enabled: false` only when built with `test-hooks`; without the feature the variable is ignored.
- Spec, read in image `mergeable-js-sut:6f55264` and cited in doc comments: `@octokit/plugin-retry` 6.0.1 (`dist-node/index.js`: `doNotRetry`, `retries: 3`, delay formula), `@octokit/plugin-throttling` (version, Bottleneck groups and their `minTime`, which requests count as writes or comment writes), Probot 13.0.2's `onRateLimit` and `onSecondaryRateLimit` handlers (retry counts, `retry-after` and `x-ratelimit-reset` use). Installation-token requests follow whatever `@octokit/auth-app` does in that image.
- Waits use `tokio::time` so tests run with paused time.

- [ ] **Step 1: Write the failing tests** (wiremock, `#[tokio::test(start_paused = true)]`):
  - `retries_502_three_times_with_plugin_retry_delays`: 4 requests in total, the waits between them equal the cited formula.
  - `does_not_retry_listed_statuses`: one request each for 400, 401, 403 (without rate-limit headers), 404, 422 and 451.
  - `primary_rate_limit_is_retried_three_times_after_reset`: 403 with `x-ratelimit-remaining: 0`; 4 requests, the first retry one second after `x-ratelimit-reset`.
  - `too_many_requests_is_retried_like_a_server_error`: 429 with `retry-after`; 4 requests with plugin-retry's delays.
  - `secondary_rate_limit_is_not_retried`.
  - `writes_are_spaced_like_plugin_throttling` and `comment_writes_are_spaced_like_plugin_throttling`.
  - `switch_off_means_one_attempt_and_no_spacing`.
  - Docker test `rust_sut_retry_and_throttling_are_disabled`, the counterpart of `js_sut_octokit_throttling_and_retry_are_disabled`: with the harness env a stubbed 502 is requested once.
- [ ] **Step 2: Run** `cargo test -p mergeable-github retry`. Expected: FAIL.
- [ ] **Step 3: Implement** as a layer inside `Installation`'s send path; no retry crate unless one reproduces these exact rules (check `reqwest-retry`/`backon` and say why in the commit body).
- [ ] **Step 4: Run** the tests, `cargo xtask ci` and `cargo xtask ci --with-rust --jobs 4`. Expected: PASS.
- [ ] **Step 5: Commit** `Retry and throttle GitHub requests like Octokit`; the commit body cites the `@octokit/plugin-throttling` version read from the image

### Task 8: Webhook endpoint

**Files:**
- Create: `crates/mergeable-server/src/webhook.rs`
- Modify: `app.rs`, `harness/port-passing.txt` (add every `runtime/webhook/` scenario but `webhook_proxy_url_inert_pass`, whose pull_request delivery needs the handlers; carried to plan 2b in `phase2-carries.md`)

**Interfaces:**
- Produces:
  - `POST /api/github/webhooks`. It verifies, parses and hands `Delivery { id: String, event: String, payload: mergeable_core::json::Json }` (any depth, iterative drop; `Delivery` is neither `Clone` nor `PartialEq`, decision 8 item 6) to `pub trait Dispatch: Send + Sync { fn dispatch(&self, delivery: Delivery) -> BoxFuture<'_, Result<(), HandlerError>>; }`.
  - 2a's `Dispatch` is `NoHandlers`: it accepts every event and does nothing. Plan 2b replaces it.
- Exact statuses and bodies are those of the goldens in `harness/scenarios/runtime/webhook/*.yml`:
  - missing `x-github-event` or `x-github-delivery`;
  - unsigned, wrong-signature, signature-without-scheme and empty-body cases;
  - malformed JSON, non-JSON content type, unknown event;
  - wrong path or method;
  - the accepted `ok\n`.

  Probot's order of checks is read in the image (`probot/lib/server`, `@octokit/webhooks` 12.1.2 `middleware/node`) and cited.
- HMAC-SHA256 over the raw request bytes, compared in constant time (`hmac::Mac::verify_slice`).
- `WEBHOOK_PROXY_URL` is accepted and ignored. Scenario `webhook_proxy_url_inert_pass` covers it.

- [ ] **Step 1: Write the failing tests**:
  - Unit tests, one per golden case, named after the scenario file.
  - `mixed_case_headers_are_accepted`.
  - `duplicate_signature_header_answers_like_probot`: record a scenario for it first with `cargo xtask record --filter runtime/webhook/duplicate_signature_header`.
  - `signature_is_checked_on_raw_bytes`: a body with non-ASCII and reordered keys, signed over its bytes, is accepted.
  - `oversized_body_answers_like_probot`: record scenario `runtime/webhook/oversized_body` with a 26 MB body first, and use its golden.
- [ ] **Step 2: Run** `cargo test -p mergeable-server webhook`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo xtask ci --with-rust --jobs 4`. Expected: `runtime/ping/` and `runtime/webhook/` pass but `webhook_proxy_url_inert_pass`, including the two new scenarios. `cargo xtask record --check --filter runtime/webhook` passes twice. `cargo xtask traceability` is OK; add the two new scenarios to the matrix rows they belong to.
- [ ] **Step 5: Commit** in two commits:
  - `Record duplicate-signature and oversized webhook scenarios`: the JS goldens only.
  - `Verify and accept webhook deliveries`.

### Task 9: `/github-ratelimit/:installationId`

**Files:**
- Create: `crates/mergeable-server/src/ratelimit.rs`
- Modify: `app.rs`, `harness/port-passing.txt` (add `runtime/ratelimit/`)

**Interfaces:**
- Consumes: `GitHub::new`, `GitHub::installation`, `Installation::get` (Task 6).
- Produces: `AppState` gains `github: mergeable_github::GitHub`, built in `main.rs` from `Config` (`github_base`, `app_id`, the private key PEM) and the process clock.
- Behaviour comes from `lib/utils/githubRateLimitEndpoint.js` and the goldens in `harness/scenarios/runtime/ratelimit/*.yml`, BUG-032 included:
  - The route exists only when `ENABLE_GITHUB_RATELIMIT_ENDPOINT` is exactly `true`.
  - Success answers with `resources.core` from `GET /rate_limit`.
  - Errors answer 200 with the JSON string `"installation error: <message>"`.

- [ ] **Step 1: Record** `runtime/ratelimit/non_numeric_installation_id` and `runtime/ratelimit/negative_installation_id` against JS. Run `cargo xtask record --check` on them twice. Add them to the traceability matrix.
- [ ] **Step 2: Write the failing tests** (router plus wiremock GitHub): one per golden, including the two new ones.
- [ ] **Step 3: Run.** Expected: FAIL.
- [ ] **Step 4: Implement.**
- [ ] **Step 5: Run** `cargo xtask ci --with-rust --jobs 4`. Expected: `runtime/ratelimit/` passes.
- [ ] **Step 6: Commit** in two commits:
  - `Record rate-limit endpoint scenarios for odd installation ids`.
  - `Serve the GitHub rate-limit endpoint`.

### Task 10: `/metrics`

**Files:**
- Create: `crates/mergeable-server/src/metrics.rs`
- Modify: `app.rs`, `ratelimit.rs` (gauge updates where `lib/stats` sets them), `harness/port-passing.txt` (add `runtime/metrics/`); only if no crate is compatible (Step 1): `harness/src/normalize.rs` (rule `metrics_exposition`), `docs/migration/divergence-decisions.md` (via the gatekeeper)

**Interfaces:**
- Produces: `pub struct Metrics` wrapping the registry of the crate chosen in Step 1, with `Metrics::observe_request(route: &str, method: &str, status: u16, request_len: Option<u64>, response_len: Option<u64>, seconds: f64)`, `Metrics::set_ratelimit(installation_id: u64, remaining: Option<f64>, limit: Option<f64>)` and `Metrics::render() -> String`; an axum middleware layer that calls `observe_request`.
- Spec for names, HELP texts, labels, buckets and values: `express-prometheus-middleware` and `prom-client` in the image (default buckets, `status` label as `4XX`, route label rule, metrics path not counted), `lib/stats` for the `github_ratelimit_*` gauges including NaN (BUG-031), and the goldens in `harness/scenarios/runtime/metrics/*.yml`. Node runtime families are not produced (design §2).
- Only if no crate is compatible: `metrics_exposition` (in `RULES`, with reason): parses a `/metrics` body in either format into families (name without `_total`, type, HELP) and samples (name, sorted labels, value; NaN equals NaN) and re-renders one canonical text. Runs after `metrics_runtime` and `metrics_timing`. Goldens are not re-recorded unless `record --check` shows a change; if it does, re-record `runtime/metrics/` in its own commit.

- [ ] **Step 1: Choose the crate.** Spike the tikv `prometheus` crate (`TextEncoder`; check its maintenance status on crates.io) and `prometheus-client`'s text output against the `runtime/metrics/` goldens after the existing normalization rules. Use the first crate whose body equals the golden; record the choice and the evidence in the report. Only if none is compatible: use `prometheus-client` (or the closest maintained crate) and send the gatekeeper the proposal (JS body, Rust body from the spike, the `metrics_exposition` rule, what it can and cannot hide, the user decision of 2026-11-29, a drafted differences entry); proceed only on APPROVED, and the decision goes into `divergence-decisions.md`.
- [ ] **Step 2: Write the failing tests**:
  - only with the rule, normalize near-miss tests: `metrics_exposition_ignores_layout` (prom-client vs OpenMetrics text of the same samples become equal), `metrics_exposition_keeps_values`, `..._keeps_labels`, `..._keeps_missing_family`, `..._keeps_help_text`, `..._keeps_bucket_bounds`.
  - server: one test per golden (compared through the harness normalizer), `metrics_path_is_not_counted`, `nan_gauge_is_exposed`.
- [ ] **Step 3: Run.** Expected: FAIL.
- [ ] **Step 4: Implement.**
- [ ] **Step 5: Run** `cargo test -p harness --test self_test`, `cargo xtask record --check --filter runtime/metrics` (twice; goldens unchanged) and `cargo xtask ci --with-rust --jobs 4`. Expected: every `runtime/` scenario but `runtime/webhook/webhook_proxy_url_inert_pass` passes; the ratchet keeps its explicit `runtime/webhook/` list until plan 2b adds that scenario.
- [ ] **Step 6: Commit** `Serve Prometheus metrics`; if the rule was needed, first `Compare metrics bodies as parsed samples` (rule, near-miss tests, decision entry).

### Task 11: Phase 2a exit

- [ ] **Step 1:** Run `cargo xtask ci`, `cargo xtask ci --with-rust --jobs 4` and `cargo xtask ci --with-js --jobs 4`. Expected: all OK.
- [ ] **Step 2:** `cargo xtask port-status` lists no listed scenario failing. Write the unlisted-but-passing ids into the report. Scenarios with no outbound behaviour, such as `mergeable/installation_*_without_scheduler_no_requests`, may pass already. Add them to the ratchet only if their pass does not depend on `NoHandlers` dropping work that 2b will implement. Decide per scenario and say why.
- [ ] **Step 3:** `docs/migration/phase2-carries.md`: mark the items 2a closed (design corrections; Rust arm skip; logs in failures; topology and isolation; header strings; retry and throttling with the test-mode switch), each with its commit. Then commit `Mark the carries phase 2a closed`.
- [ ] **Step 4:** The pair-reviewer checkpoint, and the whole-branch final review per subagent-driven-development.
