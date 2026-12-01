# Proposal: compare `/metrics` bodies as parsed samples (`metrics_exposition`)

Status: decided by decision 10 (`divergence-decisions.md`): tikv `prometheus` 0.14.0 and `metrics_exposition` approved with conditions, item 1 partly rejected (Probot's existing static files stay uncounted), items 2 to 4 not differences. The rule is in `harness/src/normalize.rs`, the port in `crates/mergeable-server/src/metrics.rs` and `app.rs` (`answered_before_metrics`).

User decision of 2026-11-29 (ruling 2a-R4): "as it's not business related if no rust crate is compatible use one that has different formatting". The port uses the first maintained crate whose `/metrics` body equals the golden after the existing `RULES`; only if none does, the closest one plus a normalization rule approved here.

## Measured in `mergeable-js-sut:6f55264`
- `prom-client` 13.2.0, `express-prometheus-middleware` 1.2.0, `url-value-parser` 2.2.0, `response-time` 2.3.2, Probot 13.0.2.
- `Registry.metrics()` joins the families with a blank line and ends with one newline (`lib/registry.js:75`); a family with no sample still prints its `# HELP` and `# TYPE` lines; `getValueAsString` prints NaN as `Nan` (`lib/util.js:3-15`, BUG-031), infinities as `+Inf`/`-Inf`, other values as JavaScript's `${value}`; histogram buckets print `le` first, then the labels in declaration order (`route`, `method`, `status`).
- Families, in registration order: `github_ratelimit_remaining_total`, `github_ratelimit_limit_total` (`lib/stats/githubPrometheusStats.js`), `http_request_duration_seconds` (buckets `exponentialBuckets(0.05, 1.75, 8)`, computed by repeated multiplication), `http_requests_total`, `http_request_length_bytes`, `http_response_length_bytes` (both with buckets `[]`, so the middleware never observes them: `src/index.js` checks `requestLengthBuckets.length`). Content-Type `text/plain; version=0.0.4; charset=utf-8`.

JS body (golden `runtime/metrics/enabled_true_unknown_path_counted`, after `RULES`):

```
# HELP github_ratelimit_remaining_total The total amount of Rate Limit requests remaining
# TYPE github_ratelimit_remaining_total gauge

# HELP github_ratelimit_limit_total The total amount of Rate Limit requests limit
# TYPE github_ratelimit_limit_total gauge

# HELP http_request_duration_seconds Duration of HTTP requests in seconds
# TYPE http_request_duration_seconds histogram
http_request_duration_seconds_bucket{le="0.05",route="/nope",method="GET",status="4XX"} <timing>
http_request_duration_seconds_bucket{le="0.08750000000000001",route="/nope",method="GET",status="4XX"} <timing>
http_request_duration_seconds_bucket{le="0.153125",route="/nope",method="GET",status="4XX"} <timing>
http_request_duration_seconds_bucket{le="0.26796875000000003",route="/nope",method="GET",status="4XX"} <timing>
http_request_duration_seconds_bucket{le="0.46894531250000004",route="/nope",method="GET",status="4XX"} <timing>
http_request_duration_seconds_bucket{le="0.8206542968750001",route="/nope",method="GET",status="4XX"} <timing>
http_request_duration_seconds_bucket{le="1.4361450195312502",route="/nope",method="GET",status="4XX"} <timing>
http_request_duration_seconds_bucket{le="2.513253784179688",route="/nope",method="GET",status="4XX"} <timing>
http_request_duration_seconds_bucket{le="+Inf",route="/nope",method="GET",status="4XX"} <timing>
http_request_duration_seconds_sum{route="/nope",method="GET",status="4XX"} <timing>
http_request_duration_seconds_count{route="/nope",method="GET",status="4XX"} 1

# HELP http_requests_total Counter for total requests received
# TYPE http_requests_total counter
http_requests_total{route="/nope",method="GET",status="4XX"} 1

# HELP http_request_length_bytes Content-Length of HTTP request
# TYPE http_request_length_bytes histogram

# HELP http_response_length_bytes Content-Length of HTTP response
# TYPE http_response_length_bytes histogram
```

## Spike: three maintained crates against the goldens
Same six families, buckets and labels, one `GET /nope` observed (bucket values masked as `metrics_timing` does), and for the NaN case both gauges set to NaN. Spike code: a scratch crate outside the repository.

| crate (latest, crates.io check 2026-11-30) | layout differences from prom-client's body |
|---|---|
| `prometheus` (tikv) 0.14.0, released 2025-03-27; repo `tikv/rust-prometheus` not archived, last push 2025-12-31; text format 0.0.4 | no blank line between families; families sorted by name; labels sorted by name with `le` last; NaN printed `NaN`; families without a sample are not printed (`Registry::gather` prunes them, `registry.rs:125`; the encoder rejects them, `encoder/mod.rs:31`). Names, HELP texts, TYPE lines, bucket bounds and values are printed as prom-client prints them. |
| `prometheus-client` 0.26.0, released 2026-11-11; repo `prometheus/client_rust` not archived, active; OpenMetrics text | HELP texts get a trailing `.`; a counter's HELP/TYPE name drops `_total` (`# TYPE http_requests counter`); `# EOF` line; no blank lines; `_sum`/`_count` before the buckets; NaN printed `NaN`; families without a sample are not printed; two bucket bounds print differently from the same `f64` inputs (`0.26796875000000006`, `0.46894531250000007`; ASSUMPTION (unverified): the crate derives the bounds itself rather than formatting the given values). |
| `metrics-exporter-prometheus` 0.18.3, released 2026-04-30; repo `metrics-rs/metrics` not archived, active; text format 0.0.4 | blank lines between families but two newlines at the end; families grouped by type (counters before histograms) and sorted; `le` last; NaN printed `NaN`; families without a sample are not printed; it is a global `metrics` recorder, which the per-`AppState` registry of the tests would have to work around. |

No crate prints a family without samples, and none prints `Nan`. So no crate is compatible, and every candidate needs a rule.

tikv `prometheus` body of the same requests:

```
# HELP http_request_duration_seconds Duration of HTTP requests in seconds
# TYPE http_request_duration_seconds histogram
http_request_duration_seconds_bucket{method="GET",route="/nope",status="4XX",le="0.05"} <timing>
http_request_duration_seconds_bucket{method="GET",route="/nope",status="4XX",le="0.08750000000000001"} <timing>
http_request_duration_seconds_bucket{method="GET",route="/nope",status="4XX",le="0.153125"} <timing>
http_request_duration_seconds_bucket{method="GET",route="/nope",status="4XX",le="0.26796875000000003"} <timing>
http_request_duration_seconds_bucket{method="GET",route="/nope",status="4XX",le="0.46894531250000004"} <timing>
http_request_duration_seconds_bucket{method="GET",route="/nope",status="4XX",le="0.8206542968750001"} <timing>
http_request_duration_seconds_bucket{method="GET",route="/nope",status="4XX",le="1.4361450195312502"} <timing>
http_request_duration_seconds_bucket{method="GET",route="/nope",status="4XX",le="2.513253784179688"} <timing>
http_request_duration_seconds_bucket{method="GET",route="/nope",status="4XX",le="+Inf"} <timing>
http_request_duration_seconds_sum{method="GET",route="/nope",status="4XX"} <timing>
http_request_duration_seconds_count{method="GET",route="/nope",status="4XX"} 1
# HELP http_requests_total Counter for total requests received
# TYPE http_requests_total counter
http_requests_total{method="GET",route="/nope",status="4XX"} 1
```

## Proposed crate: tikv `prometheus` 0.14.0 (`default-features = false`)
It is the closest: names, HELP texts, TYPE lines, bucket bounds and value spelling equal prom-client's, so the rule hides only layout, order, the NaN spelling and sample-less families. `prometheus-client` would additionally need the rule to strip a trailing `.` from HELP texts, map counter family names to their `_total` form, drop `# EOF`, and it shows bucket bounds that differ in the last digit. Its maintenance is better (tikv's last release is 20 months old, its repository is not archived and still receives commits). If the gatekeeper prefers `prometheus-client` for maintenance, the rule below grows by those three items and the bound question needs an answer first.

## Proposed rule `metrics_exposition`
In `RULES` after `metrics_runtime` and `metrics_timing`, for `GET /metrics` bodies (`metrics_bodies`), reason: "the /metrics exposition layout comes from the metrics crate (ruling 2a-R4, user decision 2026-11-29); family names, types, HELP texts, label sets, bucket bounds and sample values stay compared".

- Parses the body into families (`# HELP`, `# TYPE`) and samples (`name{labels} value`); a body it cannot parse completely stays as it is.
- Re-renders one canonical text: families with at least one sample, sorted by name, each as `# HELP`, `# TYPE`, then its samples sorted by name and label set; labels sorted by name; values as parsed numbers (`NaN`, `Nan` and `nan` all as `NaN`; `+Inf`, `-Inf`), `<timing>` kept as written; families separated by a blank line.

It hides: blank lines and line order; family order; sample order inside a family; label order; the spelling of NaN; the spelling of one number (`1e+21` vs `1000000000000000000000`); the `# HELP`/`# TYPE` lines of a family without samples.

It keeps: every family that has a sample (name, type, HELP text); every sample (name, the full label set with values, value); bucket bounds (`le` is a label value, compared as text); the number of samples; a missing or extra sample; a missing or extra family with samples.

What a scraper sees: Prometheus ingests no series from a family without samples, and reads both layouts; a client that parses prom-client's layout strictly, or matches `Nan`, would notice. The port still registers all six families (a server test pins the registered names, HELP texts and types, since the rule cannot see empty families).

Near-miss tests: `metrics_exposition_ignores_layout` (prom-client vs tikv text of the same samples become equal), `metrics_exposition_keeps_values`, `..._keeps_labels`, `..._keeps_missing_family` (a family with samples), `..._keeps_help_text`, `..._keeps_bucket_bounds`.

Goldens: the canonical text differs from the recorded bodies (order and the sample-less families), so `record --check --filter runtime/metrics` shows a change; `runtime/metrics/` is re-recorded in its own commit after the rule's commit.

## Further items found while measuring (for the gatekeeper)
1. Requests answered before the middleware are not counted in JS: `GET /ping`, the webhook route, `GET /github-ratelimit/:id` (registered on the same router before `router.use(prometheusMiddleware())`), and Probot's default app `GET /` and `GET /probot` (`server.load(defaultApp)` precedes `index.js`, `harness/js-sut/run.cjs:93`). Under ruling 2a-R5 the port answers `/` and `/probot` with the 404 page; proposed: the port does not count those two either, so the metrics stay as in JS. `/probot/static/<file>` that exists in Probot's static directory is served by JS (not counted) and answered 404 by the port (counted); proposed: accept as part of 2a-R5.
2. The `github_ratelimit_*` gauges are set only by the delivery's octokit hook (`lib/mergeable.js:54-63`, `statEventReceived`), not by `/github-ratelimit/:id`. The two `rate_limit_headers_*` goldens need the pull_request handlers (plan 2b), so the ratchet lists the eight other `runtime/metrics/` ids explicitly until then.
3. `http_request_length_bytes` and `http_response_length_bytes` are never observed (empty buckets); the planned `observe_request` parameters `request_len`/`response_len` would have no effect, so the port omits them.
4. Route label: `url.parse(originalUrl).pathname` with `url-value-parser`'s default masks replaced by `#val`, and `/metrics` itself (after that normalization) not counted; the port copies both.

## Measured for decision 10's conditions
In `mergeable-js-sut:6f55264` (`--network none`, key generated inside the container), with `ENABLE_METRICS_ENDPOINT=true`:
- Uncounted: GET, HEAD and OPTIONS on `/` and `/probot` (any case, one trailing slash, any query); GET and HEAD `/probot/static` (301) and `/probot/static/{primer.css,probot-head.png,robot.svg}` (prefix in any case, file name exact, query allowed); GET and HEAD `/ping`; GET and HEAD `/github-ratelimit/:id`; any method with an undecodable id (400; the error skips the middleware); any request whose label is `/metrics` (`POST /metrics` 404, `OPTIONS` 200, `/metrics/`).
- Counted: other methods on those paths; `/probot//`, `/probot/x`, `/probot/static/`, `OPTIONS /ping` and `OPTIONS /github-ratelimit/1` (2XX), `GET /METRICS` (2XX, label `/METRICS`), `OPTIONS *` (label `/*`).
- Served by JS, counted by the port (residual, decision 10 item 1 and check (a)): `%72obot.svg`, `./robot.svg`, `x/../robot.svg` and `//robot.svg` under `/probot/static/`.
- Headers: `GET /metrics`: `X-Powered-By`, `Content-Type`, `Date`, `Connection`, `Keep-Alive`, `Content-Length`; `HEAD`: the same without `Content-Length`; `OPTIONS`: as `OPTIONS /ping`. Pinned in `scrapes_are_written_like_node`.
- `normalizePath` outputs for about 150 targets are pinned in `route_labels_match_normalize_path`; the 8 targets `http::Uri` rejects (raw `<`, `>`, backtick; answered 400 before routing, decision 4) are pinned as rejected.

## Drafted differences entry (plan 2e)
> **`/metrics` exposition layout.** The port renders `/metrics` with the `prometheus` crate in the Prometheus text format 0.0.4, with the same family names, HELP texts, types, labels, bucket bounds and values as mergeable 2.x, and the same `Content-Type: text/plain; version=0.0.4; charset=utf-8`. The layout differs: no blank lines between families, labels sorted by name (`le` last), and families without samples are omitted (`http_request_length_bytes` and `http_response_length_bytes` are never observed, so they no longer appear; registered without buckets in JS, they carry the crate's default buckets in the port, which no scrape shows). A rate-limit gauge set from a response without `x-ratelimit-*` headers still holds NaN, printed `NaN` where mergeable 2.x printed `Nan` (BUG-031). Prometheus reads both layouts; only a scraper that parses the text strictly, or matches `Nan`, notices.
>
> Like mergeable 2.x, the port labels each request with its normalized path (`route`), so the number of `http_*` series grows with the distinct unknown paths clients send, without a bound (parity).
>
> Residual of the route label (decision 10 check (b)): a request target with a raw `#` makes `url.parse` take its slow path, which escapes the path; the port, whose `http::Uri` drops the fragment, labels the path as sent (`/a{b#c` is `/a%7Bb` in mergeable 2.x and `/a{b` in the port; from Node's slow-path code, not measured). Browsers and HTTP clients do not send fragments.

Differences entry for BUG-065 (decision 2 C7, decision 10 check (c)):
> **A request target without a path no longer stops the app (BUG-065).** With `ENABLE_METRICS_ENDPOINT=true`, mergeable 2.x ends its process on a request whose target `url.parse` gives no pathname or cannot parse, such as `GET //user@host` or `GET //a%zz@host/c`: express-prometheus-middleware's `normalizePath` throws in its response hook before the 404 is written. The container then restarts: config and settings caches start cold, the startup requests to GitHub repeat, deliveries in flight are lost, and the hourly scheduler interval stops until the restart. The port answers such a request with the express 404 page (`Cannot GET //user@host`), counts nothing in `http_requests_total`, and keeps serving with warm caches and a running scheduler. Minimal input: `printf 'GET //user@host HTTP/1.1\r\nHost: a\r\n\r\n' | nc <host> <port>` against an app with the metrics endpoint enabled. Migration path: none required; operators who relied on a restart after such a request should know it no longer happens.

Addition to the 2a-R5 entry (Probot's default app): a percent-encoded, dot-segment or doubled-slash spelling of one of Probot's static files (`/probot/static/%72obot.svg`, `/probot/static/./robot.svg`, `/probot/static//robot.svg`) is served by mergeable 2.x and answered with the 404 page by the port, which counts it in `http_requests_total` (decision 10 item 1).

## Asked
1. Approve tikv `prometheus` 0.14.0 plus `metrics_exposition` as specified, or name `prometheus-client` (with the extra rule items).
2. Approve item 1 (the port does not count `GET /` and `GET /probot`; static files under 2a-R5), item 2 (explicit ratchet ids), item 3 (no length parameters).
