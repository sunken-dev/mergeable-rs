# Proposal: raw request-target characters

Status: ruled in decision 4 of `docs/migration/divergence-decisions.md` (raw `<` `>` backtick in the path and `"` `<` `>` in the query approved with conditions; non-ASCII path and query rejected, now matched; fragment approved; HEAD /ping rejected, now matched; bare-400 headers approved with conditions). Nothing is added to the ratchet or the goldens with these mismatches.

## JS behaviour

Node 20.20.2 (llhttp 9.3.1) accepts these bytes in a request target and passes them to Express, whose final handler answers 404 with `encodeurl`-escaped text. Measured in image `mergeable-js-sut:6f55264` against express 4.18.2 (`GET /a<char>b HTTP/1.1`, raw bytes on a socket):

| Raw character in the path | JS status | JS body text |
|---|---|---|
| `<` | 404 | `Cannot GET /a%3Cb` |
| `>` | 404 | `Cannot GET /a%3Eb` |
| `"` | 404 | `Cannot GET /a%22b` |
| `^` | 404 | `Cannot GET /a%5Eb` |
| backtick | 404 | `Cannot GET /a%60b` |
| `{` `\|` `}` | 404 | `%7B`, `%7C`, `%7D` |
| backslash | 404 | `Cannot GET /a%5Cb` |

In the query, Express ignores the bytes when routing: `GET /ping?q=<` answers 200 `PONG`, `GET /a?q=<` answers 404 `Cannot GET /a`, and `POST /api/github/webhooks?x=<` reaches the webhook middleware.

## Rust behaviour

The port answers with hyper 1.13 (httparse 1.10.1, http 1.5.0). Measured against the built binary:

| Raw character | Path | Query |
|---|---|---|
| `<` | 400 | 400 |
| `>` | 400 | 400 |
| backtick | 400 | same as JS |
| `"` | same as JS (404 page) | 400 |
| `^` `{` `\|` `}` backslash | same as JS | same as JS |

So the path differs for `<`, `>` and the backtick; the query differs for `"`, `<` and `>` (`http-1.5.0/src/uri/path.rs`, `build_query_map`, rejects 0x22, 0x3C and 0x3E). Control characters, space and DEL are rejected by both.

A webhook URL whose query holds these raw bytes therefore stops working in Rust (400 where JS serves the endpoint); the migration path is to percent-encode them in the URL. ASSUMPTION (unverified): GitHub may already normalise such URLs; this proposal claims neither.

Wire tests pin the 400s (`raw_bytes_hyper_rejects_get_the_bare_400` in `crates/mergeable-server/src/app.rs`); a change in hyper or http shows up as a test failure.

Reproduce (port 3000, any app settings):

```sh
printf 'GET /a<b HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n' | nc 127.0.0.1 3000
printf 'GET /ping?q=" HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n' | nc 127.0.0.1 3000
```

JS answers `404` with `<pre>Cannot GET /a%3Cb</pre>` and `200 PONG`; Rust answers `400 Bad Request` twice.

## Rows where the port matches Node

Measured in the image (express 4.18.2, Node 20.20.2) and on the built binary, by raw bytes on a socket:

| Input | JS | Rust |
|---|---|---|
| `GET /caf\xe9` (one invalid-UTF-8 byte) | 400, `Connection: close`, empty | 400, `connection: close` (hyper rejects it in `http`) |
| `GET /caf\xc3\xa9`, `/aé`, `/?q=\xc3\xa9`, `/ping?q=é`, `/\xe2\x82\xac` (raw UTF-8 in path or query) | 400, `Connection: close`, empty | 400, `connection: close`: hyper accepts valid UTF-8, so `reject_unknown_method` in `app.rs` rejects any non-ASCII path or query before routing (wire test `raw_bytes_above_ascii_in_the_target_are_rejected_like_node`) |
| `/caf%C3%A9` | 404 page | 404 page |
| `CONNECT example.com:443` and `CONNECT /x` | connection closed at once, no answer (an `http.Server` with no `connect` listener destroys the socket) | same: `app::serve` returns an error from the service, which makes hyper drop the connection |
| a method outside Node's list (`FOO`, `get`, `PRI`) | 400, `Connection: close`, empty | same status, close and body; headers differ, see below |
| `HEAD /ping` | 200, `x-powered-by`, `date`, no `content-length` | same |

## Differences that remain

1. **Raw `<`, `>`, backtick in the path; raw `"`, `<`, `>` in the query.** Described above.
2. **Non-ASCII in the fragment.** `http` drops the fragment before any hook runs, so it cannot be inspected: `GET /ping#é` is 400 in JS and 200 `PONG` in Rust; `GET /a#é` is 400 in JS and 404 in Rust. A fragment with only ASCII behaves the same on both sides (`/a#"<>` answers 404 `Cannot GET /a`). Clients do not send fragments.
3. **Headers of bare 400 responses** (unknown method, non-ASCII or invalid target, hyper parse errors). Node's parser answers:

```
HTTP/1.1 400 Bad Request
Connection: close

```

   Rust answers:

```
HTTP/1.1 400 Bad Request
connection: close
content-length: 0
date: <HTTP date>

```

   For an empty non-HEAD response on HTTP/1.1 hyper always writes `content-length: 0` or `transfer-encoding: chunked` (`hyper-1.13.0/src/proto/h1/role.rs:933-958`), and `date` is set per connection. Status, empty body and the closed connection match. The unknown-method wire test asserts status, `connection: close` and the empty body.

## Why parity is not feasible for item 1

hyper builds the request target through `http::Uri`, and `http` rejects the characters its `PATH_MAP` and query map do not list: `scan_path_and_query` in `http-1.5.0/src/uri/path.rs:467-513` returns `InvalidUriChar`, and hyper's HTTP/1 request parsing (`hyper-1.13.0/src/proto/h1/role.rs:159-209`, `httparse::Request` then `Uri`) turns that into a 400 before any handler or tower layer runs. No axum or tower hook sees the request. Matching Node would need a vendored HTTP/1 parser or a fork of `http`; both lose the maintained-crate property and add a security-sensitive parser for requests that browsers, curl and Octokit never send (they percent-encode these bytes).

## Drafted differences-chapter entries

**Raw `<`, `>` and backtick in the request path; raw `"`, `<` and `>` in the query.**
Before (JS): the request reaches Express; an unrouted path gets the 404 page naming the percent-encoded path, and a query with these bytes is ignored, so `/ping` and the webhook endpoint answer normally.
After (Rust): the connection gets `400 Bad Request` with `connection: close` and an empty body.
Migration path: percent-encode the bytes (`%3C`, `%3E`, `%60`, `%22`), which both versions treat identically. Wire tests: `raw_bytes_hyper_rejects_get_the_bare_400`; reproduce with the `nc` commands above.

**Non-ASCII bytes in the fragment.**
Before (JS): any byte at or above 0x80 in the request target, fragment included, gets the bare 400.
After (Rust): path and query are rejected the same way; a fragment is dropped by `http`, so `GET /ping#é` answers 200 `PONG`.
The same drop shows in the webhook route's messages that echo the URL (decision 8 items 4d and 5): `GET /api/github/webhooks#x` answers `{"error":"Unknown route: GET /api/github/webhooks#x"}` in JS and `{"error":"Unknown route: GET /api/github/webhooks"}` in Rust, the 422's `Request URL could not be parsed: ...` likewise; an absolute-form URL is echoed with its scheme in lower case (`PUT HTTP://a/api/github/webhooks` → `Unknown route: PUT http://a/api/github/webhooks`), pinned by `webhook::tests::absolute_form_urls_are_echoed_with_a_lower_case_scheme`; and a fragment does not count toward the 16 KiB header limit.
Migration path: none needed; fragments are not sent over HTTP.

**Headers of bare 400 responses.**
Before (JS): `HTTP/1.1 400 Bad Request`, `Connection: close`.
After (Rust): the same status line plus `content-length: 0` and `date`, with `connection: close`.
Migration path: none; clients treat both as an empty 400.
