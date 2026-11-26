# Bug ledger

JS bugs found in mergeable 2.17.3 (reference commit `6f552642173530981daf7bd8a0ba8483c6f0f882`). Until the parity tag they are preserved, never fixed (design G2); after the tag they are fixed and the status updated (design G4).

Entry format: one `##` section per bug, `## BUG-NNN: <title>`, with the fields `Kind` (behaviour | doc-mismatch | security | operational), `Found in` (file:line in the reference), `Scenario(s)`, `Behaviour (JS 2.17.3)`, `Expected per docs`, `Status` (preserved (phase 2) | fixed in <commit>).

## BUG-001: Redis password is read from CACHE_REDIS_HOST

- Kind: security
- Found in: reference/mergeable/lib/cache/cache.js:10
- Scenario(s): none yet (Task 14 covers cache with Redis)
- Behaviour (JS 2.17.3): with `CACHE_STORAGE=redis`, the `cache-manager-ioredis` store is created with `password: process.env.CACHE_REDIS_HOST`. `CACHE_REDIS_PASSWORD` is never read. The Redis host name is sent as the AUTH password, and a real Redis password cannot be configured.
- Expected per docs: `.env.template:47` documents `CACHE_REDIS_PASSWORD` as the Redis password setting.
- Status: preserved (phase 2)

## BUG-002: size validator fetches diff_url without authentication

- Kind: behaviour
- Found in: reference/mergeable/lib/validators/size.js:178 (called from size.js:71)
- Scenario(s): none yet
- Behaviour (JS 2.17.3): with `lines.ignore_comments` set, `calculateChangesWithoutComments` calls `fetch(url)` (node-fetch) on the payload's `diff_url` with no Authorization header, no status check, and parses `response.text()` as a diff. The installation token is not used, unlike the `listFiles` call at size.js:68. For a repository the anonymous caller cannot read, the response is not a diff; how the validator then behaves is not yet verified. Classification pending scenario (Task 10): the kind may become security or operational depending on the observed private-repository behaviour.
- Expected per docs: `docs/validators/size.rst` describes `ignore_comments` as not counting comments toward the line count; it says nothing about authentication or private repositories.
- Status: preserved (phase 2)

## BUG-003: comment action does not await its comment writes

- Kind: behaviour
- Found in: reference/mergeable/lib/actions/comment.js:65-76 (the `commentables.map` callback has a block body without `return`); consequence in reference/mergeable/lib/flex/lib/processWorkflow.js:136-159
- Scenario(s): none recorded yet (the docker test in harness/src/run.rs, comment crash, reproduces it)
- Behaviour (JS 2.17.3): `afterValidate` passes `Promise.all` an array of `undefined`, so the promises from `updateItemWithComment` are neither returned nor awaited. If a write fails (for example the comment POST answers HTTP 500), the rejection is unhandled and ends the Node 20 process. Because `Promise.all(promises)` in processWorkflow.js:136 never sees the rejection, its catch handler does not run, and the "Error Occurred while executing an Action" comment (processWorkflow.js:141) is never posted for this failure. Work of the delivery that is still pending when the process exits is not done. Because `errorOccurred` stays false, `removeErrorComments` (processWorkflow.js:162) still starts its GET …/comments, which races with the exit (divergence decision 3, racy reads). Divergence handling for the process exit: gatekeeper decision 2.
- Expected per docs: `docs/changelog.rst:110` ("Create an error comment if errors have occurred during execution of actions #312"): an action failure is reported with an error comment.
- Status: preserved (phase 2)
