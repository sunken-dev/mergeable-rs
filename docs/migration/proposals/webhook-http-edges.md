# Proposal: HTTP differences left on the webhook route and the server edges

Status: proposed (phase 2a Task 8); decisions pending.

Measured on 2026-11-30 with raw sockets against `mergeable-js-sut:6f55264` (Node 20.20.2, Probot 13.0.2, `@octokit/webhooks` 12.1.2, run with `--network none`) and against the port built from the Task 8 tree. Everything else measured on the webhook route matches byte for byte apart from `Date` and decision 6 item 1's status line: the order of checks and every status and body, the lower-case `content-type` and `accept` names of Probot's `writeHead` answers, chunked framing on HTTP/1.1, close-delimited bodies on HTTP/1.0, HEAD without length, the 202 `still processing` after 9 s, `Expect` (100 and 417), and the 431 for heads over Node's `maxHeaderSize`.

## Item 1 — chunk sizes in upper-case hex
- Node: `5c\r\n{"error":...}\r\n0\r\n\r\n`; port: `5C\r\n...`. Affects the chunked answers (415, 400 for missing headers, 404 `Unknown route`, 422, 417) whose length has a hex letter.
- Why: hyper writes `{len:X}` (`hyper-1.13.0/src/proto/h1/encode.rs:361`); no option. Rewriting it is the output rewriter decision 6 item 1 rejected.
- Effect: none for a conforming client; `chunk-size = 1*HEXDIG` (RFC 9112 §7.1) and ABNF letters are case-insensitive (RFC 5234 §2.3).
- Pinned by `app::tests::webhook_answers_after_write_head_are_framed_like_node`.
- Asked: approve as a difference.

## Item 2 — HTTP/1.0 with `TE: chunked` and a `writeHead` answer
- Node: `Transfer-Encoding: chunked` with the keep-alive pair; port: `Content-Length` with the keep-alive pair. The connection stays open on both.
- Why: hyper never sends chunked encoding to an HTTP/1.0 client (`role.rs:933-937`); decision 6 item 2's carry sends this case back. The other option, a close-delimited body with `Connection: close`, would also lose the keep-alive.
- Pinned by `app::tests::webhook_answers_after_write_head_are_framed_like_node`.
- Asked: approve the `Content-Length` form.

## Item 3 — `Expect` values hyper does not continue
- Node writes `HTTP/1.1 100 Continue` for any HTTP/1.1 `Expect` matching `/(?:^|\W)100-continue(?:$|\W)/i` (`x, 100-continue` included), with or without a body. The port's `100 Continue` comes from hyper, which sends it only for a value of exactly `100-continue` on a request with a body (`conn.rs:308-318`, `role.rs:332`).
- Effect: a body-less request gets its answer without the interim line; a client that sends a list value waits its own timeout before it sends the body.
- Why: writing the interim line ourselves means writing on the socket beside hyper, which can still hold unflushed bytes of a pipelined earlier answer (the rewriter class of decisions 4 and 6).
- Pinned by `app::tests::expectations_hyper_does_not_continue`.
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
- Port: 500 `{"error":"Error: An Unspecified error occurred"}`, the middleware's text for an error it cannot describe; nothing is dispatched. Pinned by `webhook::tests::payloads_and_event_names_are_checked_like_receive`.
- Asked: confirm this answer under decision 2 C3; the crash needs a `BUGS.md` id and the C7 differences entry.

## Item 8 — found on the way, not changed: Express's 404 waits for the request body
- finalhandler answers only once the request body has been read (`onFinished(req, write)` after `req.resume()`). Measured: `POST /ping` with `Expect: 100-continue` and the body sent 400 ms later: Node writes `100 Continue` at once and the 404 after the body; the port writes the 404 at once. Without `Expect` the same holds for any body that arrives slowly.
- This is the Express 404 of Task 4, not the webhook route (Probot's `Unknown route` 404 does not wait, measured).
- Asked: rule whether the port's 404 waits for the body.
