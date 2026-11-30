# Phase-2 carries

Items phase 1 leaves for the phase-2 plan, each with its source. Collected at the phase-1 checkpoint (pair reviewer) and from the gatekeeper's phase-1 exit rulings (`divergence-decisions.md`). The phase-2 plan takes each item over or records why it drops it.

## Design corrections
- Done (phase 2a Task 1): GitHub client: a thin reqwest client with its own serde models replaces octocrab, whose typed models depend on chrono (RUSTSEC-2026-0543, unmaintained); amend design §6.1 and §6.2. Source: user decision 2026-11-26, checkpoint 16.
- Done (phase 2a Task 1): YAML: the §6.2 YAML row is wrong. The port reproduces js-yaml 3.14.1 for the pull-request, organisation and settings files and js-yaml 4.1.0 (Probot's config plugin) for the default-branch config; the `yaml` and `yaml-probot` corpora are the spec. Source: checkpoint 40, BUG-061.
- Done (phase 2a Task 1): Webhook proxy: the port has none; design §6.1's scope changes. The ported docs say `WEBHOOK_PROXY_URL` is accepted and ignored, that a JS image built with `smee-client` installed behaves differently and is out of scope, and point to an external proxy; a Rust warning log is optional. Source: user decision 2026-11-27, gatekeeper ruling D.

## Rust SUT and runner
- Topology: the Rust SUT runs in the relay topology, Jira reached on port 80 and `JIRA_HOST` without a port; Rust SUT isolation (no egress) is still to be built. Source: plan Task 2 decision note and Global Constraints, BUG-010, checkpoint 22a.
- Test clock: the Rust test clock needs the "advance" semantics of the JS preload's fake timers. Source: plan Task 2 (preload contract).
- The runner's Rust arm skips without checking that a binary exists, and `undefined: true` runs of the port can fail before comparison on the unmatched-request or stub-sequence guard. Source: Task 7 review (checkpoint 9).
- Failure messages of the runner lack the SUT's logs. Source: Task 7 review (checkpoint 9).
- The `docker-tests` step (`cargo test -p harness -- --ignored`, one libtest thread per CPU) has no concurrency cap of its own; `RUST_TEST_THREADS` works there. Source: Task 18d.
- `MERGEABLE_JOBS` (default 4) is a fixed cap that does not follow Docker's memory; a much smaller Docker VM needs it lowered by hand. Source: Task 18d.
- Retry and throttling: spec §2 (also `divergence-gatekeeper.md`) excludes retry and throttle traffic from comparison, but the harness only implements that on the JS side, by turning Octokit's retry and throttling off (`harness/js-sut/run.cjs` `HarnessOctokit`, `harness/js-sut/README.md` "Harness interventions", design §5.6). The Rust SUT needs a documented test-mode switch that disables its retries and throttling the same way, with a docker test like `js_sut_octokit_throttling_and_retry_are_disabled`. Without it, about 30 scenarios that stub a retryable 5xx GitHub response (the `github/api/*_error_rethrown` scenarios, `actions/comment/post_failure_crash`, `actions/close/write_failure_crash`, `actions/labels/mode_add_write_failure_crash`, `actions/merge/check_if_merged_error_crash`) and `actions/merge/not_mergeable_crash`, which stubs a 405 that @octokit/plugin-retry also retries, would show extra requests; throttled writes (spaced by about 1 s) would arrive after the 300 ms quiet window and be cut from the recording. A gatekeeper-approved rule that collapses retry copies is the alternative. Source: final review 2026-11-29 (Important 1).
- Retry follow-ups from phase 2a Task 7 (checkpoint 56, `review-log.md`):
  - Task 9 passes `config.retry` to `GitHub::new` and adds the docker test that a stubbed 502 is requested once by the Rust SUT; `rust_sut_retry_and_throttling_are_disabled` checks only the startup line until then.
  - A 401 stub on an installation route retries without end under the frozen clock, in both SUTs: auth-app 6.0.4 retries a 401 while the token is under 5 s old by `Date`, which the harness freezes. The recorder must refuse such a stub, or the limitation is documented in the scenario format.
  - auth-app's one retry of an app-JWT request after a clock-skew 401 (`hook`, requiresAppAuth routes) goes to the task that adds app-level requests (such as `GET /app/installations` for the scheduler); the token request does not get it.
  - GraphQL: plugin-throttling's GraphQL handling (write group, `RATE_LIMITED` errors, retry on any status but 401) and plugin-retry's retry of "Something went wrong while executing your query" go to the task that adds GraphQL requests.
- Relay drop check: `ListenDrops` covers the relay's listeners on the SUT side only; the relay→host hop to the fakes is not checked. ASSUMPTION (unverified): no connections are dropped there at the burst sizes seen so far. Source: checkpoint 49 (`review-log.md`).
- Quiet window: the 300 ms window (`DEFAULT_SETTLE`) remains a risk for unawaited work on an overloaded host, and a port with different timing changes when that work runs. Source: checkpoint 49 (`review-log.md`).

## Parity behaviour the port must implement
- Request paths: the port reproduces Octokit's RFC 6570 encoding of every `{param}` before any contents fetch. Source: decision 1.
- Crash policy: the Rust webhook response for a crashing delivery is fixed in code and documented (decision 2 C3). The differences entry covers the JS restart (cold caches, repeated startup traffic), the in-flight deliveries JS loses, the Rust response, the triggering bug with a minimal example, and that the crash stops the JS hourly scheduler interval until the restart while Rust keeps it running. Source: decision 2 C3 and C7, ruling B.
- Header strings: `accept` and `content-type` are compared verbatim, so the port must send Octokit's exact default strings (`application/vnd.github.v3+json`, `application/json; charset=utf-8`) on every request; that is client-library fidelity (only the `raw` accept carries behaviour), so the phase-2 plan adopts it consciously or takes a narrow rule to the gatekeeper. Source: final review 2026-11-29.
- Racy read: the differences entry states that JS makes the `removeErrorComments` read 0 or 1 times and Rust always makes it. Source: decision 3.
- Differences-chapter backlog, each entry with a gatekeeper approval (design §6.5): handler errors answer 500 with `{"error": <message>}` (checkpoint 31); BUG-030, the `CACHE_MEMORY_MAX` startup crash (checkpoint 34); the Jira port (BUG-010); NaN gauges (BUG-031, checkpoint 35).
- Environment reads: every environment read in the later plans (2b to 2d) goes through the `.env`-layered lookup built in `main.rs`, as `dotenv.config()` fills `process.env` before Probot reads it. `MERGEABLE_TEST_NOW` is the exception in the JS SUT: its preload reads it before Probot's `dotenv.config()`, so the Rust `test-hooks` build reading it through the same lookup (and so from `.env`) is a test-only extension, not parity. Source: checkpoint 52.
- JWT `iss`: Task 6 writes the `iss` claim from the `f64` `app_id` as JavaScript formats numbers (`42`, not `42.0`; `APP_ID=0x2A` and `APP_ID=4.2e1` both give `42`). Source: checkpoint 52.

## Fuzzing
- Grammar: extend it beyond the pull_request world (issues, check_suite, status and schedule events; Jira, teams, CODEOWNERS) and compare the port through `Side::Port`. Source: checkpoint 41.
- Determinism of multi-trigger worlds: the JS-vs-JS fuzz proof covers only the pull_request world (no ticks, several deliveries, Redis or Jira); for those the evidence is the double `record --check` alone until the grammar above is extended. Source: final review 2026-11-29.
- Scheduled fuzz CI job required by design §6.4.
- Crash cases: diff-fuzz refuses a crashing case, and the run fails unless the crash maps to a pinned cause (ruling C, conditions 1 and 2). Comparing crash cases JS against Rust is NOT approved: it would tolerate the undeclared racy cleanup GET, which decision 3 does not allow, and needs its own gatekeeper proposal. Source: gatekeeper ruling C (condition 4).
- Re-run the pull_request crash cases that phase 1 cannot record (seed 20261127: 0.37, 1.1, 3.65 and 3.84 for BUG-003; 2.176 for BUG-012). Comparing them directly needs a separate amendment of decision 3. Source: gatekeeper ruling B.

## Comparison gaps
- Trigger attribution: each golden is one multiset across all triggers (`observe.rs` `Entry.trigger` is not in `expected.rs` `ExpectedRequest`), so which delivery or tick caused a request is not compared; adding it needs a full re-record, so decide at phase-2 start. Source: final review 2026-11-29.
- Cross-kind placeholders: at an error site a golden `<js-error>` accepts an actual `<octokit-error>` or any other non-mergeable text (`compare.rs` `is_runtime_error_message`), so a changed error class goes unnoticed; distinguishing them needs a gatekeeper proposal. Source: final review 2026-11-29.
- Greedy matching: with placeholder wildcards, `compare.rs` `bind_equal` binds first-match and can pair a wildcard golden request with the actual request meant for an exact twin, reporting a false mismatch (fails closed; identical-path error-site requests only). Source: final review 2026-11-29.

## Deferred harness minors: carry or drop
From the realistic-fixtures follow-up (checkpoint 16) and the plan amendment after Task 10.2:
- Ref not percent-encoded in the URLs of a contents response (`url`, `html_url`, `download_url`, `harness/src/observe.rs` `file_response`): drop. The URLs only decorate the stub body; mergeable reads the file's `content`, never these URLs.
- `DEFAULT_REF` `master` in those URLs when the request names no ref: drop, same reason.
- Fixed blob `sha` in the contents response: drop. mergeable never reads it (it passes head shas from the payload as `ref`).
- `avatar_url` keeps the fixture template's id, and URLs are rewritten by a digit-replacement heuristic: drop. Decoration only; mergeable reads no avatar or user URL.
- An explicit user id that clashes with another login is replaced by a free id instead of failing: drop. The served body is recorded into the golden and served the same way to the port, so no comparison is weakened; only a scenario author's intent can be silently changed.
- A stub preset's retryable-response check runs before fixture resolution: drop. The two presets (`harness/fixtures/stubsets`) serve no retryable or rate-limited response, so the order changes nothing today; scenario stubs are checked after resolution. Revisit when a preset gets such a response.
- A `user(login)` payload helper: drop. Authoring convenience; payloads spell users out.
- `record --filter` without brace patterns: drop. Running per directory or per name works.
