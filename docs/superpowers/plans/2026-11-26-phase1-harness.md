# Phase 0+1 — Workspace Bootstrap and Behaviour Harness Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use subagent-driven-development (recommended) or executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Rust workspace with enforced standards and a black-box harness that records the JS mergeable app's behaviour as goldens for every test, documented feature and reachable branch — proven against the JS app before any Rust product code exists.

**Architecture:** The harness (`harness/` crate) starts fake external services (GitHub API, Jira) plus the system under test (SUT) as a separate process, sends signed webhooks, records all outbound traffic, normalizes it and compares it with goldens stored in per-scenario YAML files. The JS SUT runs in a Node 20 container built from the pinned reference submodule; a Rust SUT launcher is added in phase 2 behind the same `Sut` trait. `xtask` drives recording, CI checks, coverage and corpora.

**Tech Stack:** Rust stable (workspace), tokio, wiremock, reqwest, serde + serde_json + serde-saphyr, hmac + sha2 + hex, jiff, json-patch, libtest-mimic, testcontainers (Redis), proptest; Node 20 container (`node:20-bookworm-slim` pinned by digest), c8 for V8 coverage, @sinonjs/fake-timers.

**Spec:** `docs/superpowers/specs/2026-11-25-mergeable-rust-migration-design.md` (read it; this plan implements §5, §6.4 and the parts of §7–§8 needed in phase 1). Phase 2 and phase 3 get separate plans.

## Global Constraints

- Reference: upstream `https://github.com/mergeability/mergeable` commit `6f552642173530981daf7bd8a0ba8483c6f0f882`, submodule path `reference/mergeable`, never modified.
- JS SUT runs on Node 20 (container). Local Node 24 is only used for tooling scripts that do not run mergeable.
- No contact with real GitHub/GHE/Jira/Redis. Every SUT network destination is a local fake or a throwaway container. Enforced for the JS SUT: it runs on an `--internal` Docker network (no egress) and all its traffic, inbound webhooks included, goes through a relay container (Task 2); test `js_sut_cannot_reach_internet`. (Rust SUT isolation is planned in phase 2.)
- Harness intervention (documented in `harness/js-sut/README.md` with reason): the JS SUT runs with Octokit throttling and retry disabled, as the reference's own tests do (`__tests__/e2e/smoke.test.js`, `scheduler/test.js`). Design §2 excludes this traffic; without it, write requests are spaced ≥1 s (comments 3 s) and the frozen clock makes Bottleneck waits grow.
- Goldens (`expected:` blocks) are written only by `cargo xtask record`; never hand-edited.
- JS bugs are preserved and logged in `BUGS.md` (format in Task 9), never fixed in phase 1/2.
- Before adding any crate or npm package: check crates.io/npm for latest version, maintenance and archive status; record the check in the commit body.
- Lints: `[workspace.lints]` with `rust.unsafe_code = "forbid"`, `clippy.pedantic = "warn"`; CI uses `-D warnings`. rustfmt default style.
- License: AGPL-3.0-only (copy `LICENSE` from the reference).
- Commits: small, single-concern, imperative subject like the existing `Add Rust migration design and pair-reviewer brief`; no LLM attribution.
- Each task ends with a **pair-reviewer checkpoint** (design §7.2): resume the pair reviewer with the task id and the staged change set; resolve BLOCKING findings; write its findings and `REVIEW-LOOP` decision into `docs/migration/review-log.md` and stage it; if the review loop is required, run it on the full staged set (including that log entry) until APPROVED and note the approval in the commit body. Nothing is staged after APPROVED.
- Test targets: `cargo test` (and `cargo xtask ci`) run scenarios against the Rust SUT (`MERGEABLE_SUT=rust`, default; skipped with a message while no Rust binary exists) and need no Docker/Node. `cargo xtask ci` also runs `cargo xtask traceability`. `cargo xtask ci --with-js` additionally builds the JS image and runs the docker tests, the JS scenario tests (`MERGEABLE_SUT=js cargo test -p harness --test scenarios`, `MERGEABLE_JOBS` from `--jobs`), `record --check` twice and `corpora --check`. CI runs job `check` = `cargo xtask ci`, job `harness-js` = `cargo xtask ci --with-js --jobs "$(nproc)"` and job `js-coverage` = `cargo xtask js-image` then `cargo xtask coverage --jobs "$(nproc)"`.
- Any behaviour the harness must treat as non-comparable beyond design §2/§5.4 goes to the divergence gatekeeper (design §7.1) first.

## Review Focus

1. **Lenient comparison masking real differences** — a normalization rule or multiset compare that hides a changed body/count must fail the harness self-test (Task 6, Task 18).
2. **Concurrent JS requests recorded in different order across runs** — goldens must be stable across two recordings (Task 7 stability test, Task 17 JS-vs-JS fuzz, Task 18).
3. **SUT still working after the webhook response returned** (scheduler, async actions) — quiescence detection must not cut recordings short (Task 5 test `waits_for_late_requests`).
4. **Unstubbed request answered silently** — must fail the scenario with the unmatched request in the message (Task 4 test `unstubbed_request_fails_scenario`).
5. **Host-specific URLs in payloads and goldens** (`host.docker.internal` vs `127.0.0.1`) — goldens must be host-independent so the Rust SUT can replay them (Task 6 test `fake_host_is_placeholdered`).

---

## File Structure

```
Cargo.toml                      workspace, [workspace.lints], [workspace.dependencies]
rust-toolchain.toml             channel = "stable", components rustfmt, clippy
deny.toml                       cargo-deny: licenses (AGPL-compatible allow-list), advisories, bans
LICENSE                         AGPL-3.0 (from reference)
README.md                       project purpose, phase status, how to run checks
BUGS.md                         bug ledger (Task 9)
.github/workflows/ci.yml        runs `cargo xtask ci`; job `harness-js` runs record --check against JS
reference/mergeable/            git submodule (pinned)
xtask/src/main.rs               subcommands: ci, record, js-image, coverage, corpora
harness/
  Cargo.toml
  src/lib.rs                    re-exports
  src/scenario.rs               Scenario schema + loader
  src/fixtures.rs               shared payload fixtures + JSON merge patch + {{placeholders}}
  src/fake_github.rs            wiremock-based fake GitHub (stubs, files, token endpoint, recording)
  src/fake_jira.rs              fake Jira (same mechanics, separate server)
  src/webhook.rs                delivery signing + sending
  src/sut.rs                    Sut trait, JsSut (docker), quiescence
  src/observe.rs                Observed run result
  src/normalize.rs              normalization rules (single list, each with reason)
  src/compare.rs                multiset compare, ordering constraints, mismatch report
  src/run.rs                    run one scenario end-to-end
  tests/scenarios.rs            libtest-mimic runner: one test per scenario file (SUT from MERGEABLE_SUT=js|rust)
  tests/self_test.rs            mutation self-tests of compare/normalize
  scenarios/<area>/*.yml        scenario files
  fixtures/payloads/*.json      base webhook payloads
  js-sut/Dockerfile             Node 20 image with reference app + preload
  js-sut/preload.cjs            fixed clock, optional fake timers, coverage flush
  corpora/<lib>/cases.yml       library differential inputs
  corpora/<lib>/js-results.jsonl  JS outputs (generated)
  corpora/js-eval.cjs           evaluates corpora with the reference's node_modules
TRACEABILITY.md                 JS test → scenario ids
docs/migration/doc-coverage.md  docs page/section → scenario ids
docs/migration/coverage-justifications.md  uncovered JS lines/branches with reasons
docs/migration/divergence-gatekeeper.md     gatekeeper brief (Task 9)
docs/migration/divergence-decisions.md      gatekeeper decisions log
```

---

### Task 1: Workspace bootstrap with enforced standards

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `deny.toml`, `LICENSE`, `README.md`, `.gitignore`, `xtask/Cargo.toml`, `xtask/src/main.rs`, `harness/Cargo.toml`, `harness/src/lib.rs`, `.cargo/config.toml` (alias `xtask = "run --package xtask --"`), `.github/workflows/ci.yml`

**Interfaces:**
- Produces: `cargo xtask ci` = `cargo fmt --all --check` → `cargo clippy --workspace --all-targets --all-features -- -D warnings` → `cargo test --workspace` → `cargo deny check` → `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings`. Exits non-zero on the first failure and prints which step failed. Flag `--with-js` (implemented as later tasks add the commands) appends: `cargo xtask js-image`, `cargo test -p harness -- --ignored`, `MERGEABLE_SUT=js cargo test -p harness --test scenarios`, `cargo xtask record --check`, `cargo xtask corpora --check`.

- [ ] **Step 1:** Create the workspace (`members = ["harness", "xtask"]`, `resolver = "3"`, `edition = "2024"`, `rust-version` = current stable minor, `license = "AGPL-3.0-only"`), lints per Global Constraints, `deny.toml` allowing only licenses compatible with AGPL-3.0 (MIT, Apache-2.0, BSD-2/3, ISC, Unicode-3.0, Zlib, MPL-2.0, AGPL-3.0-only).
- [ ] **Step 2:** Write the `xtask ci` subcommand (use `std::process::Command`; argument parsing with `clap` derive).
- [ ] **Step 3:** Run `cargo xtask ci`. Expected: all five steps pass. Install `cargo-deny` first if missing (`cargo install --locked cargo-deny`).
- [ ] **Step 4:** Verify enforcement: add a deliberately unformatted line, run `cargo xtask ci`, expect failure at the fmt step; revert.
- [ ] **Step 5:** CI workflow: `ubuntu-latest`, `dtolnay/rust-toolchain@stable` (rustup then applies `rust-toolchain.toml`), `Swatinem/rust-cache`, `taiki-e/install-action` for cargo-deny, runs `cargo xtask ci`.
- [ ] **Step 6:** Pair-reviewer checkpoint; commit `Bootstrap Cargo workspace with enforced fmt, clippy and deny checks`.

### Task 2: Pinned reference and JS SUT container

**Files:**
- Create: `.gitmodules`, `reference/mergeable` (submodule), `harness/js-sut/Dockerfile`, `harness/js-sut/preload.cjs`, `xtask/src/js_image.rs`
- Test: `harness/tests/js_sut_smoke.rs`

**Interfaces:**
- Produces: image tag `mergeable-js-sut:6f55264` built by `cargo xtask js-image`. Container contract: env passed through; listens on `PORT` (3000); command `node --require /harness/preload.cjs /harness/run.cjs`, where `run.cjs` reproduces what `probot run ./index.js` does in `probot/lib/run.js` (argv path: same env reading, same apps loaded — `/app/index.js`, Probot's `defaultApp` and any `pkg.apps` — same `Server` setup) using `createProbot` + `Server`, with one difference: `Octokit: ProbotOctokit.defaults({ retry: { enabled: false }, throttle: { enabled: false } })`. (`run(appFn, additionalOptions)` only forwards `env`, so it cannot be used directly.) Harness npm deps (`@sinonjs/fake-timers`, `c8`) are pinned by `harness/js-sut/package.json` + committed `package-lock.json`, installed with `npm ci` into `/harness`;
- Network contract: per scenario the harness creates an `--internal` network; the SUT container joins only that network; a relay container (`alpine/socat` pinned by digest, or an equivalent maintained image checked at implementation time) joins both the internal network and the default bridge and forwards `relay:8080` → fake GitHub, `relay:80` → fake Jira (jira-client cannot take a port in `JIRA_HOST`, so the relay listens on the protocol default port; see `harness/src/docker.rs`), `relay:8082` → fake web host (`diff_url`), `relay:6379` → Redis container (outbound, via `host-gateway`); and inbound: the relay publishes an ephemeral host port forwarded to `sut:3000` (webhooks, `/ping`, `/metrics`). The SUT itself publishes no ports (impossible on an internal network). Fakes listen on `0.0.0.0:<ephemeral>` so the relay reaches them via `host-gateway` on Linux and macOS. `NODE_V8_COVERAGE=/coverage` when coverage is requested (mounted volume).
- Decision note for phase 2: the Rust SUT must reach the fake Jira the same way as the JS SUT (parity until the tag: `JIRA_HOST` without a port, because jira-client formats `host:port` as `http://[host:port]/`, see BUG-010). Either run the Rust SUT behind the same relay or give the local fake Jira port 80 through a forwarder; decided in the phase-2 plan.
- Preload contract: `MERGEABLE_TEST_NOW` (RFC 3339) is always set by the harness; `Date.now()`/`new Date()` return that instant and do not advance on their own. One single `@sinonjs/fake-timers` install (it refuses a second install): `toFake: ["Date"]`, or `["Date", "setInterval", "clearInterval"]` when `MERGEABLE_TEST_FAKE_TIMERS=scheduler`. In scheduler mode `POST /__harness/tick?ms=N` (on `HARNESS_CONTROL_PORT`, also relayed) advances the fake clock by N ms — this moves `Date` too, so `age`/`stale`/`formatDate`/check-run timestamps see the advanced time. The Rust test clock (phase 2) must offer the same "advance" semantics. `setTimeout` is never faked (Probot/@octokit/webhooks use it).

- [ ] **Step 1:** `git submodule add https://github.com/mergeability/mergeable reference/mergeable` and check out `6f552642173530981daf7bd8a0ba8483c6f0f882`. Verify `git -C reference/mergeable status --porcelain` is empty.
- [ ] **Step 2:** Dockerfile: `FROM node:20-bookworm-slim@sha256:<digest resolved at implementation time>`, copy `reference/mergeable` → `/app`, `npm ci --omit=dev` plus `npm ci` of `harness/js-sut/package.json` + `package-lock.json` (pins `@sinonjs/fake-timers` and `c8`) into `/harness` (not into `/app`), copy preload.
- [ ] **Step 3:** Write the failing test `js_sut_boots_and_answers_ping`: start container with `APP_ID=1`, generated test key, `WEBHOOK_SECRET=harness-secret`; `GET /ping` → 200 `PONG`. Marked `#[ignore = "needs docker"]` and run in CI's `harness-js` job.
- [ ] **Step 4:** Implement `cargo xtask js-image` and the preload; run the test with `cargo test -p harness --test js_sut_smoke -- --ignored`. Expected: PASS.
- [ ] **Step 4b:** Tests `js_sut_cannot_reach_internet` (inside the SUT container, `node -e` fetch of `https://api.github.com` with 3 s timeout fails), `js_sut_reaches_fake_through_relay` (a plain `wiremock::MockServer` started in the test answers `/api/v3/zen`; the SUT container fetches `http://relay:8080/api/v3/zen` and the mock receives it), and `js_sut_ping_through_relay` (`GET /ping` via the relay's published port → `PONG`; the `js_sut_boots_and_answers_ping` test above uses this same topology). All three must pass in the Linux CI job, not only on Docker Desktop.
- [ ] **Step 5:** Test `preload_freezes_clock`: run `node --require preload.cjs -e "console.log(new Date().toISOString())"` in the image with `MERGEABLE_TEST_NOW=2024-01-02T03:04:05Z` → prints `2024-01-02T03:04:05.000Z`.
- [ ] **Step 6:** Pair-reviewer checkpoint; commit `Add pinned mergeable reference and Node 20 SUT image`.

### Task 3: Scenario schema and loader

**Files:**
- Create: `harness/src/scenario.rs`, `harness/scenarios/_examples/minimal.yml`
- Test: unit tests in `scenario.rs`

**Interfaces:**
- Produces:
```rust
pub struct Scenario {
    pub id: String,                       // relative path without .yml, e.g. "validators/title/must_include"
    pub source: Vec<String>,              // "js:__tests__/unit/validators/title.test.js::validate returns false", "doc:validators/title.rst#must_include", "fuzz:<id>"
    pub notes: Option<String>,
    pub bugs: Vec<String>,                // BUGS.md ids pinned by this scenario
    pub undefined: bool,                  // design §5.4
    pub env: BTreeMap<String, String>,
    pub now: Option<jiff::Timestamp>,     // harness default 2024-01-01T00:00:00Z when absent; always injected
    pub files: Vec<RepoFile>,
    pub stubs: Vec<Stub>,
    pub jira: Vec<Stub>,
    pub events: Vec<Delivery>,
    pub http: Vec<HttpCall>,
    pub expected: Option<Expected>,       // compare.rs type, written by recorder only
}
pub struct RepoFile { pub repo: String /* "owner/name" */, pub path: String, pub git_ref: Option<String>, pub content: String }
pub struct Stub { pub request: RequestMatcher, pub responses: Vec<StubResponse> } // responses served in sequence, last repeats
pub struct RequestMatcher { pub method: String, pub path: String, pub query: Option<BTreeMap<String, String>>, pub body: Option<serde_json::Value> }
pub struct StubResponse { pub status: u16, pub headers: BTreeMap<String, String>, pub body: serde_json::Value }
pub struct Delivery { pub event: String, pub fixture: String, pub patch: serde_json::Value }
pub struct HttpCall { pub method: String, pub path: String, pub after_events: bool }
pub fn load(path: &Path) -> Result<Scenario, ScenarioError>;
pub fn load_all(root: &Path) -> Result<Vec<Scenario>, ScenarioError>;
pub fn write_expected(path: &Path, expected: &Expected) -> Result<(), ScenarioError>; // rewrites only the expected: block, preserving the rest byte-for-byte
```
All structs `#[serde(deny_unknown_fields)]`. `ScenarioError` via `thiserror`.

- [ ] **Step 1:** Failing tests: `loads_minimal_example` (fields round-trip), `rejects_unknown_field` (error names the field and file), `write_expected_preserves_other_content` (comments and key order outside `expected:` unchanged).
- [ ] **Step 2:** Run `cargo test -p harness scenario`; expect FAIL.
- [ ] **Step 3:** Implement with serde-saphyr. `write_expected` replaces the text from the top-level `expected:` line to EOF (expected is always the last key; `load` rejects files where it is not).
- [ ] **Step 4:** Run tests; expect PASS. Run `cargo xtask ci`.
- [ ] **Step 5:** Pair-reviewer checkpoint; commit `Add harness scenario schema and loader`.

### Task 4: Fake GitHub and fake Jira

**Files:**
- Create: `harness/src/fake_github.rs`, `harness/src/fake_jira.rs`, `harness/src/observe.rs`
- Test: unit/integration tests in those files

**Interfaces:**
- Consumes: `Scenario`, `Stub`, `RepoFile` (Task 3).
- Produces:
```rust
pub struct FakeGithub { /* wiremock::MockServer */ }
impl FakeGithub {
    pub async fn start(scenario: &Scenario) -> Self;
    pub fn base(&self, view: HostView) -> String;   // HostView::Container => "http://relay:8080" (GitHub) / "http://relay" (Jira, port 80) / "http://relay:8082" (web host); HostView::Local => "http://127.0.0.1:<p>"
    pub async fn recorded(&self) -> Vec<RecordedRequest>;
    pub async fn unmatched(&self) -> Vec<RecordedRequest>;
}
pub struct RecordedRequest { pub method: String, pub path: String, pub api_prefix: bool, pub query: BTreeMap<String, String>, pub headers: BTreeMap<String, String>, pub body: Option<serde_json::Value>, pub class: TrafficClass }
pub struct FakeWeb { /* serves diff_url etc.; same recording mechanics, no /api/v3 */ }
pub enum TrafficClass { Behaviour, Auth }   // only Behaviour is compared (design §2)
```
- All routes are served under the GHE prefix `/api/v3` (Probot builds `<proto>://<GHE_HOST>/api/v3`); `RecordedRequest.path` stores the path without the prefix and `api_prefix: bool` is recorded so a normalization rule can assert it was present. GitHub.com-mode (no prefix) of the Rust app is a phase-2 test item.
- Recording starts when the fake starts, before the SUT boots (the scheduler requests `GET /app/installations` at startup).
- Built-in behaviour: `POST /app/installations/{id}/access_tokens` answered with a fixed token, class `Auth`; `RepoFile`s answered on `GET /repos/{owner}/{repo}/contents/{path}` (path URL-decoded; raw body when `Accept` contains `raw`, otherwise contents JSON with base64), 404 JSON for missing files of the configured repos is **not** implicit — absence must be stubbed. Anything unmatched gets HTTP 599 and is listed in `unmatched()`.

- [ ] **Step 1:** Failing tests: `serves_sequenced_stub_responses`, `serves_repo_file_raw_and_json`, `token_request_is_auth_class`, `api_v3_prefix_is_stripped_and_flagged`, `unstubbed_request_fails_scenario` (unmatched list contains method+path).
- [ ] **Step 2:** Run; expect FAIL. **Step 3:** Implement with wiremock custom `Respond` impls. **Step 4:** Run; expect PASS; `cargo xtask ci`.
- [ ] **Step 5:** Pair-reviewer checkpoint; commit `Add recording fake GitHub and Jira servers`.

### Task 5: Webhook delivery, SUT launcher and quiescence

**Files:**
- Create: `harness/src/webhook.rs`, `harness/src/sut.rs`
- Test: unit tests + `harness/tests/js_sut_smoke.rs` (extend)

**Interfaces:**
- Produces:
```rust
pub const WEBHOOK_SECRET: &str = "harness-secret";
pub fn sign(body: &[u8], secret: &str) -> String;  // "sha256=" + lowercase hex HMAC-SHA256
pub async fn deliver(sut: &RunningSut, delivery_id: &str, event: &str, payload: &serde_json::Value) -> DeliveryResult; // POST {base}/api/github/webhooks (WEBHOOK_PATH default)
pub struct DeliveryResult { pub status: u16, pub body: String }
#[async_trait::async_trait] // or native async fn in trait if object safety is not needed
pub trait Sut { async fn start(&self, env: SutEnv) -> anyhow::Result<RunningSut>; fn host_view(&self) -> HostView; }
pub struct SutEnv { pub vars: BTreeMap<String, String>, pub coverage_dir: Option<PathBuf> }
pub struct RunningSut { pub base_url: String /* … plus handle to stop */ }
pub struct JsSut;  // creates the internal network + relay (Task 2 network contract), then docker run --rm --network <internal> --name mh-sut-<run-id> --network-alias sut mergeable-js-sut:6f55264 (relay likewise: unique name, alias `relay`; one internal network per scenario run, removed afterwards)
pub async fn wait_quiescent(fakes: &Fakes, settle: Duration, max: Duration) -> Result<(), QuiescenceTimeout>; // called after every trigger: SUT ready (startup traffic, e.g. scheduler GET /app/installations), each delivery response, each tick response, each HttpCall
```
Base env always set by the harness: `APP_ID=1`, `PRIVATE_KEY` (generated per harness run with the `rsa` crate, cached under `target/harness/`, never committed), `WEBHOOK_SECRET`, `GHE_HOST=relay:8080`/`GHE_PROTOCOL=http` (JS) or `127.0.0.1:<p>` (Rust), `MERGEABLE_TEST_NOW` from `scenario.now` or the default, `NODE_ENV=production` unless the scenario overrides, `LOG_LEVEL=warn`. Defaults: settle 300 ms, max 15 s. Valid only because throttling/retry are disabled (Global Constraints); @octokit/webhooks 12.1.2 awaits handlers before answering and answers 202 `still processing` after 9 s — `wait_quiescent` starts after the delivery response, and a 202 is recorded as such.

- [ ] **Step 1:** Failing tests: `sign_matches_github_example` (use the documented example from GitHub's "Validating webhook deliveries" page: secret `It's a Secret to Everybody`, payload `Hello, World!` → `sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17`; verify the values against the page), `waits_for_late_requests` (fake receives a request 200 ms after delivery; `wait_quiescent` returns only after it). Plus docker test `records_series_of_writes_and_comment` (scenario with a check-run create, update, a comment and a label write: all recorded, every run).
- [ ] **Step 2:** Run; FAIL. **Step 3:** Implement; put the @octokit/webhooks finding above into the doc comment of `wait_quiescent`.
- [ ] **Step 4:** Extend `js_sut_smoke.rs`: `js_sut_accepts_signed_delivery` (200) and `js_sut_rejects_bad_signature` (records the status and body Probot returns).
- [ ] **Step 5:** Run unit tests and the ignored docker tests; PASS. `cargo xtask ci`.
- [ ] **Step 6:** Pair-reviewer checkpoint; commit `Add webhook delivery, JS SUT launcher and quiescence wait`.

### Task 6: Normalization and comparison

**Files:**
- Create: `harness/src/normalize.rs`, `harness/src/compare.rs`
- Test: unit tests + `harness/tests/self_test.rs`

**Interfaces:**
- Consumes: `RecordedRequest` (Task 4).
- Produces:
```rust
pub struct Observed { pub requests: Vec<RecordedRequest>, pub jira_requests: Vec<RecordedRequest>, pub deliveries: Vec<DeliveryResult>, pub http: Vec<HttpRecord> }
pub struct Expected { pub requests: Vec<ExpectedRequest>, pub jira_requests: Vec<ExpectedRequest>, pub deliveries: Vec<DeliveryResult>, pub http: Vec<HttpRecord>, pub ordering: Vec<OrderingConstraint> }
pub struct ExpectedRequest { pub method: String, pub path: String, pub query: BTreeMap<String, String>, pub headers: BTreeMap<String, String>, pub body: Option<serde_json::Value> }
pub struct OrderingConstraint { pub before: usize, pub after: usize }  // indices into requests
pub struct HttpRecord { pub method: String, pub path: String, pub status: u16, pub body: String }
pub fn normalize(observed: Observed, ctx: &NormalizeCtx) -> Expected;  // recorder uses this to produce goldens
pub fn compare(expected: &Expected, actual: &Expected) -> Result<(), Vec<Mismatch>>;
pub enum Mismatch { Missing(ExpectedRequest), Extra(ExpectedRequest), BodyDiff { expected: ExpectedRequest, actual: ExpectedRequest, diff: String }, Order(OrderingConstraint), Delivery { index: usize, expected: DeliveryResult, actual: DeliveryResult }, Http { index: usize, expected: HttpRecord, actual: HttpRecord } }
pub const RULES: &[Rule];  // every rule: name, reason (one line), function
```
Rules (each a named entry with reason): drop non-`Behaviour` traffic; headers: keep `accept`, `content-type` and `authorization`; drop all others (user-agent, request ids, octokit version headers carry no mergeable behaviour). On GitHub traffic `authorization: token <t>` with `<t>` equal to the fake-issued installation token becomes `token <installation-token>` (scheme kept); `authorization: bearer <jwt>` becomes `bearer <app-jwt>` only after the JWT verifies against the harness public key with `iss` = `APP_ID` (app-level routes such as the scheduler's `GET /app/installations`; the key is regenerated per machine so the raw JWT is never stable); any other value is kept verbatim so wrong credentials show up; on Jira and web-host traffic `authorization` is kept verbatim (values come from scenario env, deterministic) and its absence is recorded as absence; strip the `/api/v3` prefix after asserting `api_prefix`; replace fake base URLs (both host views) with `{{fake_github}}` / `{{fake_jira}}` / `{{fake_web}}`; timestamps are **not** normalized (both SUTs use the injected clock, so values and their formatting must match); replace exactly the `err.message` substring at the known error-output sites (`constructError`/`constructErrorOutput` message fields, located by the surrounding mergeable template, not by searching free text) with `<js-error>` when that message is a V8 runtime message (`Cannot read properties of`, `Invalid regular expression:`, `is not a function`, `is not iterable`, `is not defined`); mergeable-authored text around it is never touched; replace js-yaml error tails after `Invalid YML format > ` with `<yaml-error>`; normalize `{{formatDate}}` output whitespace (U+202F → space). Ordering constraints are derived: a check-run `PATCH` comes after the `POST` that created that check-run id.
- Multiset comparison: requests are matched by full equality of `ExpectedRequest`; leftovers become `Missing`/`Extra`, and pairs with same method+path become `BodyDiff`.

- [ ] **Step 1:** Failing unit tests: `only_accept_content_type_authorization_headers_kept`, `github_installation_token_placeholdered_other_auth_kept`, `valid_app_jwt_placeholdered_foreign_jwt_kept`, `jira_basic_auth_kept_verbatim`, `js_error_placeholder_replaces_only_message`, `fake_host_is_placeholdered` (all three fakes, both host views), `v8_error_text_placeholdered`, `mergeable_authored_error_text_kept` (`option is not supported` untouched), `reordered_concurrent_requests_compare_equal`, `check_run_update_before_create_is_order_mismatch`.
- [ ] **Step 2:** Failing self-tests in `tests/self_test.rs` (design §5.7): starting from a fixed realistic `Expected`, each mutation must yield the named mismatch — `detects_missing_request`, `detects_extra_request`, `detects_changed_body`, `detects_duplicate_request` (multiset count), `detects_changed_delivery_status`, ``canary_detects_conclusion_change` (two observeds differing only in a check-run `conclusion` must yield `BodyDiff` under `RULES`), `over_broad_rule_fails_canary` (with an extra test-only rule that blanks all strings, the canary compares equal — proving the canary catches masking rules; the canary runs in every self-test run). In addition, **one negative self-test per entry in `RULES`** (`rule_<name>_near_miss_kept`): a near-miss input (e.g. a non-fake host URL, a mergeable-authored message next to a V8 message, a U+202F outside `formatDate` output, an `authorization` with a different token) must stay unchanged and produce a mismatch when it differs. A test fails if a rule exists without its negative test (iterate `RULES` by name).
- [ ] **Step 3:** Run; FAIL. **Step 4:** Implement. **Step 5:** Run; PASS. `cargo xtask ci`.
- [ ] **Step 6:** Pair-reviewer checkpoint (REVIEW-LOOP expected to be required — comparison logic); commit `Add normalization rules and golden comparison`.

### Task 7: Fixtures, run orchestration, recorder and runner

**Files:**
- Create: `harness/src/fixtures.rs`, `harness/src/run.rs`, `harness/tests/scenarios.rs`, `xtask/src/record.rs`, `harness/fixtures/payloads/pr.payload.json` (copied unchanged from `reference/mergeable/__fixtures__/e2e/pr.payload.json`, action `edited` — the golden's `#mergeable-data` text depends on it), `harness/scenarios/e2e/smoke_title.yml`
- Modify: `harness/src/lib.rs`

**Interfaces:**
- Consumes: Tasks 3–6.
- Produces:
```rust
pub fn build_payload(delivery: &Delivery, fake: &FakeGithub, view: HostView) -> serde_json::Value; // fixture + RFC 7396 merge patch (json-patch crate), then {{fake_github}} substitution
pub async fn run_scenario(scenario: &Scenario, sut: &dyn Sut) -> anyhow::Result<Expected>;   // normalized result
```
- `cargo xtask record [--filter <glob>] [--accept] [--check] [--coverage <dir>] [--jobs N]`: runs scenarios against `JsSut`; without `--accept` refuses to change an existing golden and prints the diff; `--check` compares only (exit 1 on mismatch); unmatched requests or quiescence timeout fail the scenario.
- `cargo test -p harness --test scenarios`: `MERGEABLE_SUT=rust` (default; until phase 2 the runner skips every scenario with one message when no Rust binary exists) or `js` (docker). Scenarios without `expected` fail.

- [ ] **Step 1:** Translate `reference/mergeable/__tests__/e2e/smoke.test.js` into `smoke_title.yml` (stubs from the e2e helper: check create/update, config, settings, list files, list comments).
- [ ] **Step 2:** Failing test `smoke_title` via the runner (no golden yet → FAIL "no expected").
- [ ] **Step 3:** Implement recorder and runner; `cargo xtask record --filter e2e/*`.
- [ ] **Step 4:** Verify the golden's check-run PATCH body equals the expectation in `smoke.test.js` (title `1/1 Fail(s):  TITLE`, conclusion `failure`, text identical apart from placeholders). This cross-checks the harness against the existing JS test.
- [ ] **Step 5:** Stability: `cargo xtask record --check` twice → both exit 0. `MERGEABLE_SUT=js cargo test -p harness --test scenarios` → PASS.
- [ ] **Step 6:** Wire the commands into `cargo xtask ci --with-js` and add CI job `harness-js` running it.
- [ ] **Step 7:** Pair-reviewer checkpoint; commit `Add scenario recorder and runner with e2e smoke scenario`.

### Task 8: JS coverage gate

**Files:**
- Create: `xtask/src/coverage.rs`, `docs/migration/coverage-justifications.md`

**Interfaces:**
- Produces: `cargo xtask coverage` = record `--check` with `--coverage target/js-coverage` for all scenarios, then `c8 report --reporter=json-summary --reporter=text --src /app` limited to `index.js`, `lib/**`, `scheduler/index.js`; fails if any uncovered line/branch is not listed in `coverage-justifications.md` (format: `file:line — reason`), and fails if a justification points at a covered line (stale).

- [ ] **Step 1:** Implement; verify with the smoke scenario that coverage output exists and the gate fails listing uncovered lines.
- [ ] **Step 2:** Pair-reviewer checkpoint; commit `Add JS coverage gate for scenarios`. (The gate becomes part of phase-1 exit, Task 18, not of `xtask ci` yet.)

### Task 9: Bug ledger and gatekeeper brief

**Files:**
- Create: `BUGS.md`, `docs/migration/divergence-gatekeeper.md`, `docs/migration/divergence-decisions.md`

**Interfaces:**
- `BUGS.md` entry format (one `##` section each): `## BUG-NNN: <title>`, fields `Kind: behaviour | doc-mismatch | security | operational`, `Found in: <file:line in reference>`, `Scenario(s): <ids>`, `Behaviour (JS 2.17.3):`, `Expected per docs:`, `Status: preserved (phase 2) | fixed in <commit>`.
- Seed entries: BUG-001 Redis password set from `CACHE_REDIS_HOST` (`lib/cache/cache.js:10`, security); BUG-002 unauthenticated `diff_url` fetch in `size` (`lib/validators/size.js:178`, verify behaviour on private repos via scenario before classifying); further entries as found.
- Gatekeeper brief: content per design §7.1 (pre-approved classes listed verbatim from design §2 non-goals and §5.4; proposal format; APPROVED/REJECTED output; append decision to `divergence-decisions.md`).

- [ ] **Step 1:** Write files. **Step 2:** Pair-reviewer checkpoint; commit `Add bug ledger and divergence gatekeeper brief`.

### Tasks 10–14: Scenario translation by area

Common steps for each task (do not repeat per area):
- [ ] **a.** For every `test(...)`/`it(...)` in the listed JS test files, write ≥1 scenario reproducing the same situation through a webhook (config in `files`, API data in `stubs`). When a JS test checks something unobservable from outside (internal return value with no external effect), write the closest observable scenario (e.g. the check-run text that contains the validator result) or mark it in `TRACEABILITY.md` as `not observable: <reason>`.
- [ ] **b.** Add `TRACEABILITY.md` rows: `<js file>::<test name> | <scenario ids or not observable: reason>`.
- [ ] **c.** `cargo xtask record --filter <area>/** --accept`, then `record --check` twice (stability).
- [ ] **d.** Inspect every new golden against the JS test's assertions; a disagreement means the scenario is wrong (fix it) unless the JS test itself is wrong (log in `BUGS.md`).
- [ ] **e.** Log any JS bug found in `BUGS.md` (Task 9 format) and reference it in the scenario's `bugs:`.
- [ ] **f.** Pair-reviewer checkpoint; one commit per area, e.g. `Add title, description and label validator scenarios`. Split large areas into several commits by validator.

| Task | Area | JS test files (under `reference/mergeable/__tests__/unit/`) | Extra harness needs |
|---|---|---|---|
| 10 | validators + options processors | `validators/**`, `validators/options_processor/**` (38 files) | `now` for age/stale; `diff_url` served by fake for size; fake Jira for `jira` option |
| 11 | filters | `filters/**` (9 files) | — |
| 12 | actions | `actions/**` (9 files) incl. handlebars/annotations | `now` for `formatDate` |
| 13 | configuration, settings, flex, interceptors, github api, context/eventAware | `configuration/**`, `settings/**`, `flex/**`, `interceptors/**`, `github/**`, top-level files in `unit/` | env vars `CONFIG_PATH`, `SETTINGS_PATH`, `USE_*`; org-level files |
| 14 | runtime surface | `reference/mergeable/scheduler/test.js`; no JS tests for the rest | scheduler via `MERGEABLE_TEST_FAKE_TIMERS=scheduler` + `/__harness/tick`; `NODE_ENV=development` 2 s interval; cache memory + Redis (testcontainers `redis:7` pinned digest, incl. the `CACHE_REDIS_HOST`-as-password bug); `/metrics` and `/github-ratelimit/:id` with `ENABLE_*`=`true` vs other values; webhook endpoint error responses; `/ping`; `WEBHOOK_PROXY_URL` against a local fake SSE endpoint |

Carried into Tasks 12 and 13 (review-log checkpoints 15–18):
- Task 12: special-character request paths for divergence decision 1 (satisfied in Task 12.2 by an assignee check and a contents path; label names never reach a request path); `check_suite` and `status` payload fixtures (built from GitHub's webhook schema) and the 12 baseRef tests deferred from Task 10.2, observed through the merge action; the action-error comment becomes a §5.4 error site when a scenario reaches it.
- Task 14: the two `mergeable.test.js` rows deferred from Task 13.2 (scheduler interval).
- Task 14: scenarios for `validators/stale.test.js` (13 tests, 20 cases with `test.each`; stale only runs on `schedule.repository`) via scheduler ticks and `now`.
- Task 13: the three `Filter#isEventSupported` tests deferred from Task 11 (need an issues-event payload); reach the `Invalid Filters` path (`processWorkflow.js:47-79`, a thrown filter) — its `summary` is raw `err.toString()`, a §5.4 error site to mask like the action-error comment.
- Task 13: a `CONFIG_PATH` with special characters (decision 1 condition); app JWT validity after scheduler ticks.

For Task 14:
- The metrics golden keeps mergeable's gauges and the HTTP request metrics' names, labels, bucket boundaries and `_count`; one rule removes `nodejs_*`/`process_*` lines (pre-approved, design §2) and one replaces only timing-derived values (`http_request_duration_seconds_bucket` counts, `_sum`) with `<timing>`; each rule gets a self-test proving a changed label or `_count` is still detected.
- Scheduler scenarios set `DISABLE_DELAY`, except one scenario per value class proving JS semantics of `delay: !process.env.DISABLE_DELAY` (`"false"` also disables the delay → `BUGS.md` entry); the random-delay branch gets a coverage justification (non-deterministic `Math.random`).

### Task 15: Documentation coverage scenarios

**Files:**
- Create: `docs/migration/doc-coverage.md`, scenarios under `harness/scenarios/docs/`

- [ ] **Step 1:** For each of the 52 `reference/mergeable/docs/**/*.rst` files, list every option, example and recipe as a row; map to existing scenarios or write new ones (every YAML example in `recipes.rst` and `configuration.rst` becomes a scenario using that YAML verbatim).
- [ ] **Step 2:** Where docs and recorded JS behaviour disagree: the golden keeps JS behaviour; add a `BUGS.md` entry with kind `doc-mismatch`.
- [ ] **Step 3:** Record, stability check, checkpoint, commit per doc group.

### Task 16: Library differential corpora

**Files:**
- Create: `harness/corpora/{regex,yaml,glob,handlebars,dates}/cases.yml`, `harness/corpora/js-eval.cjs`, `xtask/src/corpora.rs`; generated `js-results.jsonl` per library

**Interfaces:**
- Case formats: regex `{pattern, flags, input}` → `{matched, groups}` or `{error: true}`; yaml `{source}` → JSON value or `{error: true}`; glob `{pattern, path, options: {dot}}` → bool; handlebars `{template, context}` using mergeable's helpers (load `lib/actions/handlebars/populateTemplate.js`) → string; dates `{input}` for `formatDate` and `{a, b}` for day differences as in `age.js`/`stale.js` → string/number.
- `cargo xtask corpora` runs `js-eval.cjs` inside the JS SUT image (so Node 20 and the reference's exact library versions are used) and rewrites `js-results.jsonl`; `--check` fails on change.
- Seeds: all regexes/globs/templates/date usages from scenarios + the JS unit tests, plus edge cases: lookbehind, named groups, backrefs, `u`/`i`/`m`/`s` flags, YAML `yes/no/on/off`, `~`, octal `0755`, merge keys `<<`, timestamps, duplicate keys, glob `dot`, `**`, braces, negation, extglob, Handlebars escaping of `&<>"'\`=`, unknown helpers, `new Date` parsing of non-ISO strings.

- [ ] **Step 1:** Implement, generate, `--check` twice stable. **Step 2:** Checkpoint; commit `Add library differential corpora with JS results`.

### Task 17: Fuzz generators (JS-only shakedown)

**Files:**
- Create: `harness/src/fuzz/mod.rs` (proptest strategies), `xtask/src/diff_fuzz.rs`

**Interfaces:**
- Produces: `pub fn scenario_strategy() -> impl Strategy<Value = Scenario>` generating configs from the validator/filter/action/option grammar (names and option keys taken from the reference's supported-settings tables), payload mutations of the fixtures, and API response variations. `cargo xtask diff-fuzz --duration 30m --sut-a js --sut-b js` runs both SUTs (JS vs JS in phase 1) and writes mismatching cases to `harness/scenarios/fuzz/<hash>.yml` without `expected`.
- Phase-1 purpose: prove determinism of the harness itself — JS vs JS must yield zero mismatches over 30 min. Any mismatch is a harness nondeterminism bug to fix.

- [ ] **Step 1:** Implement; **Step 2:** run 30 min JS-vs-JS; expected: 0 mismatches (fix harness otherwise). **Step 3:** Checkpoint; commit `Add grammar-aware fuzz generators and differential fuzz driver`.

### Task 18: Phase 1 exit verification

- [ ] **Step 1:** `cargo xtask record --check` twice → exit 0 both times.
- [ ] **Step 2:** `MERGEABLE_SUT=js cargo test -p harness --test scenarios` → all pass (runner vs live JS, design §5.7).
- [ ] **Step 3:** `cargo test -p harness --test self_test` → all pass.
- [ ] **Step 4:** `cargo xtask coverage --jobs <cpus>` → exit 0 (every uncovered line justified); wire it and the double `record --check` (Step 1, also the guard for crashes that first appear after two surviving runs) into the `harness-js` CI job.
- [ ] **Step 5:** `TRACEABILITY.md` has a row for every JS test case and no row is `deferred:` (deferred rows count as incomplete), counting each row of the 8 `test.each` tables separately (verify with a script that parses the reference tests including `test.each` tables; rows == cases) and `doc-coverage.md` covers all 52 rst files.
- [ ] **Step 6:** `cargo xtask corpora --check` → exit 0. `cargo xtask ci` → exit 0.
- [ ] **Step 7:** Pair-reviewer checkpoint with the whole phase as scope; report results to the user; tag nothing (the only tag is `parity-2.17.3` at the end of phase 2). Resolve the design §6.2 GitHub-client decision with the user first (octocrab depends on chrono, RUSTSEC-2026-0543 unmaintained, review-log checkpoint 16), then write the phase-2 plan.
