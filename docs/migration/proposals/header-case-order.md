# Proposal: response header case and order

Status: rejected by decision 7 item 1 (implement parity). The "Remaining difference" below was wrong about `ETag`: hyper's documented `preserve_header_case` forwarding takes the case map of a parsed request into a response, so the port writes `ETag` (`connection::etag_case`).

## Measured (2026-11-29)
Node 20.20.2 with Express 4.18.2 in `mergeable-js-sut:6f55264` (raw sockets, header names as written):

| Request | Node |
|---|---|
| `GET /ping` | `X-Powered-By`, `Date`, `Connection`, `Keep-Alive`, `Content-Length` |
| `GET /nope` (404), `HEAD /nope` | `X-Powered-By`, `Content-Security-Policy`, `X-Content-Type-Options`, `Content-Type`, `Content-Length`, `Date`, `Connection`, `Keep-Alive` |
| `HEAD /ping` | `X-Powered-By`, `Date`, `Connection`, `Keep-Alive` |
| `OPTIONS /ping` | `X-Powered-By`, `Allow`, `Content-Type`, `Content-Length`, `ETag`, `Date`, `Connection`, `Keep-Alive` |
| `GET /ping` with `Connection: close` | `X-Powered-By`, `Date`, `Connection`, `Content-Length` |
| unknown method (parser 400) | `Connection` |

The port before this change wrote every name in lower case, `x-powered-by` after the route's own headers (first only for `/ping`), `content-length` among the route's headers, and `date` last, e.g. `GET /ping`: `x-powered-by`, `content-length`, `connection`, `keep-alive`, `date`; `OPTIONS /ping`: `allow`, `content-type`, `etag`, `x-powered-by`, `content-length`, `connection`, `keep-alive`, `date`.

## Implemented (parity)
- hyper's `http1::Builder::title_case_headers(true)` writes every name in title case.
- The connection layer inserts `Date` after the headers the app sets (hyper otherwise writes it last), then `Connection` and `Keep-Alive`; a `res.end` response leaves its length to hyper, which writes it after the headers, where Node writes an implicit `Content-Length`.
- The app sets `X-Powered-By` first and the OPTIONS answer's `Content-Length` before `ETag`, as Express does.
- `app::tests::headers_are_written_in_nodes_case_and_order` pins every row above.

## Remaining difference
- `OPTIONS /ping`: Node writes `ETag`, the port `Etag`. Title case capitalizes only the first letter of each dash-separated word, and `http::HeaderName` keeps names in lower case. hyper's `preserve_header_case` reads a private extension (`hyper::ext::HeaderCaseMap` is `pub(crate)`; `server/conn/http1.rs` documents that "there is no way to interact with the original cases"). Rewriting the bytes on the socket is the rewriter decision 4 rejected.
- The parser-level 400: Node writes `Connection` alone; the port adds `Date` and `Content-Length: 0` (approved in decision 4 item 3).
- HTTP header names are case-insensitive (RFC 9110 §5.1); the harness lowercases header names and keeps only the behaviour headers (`harness/src/normalize.rs`), so no golden shows case or order. Only a client that matches `ETag` case-sensitively could notice the difference.

## Asked
Approve `Etag` on `OPTIONS /ping` as a difference, or name another way to get it.
