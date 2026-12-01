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

## Decision 4 — raw request-target characters and bare-400 headers (phase 2a Task 4)
- Proposal: `docs/migration/proposals/raw-request-target.md`, plus two header items from the controller: HEAD /ping and the unknown-method 400 carry `content-length: 0` in Rust; Node sends none.
- Measured offline (2026-11-29, `mergeable-js-sut:6f55264` against the port built from the current tree, raw socket bytes):
  - Path, raw `<` `>` backtick: JS 404 `Cannot GET /a%3Cb` etc.; Rust 400 from hyper. `"` `^` `{` `|` `}` backslash behave the same on both sides.
  - Query, raw `"` `<` `>` (not covered by the proposal): JS ignores the query when routing (`GET /ping?q=<` → 200 PONG, `GET /a?q=<` → 404 `Cannot GET /a`, `POST /api/github/webhooks?x=<` reaches the webhook middleware); Rust 400. `http-1.5.0/src/uri/path.rs` `build_query_map` rejects 0x22, 0x3C and 0x3E. Backtick and `{` in the query behave the same.
  - Non-ASCII (valid UTF-8, not covered by the proposal): JS (llhttp) answers 400 for any byte ≥ 0x80 in path, query or fragment; Rust serves `/aé` (404 `/a%C3%A9`), `/ping?q=é` (200), `/ping#é` (200), `/a#é` (404). Invalid UTF-8 (single 0xE9): 400 on both sides. Tab and DEL: 400 on both sides. A fragment behaves the same when it holds only ASCII (`/a#"<>` → 404 `Cannot GET /a` on both).
  - Headers: Node's parser-level 400 is `HTTP/1.1 400 Bad Request` + `Connection: close` only. Rust's 400s (hyper parse errors and the unknown-method middleware) also carry `content-length: 0` and `date`. HEAD /ping: Node sends no `content-length`; Rust sends `content-length: 0`.

### Item 1 — raw `<`, `>`, backtick in the path; raw `"`, `<`, `>` in the query
- Decision: APPROVED WITH CONDITIONS.
- Reasons: hyper 1.13 parses the target into `http::Uri` before any axum/tower code runs; `http1::Builder` has no option to relax this; `http` 1.5 rejects these bytes (`scan_path_and_query`). Matching Node would need a fork of `http` (loses the maintained-crate property) or a byte rewriter in front of hyper, which must track HTTP/1 framing for keep-alive and pipelining — a second, security-sensitive request parser with smuggling risk. Browsers, curl and Octokit percent-encode these bytes; such requests come only from hand-made clients.
- Conditions:
  - C1: the proposal and the differences entry cover the query case (`"`, `<`, `>`), including that JS still serves the route and the webhook endpoint (it ignores the query), while Rust answers 400 — so a webhook URL whose query holds these raw bytes stops working; migration path: percent-encode them in the URL. ASSUMPTION (unverified): GitHub may already normalise such URLs; the entry must not claim either way without evidence.
  - C2: wire tests in `mergeable-server` pin the 400 for each of `<` `>` backtick in the path and `"` `<` `>` in the query, so a change in hyper/http shows up as a test failure. The proposal's table is corrected ("only `<`, `>` and backtick differ" is wrong).
  - C3: nothing is added to the ratchet or the goldens for these cases; the differences entry links the wire tests and the reproducing `nc` commands.

### Item 1a — non-ASCII bytes in the request target (found during the check)
- Decision: path and query REJECTED (implement parity); fragment APPROVED as a difference.
- Reasons: `request.uri().path()` and `.query()` keep the bytes, so a middleware placed like `reject_unknown_method` can answer Node's 400 (`connection: close`, empty body) before routing — parity is reachable. `http` drops the fragment in `PathAndQuery::from_shared` before any hook runs, so non-ASCII in a fragment cannot be detected without the rewriter rejected above.
- Conditions: the port answers 400 with `connection: close` and an empty body for any non-ASCII byte in path or query, before routing (including `/ping`), pinned by wire tests (`/aé`, `/ping?q=é`); the differences entry covers the fragment case (`GET /ping#é`: JS 400, Rust 200 PONG).

### Item 2 — `content-length: 0` on HEAD /ping
- Decision: REJECTED (implement parity).
- Reasons: the header is added by axum (`set_content_length` in `axum-0.8.9/src/routing/route.rs:190`, from an exact size hint), not hyper; hyper writes no implicit zero length for HEAD (`can_have_implicit_zero_content_length`, `hyper-1.13.0/src/proto/h1/role.rs:550`). Checked in a scratch axum 0.8.9 program: a HEAD answered with an empty body without an exact size hint (`Body::from_stream` of an empty stream) has no `content-length`, and a following GET on the same keep-alive connection is answered normally.
- Conditions: `head_ping_sends_the_headers_node_sends` asserts that `content-length` is absent and that a second request on the same connection is still served; the 404 page's explicit `content-length` on HEAD stays as it is (JS sends 144 there too).

### Item 3 — headers of bare 400 responses (unknown method, hyper parse errors)
- Decision: APPROVED WITH CONDITIONS.
- Reasons: for an empty non-HEAD response on HTTP/1.1, hyper always writes either `content-length: 0` or `transfer-encoding: chunked` (`role.rs:933-958`); an HTTP/1.1 response without either is impossible through hyper's API. Removing `date` only from these responses is also impossible (`auto_date_header` is per connection, and Node sends `Date` on every other response). The status, the empty body and the connection close all match.
- Conditions: the differences entry lists the exact Node and Rust header blocks (Rust adds `content-length: 0` and `date`); the existing unknown-method wire test keeps asserting status, `connection: close` and the empty body.

Regardless of approval, every implemented difference above gets a differences-chapter entry with a before/after state. Earlier decisions stand.

## Decision 5 — connection timeouts (phase 2a Task 4)
- Proposal: `docs/migration/proposals/connection-timeouts.md`, with the pair reviewer's addendum (hyper's single header-read timer forces a choice between 60 s and 5 s) and the task review's note that "GitHub opens a connection per delivery" is unverified.
- Measured offline (2026-11-29, `mergeable-js-sut:6f55264`, default `http.Server` settings, raw sockets, cases run in parallel): idle keep-alive after a response closed at 6.02 s; a partial head sent 0.3 s after a response, then silence, closed at 6.31 s without an answer; a trickled first head (1 byte/s), a silent new connection and a trickled second head after a response each got `HTTP/1.1 408 Request Timeout\r\nConnection: close\r\n\r\n` and a close, all three at 82.83 s.
- Source (Node 20.20.2 `_http_server`, read in the image): `resOnFinish` sets `socket.setTimeout(keepAliveTimeout + HTTP_SERVER_KEEP_ALIVE_TIMEOUT_BUFFER)` = 5000 + 1000 ms after each finished response (reset by socket activity) and calls `req._dump()` so an unread request body is still consumed; `checkConnections` runs every `connectionsCheckingInterval` (30 000 ms, from listen) and expires connections whose head is incomplete after `headersTimeout` (60 000 ms, measured from the message start, the connection start for the first message) or whose request is incomplete after `requestTimeout` (300 000 ms); `socketOnError` writes the 408 only when no response is in flight or its headers are not yet sent, then destroys the socket. The proposal's "Node checks at an interval" for the 6 s is wrong: that interval applies to the 408 timeouts only, giving 60–90 s and 300–330 s.
- Feasibility check: a scratch hyper 1.13 program (timeouts shortened to 1 s keep-alive and 2 s headers) reproduced each behaviour with an IO wrapper (last read/write time and message-start time, kept in shared per-connection state with the service's in-flight flag; on expiry it writes Node's 408 bytes and returns EOF, after which hyper sends nothing of its own: an incomplete head gives `on_error` → `None`, `hyper-1.13.0/src/proto/h1/role.rs:493-501`) and a per-connection loop calling the public `Connection::graceful_shutdown` (`server/conn/http1.rs:139`). Results: idle close at 1.05 s; 408 then close at 2.00 s for a trickled head and for a silent new connection; a 2.5 s handler was not cut and the connection closed 1 s after its answer; a partial head after a response was closed at 1.35 s without an answer. No HTTP parsing is involved; the "second state machine" reason does not hold.

### Item 1 — idle keep-alive timeout
- Decision: REJECTED (implement parity).
- Conditions: after each finished response with keep-alive, the connection closes once 6 s (5000 + 1000 ms) pass with no read or write; any socket activity resets the timer; no timer runs while a request is in flight; a partial head after a response does not stop it (closed without an answer, as measured). Wire tests with injected short durations pin: idle close; no cut during a long handler; close of a stalled partial head after a response, with no 408.

### Item 2 — headers timeout
- Decision: REJECTED (implement parity).
- Conditions: hyper's `header_read_timeout` is removed (a 60 s value would drop trickling clients silently before Node's window). A server-wide 30 s tick, started at listen, expires every connection whose current head is incomplete and whose message started more than 60 s before the tick (message start: the connection start for the first message, the first byte after the previous response for later ones); the expired connection gets exactly `HTTP/1.1 408 Request Timeout\r\nConnection: close\r\n\r\n` and is closed, and nothing else is written to it afterwards. Wire tests (short durations) pin the 408 bytes for a trickled head, for a silent new connection and for a trickled second head after a response.

### Item 3 — request timeout
- Decision: REJECTED (implement parity).
- Conditions: the same tick expires a request whose body is incomplete more than 300 s after its message start: if no response head has been written for it, it gets the exact 408 bytes and is closed, otherwise the socket is closed without writing. Like Node's `req._dump()`, the port keeps reading an unread request body after the response (holding the body until its end rather than letting hyper's `poll_drain_or_close_read` close the connection), so keep-alive and the timeout apply as in Node. Wire tests pin both branches. If hyper turns out unable to keep reading after the response, only that part comes back as a new proposal with measurements.

### Addendum rulings
- The choice between 60 s and 5 s for hyper's single timer is not ruled because neither is acceptable: each keeps a difference that items 1–2 show to be avoidable. Neither may ship as a temporary state without a new proposal.
- "GitHub opens a connection per delivery" is unverified and no longer supports anything; it is removed from the proposal or marked "ASSUMPTION (unverified)", and no differences-chapter entry may rely on it.
- The proposal is updated with these measurements and its status set to rejected; no differences-chapter entry results from this decision.

Earlier decisions stand.

## Decision 5 amendment — the request-timeout answer after a finished response (2026-11-29)
- Context: decision 5 item 3 said an expired incomplete request gets the 408 only "if no response head has been written for it". Measured in `mergeable-js-sut:6f55264` (standalone `http.createServer` with `requestTimeout: 2000`, `connectionsCheckingInterval: 250`, `Content-Length: 100` body trickled): a handler that finished its response (`res.end`) → the response, then `HTTP/1.1 408 Request Timeout\r\nConnection: close\r\n\r\n`, then close; a handler whose response is started but not ended → silent close; no response → 408 and close. `resOnFinish` detaches the response (`socket._httpMessage = null`), so `socketOnError` writes the 408 again once the response is finished.
- Ruling: item 3's condition is replaced: an expired incomplete request gets the exact 408 bytes and a close when no response is in flight (none started, or the previous one finished); it is closed without writing only while a response whose head is on the wire is unfinished.
- Conditions: `expiry_due` follows this rule; the wire test for a 404 sent before the body completes expects the 404 followed by the 408 bytes; a new wire test pins the silent close for a streaming response started and unfinished at expiry. Items 1, 2 and the addendum are met (checked at `1f7b686`).

## Decision 6 — HTTP/1.0 responses, the 408 write, and pipelined head starts (phase 2a Task 4 follow-up)
- Context: follow-up `0a12827` (Send Node's keep-alive headers). Keep-alive headers now match Node (measured matrix in `docs/migration/proposals/http-1-0-responses.md`, wire-tested); this satisfies the note given with decision 5's final check.

### Item 1 — status line for HTTP/1.0 requests
- JS: `HTTP/1.1 200 OK`; Rust: `HTTP/1.0 200 OK`.
- Decision: APPROVED WITH CONDITIONS.
- Reasons: hyper's `enforce_version` sets the response version to HTTP/1.0 for an HTTP/1.0 peer unconditionally (`hyper-1.13.0/src/proto/h1/conn.rs:700-708`); no builder option exists. Rewriting hyper's output needs response boundaries in the write stream, which hyper does not align with writes (Flatten mode appends the next head to unflushed bytes, `io.rs:135`; `try_keep_alive` from the read path, `conn.rs:315` and `:427`, returns writing to `Init` before a flush), so it is the output-side form of the rewriter rejected in decision 4. RFC 9112 permits either version in the status line.
- Conditions: differences-chapter entry with the before/after status line (migration path: none; clients accept both); a wire test pins the port's status line for an HTTP/1.0 request, so a hyper change is noticed.

### Item 2 — HTTP/1.0 keep-alive with `TE: chunked`
- Measured (2026-11-29, Node 20.20.2 in `mergeable-js-sut:6f55264`, `res.end('PONG')`, HTTP/1.0 with `Connection: keep-alive`): no `TE` → `Connection: close`, no `Content-Length`; `TE: chunked`, `gzip, chunked`, `x-chunked` → keep-alive pair, `Content-Length: 4`, open; HEAD with `TE: chunked` → keep-alive pair, no `Content-Length`, open; `TE: notchunked`, `chunkedx` → close. Source: `ServerResponse` sets `useChunkedEncodingByDefault = chunkExpression.test(req.headers.te)` (`/(?:^|\W)chunked(?:$|\W)/i`) for HTTP/1.0; `_storeHeader` keeps alive when the response has an explicit `Content-Length` or `useChunkedEncodingByDefault`, and adds the implicit `Content-Length` of `res.end` only in the latter case.
- Decision: REJECTED (implement parity).
- Conditions: on HTTP/1.0 the port keeps alive iff the request allows it and (the response sets `Content-Length` or the request's `TE` matches Node's `chunkExpression`); `GET /ping` then sends `Content-Length: 4` and `HEAD /ping` the keep-alive pair without a length; wire tests cover each measured `TE` value for GET and HEAD. Carry: Node would send `Transfer-Encoding: chunked` to such a client for an unsized body; hyper never sends chunked to HTTP/1.0 (`role.rs:933-937`). No current route sends an unsized body there; a route that does comes back to the gatekeeper.

### Item 3 — the 408 written with one `try_write`
- Decision: not a difference (APPROVED as parity).
- Reasons: `socketOnError` calls `this.write(response)` then `this.destroy(e)`; the write is tried synchronously and the rest queued, and `_destroy` closes the handle at once. ASSUMPTION (unverified, from libuv's documented `uv_close` behaviour, not measured): closing a stream cancels its queued writes, so Node sends only what fits immediately, as one `try_write` does, including a partial write. The port writes the 408 only with hyper's write buffer empty, as Node writes it only after `finish`.
- Conditions: the module doc states this equivalence with these references, including the ASSUMPTION mark.

### Item 4 — start of a partial head buffered with the previous request's last read
- Difference: when one read carries the end of a request and part of the next head, Node starts the next message at that read; the port starts it at the first later read. Bytes arriving in later reads are timed correctly.
- Decision: APPROVED WITH CONDITIONS.
- Reasons: parity needs the byte offset of the message boundary in the read stream, which hyper does not expose; inferring it from hyper's read polling depends on internals (`mid_message_detect_eof`) and timing. The case needs a client that pipelines a partial head together with a complete request.
- Conditions: `connection-timeouts.md` replaces "None known" with this case; the differences-chapter entry states the effect: the port's 408 for that head can come one or more 30 s ticks later than Node's, and while the earlier response is still running past 60 s, Node may expire that partial head (a 408 if the response has not started, otherwise a silent close of the connection) where the port finishes the response; a client that stalls afterwards is closed by the 6 s idle rule in both.

Earlier decisions stand.

## Decision 7 — response header case and the Date clock (phase 2a Task 4 follow-up)
- Context: the decision 6 round, up to `5759dd2` (Write response headers in Node's case and order). Decision 6's conditions are met in code, tests and docs (checked at `5759dd2`, 67 server tests passing); the differences-chapter entries it requires are carried as below.

### Carry of differences-chapter entries
- The chapter is written in plan 2e. Until then each proposal file keeps a "Drafted differences-chapter entries" section as the entry's source text; a draft for decision 6 item 1 (status line `HTTP/1.1` → `HTTP/1.0` for HTTP/1.0 requests; migration path: none) is added now. Plan 2e lists every approved difference as a checklist item linked to its decision (decision 4 items 1, 1a fragment and 3; decision 6 items 1 and 4; later ones as they come), and its exit check runs both ways: every chapter entry has a recorded approval and every approved item in this file has a chapter entry.

### Item 1 — `ETag` written as `Etag` (`docs/migration/proposals/header-case-order.md`)
- Decision: REJECTED (implement parity).
- Reasons: hyper documents for `preserve_header_case` that it records header cases in an extension on the `Request` and "will also look for and use such an extension in any provided `Response`" (`hyper-1.13.0/src/server/conn/http1.rs:312-320`); the server encoder uses that map when present and still title-cases names it does not hold (`role.rs:468-480`, `OrigCaseWriter` at `:603-643`). Checked in a scratch hyper 1.13 program: a `preserve_header_case(true)` connection over an in-memory `tokio::io::duplex` parses `GET / HTTP/1.1\r\nHost: a\r\nETag: x\r\n\r\n`; the captured request extensions, copied into the response with `extensions_mut().extend(..)` on a `title_case_headers(true)` connection, produced `X-Powered-By, Allow, Content-Type, Content-Length, ETag, Keep-Alive, Connection, Date`. This is hyper's documented forwarding use with public API only; no byte rewriting.
- Conditions: the case map is obtained once (at startup or lazily) through hyper's own parser as above and attached to every response that carries `ETag`; `headers_are_written_in_nodes_case_and_order` expects `ETag`; a comment names the mechanism and the hyper doc it rests on, so a hyper upgrade that changes it fails the test. The proposal's status becomes rejected with this decision.

### Item 2 — the clock of the `Date` header
- Measured (2026-11-29): the JS SUT run with `MERGEABLE_TEST_NOW=2020-01-02T03:04:05Z` answered `GET /ping` with `Date: Sun, 29 Nov 2026 15:33:42 GMT`, the wall clock. Node's `utcDate` (`internal/http`) uses `new Date()` from `primordials`, which the harness preload's fake timers do not replace.
- Decision: no difference. The port's `Date` uses the system wall clock, not the injected `Clock`; using the injected clock would create a difference under the harness.
- Conditions: a comment at `set_date` states this with the measurement; any later header that Node writes from the faked `Date` (application code, not Node internals) uses the injected `Clock`.

Earlier decisions stand.

## Decision 8 — HTTP edges of the webhook route (phase 2a Task 8)
- Proposal: `docs/migration/proposals/webhook-http-edges.md` (package `8b45d2b..db82585`; the measurements are in the proposal). Rulings rest on the implementer's measurements (raw sockets, `mergeable-js-sut:6f55264`, `--network none`) and on reading hyper 1.13, `http` 1.5 and serde_json; the gatekeeper did not re-measure this round.

### Item 1 — chunk sizes in upper-case hex
- Decision: APPROVED WITH CONDITIONS.
- Reasons: hyper writes `{len:X}` (`hyper-1.13.0/src/proto/h1/encode.rs:361`) with no option; the body's framing cannot be produced outside hyper for a kept-alive answer, and rewriting it on the socket is the output rewriter rejected in decisions 4 and 6. RFC 9112 §7.1 and RFC 5234 §2.3 make the case insignificant.
- Conditions: differences-chapter entry drafted in the proposal (carried per decision 7); the pinning test stays.

### Item 2 — HTTP/1.0 with `TE: chunked` and a `writeHead` answer
- Decision: APPROVED WITH CONDITIONS (the `Content-Length` form).
- Reasons: hyper never sends chunked to HTTP/1.0 (`role.rs:933-937`); of the two possible forms, `Content-Length` with keep-alive keeps Node's connection behaviour and the same body.
- Conditions: drafted entry; the pinning test stays. This closes decision 6 item 2's carry for `writeHead` answers.

### Item 3 — `Expect` values hyper does not continue
- Decision: REJECTED (implement parity).
- Reasons: the proposal's risk (unflushed bytes of an earlier answer) is already tracked by the connection layer's flush state, and hyper writes nothing for a request until its service returns. Node buffers a pipelined request's `writeContinue` on its response until that response gets the socket, so waiting for the previous response's flush is Node's own order.
- Conditions: for an HTTP/1.1 request whose `Expect` matches `/(?:^|\W)100-continue(?:$|\W)/i` and for which hyper sends no 100 of its own (any value other than exactly `100-continue`, or a request without a body), the service waits until the previous response is flushed, writes exactly `HTTP/1.1 100 Continue\r\n\r\n` (waiting for writability, not one `try_write`), and only then proceeds; the 100 does not change the response state of decision 5's amendment. hyper's own 100 is kept where it sends one, so a request never gets two. Wire tests: a list value, a body-less request, and a pipelined request behind an unflushed answer.

### Item 4 — the 431 at the edges
- (a) trailing white space of a value, (b) more than 2000 headers, (c) a head over hyper's read buffer, (e) timing while the head is arriving, (f) an oversized head in the same read as an earlier pipelined request: APPROVED WITH CONDITIONS. Reasons: (a) httparse drops the white space before the port sees it; (b) Node keeps the first 2000 header lines, and their order across names is not available from `HeaderMap` (hyper's `OriginalHeaderOrder` is ffi-only), so raising the limit would trade the 431 for an inexact header set at a larger per-request cost; (c) only a head over 417,792 bytes made mostly of uncounted white space reaches it, and matching Node would need an unbounded read buffer; (e) and (f) need the head's bytes before hyper's parse or the message boundary in the read stream (decision 6 item 4). Condition: one drafted entry listing all five with their effect, including that a head that never completes gets the port's 408 (60–90 s) where Node answers 431 as soon as the limit is reached.
- (d) fragment: APPROVED (as decision 4 item 1a). Absolute-form scheme and host: REJECTED (implement parity): `http::Uri` keeps scheme and authority, and the scheme loses only its case, so the counted length equals the target as sent minus the fragment. Conditions: the count uses scheme, `://`, authority and `path_and_query().as_str()`; wire tests near the 16384 boundary with an absolute-form target, with and without a path, and with an upper-case scheme.

### Item 5 — the fragment in `Unknown route` and the 422 message
- Decision: APPROVED WITH CONDITIONS, as decision 4 item 1a. Condition: the fragment entry of decision 4 covers these messages, with an example.

### Item 6 — JSON that `JSON.parse` accepts
- Depth over 128: REJECTED (implement parity). serde_json's `unbounded_depth` with `serde_stacker` (both maintained) removes the limit. Conditions: an iterative drop (and no recursive `Debug`/`Display`) for deep values, as serde_json's documentation requires; the same applies wherever the port parses JSON that JS parses with `JSON.parse` (API responses included); tests at depth 129 and 100,000; measure the depth at which Node itself fails (`JSON.parse` or later code), and treat a JS failure there as a decision 2 / §5.4 case.
- Lone surrogate escapes and numbers beyond `f64` (`1e400`): APPROVED WITH CONDITIONS. Reasons: parity would need a UTF-16 string model throughout (JS keeps and re-escapes the surrogate) or a JS number model with `Infinity` and its serialisation; neither is reasonable for input GitHub produces from UTF-8 text and bounded integers. ASSUMPTION (unverified): GitHub deliveries contain neither. Conditions: the port answers 400 `SyntaxError: Invalid JSON` without panicking (pinned by tests); drafted entry with the examples.

### Item 7 — a signed payload that is a number, a string or `true`
- JS: `@octokit/webhooks`' `receive` throws on `"action" in payload`, the middleware's catch fails, and Node exits without an answer and without outbound requests (measured).
- Ruling: design §5.4 (crash without outbound behaviour): scenarios marked `undefined: true`, safety-only comparison; decision 2 C3 (the Rust response is fixed in code and documented: 500 `{"error":"Error: An Unspecified error occurred"}`, nothing dispatched), C4 (panic detection) and C7 (differences entry: JS restarts with a cold cache and repeated startup traffic, loses in-flight deliveries, stops the scheduler interval until the restart; Rust keeps serving) apply.
- Conditions: a `BUGS.md` entry (next free id, BUG-063 if still free) naming the throwing statements (`receive`'s `"action" in payload`; the catch at `dist-node/index.js:629`) and the scenarios; recorded scenarios `runtime/webhook/non_object_payload_number_crash`, `..._string_crash` and `..._true_crash` with `undefined: true` and `bugs:`; no trigger after the crashing delivery and no scheduler (C1, C2); the unit test for all three stays; the BUGS.md entry is fixed only after the parity tag.

### Item 8 — Express's 404 waits for the request body
- Decision: REJECTED (implement parity).
- Reasons: finalhandler answers on `onFinished(req)` after `req.resume()`; the port can read the body to its end before answering. hyper's 100 Continue then goes out when the body is first read, as Node's does, and decision 5's request timeout covers a body that never ends.
- Conditions: the 404 handler drains the body before answering; wire tests: `POST /ping` with `Expect: 100-continue` and the body sent 400 ms later (100 at once, 404 after the body), and a slow body without `Expect`. Probot's `Unknown route` 404 keeps answering at once (measured).

Approved items here are carried to plan 2e's differences checklist per decision 7. Earlier decisions stand.

## Decision 8 check and amendment (2026-11-30)
- Checked at `8efd47a` (fix round 1 of Task 8): conditions of items 1–8 met; one test added below.
- Item 3: hyper 1.13 hands a pipelined request to the app only after the previous answer is flushed, so the wait for the flush never blocks today and the wire test cannot exercise it. Accepted; condition: a state-level unit test pins that `previous_response_flushed` stays pending while `unflushed` is set and completes once the flush is signalled.
- Item 6, GitHub API responses: carried (`phase2-carries.md`) to the 2b task that first decodes API response bodies into values or changes the client's JSON handling, whichever comes first. Conditions: that task makes parse, drop and stringify depth-safe together and measures Octokit's `toErrorMessage` on a deep error body (a Node failure there is a decision 2 / §5.4 case); no golden or fuzz run compares API JSON deeper than 128 before then; until then a deep API body gives a decode error, never a panic or stack overflow, pinned by a client test.
- New residuals, APPROVED: an absolute-form target without a path counts one byte more than in Node (`http` reads it as `/`); an echoed absolute-form scheme is lower-case (`http::Scheme` keeps standard schemes without their case). Both are drafted (431 entry; decision 4's fragment entry) and pinned.
- User decisions (CA trust store; Probot's default app routes dropped) are recorded by the controller; each gets a differences-chapter entry carried to plan 2e like the approved items.

## User decisions (2026-11-30)
Recorded by the controller; the gatekeeper was informed. Each gets a differences-chapter entry (drafted in `proposals/ca-trust.md` and `proposals/probot-default-app.md`) carried to plan 2e like the approved items.

### CA trust store
- Decision (user, verbatim): "the difference is accepted by me just document it".
- Difference: the port trusts the operating system's CA store; Node 20 trusts its bundled Mozilla root list and adds the file named by `NODE_EXTRA_CA_CERTS`.
- Facts, verified: image `mergeable-js-sut:6f55264` runs Node v20.20.2 (OpenSSL 3.0.19); `node --help` lists `--use-bundled-ca` as the default, `--use-openssl-ca` as the opt-in, and `NODE_EXTRA_CA_CERTS` (additional CA file, read once at process start); `tls.rootCertificates.length` is 144. reqwest 0.13.5 with rustls verifies through rustls-platform-verifier 0.7.1; its `Cargo.toml` pulls `rustls-native-certs` for unix targets other than Android and Apple, `security-framework` for Apple targets, and `webpki-root-certs` only for `wasm32` (and as a dev-dependency).
- Consequence: the production image must install `ca-certificates`; extra CAs go into the OS store.

### Probot's default app routes
- Decision (user): option (b). The port does not serve Probot's `defaultApp` routes: `GET /` (302 to `/probot`), `GET /probot` (landing page with package name, version and description) and `/probot/static/` (css, images) answer the express 404 page.
- Consequence: the ported helm chart (plan 2e) probes `/ping` for liveness and readiness; the reference chart (`reference/mergeable/helm/mergeable/templates/deployment.yaml`, lines 61 and 65) probes `/probot`. Task 4b of the phase-2a plan is removed.

## Decision 9 — rate-limit endpoint edges (phase 2a Task 9)
- Source: the Task 9 package `cd8f3d9..f932467`; its measurements are in `docs/migration/proposals/ratelimit-edges.md` ("Measured"). Rulings rest on the implementer's measurements in `mergeable-js-sut:6f55264` and on Probot 13.0.2's `octokit/get-authenticated-octokit.js:26` (`id: String(installationId)`), read in the image.

### Item 1 — an undecodable route parameter (`/github-ratelimit/%zz`)
- JS: finalhandler's 400 page; with `NODE_ENV=production` its `<pre>` holds `Bad Request`, otherwise the escaped `err.stack` (`URIError: Failed to decode param '%zz'` and its frames).
- Ruling: parity for the mode switch; the stack frames fall under design §2 and §5.4 (runtime text). The `URIError: Failed to decode param '<value>'` line is authored by express (`router/layer.js` `decode_param`) and must match.
- Conditions: the port reads `NODE_ENV` as finalhandler does (`production` → status message; anything else, unset included → the error page with express's message line, HTML-escaped as finalhandler does, frames omitted); router tests for both modes; a scenario with `NODE_ENV=production` if the harness can set it, otherwise a carry naming the harness gap; differences entry with the dev-mode before/after (§5.4 class; frames contain JS file paths).

### Item 2 — a `/rate_limit` 2xx body with a binary content type
- JS: Octokit returns an `ArrayBuffer`; `data.resources.core` throws, so the endpoint answers `installation error: Cannot read properties of undefined (reading 'core')`.
- Decision: REJECTED (implement parity).
- Reasons: the port already produces V8's TypeError texts for a missing `resources`; an `ArrayBuffer` (and a string body for text content types) has no `resources` property, so treating such a body as a value without properties gives the same text.
- Conditions: the body follows Octokit's data kinds (JSON value, string, `ArrayBuffer`) with JavaScript property access on each; tests for a binary and a text content type.

### Item 3 — throttle group key
- JS: `String(installationId)` of the value passed to `auth()`; the endpoint passes the raw parameter text (measured; `proposals/ratelimit-edges.md`), so `1e3` and `1000` are separate groups, while auth-app's `Number()` makes them share a token.
- Decision: REJECTED (implement parity): tokens stay keyed by the number; throttle groups are keyed by the string Probot uses (the raw parameter text for this route, the JavaScript `String` of the payload's number for webhooks).
- Conditions: a unit test that `1e3` and `1000` share a token and use separate throttle groups.

### Item 4 — transport failures still carrying reqwest's text
- Ruling: covered by design §5.4 (library and runtime error text), no divergence proposal needed; the mergeable-authored prefix (`installation error: `) must match.
- Conditions: any golden that contains such text uses a typed placeholder (e.g. `<transport-error>`); the differences entry lists the unmatched kinds (TLS errors, other errnos including ENETUNREACH's local-address suffix, mixed refused/timed-out multi-address, more than about 40 addresses, unmapped getaddrinfo codes) with an example.

### Item 5 — multi-address order
- Ruling: accepted with the ASSUMPTION (unverified) kept marked in code and docs: the order shows only in the multi-address connect-timeout text (item 4's class) and in which address is tried first; both reach the same host.
- Conditions: no golden depends on the order of a mixed-family host; tests use single-address or single-family hosts.

### Item 6 — an empty OS trust store
- Ruling: accepted as part of the user's CA trust decision (an empty OS store trusts nothing); starting the app, as Node does, is correct.
- Conditions: a warning at startup when no trusted roots were loaded (logs are not contract; this is operational safety); the CA trust differences entry adds that an empty OS store makes every HTTPS request fail, with the migration path "install the OS CA bundle (e.g. `ca-certificates`)"; plan 2e's production image installs it (carry), and a smoke test there makes one HTTPS request.

Earlier decisions stand.

## Decision 10 — `/metrics` exposition (phase 2a Task 10, ruling 2a-R4)
- Proposal: `docs/migration/proposals/metrics-exposition.md` (commit `1b4fb05`). Basis: user decision 2026-11-29 (ruling 2a-R4) allows a maintained crate with different formatting when none is compatible; the spike found none (no crate prints families without samples or `Nan`).

### Crate
- Decision: APPROVED: tikv `prometheus` 0.14.0 with `default-features = false`.
- Reasons: it prints the same family names, HELP texts, TYPE lines, bucket bounds and values as prom-client, so the rule hides only layout; `prometheus-client` would require hiding name (`_total`) and HELP (`.`) changes and shows different bucket bounds. Maintenance (repository not archived, last push 2025-12-31) is acceptable; a later crate change needs a new decision.

### Rule `metrics_exposition`
- Decision: APPROVED WITH CONDITIONS, scope exactly as follows.
- Applies only to `GET /metrics` response bodies (`metrics_bodies`), after `metrics_runtime` and `metrics_timing`. A body that does not parse completely as text format 0.0.4 (`# HELP`, `# TYPE`, samples; any other line included) stays unchanged, so the comparison fails closed.
- May hide: blank lines and the final newline; family order; sample order within a family; label order within a sample; the spelling of a sample value that parses to the same `f64` (`NaN`/`Nan`/`nan` as one NaN, `1e+21` vs `1000000000000000000000`); the `# HELP` and `# TYPE` lines of a family with no sample.
- Must keep: every family with a sample (name, TYPE, HELP text); every sample (metric name, full label set with values, value); `le` and every other label value compared as unescaped text, never as numbers; HELP texts compared unescaped; missing or extra samples and families with samples; `<timing>` only where `metrics_timing` put it. NaN canonicalisation applies to sample values only, never to label values or HELP texts.
- Near-miss tests: the proposal's six, plus `keeps_nan_label_value` (a label value `Nan` vs `NaN` stays different), `keeps_escaped_label_value` (a route with `"` and `\` matches only when the unescaped values are equal), and `unparseable_body_stays_raw`.
- Port conditions: the response carries prom-client's `Content-Type: text/plain; version=0.0.4; charset=utf-8` and Node's header set and order (decision 7); a server test pins all six registered families (name, HELP, TYPE, label names, bucket bounds), since the rule cannot see families without samples; a gauge set from a missing rate-limit header holds NaN.
- `runtime/metrics/` is re-recorded in its own commit after the rule's commit; the pair reviewer checks that the re-recorded bodies differ from the old ones only within the rule's scope.
- Ledger: BUG-031 (`Nan`) changes status to "not reproduced: formatting per 2a-R4 and decision 10".
- Differences entry: the proposal's draft, plus the `Content-Type` staying as in JS and BUG-031's NaN spelling; carried to plan 2e.

### Item 1 — requests JS answers before the metrics middleware
- `GET /` and `GET /probot`: the port does not count them (parity). Conditions: measure in the image which methods (at least GET, HEAD, OPTIONS) and which path spellings (case, trailing slash, query) go uncounted on `/` and `/probot`, and mirror exactly that set; other methods stay counted; router tests.
- `/probot/static/` files that exist in Probot 13.0.2: REJECTED as a 2a-R5 consequence; the port does not count GET and HEAD of each existing file's plain path, nor the directory request serve-static redirects (measure `/probot/static` and `/probot/static/`). The file list is taken from the image and pinned in a test. Encoded or dot-segment spellings of those paths: APPROVED as a residual of 2a-R5 (would need serve-static's path resolution); listed in the 2a-R5 differences entry.

### Item 2 — the two `rate_limit_headers_*` goldens
- Not a difference: the gauges are set only by the delivery's octokit hook (`lib/mergeable.js:54-63`). The ratchet lists the eight other `runtime/metrics/` ids explicitly; `phase2-carries.md` carries the two goldens and `Metrics::set_ratelimit`'s production caller to plan 2b.

### Item 3 — request and response length histograms
- Not a difference: JS registers them with empty buckets and never observes them. The port omits the length parameters and registers both families (covered by the registration test above); the differences entry notes they no longer appear in the body.

### Item 4 — route label and `/metrics` exclusion
- Parity as proposed (`url.parse` pathname, `url-value-parser` 2.2.0 masks with `#val`, `/metrics` not counted after that normalisation); unit tests with the masks' cases.

Earlier decisions stand.

## Decision 10 check and amendment (2026-11-30)
- Checked at `a3af070`: conditions met (rule scope and fail-closed parsing with the required near-miss tests; re-recorded goldens differ only within the rule's scope, read by the gatekeeper; Content-Type and header order; six families registered; NaN gauge; measured uncounted set with Probot's three static files, in the proposal's "Measured for decision 10's conditions"; route labels; BUG-031 status; drafted entries; 2b carry).
- (a) `/probot/static//robot.svg` (doubled slash), served uncounted by JS and counted by the port: APPROVED with the encoded and dot-segment spellings (needs serve-static's path resolution); listed in the 2a-R5 entry.
- (b) a raw `#` in the target: APPROVED. `url.parse` drops the fragment too; the residual is its slow-path escaping triggered by the `#` (example, from Node's slow-path behaviour, not measured: `/a{b#c` would be labelled `/a%7Bb` in JS and `/a{b` in the port), which the port cannot detect because `http::Uri` drops the fragment (decision 4 item 1a). Listed in the drafted entry.
- (c) a target whose `url.parse` pathname is null (`//user@host`): not a residual but a JS crash. Measured in `mergeable-js-sut:6f55264` with `ENABLE_METRICS_ENDPOINT=true`: `GET //user@host` ends the process (exit 1, `TypeError: Cannot read properties of null (reading 'split')` in url-value-parser's `getPathChunks`, from `normalizePath` in `response-time`'s `onHeaders`), before any byte of the answer and without outbound requests. Ruling: design §5.4 (crash without outbound behaviour) with decision 2 C3, C4 and C7, as in decision 8 item 7. Conditions: a `BUGS.md` entry (next free id, BUG-065 if still free) naming the throwing statements and the class of targets (those `normalizePath` throws on, as pinned in `route_labels_match_normalize_path`); a scenario `runtime/metrics/null_pathname_target_crash` with `ENABLE_METRICS_ENDPOINT=true`, `undefined: true` and `bugs:`, or a carry naming the harness gap if the harness cannot send that raw target; the port's fixed answer (the express 404 page, not counted) pinned by a test and documented (C3); the C7 differences entry; the drafted residual sentence is replaced by this.
- (d) tikv's default buckets on the never-observed length histograms: APPROVED (never observed, never shown). The registration test pins that these two families are never observed (no request leaves a sample in them) instead of their bucket bounds; the drafted entry keeps its note.
- Commit order: the rule commit and the re-record commit are squashed into one (the separate golden diff has been reviewed; the intermediate commit's failing `record --check` is avoidable), with the message stating that the goldens change only within the rule's scope.
