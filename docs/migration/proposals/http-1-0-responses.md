# HTTP/1.0 responses

Status: decided by decision 6 (items 1 and 2) in `docs/migration/divergence-decisions.md`; measurements in that decision.

- Item 1, the status line: approved as a difference. hyper answers an HTTP/1.0 peer with an HTTP/1.0 status line and has no option against it.
- Item 2, keep-alive with `TE: chunked`: parity implemented.

## Keep-alive headers, measured (2026-11-29)
Raw sockets against `mergeable-js-sut:6f55264` (Express 4.18.2, `app.get('/ping', (req, res) => res.end('PONG'))`). Decision 6 cites this matrix; the port's wire tests pin it.
- HTTP/1.1 `GET /ping`, `GET /nope` (404), `HEAD /ping` (no `Content-Length`), `HEAD /nope`, `OPTIONS /ping`, an explicit `Connection: Keep-Alive`, `Connection: keep-alive, Upgrade`, `POST /ping` with an unread body, pipelined `HEAD` and `GET`: `Connection: keep-alive` and `Keep-Alive: timeout=5`, connection open.
- HTTP/1.1 with `Connection: close` (`GET /ping`, `GET /nope`, `HEAD /ping`): `Connection: close`, closed. Pipelined `GET /ping` then `GET /nope` with `Connection: close`: the first keep-alive, the second close.
- HTTP/1.0 without keep-alive (`GET /ping`, `GET /nope`): `Connection: close`, closed; `GET /ping` has no `Content-Length`.
- HTTP/1.0 with `Connection: keep-alive`: `GET /ping` and `HEAD /ping` → `Connection: close`, no `Content-Length`, closed; `GET /nope`, `HEAD /nope`, `OPTIONS /ping` (explicit `Content-Length`) → the keep-alive pair, open. With `TE: chunked`: see decision 6 item 2.
- Unknown method `FOO`: `HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n`.
- Node writes `HTTP/1.1` in the status line for HTTP/1.0 requests (decision 6 item 1).

## Drafted differences-chapter entries

### Status line of responses to HTTP/1.0 requests (decision 6 item 1)
- Before (JS, Node 20.20.2): a response to an HTTP/1.0 request starts with `HTTP/1.1 200 OK`.
- After (Rust, hyper 1.13): it starts with `HTTP/1.0 200 OK`; headers and body are unchanged.
- Why: hyper's `enforce_version` sets the response version for an HTTP/1.0 peer unconditionally (`hyper-1.13.0/src/proto/h1/conn.rs:700-708`); RFC 9112 permits either version.
- Migration path: none; clients accept both.
- Pinned by `app::tests::an_http_1_0_request_gets_hypers_http_1_0_status_line`.
