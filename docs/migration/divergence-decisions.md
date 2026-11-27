# Divergence decisions

Decisions of the divergence gatekeeper (design §7.1), oldest first. Each entry: proposal, decision, reasons, conditions.

## Decision 1 — compare percent-decoded request paths (`decoded_path`)
- Proposal: a harness rule comparing request paths after percent-decoding, so `contents/.github%2Fmergeable.yml` and `contents/.github/mergeable.yml` compare equal.
- Decision: REJECTED (2026-11-26).
- Reasons: Octokit (`@octokit/endpoint` 9.0.4, checked in the pinned SUT image) fills every `{param}` per RFC 6570: every byte except `A-Za-z0-9-._~` becomes `%XX`, including `/`. This is deterministic and reproducible in Rust (`percent-encoding` with `NON_ALPHANUMERIC` minus `-._~`). Decoding would hide real differences: `/labels/a%2Fb` and `/labels/a/b` are different routes; double encoding and `%3F`/`?` would be masked.
- Conditions: raw paths are compared; the Rust app reproduces Octokit's encoding for every `{param}`; at least one scenario uses special characters (space, `#`, `/`, non-ASCII) in a contents path or label name. A future exception may only cover a specific parameter, with evidence that a maintained crate cannot avoid its own encoding.

## Decision 2 — scenarios where the JS process crashes
- Proposal: policy for scenarios in which JS makes outbound requests and then exits (for example `lib/actions/comment.js` does not await its comment writes, so a failed comment POST is an unhandled rejection that ends Node 20).
- Decision: APPROVED with conditions (2026-11-26).
- Reasons: the exit is Node runtime behaviour (design §2 non-goal, same class as §5.4); copying it would mean the Rust app deliberately exits, which is unreasonable. The user-visible effect — the outbound requests and the work that never happens — is reproducible.
- Policy: the Rust app makes exactly the outbound requests JS made before the crash, does not finish the remaining work of that delivery (finishing it is a post-tag bug fix), and does not exit or panic. The crashing trigger's delivery result is recorded as `<sut-exited>` and matches any Rust response.
- Conditions:
  - C1: only the crashing delivery's work may be missing; the recorder rejects crashing scenarios where scheduler or timer-driven work of an earlier trigger could still run.
  - C2: no trigger and no harness HTTP call after the crashing trigger.
  - C3: the Rust webhook response in this case is fixed in code and documented; the marker also applies when the exit is detected after the response arrived.
  - C4: the harness detects panics (not only exits) of the port.
  - C5: for `undefined: true`, a write is any non-GET/HEAD request to GitHub and any write to Jira or the web host.
  - C6: five identical recordings plus a pair-reviewer code reading confirming the crashing delivery starts no concurrent writes; noted next to the scenario's `bugs:` id.
  - C7: the differences-chapter entry covers: JS restarts after the crash (cold config/settings cache, repeated startup traffic) while Rust keeps serving with a warm cache; other in-flight deliveries are lost in JS and completed in Rust; the Rust webhook response; the triggering bug id with a minimal config and input; in JS the crash also stops the hourly scheduler interval until the restart, while Rust keeps it running (added by the phase-1 exit ruling B, 2026-11-27). Migration path: none required; operators relying on restart-on-crash should know it no longer happens.
  - C8: this policy is recorded in design §5.4 and here.

## Decision 3 — racy reads in crashing scenarios
- Proposal: in crashing scenarios, drop read-only requests whose count varies across the five recordings (option b), or do not record such scenarios at all (option a).
- Context: when the comment action's write fails, JS always starts `GET .../issues/{n}/comments` (`processWorkflow.js` `removeErrorComments` → `comment.js:49-56`), and that read races with the process exit, so recordings see it zero or one extra time.
- Decision: options a and b REJECTED; option c ruled (2026-11-26).
- Reasons: not recording would leave a whole class of deterministic writes uncompared; inferring races from five runs makes chance the specification and leaves the dropped reads unbounded.
- Ruling: a crashing scenario declares each racy read (`racy_reads`: GET/HEAD to GitHub only, method, path, query, min and max count, and a code reference; see the amendment below). Every undeclared request must be identical across all five recordings; each declared key must stay within its range in every run (amended below: floor+min..floor+max, min and max counting extras only); the golden stores the declaration, and comparison checks the range. A declared read must not trigger further requests (for this pattern: the comments fixture holds no comment containing `error`). Each declaration is reviewed by the pair reviewer at the golden's checkpoint; any other race pattern returns to the gatekeeper. The differences entry for this bug states that JS makes the `removeErrorComments` read 0 or 1 times depending on timing, while Rust always makes it.
- Noted gap (narrowed at checkpoint 32): the recorder refuses a crashing scenario only when it has a scheduler tick, or when it runs with `MERGEABLE_SCHEDULER=true` without `DISABLE_DELAY` (`check_crash_rules` in `harness/src/run.rs`), the cases in which timer work of an earlier trigger could still run at the crash (decision 2 C1). Scheduler crash goldens exist: the BUG-027 pair `actions/action/schedule_without_validation_crash` and `actions/action/schedule_without_schedule_result_crash` (checkpoint 33), and `actions/comment/schedule_list_comments_failure_crash` (BUG-003) and `actions/labels/schedule_mode_delete_without_labels_crash` (BUG-012) from Task 18e. A crash after a tick remains unrecordable.

## Decision 3 amendment — racy reads carry the full request and count only extras (2026-11-26)
- Context: the first crash golden (`actions/comment/post_failure_crash`, BUG-003) merged the comment action's own awaited `GET …/comments` with the racy `removeErrorComments` read under one key (min 1, max 2), so a port skipping the pre-POST read would pass; and the implementation treated the query as optional.
- Decision: optional query REJECTED; merged key REJECTED.
- Ruling: a racy-read declaration is a complete request (method, path, required query — `{}` when empty — and headers) plus `min`, `max` and `reason`; every counted request must equal it exactly. Its range counts only requests beyond those matched by `expected.requests`: a request JS makes deterministically is never counted as a racy extra and keeps its ordering constraints (here: the action's GET before the failing POST). The deterministic count is declared in the scenario (`floor`, justified by a code reference), never inferred from the runs; the golden keeps the first `floor` copies, and only those get an ordering constraint before the failing write. The recorder refuses unless every run sends between floor+min and floor+max copies and the ordering holds in all five runs.

## Decision 1 condition check — special characters in request paths (2026-11-26)
- Label names never reach a request path (`labels.js` sends them in bodies; `api.js` has no `removeLabel`), so an assignee login replaces "label name": `actions/assign/check_user_special_characters_encoded` pins Octokit's `{param}` encoding for space, `#`, `/`, `?` and non-ASCII.
- The contents `{path}` parameter matters most (a Rust crate's typed contents API may build it differently), so the condition is satisfied only with a contents-path scenario carrying a space, `#`, `?` and a non-ASCII character: `validators/contents/file_path_special_characters_encoded`. It must exist before any Rust code fetches file contents through a typed API.
- Result: SATISFIED (gatekeeper, 2026-11-26). `validators/contents/file_path_special_characters_encoded` pins `contents/docs%2Fa%20b%23c%3Fd%20%C3%BC.md`; with the assignee scenario, decision 1's conditions are met.
- Compliance: the BUG-012 crash scenarios `actions/labels/mode_add_write_failure_crash` and `actions/close/write_failure_crash` follow the approved `removeErrorComments` pattern (floor 0, extra 0–1) and comply with decisions 2 and 3 as amended.

## Phase-1 exit rulings (2026-11-27)
Four items the phase-1 checkpoint sent to the gatekeeper, checked against the pinned SUT image offline.

### A — `processWorkflow.js:123` coverage justification
- Proposal: justify the `err.toString()` arm of `(err.stack ? err.stack : err.toString())` (validator rejection without a stack) as unreachable, resting on an unverified assumption that no library a validator awaits rejects with a non-Error.
- Decision: APPROVED WITH CONDITIONS.
- Reasons: the two arms only change text written by the JS runtime or a library inside mergeable's own "Internal error!" frame (`processWorkflow.js:115-127`). Under design §5.4 goldens replace that text by a placeholder, and Rust produces its own message at the same place, so both arms give the same comparable output. The assumption is mostly verified: lodash, minimatch and moment-timezone run synchronously; p-iteration 1.1.8 passes the callback's error through unchanged; node-fetch 2.6.7's FetchError and AbortError extend Error; jira-client 6.23.0's `doRequest` throws `new Error(...)` (`lib/jira.js:355`) and request-promise's errors extend Error; the GitHub client rejects with Error subclasses.
- Conditions: the entry in `coverage-justifications.md` rests on the §5.4 point and lists that evidence; "ASSUMPTION (unverified)" stays only for transitive or untested rejection paths; no scenario is added.

### B — pull_request forms of the BUG-003 and BUG-012 crashes
- Proposal: accept that the pull_request forms of the failing comments read (BUG-003) and of the TypeError in `deleteLabels` (BUG-012), found by diff-fuzz, stay unrecorded. Their crash has no failing write, so the racing `removeErrorComments` read cannot be declared (decision 3 as amended), and the same statements are pinned by scheduled scenarios.
- Decision: APPROVED; the schedule pinning is sufficient, decision 3 is unchanged.
- Reasons: every part of the pull_request form is pinned by recorded goldens. The unawaited chain dies at the failing step and does nothing after it: `actions/comment/schedule_list_comments_failure_crash` (failing read in the comment chain) and `actions/labels/schedule_mode_delete_without_labels_crash` (TypeError after `GET …/labels`, before the PUT). On a pull_request event the workflow never sees the rejection, posts no action-error comment and its `removeErrorComments` GET races the exit: `actions/comment/post_failure_crash`, `actions/labels/mode_add_write_failure_crash` and `actions/close/write_failure_crash`. In a crash without a write the comments GET of the BUG-003 form is both the deterministic failing request and its racy copy, so a golden would add almost nothing. The schedule scenarios meet decision 2 C1: the first scheduler run happens at startup with `DISABLE_DELAY` set and there is no tick (`check_crash_rules`).
- Conditions: (1) BUG-003 and BUG-012 in `BUGS.md` name this composition and list the unrecordable fuzz cases (seed 20261127: 0.37, 1.1, 3.65 and 3.84 for BUG-003; 2.176 for BUG-012) for phase 2 to re-run; (2) decision 2 C7's differences entry adds that in JS the crash also stops the hourly scheduler interval until the restart, while Rust keeps it running (added to C7 above); (3) comparing these cases directly in phase 2 needs a separate amendment.

### C — diff-fuzz exit criterion of phase 1
- Proposal: phase 1 exits with 0 mismatches and 0 harness errors in the 30-minute JS-vs-JS run, while crash cases stay refused (the last run: 1075 cases, 9 refusals from 3 causes, all pinned).
- Decision: APPROVED WITH CONDITIONS; the phase-2 carry (compare crash cases JS against Rust) is NOT approved.
- Conditions: (1) the fuzz report lists every refused case by seed and case id, with the throwing JS location and the scenario and `bugs:` id that pin it; a refusal that maps to no pinned cause fails the run. (2) "Pinned" means a recorded scenario that runs the same throwing statement; the event may differ only as ruling B allows, stated in `BUGS.md`. (3) The seed and the case count go into the phase-1 exit record (`review-log.md`). (4) Recognising known crash causes in diff-fuzz is fine, but comparing those cases JS against Rust means tolerating the undeclared racy cleanup GET, which decision 3 does not allow; it needs its own gatekeeper proposal in phase 2. Until then crash cases stay refused, and only for pinned causes.

### D — no webhook proxy, `WEBHOOK_PROXY_URL` inert
- Proposal: the port has no webhook proxy (user decision 2026-11-27); `WEBHOOK_PROXY_URL` stays inert, as in the reference image.
- Decision: APPROVED; not a divergence.
- Reasons: the pinned image `mergeable-js-sut:6f55264` has no `smee-client` in `/app/node_modules`. Probot 13.0.2's `lib/helpers/webhook-proxy.js` wraps `import("smee-client")` in try/catch, logs a warning when the import fails and returns nothing, and the server starts normally. The variable therefore has no effect beyond a log line, and logs are not part of the contract (design §2).
- Conditions for the phase-2 docs: they say the variable is accepted and ignored, and that a JS image built with `smee-client` installed behaves differently and is out of scope. A warning log in Rust is optional.

Earlier decisions stand: decision 1 (REJECTED, conditions met), decision 2 (C1 to C8) and decision 3 as amended.
