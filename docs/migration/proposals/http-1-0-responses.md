# HTTP/1.0 responses

Status: decided by decision 6 (items 1 and 2) in `docs/migration/divergence-decisions.md`; measurements in that decision.

- Item 1, the status line: approved as a difference. hyper answers an HTTP/1.0 peer with an HTTP/1.0 status line and has no option against it.
- Item 2, keep-alive with `TE: chunked`: parity implemented.

## Drafted differences-chapter entries

### Status line of responses to HTTP/1.0 requests (decision 6 item 1)
- Before (JS, Node 20.20.2): a response to an HTTP/1.0 request starts with `HTTP/1.1 200 OK`.
- After (Rust, hyper 1.13): it starts with `HTTP/1.0 200 OK`; headers and body are unchanged.
- Why: hyper's `enforce_version` sets the response version for an HTTP/1.0 peer unconditionally (`hyper-1.13.0/src/proto/h1/conn.rs:700-708`); RFC 9112 permits either version.
- Migration path: none; clients accept both.
- Pinned by `app::tests::an_http_1_0_request_gets_hypers_http_1_0_status_line`.
