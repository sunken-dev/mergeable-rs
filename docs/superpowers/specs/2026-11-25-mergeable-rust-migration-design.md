# mergeable → Rust migration: design

Status: approved · Date: 2026-11-25 (amended 2026-11-29)
Reference implementation: mergeable 2.17.3, upstream commit `6f552642173530981daf7bd8a0ba8483c6f0f882` (https://github.com/mergeability/mergeable)

## 1. Intent

mergeable (a Probot GitHub App, Node.js, ~6.8k LOC in `lib/`) is unmaintained; its last upstream commit is from July 2024.
We replace it with a Rust implementation that **anyone currently running mergeable can drop in**:
same configuration files, same environment variables, same observable behaviour towards GitHub, Jira, Redis and HTTP clients.

Safety is the overriding concern. The migration is therefore driven by a behavioural test harness that is
built and proven against the JavaScript implementation *before* any Rust product code is written.

## 2. Goals, non-goals, anti-goals

**Goals**
- G1 Behavioural parity with mergeable 2.17.3 for every feature: all validators, filters, actions, operators, options,
  annotations, settings/config versions and transformers, interceptors, scheduler, config/settings caching
  (memory + Redis), Jira option, Prometheus metrics endpoint, GitHub rate-limit endpoint, GitHub.com and GHE.
- G2 Parity includes known bugs. Until the parity tag, the JS behaviour is the spec, even where it contradicts the docs.
- G3 Documentation ported in full, plus a new chapter documenting every unavoidable difference (see §7).
- G4 After the parity tag: fix bugs so the implementation complies with the documentation; every fix recorded.
- G5 Idiomatic Rust, enforced by tooling (see §6.4).

**Non-goals**
- Reproducing Node.js exceptions, stack traces, or JS runtime error message text (see §5.4 for how this is scoped).
- Byte-identical log output. Logs are not part of the contract. (Decision of the designer; see §10.)
- Reproducing traffic that Probot/Octokit generate on their own: automatic retries, throttling waits, installation-token
  requests and token caching. The Rust app retries and throttles like production JS; the harness turns both off on both
  sides, so that traffic stays excluded from comparison (phase-2a plan `docs/superpowers/plans/2026-11-29-phase2a-rust-foundation.md`, ruling 2a-R1).
- Reproducing Node-version-specific details of date formatting (e.g. ICU's narrow no-break space before `AM`/`PM` in
  `{{formatDate}}` output). The harness normalizes these.
- Probot's app-registration setup wizard (manifest flow when `APP_ID` is missing), Sentry integration, and Probot's
  Redis-backed cluster rate limiting. Each is documented as a difference with an example.
- Sharing a cache between JS and Rust instances. Switching to Rust starts with a cold cache (documented).
- Node.js runtime metrics (`nodejs_*`, `process_*` specifics) on `/metrics` (documented).

**Anti-goals** (failure even if "it works")
- JavaScript written in Rust syntax: mirroring the JS class hierarchy, `serde_json::Value` passed everywhere, stringly-typed dispatch.
- Re-implementing libraries that exist as maintained crates.
- Any difference from JS behaviour that is not explicitly documented with example and migration path.
- Any contact with a real production system (GitHub, GHE, Jira, Redis) during the migration.

## 3. Constraints

- No real external systems during migration. Everything the apps talk to is a local fake (fake GitHub API,
  fake Jira) or a local throwaway service (Redis in a container via `testcontainers`).
- Later the Rust app must run against both GitHub.com and GHE.
- Use up-to-date, well-maintained crates (research done 2026-11-25, see §6.2). Re-check status when adding a dependency.
- The JS reference must stay runnable for the whole of phases 1 and 2 (Node 20 per its `package.json` `engines`;
  Node 24 is what is installed locally — the harness pins and documents the Node version it uses).
- License: mergeable is AGPL-3.0-only. A port is a derivative work, so the Rust project is AGPL-3.0-only too.
  (ASSUMPTION (unverified, not legal advice): the port counts as a derivative work. Confirm with legal if it matters.)

## 4. Approaches considered

| | Approach | Trade-off | Decision |
|---|---|---|---|
| A | **Recorded golden outputs.** Data-driven scenarios run against the real JS app (black box, fake GitHub). Recorded outbound behaviour is checked in as goldens; the Rust app must reproduce them. | Needs a recording step whenever scenarios are added; goldens give a readable spec and let everyday tests run without Node. | **Chosen** |
| B | Live differential only: both apps run side by side on every test run. | No goldens to maintain, but every run needs Node + the old app, and there is no reviewable record of "correct", which phase 3 needs. | Used only for fuzzing (§5.5) |
| C | Port the JS unit tests 1:1 to Rust unit tests. | Impossible to run against the JS app: 67 of 68 test files call JS internals with mocked contexts. | Rejected; their *cases* are translated into scenarios instead |

## 5. Phase 1 — test harness (proven against JS)

### 5.1 Black-box boundary
The system under test (SUT) is a running process. The harness:
1. starts a fake GitHub API (HTTP mock server) and, where needed, a fake Jira server and/or Redis;
2. starts the SUT (JS app pinned to Node 20, the version its `engines` field declares) with environment pointing at those fakes (JS: Probot's `GHE_HOST`/`GHE_PROTOCOL` → base URL `<proto>://<host>/api/v3`; verified in Probot docs/source);
3. sends signed webhook deliveries (`X-GitHub-Event`, `X-GitHub-Delivery`, `X-Hub-Signature-256`) to the SUT;
4. waits until the SUT is quiescent (webhook response returned and no outbound request for a settle window; scheduler scenarios use explicit expectations);
5. records **all** outbound requests (method, path, query, normalized headers, JSON body) and the SUT's HTTP responses
   (webhook endpoint, `/metrics`, `/github-ratelimit/:installationId`).

Unstubbed outbound requests are a harness error (scenario fails loudly), never a silent 404, so stubs are complete and intentional.
Each scenario runs in a fresh SUT process (no cache/state bleed). Trade-off: slower; mitigated by running scenarios in parallel on distinct ports.

### 5.2 Scenario format
One YAML file per scenario under `harness/scenarios/<area>/<name>.yml`:
- `env`: environment variables for the SUT (incl. `MERGEABLE_SCHEDULER`, cache settings, `USE_CONFIG_FROM_PULL_REQUEST`, ...)
- `now`: fixed wall-clock instant (see §5.3)
- `files`: repo/org files served by the fake (`.github/mergeable.yml`, settings file, org-level config)
- `stubs`: request matcher → response (status, headers incl. rate-limit headers, body), optionally sequenced
- `events`: ordered webhook deliveries (event name + payload, payloads built from shared fixtures + overrides)
- `http`: optional extra HTTP calls to the SUT (metrics, rate-limit endpoint)
- `expected`: **written only by the recorder** (§5.6) — outbound requests and HTTP responses
- `source`: traceability — JS test name(s), doc page/section, or fuzz-case id
- `notes`: free text, incl. reference to a bug-ledger entry if the scenario pins a known bug

### 5.3 Determinism
- Timers: scheduler scenarios run with `DISABLE_DELAY` and fake timers (JS: `@sinonjs/fake-timers` installed by the same preload,
  restricted via `toFake` to the scheduler's interval timers so Probot/HTTP internals and the harness settle window keep real time).
- Out-of-API fetches: `size` fetches the PR `diff_url` with `node-fetch` (unauthenticated, web host, not affected by `GHE_HOST`);
  payload fixtures point `diff_url` at the fake server.
- Clock: both SUTs read "now" from an injected clock. JS: a preload module (`node --require`) that fixes `Date` to `MERGEABLE_TEST_NOW`.
  Rust: a `Clock` dependency; the test override is only honoured in builds with a `test-hooks` cargo feature (clock and the retry switch), never in the production image or default builds.
- Normalization (applied identically to both SUTs before comparison): auth tokens/JWTs, `User-Agent`, request ids, any timestamp
  derived from the real clock that the preload cannot fix. Every normalization rule is listed in one place with a reason.
- Ordering: mergeable issues concurrent requests (`Promise.all`), so arrival order is not deterministic. Comparison is a multiset
  of requests, plus ordering constraints only where causally required (e.g. check-run create before update for the same run).

### 5.4 Exceptions and error text
JS sometimes turns runtime exceptions into user-visible output (e.g. `filters/options_processor/options.js` pushes `err.message`
into the check-run text). Policy:
- Error text authored by a third-party library (e.g. js-yaml's message inside `Invalid YML format > …`) may differ; the
  mergeable-authored part must match exactly. In goldens the library part is a typed placeholder (`<yaml-error>`, …).
  Any place that inspects such text (tests, docs examples) is adjusted accordingly, and each case is documented with a
  before/after example (§7).
- Error *text* that originates from the JS runtime/V8 (`Cannot read properties of undefined…`, `Invalid regular expression: …`)
  is replaced in goldens by a typed placeholder (`<js-error>`); the Rust app must produce an error at the same place, with its own message.
- Error text that mergeable itself authors (e.g. `… option is not supported`, `Invalid Configuration` summaries) must match exactly.
- Scenarios where JS crashes without producing any outbound behaviour are marked `undefined: true` (safety-only comparison,
  defined in the next bullet). Each such case gets a bug-ledger entry.
- Scenarios where the JS process crashes after producing outbound behaviour (e.g. an unhandled promise rejection) follow
  gatekeeper decision 2 (`docs/migration/divergence-decisions.md`): the Rust app makes exactly the outbound requests JS made
  before the crash, does not finish the remaining work of that delivery, and does not exit or panic. The delivery result of
  the crashing trigger is recorded as `<sut-exited>` and matches any Rust response; nothing may follow the crashing trigger;
  a crashing scenario names its bug-ledger id and records identically five times, apart from declared `racy_reads`
  (decision 3). `undefined: true` means: no exit, no panic,
  no non-GET/HEAD request to GitHub and no write to Jira or the web host; everything else is free. The differences chapter
  describes the crash difference (restart and cold cache in JS, lost in-flight deliveries, the Rust webhook response).

### 5.5 Sources of scenarios (completeness)
1. **Every existing JS test** (68 files under `__tests__/` plus `scheduler/test.js`) is translated to ≥1 scenario. A traceability table
   (`harness/TRACEABILITY.md`) maps every JS `test(...)`/`it(...)` to scenario ids, or states why it is not observable.
2. **Every documented feature**: every page/option/example in `docs/*.rst` (52 files, incl. `recipes.rst` and `configuration.rst`)
   gets ≥1 scenario; a doc-coverage matrix lists page → scenarios.
3. **JS code coverage as a gate**: recording runs the JS app under V8 coverage (`c8`/`NODE_V8_COVERAGE`). Every line and branch of
   `index.js`, `lib/` and `scheduler/` is covered by a scenario or has a written justification (dead code, unreachable).
4. **Library differential tables** (cheap, high-volume): for each library seam (§6.2) a corpus of inputs is evaluated by the JS
   library via a small Node script and by the Rust crate, results diffed:
   regex (V8 RegExp vs `regress`), YAML (js-yaml 3 vs `serde-saphyr`), glob (minimatch 3 vs our wrapper), handlebars templates,
   date formatting/diff (moment-timezone vs `jiff`).
5. **Differential fuzzing** (live, approach B): `proptest` generators produce configs (grammar-aware from the validator/filter/action/
   option schema), payloads (mutations of fixtures), and API responses; both SUTs run, normalized outputs are diffed.
   Every mismatch is shrunk and committed as a regular scenario. Since JS has bugs, a mismatch is resolved by matching JS (and
   adding a bug-ledger entry if it is a bug), never by "fixing" the golden.
6. **Rust-only robustness fuzzing**: `cargo-fuzz` targets on config parsing, payload handling and templates: no panics, bounded time/memory.
   (Runs on nightly; ASSUMPTION (unverified): cargo-fuzz still requires nightly.)

### 5.6 Recorder and runner
- `cargo xtask record [filter]`: runs scenarios against the pinned JS app, writes `expected` blocks. Refuses to overwrite a golden
  that differs without `--accept`, and prints the diff.
- `cargo test -p harness --test scenarios`: `MERGEABLE_SUT` selects the SUT, both in Docker. `MERGEABLE_SUT=rust` (or `cargo xtask ci --with-rust`) runs the scenarios of the ratchet `harness/port-passing.txt` against the Rust SUT and the others as ignored tests; `MERGEABLE_SUT=js` runs every scenario against the JS app. Unset, the runner skips every scenario with a message, so `cargo test` and the CI `check` job need no Docker. Runs are compared with the goldens.
- JS SUT isolation: internal Docker network without egress, fakes reached through a relay container; Octokit throttling/retry disabled in the JS SUT (excluded traffic per §2, and otherwise incompatible with a frozen clock). The Rust SUT runs from a test image in the same relay topology (phase-2a plan `docs/superpowers/plans/2026-11-29-phase2a-rust-foundation.md`, ruling 2a-R2). `harness/port-passing.txt` is the ratchet: the scenario ids or prefixes listed in it must pass against the Rust SUT, and unlisted scenarios run as ignored tests (ruling 2a-R3 of the same plan).
- `cargo xtask diff-fuzz --duration <t>`: live differential fuzzing (needs Node).
- JS reference is vendored as a git submodule at `reference/mergeable` pinned to the commit above, installed with `npm ci`.

### 5.7 Phase 1 exit criteria
- All scenarios recorded and stable against JS (re-recording twice yields identical goldens).
- The runner, pointed at the live JS app, passes all goldens (comparison + normalization exercised before any Rust exists).
- Harness self-test: deliberately broken cases are detected — mutated golden, missing request, extra request, changed body,
  and a normalization rule that would mask a real difference.
- Traceability table complete; doc-coverage matrix complete; JS coverage gate met.
- Library differential corpora in place with their JS-side results recorded.

## 6. Phase 2 — Rust implementation

### 6.1 Architecture (cargo workspace)
- `crates/mergeable-core`: domain. Typed configuration model (serde), settings/config versions and transformers, the
  rule engine (filters → validators → actions), options processors, annotations, templating. No I/O except through traits.
- `crates/mergeable-github`: GitHub access (thin reqwest client with its own serde models; octocrab's typed models depend on chrono, RUSTSEC-2026-0543), GitHub App auth (JWT + installation tokens), GHE base URL, pagination,
  the classic-projects calls as raw REST.
- `crates/mergeable-server` (binary `mergeable`): axum server, webhook signature verification, event routing, scheduler,
  cache backends, Jira client, metrics + rate-limit endpoints, config from env.
- `harness/`: scenario runner, fake servers, recorder; `xtask/`: dev tasks; `fuzz/`: cargo-fuzz targets.
- Errors via `thiserror` (libraries) / `anyhow` only at the binary edge; logging via `tracing`; async via `tokio`.
- Configuration is parsed into typed structures, but JS-accepted loose input (wrong types, unknown keys) must yield the same
  mergeable-authored error output as JS — the harness enforces this. Raw `serde_json::Value` is allowed only where mergeable is
  genuinely schemaless (webhook payloads in `payload` filter, annotation lookups).
- Environment variables: same names and semantics as mergeable + Probot (`APP_ID`, `PRIVATE_KEY`/`PRIVATE_KEY_PATH`,
  `WEBHOOK_SECRET`, `GHE_HOST`, `GHE_PROTOCOL`, `PORT`, `LOG_LEVEL`, and the mergeable ones found in `lib/`:
  `APP_NAME`, `CACHE_*`, `CONFIG_PATH`, `SETTINGS_PATH`, `USE_CONFIG_CACHE`, `USE_SETTINGS_CACHE`, `USE_CONFIG_FROM_PULL_REQUEST`,
  `USE_ORG_AS_DEFAULT_CONFIG`, `MERGEABLE_SCHEDULER*`, `DISABLE_DELAY`, `IGNORED_ACCOUNTS`, `JIRA_*`, `ENABLE_*_ENDPOINT`,
  `LOG_CONFIG`, `NODE_ENV`; note `NODE_ENV=development` forces a 2 s scheduler interval and ignores
  `MERGEABLE_SCHEDULER_INTERVAL`). The exact Probot set is enumerated from Probot 13 source during phase 1.
- Probot surface in scope: webhook endpoint (path, signature checks, status codes and bodies for bad signature/handler error),
  `/ping`, GHE settings (`GHE_HOST`, `GHE_PROTOCOL`).
  `WEBHOOK_PROXY_URL` is accepted and ignored; use an external webhook proxy (gatekeeper ruling D).
  Out of scope (documented with examples): setup wizard, Sentry, Probot cluster rate limiting, the routes of
  Probot's default app (`GET /`, `GET /probot`, `/probot/static/`; user decision 2026-11-30, plan 2a ruling 2a-R5).

### 6.2 Library choices (status checked 2026-11-25)
| Concern | JS | Rust | Known parity risk |
|---|---|---|---|
| Regex from user config | V8 RegExp | `regress` (ECMAScript semantics) | UTF-16 vs UTF-8 edge cases; backtracking → add pattern size/time limits (a divergence to document) |
| YAML | two dialects: js-yaml 3.14.1 (pull-request, organisation and settings files); js-yaml 4.1.0 via Probot's config plugin (default-branch config) | `serde-saphyr` plus per-dialect handling | the `yaml` and `yaml-probot` corpora are the spec (BUG-061) |
| Templates | handlebars 4 | `handlebars` (crate states it is not fully compatible) | helpers re-implemented as Rust helpers (`formatDate` etc.), escaping set |
| Glob | minimatch 3 | `globset` + thin wrapper for minimatch options used (`dot`, negation) | no maintained minimatch-compatible crate; corpus-driven |
| Dates | moment-timezone (only "now" and day differences in `age`/`stale`), `Date#toLocaleString` in `{{formatDate}}` | `jiff` | fixed output format `MMM d, yyyy, h:mm AM` (en-US, UTC); JS `new Date(str)` parsing of arbitrary strings is engine-specific → corpus |
| GitHub | Probot 13 / Octokit | `reqwest` + `rsa`; the app JWT is assembled to match `universal-github-app-jwt` 1.1.2 (no JWT crate) | the JWT's `iss` is written as JavaScript writes the number; key reading follows OpenSSL and key errors carry jsonwebtoken 9's texts, which are observable through BUG-032 (`installation error: <message>`) |
| HTTP | Probot/express | `axum` | — |
| Cache | cache-manager (+ioredis) | `moka` + `redis` | no shared cache with JS; same env vars and TTL semantics. JS passes `CACHE_REDIS_HOST` as Redis password (`lib/cache/cache.js:10`) — copied until the parity tag, fixed after (BUGS.md) |
| Diff download | node-fetch | `reqwest` | same unauthenticated request to `diff_url` (likely fails on private repos → BUGS.md candidate) |
| Jira | jira-client | `reqwest` (few calls; no maintained crate worth it) | — |
| Metrics | prom-client, express-prometheus-middleware | a maintained crate emitting prom-client's text format; if none matches, `prometheus-client` with parsed-sample comparison, gatekeeper-approved (phase-2a plan `docs/superpowers/plans/2026-11-29-phase2a-rust-foundation.md`, ruling 2a-R4) | mergeable gauges (`github_ratelimit_*`) and HTTP request metrics keep names, labels and buckets; Node runtime metrics dropped |
| Fuzzing | — | `proptest`, `arbitrary`, `cargo-fuzz` | — |
| Test fakes | — | `wiremock` or `httpmock` (builder's pick) | — |

Rejected: `serde_yaml` (archived/deprecated), `chrono-tz` (archived), `fancy-regex` (Oniguruma, not ECMAScript), `fred` (stale).

### 6.3 Classic Projects
The `project` validator uses the classic Projects REST API, which GitHub removed (github.com REST: 2025-04-01; GHES 3.17).
For parity it is ported faithfully (still meaningful on GHES < 3.17, and fully testable in the harness). Replacing it with
Projects v2 is a phase-3 item.

### 6.4 Enforced standards
- `rust-toolchain.toml` pinning stable; MSRV declared in `Cargo.toml`.
- `rustfmt` (default style, `rustfmt.toml` only if needed) — CI fails on `cargo fmt --check`.
- `clippy` with `[workspace.lints]`: `clippy::pedantic` warn, `unsafe_code = "forbid"`, `missing_docs` on public API of library crates;
  CI runs `cargo clippy --all-targets -- -D warnings` with and without `--all-features`, and `cargo test` with and without `--all-features`, so code behind a cargo feature (`test-hooks`) is linted and tested too.
- `cargo-deny` (licenses compatible with AGPL, advisories, banned/duplicate crates), `cargo doc` without warnings.
- CI (GitHub Actions): fmt, clippy, test (unit + harness goldens), deny, docs build; scheduled job for differential fuzzing.
- One local entry point: `cargo xtask ci` runs what the CI `check` job runs; `cargo xtask ci --with-js` runs what the `harness-js` job runs (needs Docker); `cargo xtask ci --with-rust` runs what the `harness-rust` job runs (needs Docker): it builds the Rust test image (`cargo xtask rust-image`), runs the Rust docker tests and the scenarios of the ratchet `harness/port-passing.txt` against the Rust SUT.
- The JS SUT can only be pointed at fakes through `GHE_HOST`, so goldens exercise the GHE path (`/api/v3` prefix, normalized away). The Rust app's GitHub.com mode gets its own tests in phase 2.

### 6.5 Phase 2 exit criteria → parity tag
- 100% of scenarios pass against Rust, and `harness/port-passing.txt` reads `*`; library corpora match or are covered by a documented divergence.
- Differential fuzzing ran for at least 30 min cumulative with zero unexplained mismatches.
- Every entry in the differences chapter has a recorded approval by the divergence gatekeeper (§7.1).
- Docs ported; divergence chapter complete; deployment docs for the Rust binary and container image.
- Tag `parity-2.17.3` (name is the designer's call).

## 7. Documentation
- The Sphinx/RST docs (`docs/`, 54 files) are ported to Markdown in an `mdBook` at `book/`, keeping structure and content
  (same pages, same examples). The book builds in CI; every YAML example in the book is extracted and validated by a test.
- New chapter **"Differences from mergeable (JavaScript)"**: one entry per unavoidable difference, each with
  what differs, a minimal config/input example, JS output, Rust output, and a migration path for users.
  Each entry is linked to the scenario(s) / corpus cases that demonstrate it.
- Deployment chapter rewritten for the Rust binary/container; env var reference kept compatible.
- `helm/mergeable` chart and `compose.yaml` are ported to the Rust image, keeping values/variables compatible; differences documented.

### 7.1 Divergence gatekeeper
Until the parity tag, no difference from JS behaviour is accepted without approval by a dedicated reviewer agent
(the *gatekeeper*) that did not implement it and does not modify files.
- Its standing brief lives in `docs/migration/divergence-gatekeeper.md`: project goal (1:1 parity, bugs included), the
  already-approved difference classes from this design (§2 non-goals, §5.4), and the rule that a difference is acceptable
  only when matching JS is impossible or unreasonable with maintained crates, never because it is merely easier.
- Each proposal gives: the JS behaviour, the proposed Rust behaviour, the reproducing scenario/corpus case, why parity is not
  feasible, and the drafted differences-chapter entry (before/after example + migration path).
- The gatekeeper answers APPROVED or REJECTED with reasons. Rejected → implement parity. Every decision is appended to
  `docs/migration/divergence-decisions.md` so the user can audit them.
- Regardless of approval, every implemented difference must have a differences-chapter entry with before/after state.

### 7.2 Pair reviewer
A second, persistent reviewer agent accompanies the whole migration like a pair programmer. It never modifies files.
- Its brief lives in `docs/migration/pair-reviewer.md`. It is resumed (same agent, keeping its context) at fixed checkpoints:
  after each plan task, whenever a golden/scenario is recorded or changed, whenever a bug-ledger entry is added, and before every commit.
- At each checkpoint it inspects the actual diff and worktree itself (not a summary) and may stop the work: any finding marked
  BLOCKING must be resolved before work continues.
- Before every commit it decides whether the commit needs an additional independent review loop (the CLAUDE.md review loop with a
  fresh reviewer until APPROVED). Its decision and reason are recorded in the commit's checkpoint note in
  `docs/migration/review-log.md`.
- It is separate from the gatekeeper (§7.1) so that divergence approval stays independent from day-to-day review.
- Limitation: agents cannot observe work continuously or interrupt mid-step; "watching" means mandatory checkpoints. Long tasks are
  therefore split so that checkpoints occur at least once per plan task.

## 8. Phase 3 — bugs (after the parity tag)
- Bug ledger `BUGS.md`: every known JS bug found during phases 1–2 is logged immediately when found (id, description, scenario,
  doc reference), but **not fixed** before the tag.
- After the tag, each fix is one focused commit: implementation change + golden update + ledger entry marked fixed + changelog line
  ("Behaviour change vs mergeable 2.17.3"). Goldens changed in phase 3 carry the ledger id.
- Goal of phase 3: full compliance with the (ported) documentation. Where docs and behaviour disagreed, the ledger states which
  one was declared correct.

## 9. Risks
- Concurrency/order nondeterminism in JS making goldens flaky → multiset comparison + double-recording stability check.
- Hidden JS loose-typing behaviour (truthiness, `==`, implicit string conversion) in config handling → coverage gate + fuzzing.
- Handlebars and glob semantics gaps → corpora + divergence chapter.
- Scenario volume (likely several hundred) → parallel execution, shared payload fixtures.

## 10. Decisions made by the designer (open to correction)
- Logs are not part of the parity contract (structure kept similar, not identical).
- The gatekeeper is first started when the first non-pre-approved difference is proposed (nothing to judge before that).
- Fresh SUT process per scenario.
- AGPL-3.0-only license for the port.
- Classic projects ported faithfully; Projects v2 in phase 3.
- Parity tag name `parity-2.17.3`; Rust crate versioning starts at 3.0.0 (ASSUMPTION: a major bump signals the runtime change).

## 11. Left to the builder
- Choice between `wiremock` and `httpmock`; exact scenario YAML schema; exact normalization rules (listed in one file).
- Module layout inside crates; how validators/filters/actions are modelled (trait objects vs enums), as long as §2 anti-goals hold.
- Proptest generator design.
