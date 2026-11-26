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
  - C7: the differences-chapter entry covers: JS restarts after the crash (cold config/settings cache, repeated startup traffic) while Rust keeps serving with a warm cache; other in-flight deliveries are lost in JS and completed in Rust; the Rust webhook response; the triggering bug id with a minimal config and input. Migration path: none required; operators relying on restart-on-crash should know it no longer happens.
  - C8: this policy is recorded in design §5.4 and here.

## Decision 3 — racy reads in crashing scenarios
- Proposal: in crashing scenarios, drop read-only requests whose count varies across the five recordings (option b), or do not record such scenarios at all (option a).
- Context: when the comment action's write fails, JS always starts `GET .../issues/{n}/comments` (`processWorkflow.js` `removeErrorComments` → `comment.js:49-56`), and that read races with the process exit, so recordings see it zero or one extra time.
- Decision: options a and b REJECTED; option c ruled (2026-11-26).
- Reasons: not recording would leave a whole class of deterministic writes uncompared; inferring races from five runs makes chance the specification and leaves the dropped reads unbounded.
- Ruling: a crashing scenario declares each racy read (`racy_reads`: GET/HEAD to GitHub only, method, path, query, min and max count, and a code reference; see the amendment below). Every undeclared request must be identical across all five recordings; each declared key must stay within its range in every run (amended below: floor+min..floor+max, min and max counting extras only); the golden stores the declaration, and comparison checks the range. A declared read must not trigger further requests (for this pattern: the comments fixture holds no comment containing `error`). Each declaration is reviewed by the pair reviewer at the golden's checkpoint; any other race pattern returns to the gatekeeper. The differences entry for this bug states that JS makes the `removeErrorComments` read 0 or 1 times depending on timing, while Rust always makes it.
- Noted gap: the recorder currently refuses every crashing scenario that runs with `MERGEABLE_SCHEDULER=true`; this is stricter than decision 2 C1 and is a known coverage gap, not policy.

## Decision 3 amendment — racy reads carry the full request and count only extras (2026-11-26)
- Context: the first crash golden (`actions/comment/post_failure_crash`, BUG-003) merged the comment action's own awaited `GET …/comments` with the racy `removeErrorComments` read under one key (min 1, max 2), so a port skipping the pre-POST read would pass; and the implementation treated the query as optional.
- Decision: optional query REJECTED; merged key REJECTED.
- Ruling: a racy-read declaration is a complete request (method, path, required query — `{}` when empty — and headers) plus `min`, `max` and `reason`; every counted request must equal it exactly. Its range counts only requests beyond those matched by `expected.requests`: a request JS makes deterministically is never counted as a racy extra and keeps its ordering constraints (here: the action's GET before the failing POST). The deterministic count is declared in the scenario (`floor`, justified by a code reference), never inferred from the runs; the golden keeps the first `floor` copies, and only those get an ordering constraint before the failing write. The recorder refuses unless every run sends between floor+min and floor+max copies and the ordering holds in all five runs.

## Decision 1 condition check — special characters in request paths (2026-11-26)
- Label names never reach a request path (`labels.js` sends them in bodies; `api.js` has no `removeLabel`), so an assignee login replaces "label name": `actions/assign/check_user_special_characters_encoded` pins Octokit's `{param}` encoding for space, `#`, `/`, `?` and non-ASCII.
- The contents `{path}` parameter matters most (a Rust crate's typed contents API may build it differently), so the condition is satisfied only with a contents-path scenario carrying a space, `#`, `?` and a non-ASCII character: `validators/contents/file_path_special_characters_encoded`. It must exist before any Rust code fetches file contents through a typed API.
- Result: SATISFIED (gatekeeper, 2026-11-26). `validators/contents/file_path_special_characters_encoded` pins `contents/docs%2Fa%20b%23c%3Fd%20%C3%BC.md`; with the assignee scenario, decision 1's conditions are met.
- Compliance: the BUG-012 crash scenarios `actions/labels/mode_add_write_failure_crash` and `actions/close/write_failure_crash` follow the approved `removeErrorComments` pattern (floor 0, extra 0–1) and comply with decisions 2 and 3 as amended.
