# Proposal: connection timeouts

Status: rejected by decision 5 of `docs/migration/divergence-decisions.md`. Parity is feasible and implemented in `crates/mergeable-server/src/connection.rs`; no differences-chapter entry results.

## JS behaviour

Node 20.20.2 `http.Server` defaults, read in image `mergeable-js-sut:6f55264` (`node -e 'const s=require("http").createServer(); console.log(s.headersTimeout, s.requestTimeout, s.keepAliveTimeout)'` prints `60000 300000 5000`). Neither Probot 13 (`lib`) nor Express nor mergeable (`index.js`, `lib`) sets `headersTimeout`, `requestTimeout`, `keepAliveTimeout` or `server.timeout` (grep found none).

Source (`_http_server`, Node 20.20.2, read in the image):
- `resOnFinish` calls `socket.setTimeout(keepAliveTimeout + HTTP_SERVER_KEEP_ALIVE_TIMEOUT_BUFFER)`, 5000 + 1000 ms, after each finished response; socket activity resets it. It also calls `req._dump()`, so an unread request body is still consumed.
- `checkConnections` runs every `connectionsCheckingInterval` (30 000 ms, from listen) and expires connections whose head is incomplete `headersTimeout` (60 000 ms) after the message start (the connection start for the first message), or whose request is incomplete `requestTimeout` (300 000 ms) after it. `socketOnError` writes `HTTP/1.1 408 Request Timeout\r\nConnection: close\r\n\r\n` only when no response is in flight or its headers are not yet sent, then destroys the socket.

Measured against an Express app in the image, raw sockets, cases run in parallel:

| Situation | JS |
|---|---|
| keep-alive connection idle after a complete answer | closed after 6.02 s |
| partial head sent 0.3 s after a response, then silence | closed after 6.31 s, no answer |
| first head trickled at 1 byte per second | `HTTP/1.1 408 Request Timeout` + `Connection: close`, closed at 82.83 s |
| silent new connection | the same 408, closed at 82.83 s |
| second head trickled after a response | the same 408, closed at 82.83 s |

The 408 cases fall between 60 and 90 s because the 30 s tick checks the 60 s limit; the 6 s idle close is a socket timer, not the tick. A request incomplete after 300 s expires between 300 s and 330 s (documented in the source, not measured).

## Rust behaviour

hyper 1.13 has no idle or request timeout, and its `header_read_timeout` is one timer for both the head read and the idle wait, so neither 60 s nor 5 s would match. The port does not use it. `connection.rs` wraps the socket (no HTTP parsing): it records the time of the last read or write, the message start and whether the head and the request are complete, ends idle connections, and a response body wrapper marks the response finished when its body ends; an expired or idle connection is closed by dropping hyper's connection future, which destroys the socket whatever hyper is doing (a stalled writer or a body drain included). It runs a tick every 30 s from listen that expires overdue messages: the exact 408 bytes when no response is in flight (none started, or the previous one finished), a silent close while a response whose head is on the wire is unfinished (decision 5 amendment). The request body is wrapped so that a body the router drops is still read to its end, as `req._dump()` does. A scratch prototype for the decision reproduced idle close at 1.05 s, 408 at 2.00 s for a trickled head and a silent connection, an uncut 2.5 s handler, and a silent close of a partial head after a response.

Wire tests with injected short durations (`connection::tests`): idle close; no cut during a handler longer than the keep-alive time; a partial head after a response closed without an answer; the 408 bytes for a silent connection, a trickled head and a trickled second head; the 408 for an incomplete request before any response byte and for a trickled request after a finished response; a silent close for an incomplete request during an unfinished (streaming) response; the idle rule closing a stalled body after a finished response and a connection hyper is still draining; a response body longer than the keep-alive time not cut; a writer stalled on a client that does not read closed at the request timeout; an unread request body read after the response with the connection still usable. The production values are Node's (`Timeouts::NODE`, tested).

## Remaining differences

One, approved by decision 6 item 4: when one read carries the end of a request and part of the next head, Node starts the next message at that read, the port at the first later read (hyper does not expose where the message boundary falls in its buffer); bytes arriving in later reads are timed as in Node. Effect: the port's 408 for that head can come one or more 30 s ticks later than Node's, and while the earlier response is still running past 60 s, Node may expire that partial head (a 408 if the response has not started, otherwise a silent close of the connection) where the port finishes the response; a client that stalls afterwards is closed by the 6 s idle rule in both. Only a client that pipelines a partial head together with a complete request meets this.

An earlier draft claimed that GitHub opens a connection per delivery; that is unverified and is not relied on.
