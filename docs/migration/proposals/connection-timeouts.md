# Proposal: connection timeouts

Status: draft for the divergence gatekeeper (design section 7.1). Nothing is added to the ratchet or the goldens with these mismatches.

## JS behaviour

Node 20.20.2 `http.Server` defaults, read in image `mergeable-js-sut:6f55264` (`node -e 'const s=require("http").createServer(); console.log(s.headersTimeout, s.requestTimeout, s.keepAliveTimeout)'` prints `60000 300000 5000`). Neither Probot 13 (`lib`) nor Express nor mergeable (`index.js`, `lib`) sets `headersTimeout`, `requestTimeout`, `keepAliveTimeout` or `server.timeout` (grep found none).

Measured against an Express app in the image, raw socket:

| Situation | JS |
|---|---|
| keep-alive connection idle after a complete answer | closed after about 5 s (6.0 s measured; Node checks at an interval) |
| request headers never completed | after 60 s: `HTTP/1.1 408 Request Timeout`, `Connection: close`, then closed |
| a request whose body takes longer than 300 s | `408` and closed (`requestTimeout`; documented, not measured) |

## Rust behaviour

The port answers with hyper 1.13 (`hyper-1.13.0/src/server/conn/http1.rs`). The only timeout of its HTTP/1 server is `header_read_timeout`, which needs a `Timer` and defaults to 30 s once one is set. The port sets it to 60 s (`HEADERS_TIMEOUT` in `crates/mergeable-server/src/app.rs`), and tests with a short value pin both effects:

| Situation | Rust |
|---|---|
| request headers never completed | closed at the header timeout, with no `408` answer (`a_client_that_stalls_in_the_headers_is_disconnected`) |
| keep-alive connection idle after a complete answer | closed at the same header timeout, 60 s, not 5 s: hyper starts the timer when it waits for the next request head (`hyper-1.13.0/src/proto/h1/conn.rs:224-236`; `an_idle_keep_alive_connection_is_closed_at_the_header_timeout`) |
| a slow request body | no limit |

## Why parity is not feasible

hyper has no idle keep-alive timeout and no total request timeout for HTTP/1, and one setting serves both the header read and the idle wait, so 60 s (Node's `headersTimeout`) and 5 s (`keepAliveTimeout`) cannot both be expressed. A hand-written wrapper around the socket would implement a second connection state machine next to hyper's; none is added. Tower's `TimeoutLayer` bounds the time to produce a response, not the body upload, and would answer 408 for different cases than Node.

## Drafted differences-chapter entries

**Idle keep-alive connections.**
Before (JS): closed after 5 s of idle time.
After (Rust): closed after 60 s.
Migration path: none needed; clients reconnect on a closed connection, and GitHub opens a connection per delivery.

**Stalled request headers.**
Before (JS): after 60 s the client gets `408 Request Timeout` and the connection closes.
After (Rust): after 60 s the connection closes with no answer.
Migration path: none.

**Request body time limit.**
Before (JS): a request not completed within 300 s gets `408`.
After (Rust): no limit; the connection stays open while the client keeps sending.
Migration path: none for GitHub deliveries; a reverse proxy in front of the app can impose a limit.
