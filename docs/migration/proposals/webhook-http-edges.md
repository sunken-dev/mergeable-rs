# Proposal: HTTP differences left on the webhook route and the server edges

Status: decided by decision 8 in `docs/migration/divergence-decisions.md`: items 1, 2, 4 (a–c, e, f, the fragment of d), 5 and 6 (lone surrogates, `1e400`) approved with conditions; items 3, 4d (absolute-form count), 6 (depth) and 8 rejected, parity implemented; item 7 is a design §5.4 crash (BUG-063). The drafted differences-chapter entries are at the end.

Measured on 2026-11-30 with raw sockets against `mergeable-js-sut:6f55264` (Node 20.20.2, Probot 13.0.2, `@octokit/webhooks` 12.1.2, run with `--network none`) and against the port built from the Task 8 tree. Everything else measured on the webhook route matches byte for byte apart from `Date` and decision 6 item 1's status line: the order of checks and every status and body, the lower-case `content-type` and `accept` names of Probot's `writeHead` answers, chunked framing on HTTP/1.1, close-delimited bodies on HTTP/1.0, HEAD without length, the 202 `still processing` after 9 s, `Expect` (100 and 417), and the 431 for heads over Node's `maxHeaderSize`.

## Item 1 — chunk sizes in upper-case hex
- Node: `5c\r\n{"error":...}\r\n0\r\n\r\n`; port: `5C\r\n...`. Affects the chunked answers (415, 400 for missing headers, 404 `Unknown route`, 422, 417) whose length has a hex letter.
- Why: hyper writes `{len:X}` (`hyper-1.13.0/src/proto/h1/encode.rs:361`); no option. Rewriting it is the output rewriter decision 6 item 1 rejected.
- Effect: none for a conforming client; `chunk-size = 1*HEXDIG` (RFC 9112 §7.1) and ABNF letters are case-insensitive (RFC 5234 §2.3).
- Asked: approve as a difference.

## Item 2 — HTTP/1.0 with `TE: chunked` and a `writeHead` answer
- Node: `Transfer-Encoding: chunked` with the keep-alive pair; port: `Content-Length` with the keep-alive pair. The connection stays open on both.
- Why: hyper never sends chunked encoding to an HTTP/1.0 client (`role.rs:933-937`); decision 6 item 2's carry sends this case back. The other option, a close-delimited body with `Connection: close`, would also lose the keep-alive.
- Asked: approve the `Content-Length` form.

## Item 3 — `Expect` values hyper does not continue
- Node writes `HTTP/1.1 100 Continue` for any HTTP/1.1 `Expect` matching `/(?:^|\W)100-continue(?:$|\W)/i` (`x, 100-continue` included), with or without a body. The port's `100 Continue` comes from hyper, which sends it only for a value of exactly `100-continue` on a request with a body (`conn.rs:308-318`, `role.rs:332`).
- Effect: a body-less request gets its answer without the interim line; a client that sends a list value waits its own timeout before it sends the body.
- Why: writing the interim line ourselves means writing on the socket beside hyper, which can still hold unflushed bytes of a pipelined earlier answer (the rewriter class of decisions 4 and 6).
- Rejected by decision 8: parity is implemented and tested by `app::tests::every_expectation_node_continues_gets_one_100_continue` and `connection::tests::a_pipelined_100_continue_waits_for_the_previous_response`.
- Asked: approve as a difference.

## Item 4 — the 431 at the edges
Node answers `HTTP/1.1 431 Request Header Fields Too Large\r\nConnection: close\r\n\r\n` once the request target plus every header name and value (leading white space excluded) reaches 16384 bytes. The port counts the same from hyper's parsed head and writes the same bytes. Left over:
- a value's trailing white space: Node counts it, httparse drops it before the count (pinned in `app::tests::heads_over_nodes_header_limit_get_its_431`);
- more than 2000 headers: Node keeps the first 2000 and ignores the rest; hyper answers its own 431 (with `Content-Length: 0` and `Date`; pinned by `app::tests::heads_with_more_than_2000_headers_get_hypers_431`); raising hyper's limit costs a header array of that size per request;
- a head larger than hyper's read buffer (417,792 bytes): hyper's own 431, as above;
- a fragment and the scheme and host of an absolute-form target count in Node, not in the port (`http` keeps neither in the path and query);
- timing: Node answers while the head is still arriving, the port once it is complete;
- an oversized head in the same read as an earlier pipelined request: Node answers by the earlier response's state at that moment (after a synchronous `/ping`: a silent close; before an asynchronous answer has started: the 431 and no earlier answer); the port gives the earlier answer, then the 431. With the head in a later read both give the earlier answer and the 431.
- Asked: approve these as differences.

## Item 5 — the fragment in `Unknown route`
- `GET /api/github/webhooks#x`: Node `{"error":"Unknown route: GET /api/github/webhooks#x"}`; port the same without `#x`. The same holds for the 422 message.
- Why: `http` drops the fragment before any app code runs; decision 4 item 1a approved the fragment case for the same reason.
- Asked: approve as a difference.

## Item 6 — JSON that `JSON.parse` accepts and serde_json rejects
- A signed body with a lone surrogate escape (`{"a":"\ud800"}`), nesting deeper than 128 levels, or a number beyond the `f64` range (`1e400`, Infinity in JavaScript): Node accepts (200 `ok`), the port answers 400 `SyntaxError: Invalid JSON`.
- ASSUMPTION (unverified): GitHub's deliveries contain none of these.
- Options: (a) approve as differences; (b) lift serde_json's depth limit (`unbounded_depth` with `serde_stacker`, a new crate) and approve the other two.
- Pinned by: nothing yet; a test follows the decision.

## Item 7 — a payload that is neither object, array nor false-like (decision 2)
- A signed `1`, `"x"` or `true`: `@octokit/webhooks`' `receive` throws a `TypeError` (`"action" in payload`), and the middleware's catch block fails on it (`err.message` of `undefined`, `dist-node/index.js:629`), so the Node process exits with no answer (measured).
- Port: 500 `{"error":"Error: An Unspecified error occurred"}`, the middleware's text for an error it cannot describe; nothing is dispatched.
- Asked: confirm this answer under decision 2 C3; the crash needs a `BUGS.md` id and the C7 differences entry.

## Item 8 — found on the way, not changed: Express's 404 waits for the request body
- finalhandler answers only once the request body has been read (`onFinished(req, write)` after `req.resume()`). Measured: `POST /ping` with `Expect: 100-continue` and the body sent 400 ms later: Node writes `100 Continue` at once and the 404 after the body; the port writes the 404 at once. Without `Expect` the same holds for any body that arrives slowly.
- This is the Express 404 of Task 4, not the webhook route (Probot's `Unknown route` 404 does not wait, measured).
- Asked: rule whether the port's 404 waits for the body.

## Drafted differences-chapter entries

**Chunk sizes in upper-case hex (decision 8 item 1).**
Before (JS): a chunked answer writes its chunk size in lower-case hex, `5c\r\n{"error":...}\r\n0\r\n\r\n`.
After (Rust): `5C\r\n...`; the body and the framing are the same. Affects the webhook route's 415, 400 (missing headers), 404 `Unknown route`, 422 and the 417 when the length has a hex letter.
Migration path: none; chunk sizes are case-insensitive (RFC 9112 §7.1, RFC 5234 §2.3). Pinned by `app::tests::webhook_answers_after_write_head_are_framed_like_node`.

**`writeHead` answers to HTTP/1.0 with `TE: chunked` (decision 8 item 2).**
Before (JS): `Transfer-Encoding: chunked` and the keep-alive pair.
After (Rust): `Content-Length` and the keep-alive pair; same body, the connection stays open.
Migration path: none. Pinned by `app::tests::webhook_answers_after_write_head_are_framed_like_node`.

**The 431 at the edges (decision 8 item 4 a–c, e, f).**
Before (JS): Node answers `HTTP/1.1 431 Request Header Fields Too Large\r\nConnection: close\r\n\r\n` as soon as the target plus every header name and value reaches 16384 bytes, while the head is still arriving.
After (Rust): the same bytes for the same count, with these exceptions:
- a value's trailing white space is not counted (httparse drops it), so such a head can be served where JS answers 431;
- a head with more than 2000 headers gets hyper's 431 with `Content-Length: 0` and `Date`, where Node keeps the first 2000 and serves the request;
- a head over 417,792 bytes gets the same hyper 431;
- the 431 is written once the head is complete; a head that never completes gets the port's 408 after the headers timeout (60–90 s) where Node answers 431 at once;
- an oversized head in the same read as an earlier pipelined request: Node answers by the earlier response's state (a silent close after a synchronous answer, the 431 and no earlier answer before an asynchronous one), the port gives the earlier answer, then the 431;
- an absolute-form target without a path counts one byte more (`http` reads it as `/`).
Migration path: none for GitHub's deliveries, which stay far below the limit. Pinned by `app::tests::heads_over_nodes_header_limit_get_its_431`, `app::tests::heads_with_more_than_2000_headers_get_hypers_431` and `app::tests::absolute_form_targets_count_as_sent`.

**The fragment in the route's messages (decision 8 items 4d and 5).** Covered by decision 4's fragment entry (`docs/migration/proposals/raw-request-target.md`), which carries the example.

**JSON that only `JSON.parse` accepts (decision 8 item 6).**
Before (JS): a signed delivery whose body holds a lone surrogate escape (`{"a":"\ud800"}`) or a number beyond the double range (`{"a":1e400}`, Infinity) is accepted: 200 `ok`.
After (Rust): 400 `{"error":"SyntaxError: Invalid JSON"}`. Nesting depth is not limited on either side.
Migration path: none; GitHub produces neither (ASSUMPTION, unverified). Pinned by `webhook::tests::json_that_only_json_parse_accepts_is_invalid` and `mergeable_core::json`'s tests.

**A signed payload that is a number, a string or `true` (decision 8 item 7, BUG-063, decision 2 C7).**
Before (JS): the process exits without an answer and without outbound requests; a process manager restarts it with a cold configuration and settings cache and repeats its startup traffic; deliveries in flight are lost and the hourly scheduler interval stops until the restart.
After (Rust): 500 `{"error":"Error: An Unspecified error occurred"}`, nothing is dispatched, and the app keeps serving with its caches and scheduler.
Migration path: none required; operators relying on restart-on-crash should know it no longer happens. Pinned by `webhook::tests::payloads_and_event_names_are_checked_like_receive` and the `runtime/webhook/non_object_payload_*_crash` scenarios (`undefined: true`).
