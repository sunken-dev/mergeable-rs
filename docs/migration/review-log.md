# Review log

Pair-reviewer checkpoint decisions (design §7.2), newest last.

## Checkpoint 1 — design doc commit
- Findings: 2 MAJOR (scheduler/test.js missing from traceability; no proof the comparison logic works) and 8 MINOR; all resolved in the design before commit, except m8 (local reference checkout has a modified package-lock.json), which is handled when the pinned submodule is added.
- REVIEW-LOOP: NOT REQUIRED — documentation only, no code, goldens, CI or security-sensitive changes.
- Verdict: CONTINUE

## Checkpoint 2 — phase-1 harness plan (+ design alignment)
- Findings: 1 BLOCKING (300 ms settle window vs Probot 13 throttling/retry and frozen clock → missed requests), 6 MAJOR (/api/v3 prefix, header contract undecided, test.each traceability count, default SUT contradicting design, no-internet not enforced, container→fake reachability on Linux), 8 MINOR. All resolved in the plan; design §5.6/§6.4 aligned.
- REVIEW-LOOP: REQUIRED — the plan fixes the comparison/normalization/quiescence contract and CI gates.
- Review loop round 1: CHANGES REQUESTED — 1 BLOCKING (SUT port cannot be published from an internal-only network), 5 MAJOR (host views vs relay, auth headers dropped, fake-timers single install / tick advances clock, optional now, single canary), 7 MINOR. All resolved in the plan.
- Review loop round 2: CHANGES REQUESTED — 1 MAJOR (app JWT verbatim in goldens), 3 MINOR (npm pinning contradiction, fixed container names, stale task refs). All resolved.
- Verdict after fixes: pending review loop round 3 (result in commit body).

## Checkpoint 3 — Task 1: workspace bootstrap
- Task review: approved after 1 fix round (with-js steps deferred until they exist, spawn errors printed, deny warnings silenced). LICENSE verified identical to the reference.
- Pair reviewer: 4 MINOR (with-js silently green, missing_docs lint, --locked, process reminders); fixed.
- REVIEW-LOOP: REQUIRED (CI gate) — the read-only task reviewer re-reviews the complete staged set including this entry; result in commit body.

## Checkpoint 4 — Task 2: pinned reference and Node 20 SUT image
- Task review: 1 CRITICAL (Octokit throttling stayed on: Probot's throttle options replaced `{enabled: false}`), 2 IMPORTANT (test-key init race, coverage volume missing); fixed with function-form Octokit defaults plus a timing test, serialized key publishing, and a named coverage volume. Re-review: all addressed.
- Local evidence: image built with BuildKit secrets (npmrc env references expanded in memory); docker tests pass on macOS/colima.
- Pair reviewer: 0 BLOCKING, 2 MAJOR (CI never ran on non-main branches; consequence of disabled retry/throttling for goldens undocumented), 4 MINOR. Fixed: CI runs on every push and on manual dispatch; js-sut README states the scenario rule (no retryable or rate-limited response followed by a different response for the same matcher), enforced by the scenario loader and fakes in Tasks 3/4; `Container::stop()` documents the SIGTERM wait. Remaining minors are tracked for Task 5 and the final review.
- Open: the Linux `harness-js` CI job has not run yet (the repository has no remote).
- REVIEW-LOOP: REQUIRED — parity-relevant SUT behaviour and build credential handling; the task reviewer re-reviews the complete staged set including this entry; result in commit body.

## Checkpoint 5 — Task 3: scenario schema and loader
- Task review: approved, no Critical/Important findings. Minors tracked: TDD red step skipped (disclosed; tests pin the contract), golden round-trip with awkward strings to be made a permanent test in Task 7, loader heuristics fail closed.
- Pair reviewer: 0 BLOCKING, 1 MAJOR (golden had no place for requests to the fake web host, so the size validator's `diff_url` fetch would never be compared), 3 MINOR. Fixed: `Expected.web_requests`; the retryable-then-different rule applies to GitHub stubs only (Jira and web clients have no retry layer); `write_expected` writes atomically. Carried to Task 4: raw serving of non-JSON stub bodies.
- REVIEW-LOOP: REQUIRED — the golden format and stub validation decide what goldens mean; the task reviewer re-reviews the complete staged set including this entry; result in commit body.

## Checkpoint 6 — Task 4: fake GitHub, Jira and web hosts
- Task review: approved, no Critical/Important findings. Minors tracked for the final review (duplicated wrapper code, test gaps, 0.0.0.0 bind note); TDD red step skipped again, so later tasks must show the failing run.
- Pair reviewer: 0 BLOCKING, 1 MAJOR (every installation got the same token, so the installation a request acts as was invisible in goldens), 5 MINOR. Fixed: per-installation tokens `harness-installation-token-<id>` (Task 6 normalizes them to `token <installation-token:<id>>`); a scenario stub can override the token endpoint (still auth traffic). Not changed: the duplicate base64 crate stays, since most dependencies use 0.23 and only wiremock uses 0.22. Carried to Task 6: path percent-encoding and repeated query names.
- REVIEW-LOOP: REQUIRED — the fakes decide what is recorded and how traffic is classified; the task reviewer re-reviews the complete staged set including this entry; result in commit body.

## Checkpoint 7 — Task 5: webhook delivery, JS SUT launcher and quiescence wait
- Task review: approved, no Critical/Important findings. Minors tracked for the final review: the stale-resource sweep swallows errors, and there is no explicit teardown test.
- Pair reviewer: 0 BLOCKING, 1 MAJOR (nothing detected that the JS app had died, so a crash after the delivery response would be recorded as fewer requests), 2 MINOR. Fixed: `RunningSut::exited()` is checked after a failed delivery and must be checked after every quiescence wait (contract for run orchestration, Task 7); `Expected.sut_exited` records it; the ping wait fails fast on exit and requires a 2xx; a docker test covers a crash. The wrong doc comment is corrected, and the timing bound is loosened to 5 s (throttled writes would exceed it).
- JS bug found (goes to BUGS.md in Task 9): `lib/actions/comment.js` `afterValidate` neither returns nor awaits the `commentables.map` promises, so a failed comment write (for example HTTP 500) is an unhandled rejection that ends the Node 20 process.
- REVIEW-LOOP: REQUIRED — the quiescence contract decides every golden, and webhook signing is security-relevant; the task reviewer re-reviews the complete staged set including this entry; result in commit body.

## Checkpoint 8 — Task 6: normalization rules and golden comparison
- Task review: approved, no Critical/Important findings. Minors tracked for the final review: V8 phrase matching uses substring search; out-of-range ordering indices are skipped; canary test naming.
- Divergence gatekeeper, decision 1: the proposed `decoded_path` rule (compare percent-decoded request paths) was REJECTED. Octokit fills `{param}` per RFC 6570 (everything except `A-Za-z0-9-._~` becomes `%XX`, including `/`), which is deterministic and reproducible in Rust. Decoding would hide real differences (`/labels/a%2Fb` vs `/labels/a/b`, double encoding). Raw paths are compared; the Rust app must reproduce the encoding; a scenario with special characters in a contents path or label name is required (Tasks 10–14). The rule's tests, never committed, were replaced by a test proving that encoded and raw paths differ.
- Pair reviewer: 0 BLOCKING, 1 MAJOR (a golden `<js-error>` could only match V8 text, so the Rust app's own message at the same place could never compare equal, contrary to design §5.4), 3 MINOR. Fixed: at the known error sites a golden `<js-error>` matches any one-line message except mergeable-authored text; the yaml-error rule leaves text unmasked when no end marker is found. Controller ruling under §5.4 and §2: V8 error class names used as descriptions at error sites become `<js-error>` (plain `Error` stays exact), and the `Internal error!` stack frames become `<js-stack>`. App JWTs after a scheduler tick are carried to Task 13.
- REVIEW-LOOP: REQUIRED — this is the comparison core; the task reviewer re-reviews the complete staged set including this entry; result in commit body.

## Checkpoint 9 — Task 7: recorder, runner and first golden
- Task review: approved, no Critical/Important findings. Minors tracked: failure errors lack SUT logs, coverage of failing runs is lost, the Rust runner arm always skips.
- Pair reviewer: 0 BLOCKING, 1 MAJOR (no defined golden or comparison policy for scenarios where the JS app crashes; `undefined: true` not implemented), 4 MINOR. Stability verified: `record --check` 3 times sequentially and 6 times concurrently, golden unchanged.
- Divergence gatekeeper, decision 2 (crash policy): APPROVED with conditions — the port makes exactly the requests JS made before the crash, does not finish that delivery's remaining work, and neither exits nor panics; `<sut-exited>` delivery marker; nothing after the crashing trigger; five identical recordings; bug id required.
- Divergence gatekeeper, decision 3 (racy reads): the `removeErrorComments` read races with the exit, so crashing scenarios declare such reads (`racy_reads`, GET/HEAD to GitHub, min/max, code reference) and comparison checks the range; inferring races from run variance was rejected.
- Fixed in this commit: crash marker, refusal of triggers after a crash, five-run recording, `racy_reads`, `undefined: true` comparison (no exit, no GitHub non-GET/HEAD, no Jira/web writes), panic detection in SUT logs, a guard against multi-response stubs served concurrently within one trigger, and `--with-js` no longer repeats `record --check` through the test runner. Known gap: crashing scenarios with the scheduler enabled are refused.
- REVIEW-LOOP: REQUIRED — the recorder and runner decide every golden; the task reviewer re-reviews the complete staged set including this entry; result in commit body. Decisions 2–3 are written into the design and `divergence-decisions.md` in a separate commit.

## Checkpoint 10 — gatekeeper decisions 1–3 recorded in the design and decisions log
- Pair reviewer: 0 BLOCKING, 0 MAJOR, 4 MINOR; fixed: one definition of `undefined: true` in §5.4, "identical apart from declared `racy_reads`", the optional racy-read query stated (the gatekeeper confirms it at the first crash golden). The gatekeeper brief file follows in Task 9.
- REVIEW-LOOP: NOT REQUIRED — documentation only, recording decisions already made about reviewed code.

## Checkpoint 11 — Task 8: JS coverage gate
- Task review: approved, no Critical/Important findings. Minors tracked: entries are only lines starting with `- `, duplicate docker helper, the gate itself needs Docker to test.
- Pair reviewer: 0 BLOCKING, 1 MAJOR (the gate passed if c8's report listed no files), 1 MINOR (the justifications file claimed crash scenarios produce no coverage; disproved in the image). Fixed: the gate compares the report's file set with the reference's `index.js`, `scheduler/index.js` and `lib/**/*.js` in both directions; the doc states that only failing runs contribute nothing; a docker test shows a crashing scenario leaves coverage. The gate runs in the `harness-js` CI job from Task 18.
- REVIEW-LOOP: REQUIRED — phase-1 exit gate; the task reviewer re-reviews the complete staged set including this entry; result in commit body.

## Checkpoint 12 — Task 9: bug ledger and gatekeeper brief
- Task review: approved, no Critical/Important findings; minors fixed (BUG-002 kind field, BUG-003 documentation citation).
- Pair reviewer: 0 BLOCKING, 0 MAJOR, 4 MINOR; verified the brief's copy of design §2 and §5.4 is exact and the bug entries match the reference. Fixed: the brief makes earlier decisions binding precedent; BUG-003 cites `docs/changelog.rst:110`, limits lost work to work still pending at exit, and links the racing `removeErrorComments` read to decision 3.
- REVIEW-LOOP: NOT REQUIRED — documentation only, checked against the reference by the pair reviewer.

## Checkpoint 13 — recorder runs every scenario at least twice
- Change: every scenario is recorded twice; any exit or difference escalates to five runs; a crash in only some runs is refused as not reproducible. Recording, `--check` and the coverage gate take twice as long; a crash first appearing after two agreeing surviving runs is still missed (Task 18's double `record --check` narrows that).
- Task 7 reviewer: approved; minors (cost in the commit body, test naming).
- Pair reviewer: 0 BLOCKING, 0 MAJOR, 3 MINOR (Task 18 relies on the double check; coverage gate needs `--jobs` before bulk scenarios; fixture naming).
- REVIEW-LOOP: REQUIRED — changes how every golden is recorded; the Task 7 reviewer confirms the staged set including this entry.

## Checkpoint 14 — coverage gate `--jobs`
- Task 8 reviewer: approved. Pair reviewer: 0 BLOCKING, 0 MAJOR, 1 MINOR (Task 18 passes `--jobs` in CI).
- REVIEW-LOOP: NOT REQUIRED — flag passthrough with tests; no change to what the gate decides.

## Checkpoint 15 — Task 10.1: validator option processor scenarios
- Task review: needs fixes — wrong `TRACEABILITY.md` names for the `max` tests with two scenarios unreferenced, a golden containing Node's module-resolution text and require stack, and the missing `team` option module not logged. Fixed; BUG-005 (`team` listed as supported without a module) and BUG-006 (`no_empty` accepts `[1]`) added; `missing_module` leaves this commit until the normalizer recognises Node module-resolution text (design §5.4 runtime text). Re-review: approved.
- Pair reviewer: 0 BLOCKING, 1 MAJOR (stubbed GitHub responses are unrealistic — check-run create answers `200 {"id":4}` — and the boilerplate would spread to hundreds of scenarios), 3 MINOR. The MAJOR is resolved in a follow-up commit before Task 10.2 (shared realistic response fixtures, this slice retrofitted with goldens unchanged); 10.2 is blocked on it. `max` integer-input tests are "unreachable through the app" and go to the coverage justifications.
- REVIEW-LOOP: REQUIRED — new goldens; the task reviewer confirms the staged set including this entry; result in commit body.

## Checkpoint 16 — realistic GitHub response fixtures and stub presets
- Resolves checkpoint 15's MAJOR: stub responses use realistic fixtures (201 for creates) checked against GitHub's own API description (rest-api-description @36dd877, GHES 3.23 and api.github.com, MIT); presets remove the shared boilerplate; all 71 existing goldens are unchanged (verified byte-identical and by `record --check`).
- octocrab was tried for the realism check, but `cargo deny` fails on RUSTSEC-2026-0543 (chrono unmaintained since 2026-09-14, no fixed version), so it was removed rather than ignored; fixtures are validated with `jsonschema` instead.
- Task review: needs fixes — list items built from one fixture element shared ids, urls and values GitHub never sends. Fixed: distinct ids/node_ids/shas per element, neutral templates, a check over every scenario, schema validation of every resolved fixture body with named exceptions.
- Pair reviewer: 0 BLOCKING; 1 MAJOR on the design, not this commit — design §6.2's octocrab carries the chrono advisory into the port; open design decision for the user before the phase-2 plan.
- REVIEW-LOOP: REQUIRED — stub resolution decides every golden; the task reviewer re-reviews the complete staged set including this entry; result in commit body.

## Checkpoint 17 — Node module-resolution text and and/or error items
- Change: `node_module_error` masks Node's "Cannot find module … Require stack" at mergeable's error sites (design §5.4 runtime text, controller ruling); V8 masking extended to and/or error items; `missing_module` scenario added (BUG-005); all other goldens unchanged.
- Task 6 reviewer: approved; minor: "Error occurred: " added to the mergeable-authored list.
- Pair reviewer: 0 BLOCKING, 1 MAJOR (`missing_module` still had the pre-fixture stubs); fixed with the preset, and the loader now rejects a successful check-run create/update stub without `body_fixture`.
- REVIEW-LOOP: REQUIRED — normalization and comparison logic plus a new golden; the Task 6 reviewer confirms the staged set including this entry.

## Checkpoint 18 — Task 10.2: title, description, label, milestone, assignee and ref validator scenarios
- 72 scenarios with an `issues.get` fixture (schemas for GHES 3.23 and api.github.com); no new JS bugs.
- Task review: needs fixes — 12 baseRef `check_suite`/`status` tests were marked "not observable" although the merge action shows their result; the gatekeeper's path-encoding condition (decision 1) is not met by label listings. Rulings: the 12 tests are deferred to Task 12 (merge action with `check_suite`/`status` payloads); the path-encoding condition is owned by Task 12 (labels action request paths such as `DELETE …/labels/{name}`) and Task 13 (`CONFIG_PATH` with special characters). Misleading names fixed. Re-review: approved.
- Pair reviewer: 0 BLOCKING, 0 MAJOR, 4 MINOR — the open items become plan checklist items for Tasks 12, 13 and 18 (`deferred:` rows count as incomplete at the phase-1 exit); user-object boilerplate and recorder brace filters are follow-ups.
- REVIEW-LOOP: REQUIRED — 72 new goldens; the task reviewer confirms the staged set including this entry.

## Checkpoint 19 — plan amendment: carried items for Tasks 12, 13 and 18
- Pair reviewer: 0 BLOCKING, 0 MAJOR, 1 MINOR (the GitHub-client decision must be in the plan, not only here); fixed in Task 18 Step 7.
- REVIEW-LOOP: NOT REQUIRED — plan text only.

## Checkpoint 20a — fake response headers and the action-error comment site (harness part of Task 10.3)
- `{{fake_server}}` in a stub response header becomes the URL the client used to reach the fake, so paginated stubs can send a `Link` header the JS app follows through the relay (JS paginates reviews via `octokit.paginate`, `lib/github/api.js:467`).
- The action-error comment (`processWorkflow.js:138-145`, `err.toString()` after "Error Details") is now a §5.4 error site: a V8 error there becomes `<js-error>`, and a golden placeholder matches the port's own one-line message but never mergeable-authored text.
- Task review (10.3 reviewer) approved the header change; pair reviewer: CONTINUE for this commit, and the error-site rule was its BLOCKING finding against the scenario commit (two BUG-007 goldens recorded raw V8 text there).
- REVIEW-LOOP: REQUIRED — changes how fakes answer and what goldens compare; the Task 6 reviewer reviews this commit's exact set. Verified to pass `cargo xtask ci` on its own in a separate worktree.

## Checkpoint 20 — Task 10.3: author, approvals, owners, teams and assignees validator scenarios
- 89 scenarios; new fixtures (team members, team membership, compare commits, create comment) with schemas for GHES 3.23 and api.github.com.
- JS bugs: BUG-007 (`teams.js:52` passes the event context to `consolidateResult`, so a failing `team` option throws a TypeError and the action-error comment is posted instead of a completed check run); BUG-008 (CODEOWNERS team owners are never expanded to members).
- Task review: needs fixes — owners scenarios used compare-commits filenames with a leading slash, which GitHub never sends; fixed with repo-relative paths (conclusions unchanged). The controller found that JS paginates reviews, so the "more than 30 reviews" scenario serves two pages with a `Link` header (harness support in 41a666e). Re-review: approved.
- Pair reviewer: BLOCKING — the two BUG-007 goldens recorded raw V8 text in the action-error comment; resolved by the error site in 41a666e and re-recording those two scenarios (one line each). Minor: later slices must paginate list stubs above 30 items.
- REVIEW-LOOP: REQUIRED — 89 goldens; the task reviewer confirms the final staged set including this entry.

## Checkpoint 21 — Task 10.4: age, stale, comment, commit, contents, changeset, project and dependent (fixtures commit + scenarios commit)
- Fixtures commit: `pulls.get`, `pulls.list-commits` and classic Projects fixtures; `cargo xtask github-schemas` can take an operation from a specific description, and the classic Projects schemas come from GHES 3.16 (operation ids `projects-classic/*`, design §6.3 target GHES < 3.17). Verified to pass `cargo xtask ci` on its own.
- Scenarios commit: 90 scenarios; BUG-009 (lastComment, contents and changeset delete `comment_author`/`files` from the settings object, so the check run's Settings line omits them); BUG-004 extended; age boundary scenarios pin the duration-based threshold (exactly 24 h passes, 23 h 59 m fails, across midnight fails).
- stale's 13 tests (20 cases with `test.each`) are deferred to Task 14: the validator only runs on `schedule.repository` (controller ruling; plan item follows).
- Task review: needs fixes (stale ownership and `test.each` rows, BUG-009 changeset scenario, a missing traceability link, stale doc comments) — all fixed, approved after four rounds.
- Pair reviewer: 0 BLOCKING, 1 MAJOR (the classic Projects schemas were wrongly declared absent; they exist under renamed ids in GHES 3.16) — fixed; minors fixed.
- REVIEW-LOOP: REQUIRED for both commits — the task reviewer confirms the complete staged set including this entry.

## Checkpoint 21b — plan item for the deferred stale tests
- Task 14 gains the `stale.test.js` scenarios deferred from Task 10.4.
- REVIEW-LOOP: NOT REQUIRED — plan text only (pair reviewer, checkpoint 21).

## Checkpoint 22a — Jira through the relay on port 80 and fake-web payload URLs (harness part of Task 10.5)
- jira-client takes no port (`lib/validators/options_processor/options/jira.js:54-59`) and formats `relay:8081` as `http://[relay:8081]/`, so the relay serves Jira on port 80 and the JS base environment sets `JIRA_HOST=relay`, `JIRA_PROTOCOL=http`; the plan records that the Rust SUT must reach the fake Jira the same way (decided in the phase-2 plan). Payloads can reference `{{fake_web}}` (`diff_url`). Base URLs are replaced only as a whole authority.
- Task review: approved. Pair reviewer: 0 BLOCKING, 1 MAJOR (the port limitation is a JS bug and a phase-2 constraint) — documented here and in the plan; the bug entry lands with the scenarios.
- Verified: passes `cargo xtask ci` on its own; `cargo xtask ci --with-js` exit 0 on the full set (386 scenarios unchanged).
- REVIEW-LOOP: REQUIRED — network contract, payload building and a normalization rule; the task reviewer confirms this commit's exact set including this entry.

## Checkpoint 22b — "Unsupported validator" runtime text (normalizer part of Task 10.5)
- The logical validators render "Unsupported validator " (mergeable-authored, kept exact) followed by Node's module-resolution error (`logicalConnectiveValidatorProcessor.js:30-38`); the Node part becomes `<js-error>` (design §5.4, controller ruling, same class as checkpoint 17) and matches the port's own one-line message. All other goldens unchanged (record --check over 390 scenarios).
- REVIEW-LOOP: REQUIRED — normalization and comparison logic; the Task 6 reviewer reviews this commit's exact set including this entry. Verified to pass `cargo xtask ci` on its own.

## Checkpoint 22 — Task 10.5: size, jira, and, or, not and validator base scenarios
- 66 scenarios (including the three "unsupported classes" scenarios that use the 22b masking). BUG-002 classified operational: the size validator fetches `diff_url` with only `accept: */*` and passes silently on a 404 (private-repository consequence marked as inference). BUG-010 (operational): `JIRA_HOST` cannot carry a port.
- Task review: needs fixes (pending rows, mixed harness and scenario changes, `--with-js` not run) — resolved by the split into 74bd9e3 (harness), 4575f15 (masking) and this commit; `cargo xtask ci --with-js` exit 0.
- Pair reviewer: MAJOR (Jira port limitation) resolved with BUG-010 and the plan note; Task 11 must extend the masking to "Unsupported filter " when a scenario reaches it.
- REVIEW-LOOP: REQUIRED — 66 goldens; the task reviewer confirms the staged set including this entry.

## Checkpoint 23 — Task 11: filter scenarios
- 85 scenarios for the and, or, not, baseRef, author, repository and payload filters and the filter base; `repos.get-all-topics` fixture committed separately (399cf85, data only). Filter outcomes are observable by status only (`processWorkflow.js:84-95`): fail skips the rule, pass and error run it; error scenarios wrap the filter in `and` with a failing sibling.
- BUG-011: a filter that errors neither skips the rule nor is reported.
- Task review: approved; minors (TRACEABILITY header defines the row labels and the status-only observation) fixed.
- Pair reviewer: 0 BLOCKING, 0 MAJOR; the `Invalid Filters` path (`processWorkflow.js:47-79`) and the three `Filter#isEventSupported` tests go to Task 13.
- REVIEW-LOOP: REQUIRED for the scenarios (task reviewer confirms the staged set including this entry); NOT REQUIRED for the fixture commit.

## Checkpoint 23b — plan items from Task 11
- Task 13 gains the three `Filter#isEventSupported` tests and the `Invalid Filters` error site. REVIEW-LOOP: NOT REQUIRED — plan text only.

## Checkpoint 24a — racy reads carry the full request and count only extras (decision 3 amendment)
- Gatekeeper amended decision 3 after the first crash golden: a racy read is a complete request (query required, headers) and its range counts only copies beyond those matched by `expected.requests`; deterministic copies (declared `floor`, never inferred from the runs) stay ordinary golden requests, and only they get a derived "before the failing write" ordering constraint; the recorder refuses runs outside floor+min..floor+max or with a violated ordering. Recorder, loader and comparison implement it; self-tests cover a different query/header, a missing pre-write read (ordering mismatch), too many extras and a missing read.
- Verified: passes `cargo xtask ci` on its own; `record --check` over all 510 scenarios unchanged except the new crash scenario (committed with Task 12.1).
- REVIEW-LOOP: REQUIRED — recording and comparison logic; the Task 7 reviewer reviews this commit's exact set including this entry and the decisions-log amendment.

## Checkpoint 24 — Task 12.1: checks, comment, action base and annotation scenarios
- 35 scenarios; six schedule-only tests deferred to Task 14; two "undefined event" tests not observable (mock-only context).
- First crash golden: `actions/comment/post_failure_crash` (BUG-003) under decisions 2 and 3 as amended (racy read with `floor: 1` for the comment action's awaited GET, extra 0–1 for `removeErrorComments`, ordering before the failing POST; implemented in 25b3b7f).
- Decision 2 C6, pair reviewer's code reading: the crashing delivery's only write is the failing comment POST (`comment.js:7-10` awaits the list GET and an empty-list delete step before the POST; `processWorkflow.js:136-162` sees no error and only reads comments again); no check-run, no other action, no scheduler.
- Task review: approved; minors fixed (notes on the uncovered unknown validator/filter summary, `processWorkflow.js:19-35, 45-60` — a §5.4 site masked in a follow-up commit).
- REVIEW-LOOP: REQUIRED — 35 goldens including a crash golden; the task reviewer confirms the staged set including this entry.

## Checkpoint 25 — "have thrown" summaries (normalizer) and unknown validator/filter scenarios
- Normalizer: a check-run summary that is "Error: <Filters|Validators|Actions> have thrown " plus Node's module-resolution error (`register.js:51-61`, posted by `processWorkflow.js:19-35`) masks only the Node part (design §5.4 runtime text, same class as checkpoints 17 and 22b).
- Scenarios: `actions/checks/unknown_validator_check_run` and `unknown_filter_check_run` (a cancelled check run whose summary carries the placeholder); 512 scenarios re-check unchanged.
- REVIEW-LOOP: REQUIRED for both commits — the Task 6 reviewer confirms the normalizer set (including this entry), the 12.1 reviewer the scenario set.

## Checkpoint 26 — Task 12.2: labels, assign, close and request_review scenarios
- 35 scenarios (fixtures committed separately in b9a3ed3, data only). BUG-012 (labels `mode` form and close do not await their writes) verified by two crash goldens; BUG-013 (`request_review` requests non-collaborators too). Schedule-only tests deferred to Task 14.
- Decision 1 condition SATISFIED: `actions/assign/check_user_special_characters_encoded` (assignee path parameter) and `validators/contents/file_path_special_characters_encoded` (`contents/docs%2Fa%20b%23c%3Fd%20%C3%BC.md`); label names never reach a request path.
- Decision 2 C6, pair reviewer's code reading: in `actions/labels/mode_add_write_failure_crash` the only write is the unawaited `POST …/issues/49/labels` (`labels.js:69-79`, `api.js:135-146` rethrows); in `actions/close/write_failure_crash` the only write is the unawaited `PATCH …/issues/49` (`close.js:17-30`, `api.js:224-236` returns the promise un-awaited). Both race only the `removeErrorComments` GET (floor 0, extra 0–1); gatekeeper: compliant.
- Task review: approved; minors fixed (notes, neutral collaborator template, table order).
- REVIEW-LOOP: REQUIRED — 35 goldens including two crash goldens; the task reviewer confirms the staged set including this entry.

## Checkpoint 27a — webhook payload fixtures and schema tooling (Task 12.3 fixtures)
- `cargo xtask github-schemas` also vendors webhook payload schemas (`x-webhooks`); `check_suite` and `status` payload fixtures validate against them and stay consistent with `pr.payload.json` (repo, PR, head sha); `pr.payload.json` (the reference fixture, unchanged) fails the current schema only in four documented fields, asserted by a test. REST fixtures `pulls.merge`, `repos.list-pull-requests-associated-with-commit`, `search.issues-and-pull-requests`; a nullable enum already listing null keeps it once.
- Task review approved; pair reviewer: REVIEW-LOOP REQUIRED (schema tooling). Verified to pass `cargo xtask ci` on its own.

## Checkpoint 27 — Task 12.3: merge action and check_suite/status baseRef scenarios
- 28 scenarios (fixtures in b6999b3): the merge action, and the 12 baseRef `check_suite`/`status` tests deferred from Task 10.2, observed through the merge action (pass merges with `squash`, fail with `rebase`); the no-PR `check_suite` fail is not observable (smoke scenario only).
- BUG-014 (`mediaType.previews` never reaches GitHub; the port must not send `groot-preview` before the tag). BUG-015 (operational): `merge.js:69-81` runs merges unawaited, so a merge GitHub refuses (other than a "required status check" 405/409) or a failing merged-check ends the JS process.
- Decision 2 C6, pair reviewer's code reading: `actions/merge/not_mergeable_crash` — the only write is the failing `PUT …/pulls/49/merge` (405), no comment action on `status`, so no racy read; `actions/merge/check_if_merged_error_crash` — no write at all, the crash follows the failing `GET …/merge` (500), so the port must stop the delivery there without exiting.
- Task review: approved; minors fixed (not-observable row, `pr.payload.json` schema error set, table order). Carried to Task 13: the `api.test.js` rows for "mergePR/checkIfMerged that error are re-thrown" map to these scenarios.
- REVIEW-LOOP: REQUIRED — 28 goldens including two crash goldens; the task reviewer confirms the staged set including this entry.

## Checkpoint 28a — config-error summary site (normalizer part of Task 13.1)
- The invalid-configuration summary item "Github API Error occurred while fetching the config/settings file at <path> \n Error from api: <error>" (`configuration.js:202-205`, `settings.js:144-147`) is a design §5.4 site: V8 text becomes `<js-error>`, Probot's octokit-plugin-config text becomes `<config-plugin-error>`; at this site both placeholders match the port's own one-line message, never mergeable-authored text.
- Task 6 reviewer: approved; pair reviewer MAJOR (the plugin placeholder matched only itself) fixed. An assertion that a foreign library message mismatches the plugin golden was removed from the near-miss test, because matching it is now the intended behaviour.
- REVIEW-LOOP: REQUIRED; no goldens in this commit (pair reviewer's hold on golden commits until the isolation fix does not apply).

## Checkpoint 29 — harness isolation: fakes cannot bind a shadowed port, later shadows are caught at the next identity check, deliveries go through the relay
- Found during a full `record --check`: a run's installation-token POST was answered by a foreign HTTP server. Root cause reproduced: on macOS a listener on `127.0.0.1:P` (Docker/lima-forwarded ports, IDEs) shadows a fake bound to `0.0.0.0:P` with `SO_REUSEADDR`, so SUT traffic could reach another run's SUT or unrelated local services. Separately, lima's forwarding of the relay's published port stalled occasionally.
- Fix: fakes bind random ports in 61000–65535 without `SO_REUSEADDR` (a port with any listener is refused); every fake answers `/__harness/identity` with a per-run token, checked through the relay before the SUT starts and after every quiescence wait (a mismatch is a harness error, never recorded); deliveries, pings and harness HTTP calls go through `docker exec` into the run's relay (no published port); per-run webhook secret. Docker test: a forward answered by a foreign server fails the run.
- Evidence: `cargo xtask record --check --jobs 4` twice, 656 scenarios, 0 failed; existing goldens unchanged; verified to pass `cargo xtask ci` on its own.
- REVIEW-LOOP: REQUIRED — network contract and isolation; the Task 5 reviewer reviews the exact set including this entry.

## Checkpoint 28 — Task 13.1: configuration and settings scenarios
- 82 scenarios: configuration (v1, v2, environment variables, `CONFIG_PATH` with special characters, org-level config), settings, two config-error summary scenarios (masking in 2e4484c) and the project validator on an `issues` rule. All recorded and checked after the isolation fix (05137e9); the two full checks before that commit already included them (0 failures).
- JS bugs: BUG-016 (`USE_CONFIG_FROM_PULL_REQUEST=false` ignored), BUG-017 (push interceptor fails before global settings exist; inferred), BUG-018 (push never resets the settings cache), BUG-019 (PR config detection ignores `config_path`), BUG-020 (`JIRA_STRICT_SSL` always true; not observable with the plain-HTTP fake), BUG-021 (missing head-branch config throws a TypeError into the summary), BUG-022 (invalid default-branch YAML surfaces the config plugin's error text), BUG-023 (the project validator on an `issues` event dereferences `pr.head` and ends in the internal-error comment).
- Task review: needs fixes (pending row for BUG-021/022, unlogged project crash) — fixed. Pair reviewer: STOP until the isolation fix and clean full checks — resolved.
- REVIEW-LOOP: REQUIRED — 82 goldens; the task reviewer confirms the staged set including this entry; pair reviewer's BUG-023 reading: the validator runs on `issues.*` (`project.js:10-14`), reads the projects list, then `extractIssueIdsFromCards` reads `pr.head.repo` of the issue payload (`project.js:61`) and throws; `processWorkflow.js` turns it into the internal-error comment (stack masked), so the validator can never pass or fail on issues events. Not a crash: the comment POST succeeds.

## Checkpoint 30 — Task 13.2: flex, interceptors, top-level and filter follow-ups
- Payload fixtures (issues, check_run, push) committed separately in 9205899 (data, schema-validated; review loop not required).
- 33 scenarios: flex, the check_rerun, milestoned and push interceptors, the top-level app test, and filter event support (the three tests deferred from Task 11). The `Invalid Filters` path is reached with mergeable's own error text, so no masking is needed; the two `mergeable.test.js` rows go to Task 14 (scheduler interval).
- BUG-024: the check run name carries the "Mergeable: " prefix twice (`createCheckName` applied in processWorkflow and again in `createChecks`); BUG-017 confirmed by recording (push never lists pull requests).
- Task review: approved; minors fixed. The two-rule flex scenario now matches each check-run create by rule name (distinct ids), because a sequenced stub would race (pair reviewer).
- REVIEW-LOOP: REQUIRED — 33 goldens; the task reviewer confirms the staged set including this entry.

## Checkpoint 30b — plan item for the deferred mergeable.test.js rows
- Task 14 gains the two `mergeable.test.js` rows deferred from Task 13.2. REVIEW-LOOP: NOT REQUIRED — plan text only.

## Checkpoint 31a — Octokit HttpError text at error sites (normalizer)
- Octokit's "HttpError: …" message is library-authored (design §5.4); the webhook handler-error response (Probot's `{"error":"…"}` envelope, in scope per §6.1) and every known error site (errored descriptions, and/or items, "Error : " lines, the internal-error stack header, the action-error comment, the config "Error from api" item, the "Invalid Filters" summary) mask it as `<octokit-error>`, which matches the port's own one-line message there, never mergeable-authored text. Controller ruling under the pre-approved §5.4 class.
- No committed golden changes; the 20 affected goldens are the new Task 13.3 scenarios.
- REVIEW-LOOP: REQUIRED — normalization and comparison logic; the Task 6 reviewer reviews the exact set including this entry. Verified to pass `cargo xtask ci` on its own.

## Checkpoint 31 — Task 13.3: GitHub API wrapper scenarios
- 30 scenarios under `github/api/` and 68 TRACEABILITY rows for `api.test.js`; most rows map to existing scenarios (merge, labels and close crashes, pagination, review requests). New scenarios pin error branches (404 swallowing, rethrown errors, handler-error 500 responses) and pagination for files, comments and commits; Octokit's message is masked per f97293d.
- BUG-025: `getIssues` returns undefined on a 404 (`api.js:219`) and milestone deep validation dereferences it (`deepValidation.js:23-25`), ending in an internal error. A handler error answered with a delivery 500 is not a process crash, so decision 2 does not apply.
- Task review: needs fixes (unlogged BUG-025, notes contradicting a golden) — fixed. Pair reviewer: CONTINUE.
- REVIEW-LOOP: REQUIRED — 30 goldens; the task reviewer confirms the staged set including this entry.

## Checkpoint 32 — Task 14.1: harness support for runtime-surface scenarios
- Ordered `steps` (delivery, scheduler tick, HTTP call with headers/body/signature); fake-timer mode switches on automatically; app JWTs are checked against the clock advanced by ticks. Optional throwaway Redis 7.4.12 (pinned digest) on the run's internal network, no published port. `/metrics` rules: `nodejs_*`/`process_*` families dropped (design §2), only duration bucket counts and `_sum` masked as `<timing>`, with self-tests that labels and `_count` stay compared.
- Webhook proxy: the production install has no `smee-client` (a dev dependency), so `WEBHOOK_PROXY_URL` only logs a warning; a recording proxy fake (identity-guarded) proves the app never connects. Parity target pending a design decision by the user (the documented proxy works with a full npm install); no proxy scenario is recorded until then (pair reviewer MAJOR).
- Crash rule refined: a crashing scenario is refused only after a tick or with the scheduler on without `DISABLE_DELAY` (decision 2 C1).
- `record --check` over 719 scenarios unchanged. A delivery answered 202 "still processing" (Probot's 9 s handler timeout, seen once under `--jobs 6`) is now a harness error in record and check mode, so machine load cannot become a golden (pair reviewer MAJOR); Task 18 sets the CI job count.
- REVIEW-LOOP: REQUIRED — recording, topology and normalization; the Task 7 reviewer reviews the exact set including this entry.

## Checkpoint 33 — Task 14.2: scheduler, stale and schedule-deferred scenarios
- Fixtures committed separately (data only). 48 scenarios: the scheduler (installation listing, pagination, development 2 s interval boundary, `DISABLE_DELAY` value classes), 19 stale cases, the schedule cases of the comment, action, labels and close actions, and v1 stale configs. All 39 rows deferred to Task 14 are resolved; the random first-run delay is a coverage justification.
- JS bugs: BUG-026 (v1 `stale` never runs: `type` becomes a string), BUG-027 (a schedule rule without a result and a comment/labels/close action ends the process), BUG-028 (`DISABLE_DELAY=false` disables the delay), BUG-029 (`IGNORED_ACCOUNTS`, undocumented, is not applied on `installation.created`).
- Decision 2 C6, pair reviewer's code reading for both BUG-027 crash scenarios: the schedule payload has no issue, so `comment.afterValidate` throws before any request, `handleError` throws unhandled, and Node exits — no write, no concurrent request, no racy read; no tick and `DISABLE_DELAY` set (decision 2 C1).
- Task review: approved; minors fixed. The coverage gate ran out of memory locally at the report step; it runs in CI from Task 18.
- REVIEW-LOOP: REQUIRED — 48 goldens including two crash goldens; the task reviewer confirms the staged set including this entry.

## Checkpoint 34a — ioredis ReplyError text at error sites (normalizer)
- ioredis' "ReplyError: …" (for example WRONGPASS from BUG-001) is library-authored (design §5.4, same class as checkpoint 31a): at every known error site it becomes `<redis-error>`, which matches the port's own one-line message there but never mergeable-authored text. The HttpError masking now shares the same helper; behaviour unchanged.
- Controller ruling under the pre-approved class; tests written and run red before the code. No committed golden changes (the affected golden is a new Task 14.3 scenario).
- REVIEW-LOOP: REQUIRED — the Task 6 reviewer reviews the exact set including this entry. Verified to pass `cargo xtask ci` on its own.

## Checkpoint 34 — Task 14.3: config cache scenarios (memory and Redis)
- 9 scenarios: memory storage (explicit and as fallback), TTL on the fake clock (59 s cached, 61 s refetched), settings and config caches together, Redis without a password and with DB/TTL/threshold variables set. BUG-001 is pinned both ways: a `requirepass` equal to the host name works, `CACHE_REDIS_PASSWORD` is ignored (WRONGPASS, masked per e02c19f; the error surfaces in the config fetch's "Error from api" item).
- BUG-030: a non-empty `CACHE_MEMORY_MAX` crashes JS at startup (lru-cache gets a string); not recordable; until the tag the port starts normally with a numeric value (decision 2 reasoning), noted for the differences chapter. Redis server-side expiry and key inspection are not covered.
- Task review: approved; minors fixed (BUG-001 wording, BUG-030 title, scenario name). Pair reviewer: CONTINUE.
- REVIEW-LOOP: REQUIRED — 9 goldens; the task reviewer confirms the staged set including this entry.

## Checkpoint 35 — Task 14.4: metrics, rate-limit, webhook endpoint and ping scenarios
- Fixture committed separately (data only). 34 scenarios: `/ping`, `/metrics` and `/github-ratelimit/:id` (enabled only by the exact value `true`), and the webhook endpoint's rejections (signature, headers, body, content type, path, method), whose Probot and `@octokit/webhooks` status codes and bodies are in scope exactly (design §6.1).
- BUG-031: rate-limit gauges become NaN when responses lack `x-ratelimit-*` headers; prom-client prints `Nan`, which the port must reproduce. BUG-032: the rate-limit endpoint answers 200 with a JSON string on every error. Unreachable endpoint branches have coverage justifications (not yet confirmed by the gate, which runs in CI from Task 18).
- Task review: needs fixes (a scenario name contradicting its golden, unexplained unreachable branches) — fixed. Pair reviewer: CONTINUE.
- REVIEW-LOOP: REQUIRED — 34 goldens; the task reviewer confirms the staged set including this entry.

## Checkpoint 36 — Task 15.1: validator documentation coverage
- `docs/migration/doc-coverage.md` started: rows for every option, example and documented behaviour on the 18 validator pages, mapped to scenarios; 82 new scenarios under `docs/validators/`, each documented YAML example used verbatim (examples that cannot work get a second scenario isolating the faulty line). Supported-event lists were compared statically against each validator's `supportedEvents`; only lastComment differs.
- Bugs: BUG-033 to BUG-036 and BUG-038 to BUG-042 are doc-mismatches (age example comment text, baseRef previews, dependent YAML, stale `type` string, commit `jira` never evaluated, approvals and project messages ignored, lastComment `issue_comment.deleted`, size `match: ['src']`); BUG-037: `ends_with` uses the first `indexOf` match. BUG-036's rejection is not observable (an error action crashes per BUG-027); it points to the generic settings-type scenario.
- Task review: needs fixes (unlogged lastComment mismatch) — fixed. Pair reviewer: CONTINUE.
- REVIEW-LOOP: REQUIRED — 82 goldens; the task reviewer confirms the staged set including this entry.

## Checkpoint 37 — Task 15.2: option and operator documentation coverage
- Rows for the 10 option pages and 3 operator pages; 31 scenarios; every documented example is used verbatim, with working variants where an example cannot run.
- Doc-mismatches BUG-043 to BUG-051: `min` means "at least"; Supported Validators lists name validators that reject the option (BUG-044) or misspell `contents` (BUG-051); operator examples use string option values (BUG-045: the filter side ends in "Invalid Filters", the validator side in an internal error); `not` takes exactly one item; the jira example is invalid YAML; several default messages differ from the pages. The https and strictSSL defaults are not observable with the plain-HTTP Jira fake.
- Task review: approved; minors fixed. Pair reviewer: CONTINUE.
- REVIEW-LOOP: REQUIRED — 31 goldens; the task reviewer confirms the staged set including this entry.

## Checkpoint 38 — Task 15.3: action and filter documentation coverage
- Rows for the 7 action pages and 4 filter pages; 45 scenarios use every documented example verbatim (the close example already existed). Documented supported events match every class's `supportedEvents`.
- Doc-mismatches: BUG-052 (the comment example's folded block posts its remarks as text), BUG-053 (`labels` given as a string is forwarded although the page accepts only arrays; the real-GitHub outcome is not shown because the fake accepts it), BUG-054 (the checks error example folds its template into one line). The "re-run on config change" note is BUG-017. Filter `message` options and the checks statuses `cancelled`/`timed_out` are noted as not separately observed.
- Task review: needs fixes (a labels scenario claimed an overwrite that only the static stub produced) — reworded and renamed; stubs are not stateful. Pair reviewer: CONTINUE.
- REVIEW-LOOP: REQUIRED — 45 goldens; the task reviewer confirms the staged set including this entry.

## Checkpoint 39 — Task 15.4: root documentation pages
- 35 scenarios: all 13 recipes and both configuration.rst examples verbatim (plus pass/fail and fixed variants), `MERGEABLE_VERSION`, `APP_NAME`, the changelog's cache variable, and organisation defaults. `docs/migration/doc-coverage.md` now covers all 52 pages, every changelog entry in exactly one row; the `WEBHOOK_PROXY_URL` rows are pending the user's design decision on the proxy parity target.
- Bugs: BUG-055 to BUG-059 doc-mismatches (reusable example uses `labels`, comment-to-merge recipe is invalid YAML, `MERGEABLE_VERSION` and `MERGEABLE_ENABLE_CONFIG_CACHE` are never read, `APP_NAME` does not rename check runs); BUG-060 (behaviour): with `use_org_as_default_config` and no repository config the organisation rules run twice (merge mechanism inside Probot marked inference).
- Task review: approved; minors fixed (source tags aligned with rows, line numbers, notes). Pair reviewer: CONTINUE; the proxy decision must be taken before Task 18.
- REVIEW-LOOP: REQUIRED — 35 goldens; the task reviewer confirms the staged set including this entry.

## Checkpoint 40 — Task 16: library differential corpora
- `cargo xtask corpora [--check]` evaluates hand-maintained cases for regex, YAML, glob, handlebars and dates inside the pinned JS image (no network, frozen clock, `TZ=UTC`), calling each library the way mergeable does; `corpora --check` runs in `ci --with-js`, and `cargo xtask ci` validates every `cases.yml` without Docker.
- mergeable parses configuration with two YAML dialects (pair reviewer): js-yaml 3.14.1 for the pull-request config, organisation config and settings, js-yaml 4.1.0 inside Probot's config plugin for the default-branch config. A second corpus (`yaml-probot`) pins js-yaml 4; 8 of 96 cases differ (octal, sexagesimal, tabs, `__proto__`). BUG-061 and a scenario pair (next commit) make the difference visible (`493, 90` vs `755, 1:30`).
- Phase-2 design correction (before any Rust YAML code): design §6.2 chose serde-saphyr for yes/no booleans, but both js-yaml versions keep those as strings; the port must reproduce each dialect per source, with the corpora as the spec.
- Task review: approved; minors fixed (stale.js time-zone cases added, glob evaluator wrapped, cases validated without Docker).
- REVIEW-LOOP: REQUIRED — new CI gate and the corpora phase 2 is specified against; the task reviewer confirms the staged sets (corpora commit including this entry, then BUG-061 scenarios).

## Checkpoint 41 — Task 17: fuzz generators and JS-vs-JS shakedown
- proptest generators (`harness/src/fuzz`) produce scenarios in the pull_request world (validators, filters, actions, logical operators) that go through the normal loader; `cargo xtask diff-fuzz --duration --sut-a --sut-b` records SUT A through the regular recorder and compares SUT B, shrinking mismatches into `harness/scenarios/fuzz/` without goldens. Record errors are typed (crash-rule refusal, not reproducible, runs differ, harness), and any harness error fails the run.
- 30-minute JS-vs-JS run (`--jobs 4`, seed 20261127): 1096 cases, 0 mismatches, no instability, one refused crash. After the fix round (typed errors, grammar options), a 2-minute smoke run: 75 cases, 0 mismatches, 0 harness errors. Task 18 re-runs the 30 minutes on the final grammar.
- The refused crash is BUG-015 with a new trigger: an invalid `commit_title` template fails lazily inside the unawaited merge chain. Pinned by `actions/merge/invalid_commit_title_template_crash` in the next commit.
- Phase-2 items: extend the grammar beyond the pull_request world (issues, check_suite, status, schedule; Jira, teams, CODEOWNERS), compare the port with `Side::Port`.
- Task review: needs fixes (harness errors counted as refusals with exit 0) — fixed. Pair reviewer: CONTINUE.
- REVIEW-LOOP: REQUIRED — new harness module, xtask driver, proptest dependency and scenario serialization; the task reviewer confirms the harness set including this entry, then the crash-scenario set (pair reviewer gives the C6 reading).

## Checkpoint 41b — BUG-015 template trigger scenario
- `actions/merge/invalid_commit_title_template_crash`: decision 2 C6, pair reviewer's code reading — on a `status` event the merge chain runs unawaited; Handlebars compiles lazily, so `{{unclosed` throws when the template is first rendered after `GET pulls/49` and before any PUT; Node exits. The delivery makes reads only, no write and no racy read; the port must make the same reads, stop that delivery before the merge request, and keep running.
- REVIEW-LOOP: REQUIRED — the task reviewer confirms this set including this entry.

## Checkpoint 42 — Task 18a: exit-verification infrastructure (seven commits)
- Coverage report: V8 files are cut down to the app's own scripts before `c8 report` (the 2 GB Docker VM OOM-killed the full merge; `--merge-async` was rejected because it changes branch maps); byte-identical on a subset; the report step now runs in seconds (6.8 s over 810 files), the full gate takes about 20 minutes, mostly recording.
- `ci --with-js` runs `record --check` twice with `--jobs`; `actions/checkout` v7; `cargo xtask traceability` checks one row per Jest test case (643, matched against a real Jest run) and the 52 doc pages, and rejects `deferred:`/`pending:` items; `{{fake_server}}` without a Host header fails; the approvals justification is split to the uncovered lines.
- The gates now run to completion and report real gaps: 169 coverage items and 42 traceability problems, closed in Task 18 before the coverage CI job and the traceability check are wired into CI.
- Process note: an implementer rebuilt the missing JS image with the user's npm credentials (BuildKit secret, in memory); the question whether agents may do so went to the user. A full `record --check` afterwards: 1006 scenarios, 0 failed.
- Task review: needs fixes (the coverage CI job would be red) — ruled: it lands with the coverage closure. Pair reviewer: CONTINUE.
- REVIEW-LOOP: REQUIRED — gate logic; the task reviewer confirms all seven commits; this entry goes into the last one.

## Checkpoint 43 — Task 18b: coverage and traceability gaps (fifteen commits and BUG-062)
- 49 scenarios (48 for coverage, `runtime/webhook/webhook_proxy_url_inert_pass` for the proxy decision) and 59 justification entries close the 169 coverage items of Task 18a; `cargo xtask coverage --jobs 4`: 1055 scenarios, every uncovered line and branch justified. TRACEABILITY.md maps every Jest case to its own row (643 cases, 52 pages); the traceability check runs in `cargo xtask ci` and the `js-coverage` CI job runs the coverage gate.
- BUG-062: EMAIL_REGEX is a string, so a CODEOWNERS owner without `@` throws a TypeError and approvals ends in an internal error (`validators/approvals/owners_email_owner_internal_error`).
- Task review round 0: CHANGES REQUESTED (1 Medium, 4 Low): repo-relative filename in the BUG-062 scenario (gitPattern.js:43-44 and the :42 branch justified as unreachable with real payloads, the Task 10.3 decision), realistic installation actions (`created`, `added`) with mergeable.js:28 and :30-32 and the :27 and :29 branches justified, wording and line fixes. Round 1: clean. Each of the fifteen commits passed `cargo xtask ci` in a scratch worktree.
- `295fbbd` (Map every JS test case of TRACEABILITY.md to its own row) was published with "Review loop: pending" by a delayed push before the review finished; the rest of the stack was rebased onto it without a force push. Its content was covered by the Task 18b task review, rounds 0 and 1.
- Open for the phase checkpoint: the `processWorkflow.js:123` ASSUMPTION (gatekeeper, ruling A of the phase-1 exit).
- No pair checkpoint is recorded for this task; the phase-1 checkpoint (checkpoint 47) reviewed it after the fact.

## Checkpoint 44 — Tasks 18c and 18d: exit run, scenario-test memory cap, JS scenarios in `ci --with-js`
- Exit run at `b05d4e5` (Task 18c): `record --check --jobs 4` twice, 1055 scenarios, 0 failed each; `self_test` 53 passed; `coverage --jobs 4` passed; traceability 643 cases, 52 pages; `corpora --check` and `ci` passed; `diff-fuzz` 30 min, seed 20261127: 1081 cases, 0 mismatches, 0 harness errors, 9 refused crashes. Step 2 (`MERGEABLE_SUT=js cargo test -p harness --test scenarios`) failed: 151, then 66 failures, SUT exit 137.
- Cause (Task 18d, confirmed): libtest-mimic ran 18 scenarios at once (one per host CPU) in a 2-CPU, 1.9 GiB Docker VM; every SUT container that died had `OOMKilled=true`. libtest-mimic 0.8.2 ignores `RUST_TEST_THREADS`. Fix: the scenario runner caps itself at `MERGEABLE_JOBS` (default 4) when `--test-threads` is not given. Two plain runs after the fix: 1055 passed each, no OOM.
- `cargo xtask ci --with-js` gains the `js-scenarios` step (`MERGEABLE_SUT=js`, `MERGEABLE_JOBS` from `--jobs`), which plan Task 1 lists but xtask never had; `ci --with-js --jobs 4` passed end to end in 49 min.
- Concerns carried to `phase2-carries.md`: the `docker-tests` step has no cap of its own; `MERGEABLE_JOBS` does not follow Docker's memory.
- Task review: clean. No pair checkpoint is recorded for these tasks; the phase-1 checkpoint (checkpoint 47) reviewed them after the fact.

## Checkpoint 45 — Task 18e: triage of the 9 refused fuzz cases
- Three root causes, all existing bugs: BUG-003 (cases 0.37, 1.1, 3.65, 3.84: the comment chain's GET of the comments fails), BUG-012 (2.176: `mode: delete` without `labels` throws in `deleteLabels`), BUG-015 (2.95, 1.178, 0.189: `{{unclosed`, already pinned; 1.25: the `toUpperCase` helper on a missing field). New scenarios `actions/merge/commit_title_helper_error_crash`, `actions/comment/schedule_list_comments_failure_crash`, `actions/labels/schedule_mode_delete_without_labels_crash`. The pull_request forms of BUG-003 and BUG-012 cannot be recorded (their crash has no failing write, so the racing `removeErrorComments` read cannot be declared) and went to the gatekeeper (ruling B of the phase-1 exit).
- Re-run, seed 20261127: 1075 cases, 0 mismatches, 0 harness errors, the same 9 refusals; generated cases carry no `bugs:`, so a refusal is structural.
- Task review: clean after round 1. The three crash goldens were committed and pushed before the pair reviewer's decision 2 C6 code reading; the readings below came at the phase-1 checkpoint.
- Decision 2 C6, pair reviewer's code reading (checked against reference/mergeable):
  - `actions/merge/commit_title_helper_error_crash` (BUG-015): confirmed. `merge.js:63` drops search item 50 (no `pull_request`), so `mergePR` runs only for PR 49: the 404 at `checkIfMerged`, then `getPR` (open, clean); `merge.js:15-16` renders the template with `pullRequest.data`, which has no `validationStatus`, and the `toUpperCase` helper (`populateTemplate.js:11-13`, registered at startup through `processWorkflow.js:10` → `comment.js` → `populateTemplate`) throws a TypeError. The callback at `merge.js:71-80` returns nothing, so the rejection is unhandled. The crash comes before the PUT; no writes. `Comment.supportedEvents` has no `status` entry, so no `removeErrorComments` read and no racy read.
  - `actions/comment/schedule_list_comments_failure_crash` (BUG-003): confirmed. On `installation.created` the handler at `scheduler/index.js:25-30` schedules the repository with delay 0 (lines 16 and 61); the first schedule event is sent at line 78 through a 0 ms `setTimeout`, and the 1-hour interval never fires because there is no tick. `getActionables` (`action.js:59-68`) returns issue 1; `leave_old_comment` is unset, so `listComments` is the first request (`comment.js:7,14`). It answers 500, `checkCommonError` rethrows it (`api.js:28`), and the callback at `comment.js:67-75` returns nothing, so the rejection is unhandled. On a schedule event `getPayload` reads `payload.schedule`, undefined (`eventAware.js:27`), so `removeErrorComments` returns at `comment.js:50` without a request. No writes, no racy read.
  - `actions/labels/schedule_mode_delete_without_labels_crash` (BUG-012): confirmed. `mode: delete` without `delete`, `add` or `replace` skips `labels.js:37` and takes the mode path; `deleteLabels` (`labels.js:63`) calls `listLabelsOnIssue` (`api.js:120-133`), which returns `['stale']`; `matchesPatterns('stale', undefined)` throws a TypeError at `labels.js:6` (from line 16) before the `setLabels` PUT. The callback at `labels.js:71-78` returns nothing, so the rejection is unhandled. `comment.js:50` returns early on a schedule event. No writes, no racy read.
  - For both scheduled scenarios the startup `GET /app/installations` returns `[]`, so no earlier trigger has work left (decision 2 C1).

## Checkpoint 46 — gatekeeper: phase-1 exit rulings
- A (`processWorkflow.js:123` justification): APPROVED WITH CONDITIONS — rests on design §5.4, library evidence listed, ASSUMPTION only for transitive or untested rejection paths, no scenario.
- B (pull_request forms of the BUG-003 and BUG-012 crashes): APPROVED — schedule pinning is sufficient, decision 3 unchanged; BUGS.md names the composition and the unrecordable fuzz cases; decision 2 C7 adds the stopped JS scheduler interval; a direct comparison needs a separate amendment.
- C (diff-fuzz exit criterion): APPROVED WITH CONDITIONS — every refusal listed by seed and case id with its throwing JS location and pinning scenario and bug, an unpinned refusal fails the run; "pinned" means a recorded scenario running the same throwing statement; seed and case count in the exit record. The phase-2 carry (compare crash cases JS against Rust) is not approved.
- D (no webhook proxy, `WEBHOOK_PROXY_URL` inert): APPROVED, not a divergence.
- Recorded in `divergence-decisions.md` (Phase-1 exit rulings).

## Checkpoint 47 — phase-1 checkpoint (pair reviewer)
- Verdict: HOLD. The technical exit criteria (plan Task 18, Steps 1-6) are met; the record was incomplete.
- MAJOR: no review-log entries after checkpoint 42 (entries 43-46 above); the `processWorkflow.js:123` ASSUMPTION and the pull_request forms of the BUG-003/BUG-012 crashes were never taken to the gatekeeper (ruled in checkpoint 46); no CI result yet on the final head.
- MINOR: decision 3's noted gap out of date; BUG-003 cited `processWorkflow.js:136` for `Promise.all` (line 138); the review status of `295fbbd` unrecorded (checkpoint 43); the plan's Global Constraints described an old `ci --with-js`; the 18d concerns and the deferred harness minors had no carry or drop.
- Conditions to close: a green CI run on the final head with all three jobs; the review-log entries; the gatekeeper rulings and the noted-gap update in `divergence-decisions.md`; the BUG-003 line. Task 18f closes all but the first: the rulings, the coverage justification, BUGS.md, the plan text and `phase2-carries.md` in separate commits, then the diff-fuzz refusal mapping (ruling C) and the exit record.

## Incident — commit subjects replaced by a signature line (2026-11-27)
- Scripts that rewrote commit trailers read messages with `git log -1 --format=%B` while `log.showSignature` was on, so the "Good \"git\" signature for …" line leaked into the message: 20 pushed commits (the Task 18b stack from "Cover the actions' plain-issue, payload and template branches" to the Task 18e commit "Pin the labels delete-without-labels crash under BUG-012") had it as their subject.
- Fix: a message-only history rewrite (every tree unchanged), force-pushed with the user's approval; `origin/phase1-harness` is `20722b7`. Messages are now read with `git -c log.showSignature=false`.

## Checkpoint 48 — Task 18f: phase-1 exit record
- Closes the phase-1 checkpoint conditions in separate commits: gatekeeper rulings and the noted-gap update (`divergence-decisions.md`), the `processWorkflow.js:123` justification (ruling A), the BUG-003/BUG-012 composition and the BUG-003 line (ruling B), the plan's `ci` wording, `phase2-carries.md`, review-log entries 43-47 and the incident note. Still open: the HOLD's first condition, a green CI run with all three jobs on the final head (run 46017615547 on `20722b7`: `check` succeeded; `harness-js` and `js-coverage` were still running at 15:12).
- Ruling C, conditions 1 and 2: a crash-rule refusal carries the SUT's output; `cargo xtask diff-fuzz` maps the app frames of the crash report through `harness/fuzz/pinned-crashes.yml` to the pinning scenario and bug, lists every refused case, and fails the run on an unpinned refusal. A unit test checks that every pin names a recorded crash scenario of its bug; a docker test (in `ci --with-js`) checks that each pinning scenario crashes at exactly its mapped frames, and it passed.
- Ruling C, condition 3 — fuzz run `cargo xtask diff-fuzz --duration 30m --sut-a js --sut-b js --jobs 4 --seed 20261127` at `53f4c12`: 1040 cases, 1030 agreed, 9 refused (9 pinned), 1 mismatched, 0 harness errors; exit 1. Refusals:
  - 0.37, 1.1, 3.65, 3.84: thrown at `lib/github/api.js:183 < lib/actions/comment.js:14 < lib/actions/comment.js:7`; pinned by `actions/comment/schedule_list_comments_failure_crash` (BUG-003).
  - 2.176: thrown at `lib/actions/labels.js:6 < lib/actions/labels.js:16 < lib/actions/labels.js:16`; pinned by `actions/labels/schedule_mode_delete_without_labels_crash` (BUG-012).
  - 0.189, 1.178, 2.95: thrown at `lib/actions/merge.js:16`; pinned by `actions/merge/invalid_commit_title_template_crash` (BUG-015).
  - 1.25: thrown at `lib/actions/handlebars/populateTemplate.js:12 < lib/actions/merge.js:16`; pinned by `actions/merge/commit_title_helper_error_crash` (BUG-015).
- The mismatch is SUT A disagreeing with itself on seed 20261127, case 2.79: one of five runs lacked the close action's `PATCH …/issues/49`. Case 2.79 agreed in the Task 18c and 18e runs of the same seed. Recorded alone on an idle machine, the shrunk case (not in the repository) failed 2 of 11 recordings (once the `PATCH` missing, once an extra `GET …/pulls/49/files`). Not triaged: either JS timing nondeterminism or the 300 ms settle window ending a run before late requests (Review Focus 3). A debugging task (Task 18g) is running on it. The diff-fuzz exit criterion (0 mismatches) is not met by this run. Phase 1 is not exited.

## Checkpoint 49 — Task 18g and the phase-1 exit record
- Task 18g: the case 2.79 mismatch was a harness defect, not JS nondeterminism. The relay's socat listeners used socat's default accept queue of 5; a burst of 7 SUT connections overflowed it, the dropped SYN was retried after the 1 s retransmission timeout, past the 300 ms quiescence wait, and the unawaited close PATCH (BUG-012) went missing from the recording. Evidence: 8 of 122 runs differed before the fix, and the relay's `ListenDrops` counter was non-zero only in the differing run. Fix: a run fails as a harness error when the relay's `ListenDrops` is non-zero (`76ae7bf`), and every relay listener uses `backlog=4096` (`7ad6799`). The shrunk case agreed 100 of 100 times; `record --check` passed for all 1058 scenarios. Task review: APPROVED. Open (phase-2 carries): the relay→host hop is not covered by the drop check (ASSUMPTION (unverified): no drops there at these burst sizes); the 300 ms window remains a risk for unawaited work on an overloaded host.
- Exit fuzz (ruling C, condition 3) at `4998a08`: `cargo xtask diff-fuzz --duration 30m --sut-a js --sut-b js --jobs 4 --seed 20261127`: 1068 cases, 1059 agreed, 9 refused (9 pinned: 0.37, 1.1, 3.65, 3.84 → BUG-003; 2.176 → BUG-012; 0.189, 1.178, 2.95, 1.25 → BUG-015), 0 mismatched, 0 harness errors.
- CI run 46036435766 on `4998a08`: all three jobs (check, harness-js, js-coverage) green.
- The checkpoint-47 conditions are closed. Phase 1 exits after the final whole-branch review.

## Checkpoint 50 — phase 2a Task 1: plan and design amendments (pair reviewer)
- Commits: `47c6698` (Add phase-2a implementation plan), `fda9547` (Amend design for the reqwest client, YAML dialects and the Rust SUT). `cargo xtask ci` OK on `fda9547`.
- Verdict: CONTINUE; no BLOCKING.
- MAJOR: `divergence-gatekeeper.md:20-22` still quoted the old design §2 retry non-goal, contradicting the amended §2; the gatekeeper's brief is updated in its own commit.
- MAJOR: ruling 2a-R4 reversed the user's condition (2026-11-29: a differing exposition layout only if no compatible crate exists); Task 10 tries a compatible crate first and the design row is conditional.
- MAJOR: citing plan rulings by id from the design is acceptable as a rationale pointer when the design states the contract itself and names the source document; the ratchet semantics and its §6.5 exit link are written into the design.
- MINOR: the §6.4 CI-line change moves to Task 5; 2a-R2 and 2a-R3 carry the user-decision tag; Task 7's commit cites the plugin-throttling version. The §5.3 wording ("never in the production image or default builds", since the test image is a release build with `test-hooks`) was corrected by the implementer unprompted in the fix round.
- Review loop: REQUIRED for the plan, the design amendments and the gatekeeper-brief fix (parity contract, divergence route, gatekeeper's standing brief); one loop over the three after the fixes.
- Fixes: `48dc0a9` (plan), `f9e7797` (design: ruling cites name the plan, ratchet semantics in §5.6, §6.5 exit via `port-passing.txt`, conditional Metrics row, §5.3 wording), `2307084` (gatekeeper brief).
- Fix round 1 re-check (pair reviewer): MAJOR 1-3 and MINOR 4-6 resolved (`48dc0a9`, `f9e7797`, `2307084`; §5.3 wording corrected by the implementer: the test image is a release build with `test-hooks`). Remaining MINOR: the plan's Task 1 step (line 102) and file map (line 79) still name the unconditional `prometheus-client` row; Task 10's file list (line 341) puts the `runtime/metrics/` ratchet entry under the no-compatible-crate condition; the squashed design commit's body must drop "metrics comparison stated as decided". Verdict: CONTINUE. Review loop: REQUIRED for the plan, design and gatekeeper-brief commits after these fixes; NOT REQUIRED for the review-log commit.
- Review loop: APPROVED after two rounds. Final commits after the autosquash: plan `fa2338d`, design `4e87a1b`, gatekeeper brief `d77335c` (the fix-round shas above were squashed into them).

## Checkpoint 51 — phase 2a Task 2: crates and the clock (pair reviewer)
- Commit: `d0d3a74` (Add the mergeable crates and the injectable clock). Checked: `cargo test -p mergeable-core` (2 passed) and `--all-features` (3 passed); clippy without features clean. Without `test-hooks` no code reads `MERGEABLE_TEST_NOW` (`clock.rs:82-86`).
- Verdict: CONTINUE; no BLOCKING.
- MAJOR: `cargo xtask ci` tests only without features (`xtask/src/main.rs:126`) and no member enables `mergeable-core/test-hooks`, so the FixedClock tests (`clock.rs:93-108`) never run in CI; add a test-hooks test step in its own commit.
- MINOR: clippy runs only with `--all-features` (`xtask/src/main.rs:113-123`), so the not-test-hooks code is never linted; `clock_from_env` treats a non-UTF-8 `MERGEABLE_TEST_NOW` as unset (`clock.rs:73-76`); `#[allow(clippy::unnecessary_wraps)]` has no reason (`clock.rs:84`); `use mergeable_core as _;` (`main.rs:3`) answers no enabled lint; the RED step of plan Task 2 Step 2 was skipped (implementer report).
- Task review (separate reviewer): `anyhow` in the public API of `mergeable-core` (`clock_from_env`) contradicts the Global Constraint "`anyhow` only in `main.rs` and in the harness/xtask"; ruled: a `thiserror` error type.
- Review loop: NOT REQUIRED for `d0d3a74` (skeleton and clock; the test-hooks gate checked by inspection and by building and testing with and without the feature); REQUIRED for the follow-up xtask `ci` commit (CI gate).
- Fixes: fixup of `d0d3a74` (ClockError via thiserror, anyhow removed from mergeable-core, clock_from_env tests, expect/main.rs/Cargo.toml order), then the xtask ci commit (test-hooks test step and feature-less clippy).
- Final commits after the autosquash: `2fba66d` (crates and clock, fix round folded in), `1fca32e` (xtask ci; review loop APPROVED).

## Checkpoint 52 — phase 2a Task 3: configuration from the environment (pair reviewer)
- Commit: `7ae770e` (Read the app configuration from the environment). Compared with Probot 13.0.2 (`lib/run.js`, `lib/bin/read-env-options.js`, `lib/probot.js`, `lib/server/server.js`) and `@probot/get-private-key` 1.1.2 in image `mergeable-js-sut:6f55264`.
- Verdict: STOP.
- BLOCKING: the test keys `crates/mergeable-server/tests/keys/pkcs{1,8}.pem` were not in the commit (ignored by a global `*.pem` rule) while `config.rs` included them, so a clean checkout did not compile (also found by the task review). Ruled: keys are generated at test time, as `harness/src/keys.rs` does; none committed.
- MAJOR: the startup signature check made an unusable key a start failure where Probot starts and fails at the first JWT. Ruled: parity — only Probot's PEM checks at startup; the key is parsed when the first JWT is signed (Task 6).
- MAJOR: Probot loads `.env` (`run.js:23`, documented in `deployment.rst:50`); the port did not. Ruled: parity — load `.env` the way dotenv does (no override of set variables).
- MAJOR: Review Focus 4's scheme and trailing-slash `GHE_HOST` rows were missing; Probot interpolates the host verbatim (a doubled scheme). Ruled: parity — the base URL is a string built as Probot builds it and joined by concatenation as Octokit does; the plan's Review Focus 3 and 4 wording is corrected.
- MINOR: `Number()` semantics for APP_ID and PORT; ruled: parse with ECMAScript StringToNumber, falsy values behave like unset, a PORT that `listen` rejects fails startup. `cargo::unused_dependencies` warns on `mergeable-core`; `main` now calls `clock_from_env`.
- Correction to checkpoint 51: the MINOR on `use mergeable_core as _;` is retracted; cargo's `unused_dependencies` lint warns by default.
- Review loop: REQUIRED for the Task 3 commit (private key and webhook secret handling), after the fixes.
- Fixes: `60ed706` (test keys generated at test time, README dropped), `104bf5c` (startup checks only Probot's PEM checks; jsonwebtoken dropped), `3038f4e` (GHE base URL as a verbatim string; url crate dropped, so the workspace-order MINOR is moot), `625e825` (ECMAScript Number for APP_ID and PORT), `ce41903` (.env via dotenvy, env beats .env), `65dbd82` (clock selected at startup), `1e289e4` (plan Review Focus 3 and 4 and the Task 3 test list).
- Fix round 1 re-check (pair reviewer), `60ed706`..`a64c783`: BLOCKING resolved at HEAD (keys generated at test time, none committed); MAJOR startup key check, MAJOR GHE_HOST, MINOR Number() and MINOR unused dependency resolved; plan wording corrected. Verdict: HOLD.
- MAJOR (pair reviewer and task review): dotenvy 0.15.7 is not dotenv 16.4.5 (checked against `node_modules/dotenv/lib/main.js` and dotenvy runs): unquoted `a#b`, `KEY: value`, backticks, `"q\"x"`, `$VAR` expansion, `"m\tn"`, unquoted values with spaces and empty values differ, and dotenvy parse errors drop the variable. Ruled: dotenv's `parse()` is ported with the `regex` crate and a table test; dotenvy is dropped.
- MAJOR: `7ae770e` does not build on its own; the follow-ups that fix or revert it are squashed into it before the branch is pushed.
- Task review: the scheme and trailing-slash `GHE_HOST` rows were not in the test table; added.
- MINOR: every later environment read uses the `.env`-layered lookup, as `dotenv.config()` fills `process.env` (carry to 2b/2d; `MERGEABLE_TEST_NOW` included); Task 6 writes the JWT `iss` from the f64 `app_id` as JavaScript formats numbers (`42`, not `42.0`); the layered lookup uses `var_os` so a non-UTF-8 value counts as set.
- Review loop: REQUIRED for Task 3 after the dotenv port and the squash; NOT REQUIRED for the plan-wording and review-log commits.
- Final (pair reviewer), after fix round 2 and the squash: all findings resolved; the dotenv 16.4.5 port matches `require("dotenv").parse` in image `mergeable-js-sut:6f55264` on the table rows plus BOM, U+2028, multi-line and comment cases; no key material is tracked. Verdict: CONTINUE. Review loop: REQUIRED for the configuration and `.env` commits; NOT REQUIRED for the clock, plan, carries and review-log commits.
- Review loop (task reviewer), three rounds: round 2 asked for focused history and found two parity gaps (U+2028 and U+2029 as line terminators; Node's lossy decoding of non-UTF-8 values), fixed in round 3. The history was rebuilt as `a4af10b` (clock lookup), `975032b` (select the clock), `2388962` (configuration), `0a706c8` (`.env` like dotenv 16.4.5), `dadf011` (plan wording), `bde24f4` (carries) and this entry; every commit passes the crate tests with and without features and clippy. A differential run of 10,000 random inputs against dotenv 16.4.5 gave 0 differences. Round 3: APPROVED.
- `fancy-regex` runs the fixed `.env` LINE pattern, which needs lookaround; design §6.2's rejection concerns regexes from user configuration, which must follow ECMAScript semantics.

## Checkpoint 53 — phase 2a Task 4: HTTP server, /ping and express-style 404 (pair reviewer)
- Commit: `023bbbd` (Serve /ping and express-style not-found pages). Checked against express 4.18.2 and Probot 13.0.2 in image `mergeable-js-sut:6f55264` (`run.js`, `server.js`, `apps/default.js`).
- Verdict: CONTINUE; no BLOCKING.
- MAJOR (also the task review's Important): Probot's `defaultApp` (loaded by `probot run`, mirrored by `harness/js-sut/run.cjs`) serves `GET /probot` (page with the package name, version and description) and redirects `GET /` to `/probot`; `server.js` serves `/probot/static/`. The port answered 404 and no scenario recorded these routes. Ruled: new plan Task 4b records them against JS, then ports them; any part not ported goes to the gatekeeper.
- MAJOR: `HOST` (read-env-options.js, server.js `listen(port, host)`) was ignored and the port always bound 0.0.0.0; Node binds `::` dual-stack without HOST. Ruled: read HOST with Probot's falsy rule and bind it, else `[::]` with a 0.0.0.0 fallback.
- MINOR: an unknown method gets 400 with `connection: close` from Node's parser; ruled: answer the same for methods outside llhttp's list. Raw `<`, `"`, `^`, backtick, `{`, `|`, `}`, `\` in the request target give 400 in hyper where Node serves the 404 page; ruled: gatekeeper proposal with a differences entry. SIGTERM: Probot installs no handler; ruled: parity, the port installs none either (no graceful drain).
- Concerns judged acceptable: the current-thread runtime; the LOG_LEVEL mapping; HEAD /ping headers (not in the goldens; matched to Node where measured).
- Review loop: REQUIRED for the Task 4 server commit after these fixes.
- Fix round 1 re-check (pair reviewer), `7d0db52`..`47cbbd3`: MAJOR HOST/bind resolved (`Config.host` with the falsy rule, first resolved address, `[::]` with a `0.0.0.0` fallback, tested); MAJOR default-app routes moved to plan Task 4b (record against JS first, version to the gatekeeper); unknown methods answer 400 with `connection: close` for methods outside Node 20's 35-method llhttp list, wire-tested; no signal handler, as in Probot. Correction to the MINOR above: measured on the built binary, hyper rejects only raw `<`, `>` and backtick; `"`, `^`, `{`, `|`, `}` and `\` reach the handler and give the JS page (proposal `docs/migration/proposals/raw-request-target.md`). Accepted: hyper's `content-length: 0` on HEAD and on the 400 (not in the goldens).
- New MINOR: the proposal recorded Node's 400 for a raw 0xE9 byte but not the port's answer; CONNECT was unverified on both sides; Task 4b checks how the recorder stores a non-UTF-8 body before recording `probot-head.png`, and its version wording names mergeable 2.17.3 (`defaultApp` reads `/app/package.json`). Fix round 2 measures and matches or proposes both. The fixups are squashed into the Task 4 server commit before push.
- Verdict: CONTINUE. Review loop: REQUIRED for the squashed Task 4 server commit; NOT REQUIRED for the proposal, the plan Task 4b commit and the review-log commit.
- Final (pair reviewer), after fix round 2: the round-1 MINORs and every condition of gatekeeper decision 4 are met (CONNECT closes the connection without an answer; non-ASCII path and query get Node's bare 400 before routing; HEAD /ping has no content-length and the keep-alive follow-up is served; the six bytes hyper rejects are pinned by wire tests; the query case and the header blocks are in the proposal; dual-stack `[::]` with `IPV6_V6ONLY` off). Gatekeeper: CONDITIONS MET.
- New MAJOR (pair reviewer and task review): `app::serve` returned on the first accept error (`EMFILE` ended the process, where `axum::serve`, `listener.rs:140-158`, and Node keep serving), and hyper ran without a timer, so no header-read or idle keep-alive timeout was active (Node 20: headersTimeout 60 s, requestTimeout 300 s, keepAliveTimeout 5 s). Ruled: handle accept errors as axum does, set a timer with Node's timeouts, wire-test the idle close; any part hyper cannot express goes to the gatekeeper.
- MINOR: `reject_unknown_method` renamed for what it does; the server commit split into bind, parser-parity layer and routes; decision 4 recorded before the commit that cites it; unused axum features dropped.
- Task 5 note: a Rust PID 1 without a SIGTERM handler ignores SIGTERM like the JS SUT; both SUT containers are stopped by kill/rm -f and neither runs under an init.
- Review loop: REQUIRED for the server commits after the fix; NOT REQUIRED for the proposal, plan, review-log and decision-record commits.
- Fix rounds 4 and 5 (decision 5 parity): Node 20's timeouts implemented in `connection.rs` (6 s idle close after a finished response, a 30 s tick expiring heads after 60 s with Node's exact 408 and requests after 300 s, unread bodies drained); the gatekeeper amended decision 5 (408 also after a finished response). Pair reviewer: CONTINUE after each round; the review loop found further edge cases each round (idle close while hyper drains, expiry acting only on reads, finish at body end).
- The fix-loop cap of five rounds was reached with one Important open (a pipelined request could bypass the request timeout) and an unapproved difference (Node's `Connection`/`Keep-Alive` response headers). Ruled (breaker): real and load-bearing, so a fresh implementer on a stronger model took the connection layer over; Task 4 stayed unapproved until then.
- Follow-up (pair reviewer, `93480ff`..`d13ec0a`): a response is finished at the first flush after its body ended (hyper flushes the socket only with an empty write buffer, `hyper-1.13.0/src/proto/h1/io.rs:278-308`), so a 408 cannot overtake a buffered tail; body ends carry their message number; pipelined heads start at the completing read or the first read after it; `Connection: keep-alive` with `Keep-Alive: timeout=5`, or `Connection: close`, as Node sends them. Review loop: APPROVED.
- Gatekeeper decision 6: the HTTP/1.0 status line and the late start of a pipelined partial head approved with conditions; HTTP/1.0 keep-alive with `TE: chunked` rejected (parity implemented); the single `try_write` of the 408 is parity. Header case and order go to their own proposal.
- Carries to Task 8: Node's `maxHeaderSize` and 431 against hyper's buffer; `Expect: 100-continue` against the 408 rule (measure).
- Decision-6 round (pair reviewer): decision 6 implemented (Node's chunkExpression on HTTP/1.0 TE, implicit length only where Node sends one, each measured TE value wire-tested; the 408 single-write equivalence documented; the pipelined partial head named in `connection-timeouts.md`; the HTTP/1.0 status line pinned). Header case and order match Node as measured. Review loop: APPROVED; gatekeeper: CONDITIONS MET.
- Decision-7 round (pair reviewer): `ETag` keeps Node's case through hyper's documented `preserve_header_case` forwarding (a case map captured once at startup with hyper's own parser, attached to responses carrying ETag; public API only), pinned by `headers_are_written_in_nodes_case_and_order`; the `Date` header reads the wall clock, as Node's primordial `Date` does under the harness (measured). Decision 6 item 1's drafted differences entry is in `docs/migration/proposals/http-1-0-responses.md`; plan 2e lists every approved difference and checks both ways (decision 7). Review loop: APPROVED; gatekeeper: CONDITIONS MET. Verdict: CONTINUE; Task 4 final.
- Review loop: APPROVED for the server, bind, parser-layer, timeout, keep-alive-header and header-case commits; not required for the proposals, decision records, plan Task 4b and this log.

## Checkpoint 54 — phase 2a Task 5: Rust SUT in the harness, ratchet and CI job (pair reviewer)
- Commits: `c27ae6a` (Log the fixed test clock at startup), `2b65e3c` (Run the Rust app as a harness SUT), `0662b79` (Add the port ratchet and the harness-rust CI job). Re-run here: xtask unit tests 102 passed, `port_listed`, `fixed_clock_line` (test-hooks); image `mergeable-rust-sut:dev` present. From the implementer: `ci --with-rust --jobs 4` green (3 docker tests, 3 runtime/ping scenarios passed, 1055 ignored); `ci --with-js --jobs 4` green (1058 passed).
- Verdict: CONTINUE; no BLOCKING or MAJOR. Task review (separate reviewer): Approved, no Critical or Important.
- Checked: two-stage image pinned by digest, `--locked --features test-hooks`, cache mounts with the copy in the same RUN, allow-list context; RustSut shares the JS SUT's isolated start (internal network, relay, identity check, rm --force, no init) and refuses coverage; sidecar egress probe with loopback controls; ratchet (ids, `/` prefixes, `*`, `#`), unlisted scenarios ignored, `Side::Port { undefined }`; missing image exits 1 with the rust-image hint; log tail on failures in both arms; the fixed-clock line exists only with test-hooks.
- MINOR: design §5.6 said `cargo test -p harness` runs the scenarios against Rust, while unset `MERGEABLE_SUT` skips them as in phase 1 (ruled: unset skips so `check` needs no Docker; §5.6 amended); the egress probe could fail at DNS (IP-literal probe added for both SUTs); the plan's "runtime image has no shell" was wrong (wording fixed); `--with-js` excluded the Rust docker tests by name prefix (JS targets selected instead); each harness-rust CI run builds the release binary without cache (accepted cost of 2a-R2, stated); the image's pinned toolchain is the MSRV (noted); `port-status` runs the existing image and reports a crashed run (notice and status added).
- Accepted: `port-status` exits 0 (a report; `ci --with-rust` is the gate); carries are marked in Task 11, and the "Rust arm skips without checking" carry's `undefined: true` guard part stays open.
- Review loop: NOT REQUIRED for `c27ae6a`; REQUIRED for `2b65e3c` and `0662b79`.
- Fix round 1 resolved every MINOR (design §5.6 amended, IP-literal egress probes for both SUTs, JS docker tests selected by target, `port-status` notice and exit status, MSRV and CI-cache notes, plan wording). Review loop (task reviewer): APPROVED.

## Checkpoint 55 — phase 2a Task 6: GitHub client (pair reviewer)
- Commits: `56e7c01` (Expand GitHub route templates like Octokit), `ed192fc` (Sign the GitHub App JWT like universal-github-app-jwt), `1c933d7` (Add the GitHub client with app and installation auth). `cargo test -p mergeable-github`: 10 unit + 11 integration passed. aws-lc-rs enters through rustls (reqwest, platform verifier); ring is not a normal dependency.
- Verdict: CONTINUE; no BLOCKING or MAJOR.
- Checked: `expand` ports @octokit/endpoint 9.0.4 (decision-1 encoding, empty values, encodeURI literals, trailing slash), table from the goldens and the image; the JWT claims follow universal-github-app-jwt 1.1.2 on the injected clock, signed with rsa's PKCS#1 v1.5 SigningKey<Sha256>; key-error texts match jsonwebtoken 9.0.2 in the image (observable via BUG-032); PKCS#8 via PRIVATE_KEY_PATH signs in JS (closes checkpoint 52's ASSUMPTION); token POST with Octokit's headers and `{}`, one attempt per request; error Display follows @octokit/request 8.2.0 toErrorMessage, table produced by Node; 59-minute token reuse follows Probot's LRU TTL (expires_at is never read in JS).
- Task review (separate reviewer), Important: reqwest honours HTTP_PROXY/HTTPS_PROXY/ALL_PROXY by default while Node 20's fetch in the JS app ignores them; ruled: parity, `no_proxy()`.
- MINOR: the token TTL used the injected Clock while lru-cache uses performance.now (monotonic, not faked); ruled: tokio::time::Instant. Design §6.2 named jsonwebtoken; amended with the reason. deny.toml's CDLA-Permissive-2.0 exception for webpki-root-certs is shown to the user. aws-lc-sys (C) enters the graph: Task 9 checks `cargo xtask rust-image`. ASSUMPTION (unverified): rustls-platform-verifier needs system roots on Linux; the 2e production image installs ca-certificates or proves the bundled roots are used. Transport errors carry reqwest's text where JS reports undici's message as a status-500 RequestError (Task 7 retry, Task 9 message); undici's 300 s headers/body timeouts (Task 7); concurrent first requests each mint a token (matched to auth-app's behaviour).
- Accepted: the constructor signature, the AppKey variant, the js.rs/jwt.rs modules, no reqwest json feature, the unbounded token map, GitHub not yet in AppState (Task 9). Carries: auth-app's 401 retries (Task 7); requiresAppAuth routes (no mergeable caller in lib/ or index.js; 2b/2d close it).
- Review loop: REQUIRED for all three commits.
- Fix round 1: `no_proxy()` with a child-process test, monotonic token age (`tokio::time::Instant`, the JWT `iat` on the injected clock), concurrent first requests mint separately as auth-app does (cited), design and plan text corrected. Review loop (task reviewer): APPROVED after a commit-message correction.

## Checkpoint 56 — phase 2a Task 7: retry, rate-limit handling, throttling and the test switch (pair reviewer)
- Commits: `6b39e6b` (Time out stalled GitHub responses like undici), `752fcdd` (Retry installation 401s during token replication like auth-app), `0de7df0` (Retry and throttle GitHub requests like Octokit), `a1110fa` (Turn off GitHub retries in the harness's Rust SUT). `cargo test -p mergeable-github`: 29 unit + 15 client + 8 retry passed; server retry-switch tests passed with --all-features. From the implementer: `ci --with-rust --jobs 4` green (rust_sut_smoke 4/4).
- Verdict: CONTINUE; no BLOCKING or MAJOR.
- Checked against the image measurements: plugin-retry 6.0.1 (doNotRetry list, 3 retries after (n+1)^2 s, count shared with throttling, transport failure as status 500: 0/1/5/14 s); Probot's rate-limit handlers (403 primary retried 3 times from x-ratelimit-reset on the injected clock, secondary not retried, 429 left to plugin-retry); Bottleneck groups per installation (writes 1 s, notifying routes 3 s, search 2 s, 10 concurrent, rate-limit retries weight 0); auth-app's 401 retry under 5 s token age; MERGEABLE_TEST_DISABLE_RETRY=true honoured only with test-hooks and set by RustSut::start, disabling what HarnessOctokit disables, the same on both sides.
- Task review (separate reviewer), Important: a JSON response whose body stalls resolves with an empty body in JS (`getResponseData`'s `.catch(() => "")`) while the port returned a transport error that the retry layer then retried; ruled: parity. Important: JS StringToNumber implemented twice; ruled: shared in mergeable-core.
- MINOR: ruling 2a-R1's plan text (2 retries, 429 as primary rate limit) contradicted the image; plan corrected. A 401 stub on an installation request would retry without end in both SUTs under the frozen clock (harness carry). undici's connect timeout of 10 s was measured in the image and matched. `wait_quiescent`'s doc names both SUTs. Throttle classification uses the expanded path (noted on `Route::of`). GraphQL throttling not modelled (carry to the task adding GraphQL). A cancelled wait keeps its slot.
- Accepted, with carries: the docker test checks the startup line (Task 9 adds the stubbed-502-once test and passes `config.retry` to `GitHub::new`); write spacing tested on retry::run until write methods exist; the JWT clock-skew retry goes to the task adding app-level requests; Bottleneck priorities and Redis clustering not modelled; reqwest's idle read timeout vs undici's headersTimeout; undici texts recorded for Task 9.
- Review loop: REQUIRED for the 401-retry, retry/throttle and test-switch commits; NOT REQUIRED for the read-timeout commit, which the fix round changed only in its message.
- Fix round 1: a JSON body that breaks off reads as empty like `getResponseData`; undici's 10 s connect timeout; `string_to_number` shared in `mergeable_core::js`; plan text corrected; carries recorded. Review loop (task reviewer): APPROVED.

## Checkpoint 57 — phase 2a Task 8: webhook endpoint, 431 and Expect carries (pair reviewer)
- Commits: `6fbc277` (Let harness HTTP calls pad their body), `506c0b7` (Record duplicate-signature and oversized webhook scenarios), `a85a514` (Answer oversized request heads like Node), `0ba7aed` (Answer Expect headers like Node), `6ad5419` (Propose the remaining webhook-route HTTP differences), `39cb4c8` (Verify and accept webhook deliveries). `cargo test -p mergeable-server` 108 passed; clippy clean. From the implementer: `ci --with-rust --jobs 4` green (18 Rust scenarios: 3 ping + 15 webhook); `record --check` over runtime/webhook twice; 48 raw-socket cases against JS differ only as proposed.
- Verdict: CONTINUE; Task 8 closes after the MAJOR below and the gatekeeper's rulings on `webhook-http-edges.md`.
- Checked: the @octokit/webhooks 12.1.2 middleware order (422, WHATWG path, 404 Unknown route, 415, headers, unlimited body, HMAC-SHA256 or SHA-1 without the prefix with verify_slice, JSON, receive checks, 202 after 9 s); HMAC over Node's lossy UTF-8 text, measured (equals the raw bytes for valid UTF-8); the two new goldens recorded against JS; Node's 431 counting rule and exact bytes, max_headers 2000; Expect 100/417 like Node, the 100 not stopping the 408; writeHead answers' lower-case names and framing.
- MAJOR: proposal item 7 is a new JS crash (a signed non-object payload ends the Node process); BUGS.md has no entry (last BUG-062). Add BUG-063, record `runtime/webhook/non_object_payload_crash` against JS (`<sut-exited>`, decision 2), add it to the ratchet and draft the C7 entry; the gatekeeper confirms the port's 500 under C3.
- MINOR: the unbounded unauthenticated webhook body is a memory-exhaustion risk on both sides; log it in BUGS.md for phase 3. The plan's Task 8 "runtime/webhook/ passes" and Task 10's "collapse into runtime/" cannot hold before 2b (webhook_proxy_url_inert_pass needs the handlers); correct both and carry the scenario to 2b. `start_reading` relies on hyper reading before it polls the service again (stable 15 runs; comment the dependency). Proposal item 8 concerns Task 4's final 404 and reopens it if ruled parity.
- Accepted: max_headers 2000 allocation, one task per 202 delivery; proposal items 1–6 and 8 as gatekeeper questions.
- Review loop: NOT REQUIRED for `6fbc277` (input padding helper) and `6ad5419` (proposal); REQUIRED for `506c0b7` (goldens), `a85a514` (parser-level 431), `0ba7aed` (Expect and connection state) and `39cb4c8` (signature verification, check order, dispatch, ratchet).
- Gatekeeper decision 8: items 1, 2, 4 (a–c, e, f), 4d fragment, 5 and 6 (lone surrogates, `1e400`) approved with conditions; items 3 (other `Expect` values), 4d (absolute-form count), 6 (depth limit) and 8 (the 404 drains the body) rejected, parity implemented; item 7 is a §5.4 crash without outbound behaviour (`undefined: true` scenarios, BUG-063).
- Task review (separate reviewer): Approved; minors — absolute-form targets echoed normalized in `Unknown route` (added to decision 8 item 5's entry or matched), test helper copies harness padding, `Webhooks` built three times, `start_reading` scheduling dependency, `max_headers` cost, proposal citing later tests, timing-dependent tests, `WriteHead` framing in the route commit.
- Pair reviewer, final (fix round 1, `39cb4c8..7b1a029`): the MAJOR is resolved (BUG-063, the three `runtime/webhook/non_object_payload_*_crash` scenarios with `undefined: true`, ratchet and drafted C7 entry; the 500 confirmed by decision 8 item 7). Carried to 2b: `Json` derefs to `serde_json::Value`, so handlers must not clone, compare, stringify or `from_value` a whole payload (`phase2-carries.md`). Accepted: the `deny.toml` exception for `ar_archive_writer` (psm's build dependency, Apache-2.0 WITH LLVM-exception).
- Review loop (fix round 1): CHANGES REQUESTED, one Important: `Json::parse` still dropped deep values recursively when a syntax error followed a deep element (`[<deep>, x]`) or a repeated name replaced a deep value (`{"a":<deep>,"a":1}`), a stack-overflow abort at depth 100,000. Fixed in fix round 2: the parser builds its own node tree with an iterative drop and moves it into a `Value` with an explicit stack, dropping replaced values iteratively; tests at depth 100,000 on a 2 MiB stack in core and on the route (400 and 200, as Node answers). The decision 8 check's two tests (the 100 Continue's flush wait, deep GitHub API bodies as decode errors) were added in the same round.
- Fix round 2: deep JSON left half-built by a syntax error or replaced under a repeated name is freed without recursion (`Json::parse` builds its own node tree, then moves it into a `Value`; both shapes answer like Node at depth 100,000 on a 2 MiB stack); the self-written 100 Continue's wait is pinned at the state level; deep GitHub API bodies are pinned as decode errors; the gatekeeper's decision-8 check and the JSON-depth carries are recorded. Payloads are built twice (nodes, then `Value`), a memory cost on large deliveries accepted for depth safety. Review loop (task reviewer): APPROVED.
