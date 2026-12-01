//! mergeable's Prometheus metrics: express-prometheus-middleware 1.2.0's request metrics,
//! mounted by `router.use(prometheusMiddleware())` when `ENABLE_METRICS_ENDPOINT` is `true`
//! (`index.js:14-17`), and the `github_ratelimit_*` gauges of
//! `lib/stats/githubPrometheusStats.js`.
//!
//! The tikv `prometheus` crate renders the text format 0.0.4 with prom-client's family names,
//! HELP texts, types, labels, bucket bounds and values; its layout differs from prom-client's
//! (decision 10, ruling 2a-R4): no blank lines, sorted labels with `le` last, `NaN` instead of
//! prom-client's `Nan` (BUG-031), and no lines for a family without samples. Node.js runtime
//! families are not produced (design section 2).

use std::sync::LazyLock;

use axum::http::Uri;
use fancy_regex::Regex;
use mergeable_core::js::{decode_uri_component, number_to_string};
use prometheus::core::Collector;
use prometheus::{
    Encoder as _, GaugeVec, HistogramOpts, HistogramVec, IntCounterVec, Opts, TextEncoder,
};

/// prom-client's `register.contentType`.
pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

/// The middleware's `metricsPath`; a request whose route label equals it is not counted
/// (`src/index.js:75`).
pub const METRICS_PATH: &str = "/metrics";

/// The labels of every request metric, in the middleware's order.
const REQUEST_LABELS: [&str; 3] = ["route", "method", "status"];

/// The metrics a scrape renders.
#[derive(Debug, Clone)]
pub struct Metrics {
    ratelimit_remaining: GaugeVec,
    ratelimit_limit: GaugeVec,
    request_duration: HistogramVec,
    requests: IntCounterVec,
    /// Registered with no buckets, so the middleware never observes it (`src/index.js:89`).
    request_length: HistogramVec,
    /// Registered with no buckets, so the middleware never observes it (`src/index.js:97`).
    response_length: HistogramVec,
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

impl Metrics {
    /// The six families of mergeable's registry, none with a sample yet.
    #[must_use]
    pub fn new() -> Self {
        let gauge = |name: &str, help: &str| {
            GaugeVec::new(Opts::new(name, help), &["installationId"])
                .expect("the gauge's name and label are valid")
        };
        let histogram = |name: &str, help: &str, buckets: Vec<f64>| {
            HistogramVec::new(
                HistogramOpts::new(name, help).buckets(buckets),
                &REQUEST_LABELS,
            )
            .expect("the histogram's name, labels and buckets are valid")
        };
        Self {
            ratelimit_remaining: gauge(
                "github_ratelimit_remaining_total",
                "The total amount of Rate Limit requests remaining",
            ),
            ratelimit_limit: gauge(
                "github_ratelimit_limit_total",
                "The total amount of Rate Limit requests limit",
            ),
            request_duration: histogram(
                "http_request_duration_seconds",
                "Duration of HTTP requests in seconds",
                exponential_buckets(0.05, 1.75, 8),
            ),
            requests: IntCounterVec::new(
                Opts::new("http_requests_total", "Counter for total requests received"),
                &REQUEST_LABELS,
            )
            .expect("the counter's name and labels are valid"),
            request_length: histogram(
                "http_request_length_bytes",
                "Content-Length of HTTP request",
                Vec::new(),
            ),
            response_length: histogram(
                "http_response_length_bytes",
                "Content-Length of HTTP response",
                Vec::new(),
            ),
        }
    }

    /// Counts a request as the middleware's `redMiddleware` does: the counter and the
    /// duration histogram, labelled with the route label ([`route_label`]), the method and
    /// the status class.
    pub fn observe_request(&self, route: &str, method: &str, status: u16, seconds: f64) {
        let status = status_class(status);
        let labels = [route, method, status];
        self.requests.with_label_values(&labels).inc();
        self.request_duration
            .with_label_values(&labels)
            .observe(seconds);
    }

    /// Sets the rate-limit gauges of `installation_id`, the payload's JavaScript number labelled
    /// as `String()` writes it, to a GitHub response's
    /// `x-ratelimit-remaining` and `x-ratelimit-limit` read as JavaScript's `Number()`;
    /// `None` is a missing header, which `Number(undefined)` reads as NaN (BUG-031).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the delivery handlers (plan 2b) call it")
    )]
    pub fn set_ratelimit(&self, installation_id: f64, remaining: Option<f64>, limit: Option<f64>) {
        let installation = number_to_string(installation_id);
        self.ratelimit_remaining
            .with_label_values(&[installation.as_str()])
            .set(remaining.unwrap_or(f64::NAN));
        self.ratelimit_limit
            .with_label_values(&[installation.as_str()])
            .set(limit.unwrap_or(f64::NAN));
    }

    /// The body of `GET /metrics`: every family with a sample, in registration order.
    #[must_use]
    pub fn render(&self) -> String {
        let families: Vec<_> = self
            .collectors()
            .iter()
            .flat_map(|collector| collector.collect())
            .filter(|family| !family.get_metric().is_empty())
            .collect();
        let mut body = Vec::new();
        TextEncoder::new()
            .encode(&families, &mut body)
            .expect("families with samples encode into a buffer");
        String::from_utf8(body).expect("the text format is UTF-8")
    }

    fn collectors(&self) -> [&dyn Collector; 6] {
        [
            &self.ratelimit_remaining,
            &self.ratelimit_limit,
            &self.request_duration,
            &self.requests,
            &self.request_length,
            &self.response_length,
        ]
    }
}

/// prom-client's `exponentialBuckets`: each bound the previous one times `factor`.
fn exponential_buckets(start: f64, factor: f64, count: usize) -> Vec<f64> {
    std::iter::successors(Some(start), |bound| Some(bound * factor))
        .take(count)
        .collect()
}

/// The middleware's `normalizeStatusCode`.
fn status_class(status: u16) -> &'static str {
    match status {
        200..=299 => "2XX",
        300..=399 => "3XX",
        400..=499 => "4XX",
        _ => "5XX",
    }
}

/// The middleware's route label of a request target: `url.parse(originalUrl).pathname` with
/// `url-value-parser` 2.2.0's values replaced by `#val` (`normalizePath`). `None` where
/// `normalizePath` throws: `url.parse` finds no pathname (`//user@host` without a path) or
/// cannot decode the auth part (`//a%zz@host/`).
///
/// `http::Uri` drops a fragment, so a target with a raw `#` is labelled as if it had none;
/// `url.parse` would escape the path on its slow path (decision 10 check (b)).
pub fn route_label(uri: &Uri) -> Option<String> {
    let pathname = if uri.scheme().is_some() {
        auto_escape(&uri.path().replace('\\', "/"))
    } else {
        let target = uri.path_and_query().map_or("/", |target| target.as_str());
        url_parse_pathname(target)?
    };
    Some(replace_path_values(&pathname))
}

/// `url.parse(target).pathname` of a target without scheme (Node 20's legacy parser,
/// `lib/url.js`); `None` where it has none or throws. A backslash before the query reads as
/// `/`. A target without `@` there that starts with one or two slashes and a non-slash takes
/// the fast path and keeps its characters; any other takes the slow path, which reads
/// `//user@host` as an authority ([`after_authority`]) and percent-escapes `autoEscapeChars`.
fn url_parse_pathname(target: &str) -> Option<String> {
    static HOST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("^//[^@/]+@[^@/]+").expect("the pattern compiles"));
    let split = target.find('?').unwrap_or(target.len());
    let (path, query) = target.split_at(split);
    let path = path.replace('\\', "/");
    if !path.contains('@') && path.starts_with('/') && !path.starts_with("///") {
        return Some(path);
    }
    let rest = format!("{path}{query}");
    let rest = if HOST.is_match(&rest).unwrap_or(false) {
        after_authority(&rest[2..])?
    } else {
        rest
    };
    let rest = auto_escape(&rest);
    let end = rest.find('?').unwrap_or(rest.len());
    (end > 0).then(|| rest[..end].to_owned())
}

/// What `url.parse` leaves of `//`-less `rest` after the authority: the auth part ends at the
/// last `@`, the host at the first of Node's `nonHostChars` or host-ending characters after it;
/// a hostname that keeps a `:` without a numeric port moves its rest into the path
/// (`getHostname`), and an IPv6 host (`[...]`) puts a `/` before the rest. `None` where
/// `url.parse` throws: `decodeURIComponent` of the auth part fails, or another hostname holds
/// `[` or `]` (`ERR_INVALID_URL`).
fn after_authority(rest: &str) -> Option<String> {
    let mut non_host = None;
    let mut at_sign = None;
    for (i, c) in rest.char_indices() {
        match c {
            ' ' | '"' | '%' | '\'' | ';' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}' => {
                non_host.get_or_insert(i);
            }
            '#' | '/' | '?' => {
                non_host.get_or_insert(i);
                break;
            }
            '@' => {
                at_sign = Some(i);
                non_host = None;
            }
            _ => {}
        }
    }
    let start = match at_sign {
        Some(at_sign) => {
            decode_uri_component(&rest[..at_sign])?;
            at_sign + 1
        }
        None => 0,
    };
    let (host, path) = rest[start..].split_at(non_host.unwrap_or(rest.len()) - start);
    let hostname = host
        .rfind(':')
        .filter(|colon| host[colon + 1..].bytes().all(|b| b.is_ascii_digit()))
        .map_or(host, |colon| &host[..colon]);
    let ipv6 = hostname.starts_with('[') && hostname.ends_with(']');
    let (hostname, path) = match hostname.find(':').filter(|_| !ipv6) {
        Some(colon) => (&hostname[..colon], format!("/{}{path}", &hostname[colon..])),
        None => (hostname, path.to_owned()),
    };
    // Node checks a hostname of at most 255 characters against `forbiddenHostChars`, or
    // `forbiddenHostCharsIpv6` for a bracketed one, and throws ERR_INVALID_URL; the host loop
    // and `getHostname` leave only `[` and `]` of those sets to find.
    if !ipv6 && hostname.len() <= 255 && hostname.contains(['[', ']']) {
        return None;
    }
    Some(if ipv6 && !path.starts_with('/') {
        format!("/{path}")
    } else {
        path
    })
}

/// Node's `autoEscapeStr` for the characters a request target can hold.
fn auto_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => escaped.push_str("%22"),
            '\'' => escaped.push_str("%27"),
            '<' => escaped.push_str("%3C"),
            '>' => escaped.push_str("%3E"),
            '^' => escaped.push_str("%5E"),
            '\x60' => escaped.push_str("%60"),
            '{' => escaped.push_str("%7B"),
            '|' => escaped.push_str("%7C"),
            '}' => escaped.push_str("%7D"),
            _ => escaped.push(c),
        }
    }
    escaped
}

/// `UrlValueParser.replacePathValues(path, '#val')`: the non-empty `/` chunks, each replaced
/// when one of `ValueDetector`'s default masks matches it.
fn replace_path_values(path: &str) -> String {
    let chunks: Vec<&str> = path
        .split('/')
        .filter(|chunk| !chunk.is_empty())
        .map(|chunk| if is_value(chunk) { "#val" } else { chunk })
        .collect();
    format!("/{}", chunks.join("/"))
}

/// `ValueDetector.isValue` with the default masks (`minHexLength` 7, `minBase64Length` 66).
/// The classic-Base64 mask is built as `{16.5,}`, which JavaScript reads as literal text.
fn is_value(chunk: &str) -> bool {
    static MASKS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        [
            r"^-?[0-9]+$",
            r"^([0-9]{2}|[0-9]{4})-[0-9][0-9]-[0-9][0-9]$",
            r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$",
            r"^[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}$",
            r"^[0-9a-f]{7,}$",
            r"^[0-9A-F]{7,}$",
            r"^[a-zA-Z0-9\-_]{18,}?\.[a-zA-Z0-9\-_]{3,}?\.[a-zA-Z0-9\-_]{39,}?$",
            r"^[a-zA-Z0-9\-_]{66,}$",
            r"^(?:[A-Za-z0-9+/]{4})\{16\.5,\}(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?",
        ]
        .into_iter()
        .map(|mask| Regex::new(mask).expect("the mask compiles"))
        .collect()
    });
    MASKS
        .iter()
        .any(|mask| mask.is_match(chunk).unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use axum::body::{Body, to_bytes};
    use axum::http::{Request, Uri};
    use harness::expected::HttpRecord;
    use harness::observe::Observed;
    use harness::scenario::Step;
    use mergeable_core::clock::SystemClock;
    use prometheus::proto::MetricType;
    use rsa::PrivateKey;
    use rsa::pkcs1::DecodeRsaPrivateKey as _;
    use tower::ServiceExt as _;

    use super::{Metrics, route_label, status_class};
    use crate::app::{AppState, router};
    use crate::config::Config;
    use crate::webhook::{NoHandlers, Webhooks};

    fn state(vars: &[(&str, &str)]) -> AppState {
        let vars: Vec<(String, String)> = vars
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        let env = |name: &str| match name {
            "APP_ID" => Some("1".to_owned()),
            "PRIVATE_KEY" => Some(
                "-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----".to_owned(),
            ),
            _ => vars
                .iter()
                .find(|(var, _)| var == name)
                .map(|(_, value)| value.clone()),
        };
        let config = Arc::new(Config::from_env(env).unwrap());
        let webhooks = Arc::new(Webhooks::new(&config, Arc::new(NoHandlers)));
        AppState::new(config, Arc::new(SystemClock), webhooks).unwrap()
    }

    fn enabled() -> AppState {
        state(&[("ENABLE_METRICS_ENDPOINT", "true")])
    }

    async fn send(state: &AppState, method: &str, uri: &str) -> (u16, String) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        let response = router(state.clone()).oneshot(request).await.unwrap();
        let status = response.status().as_u16();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    async fn scrape(state: &AppState) -> String {
        send(state, "GET", "/metrics").await.1
    }

    fn normalize_ctx() -> harness::normalize::NormalizeCtx {
        let key =
            PrivateKey::from_pkcs1_pem(harness::keys::test_private_key_pem().unwrap()).unwrap();
        harness::normalize::NormalizeCtx {
            fake_bases: Vec::new(),
            app_id: "1".to_owned(),
            app_key: key.to_public_key(),
            now: jiff::Timestamp::UNIX_EPOCH,
            clock_end: jiff::Timestamp::UNIX_EPOCH,
        }
    }

    /// Makes the golden's HTTP calls, after `setup` stands in for its deliveries, and compares
    /// the answers with the golden through the harness normalizer.
    async fn answers_like_its_golden(name: &str, setup: impl FnOnce(&Metrics)) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../harness/scenarios/runtime/metrics")
            .join(format!("{name}.yml"));
        let scenario = harness::scenario::load(&path).unwrap();
        let vars: Vec<(&str, &str)> = scenario
            .env
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let state = state(&vars);
        setup(&state.metrics);
        let steps = scenario.steps.iter().filter_map(|step| match step {
            Step::Http(call) => Some(call),
            _ => None,
        });
        let mut http = Vec::new();
        for call in scenario.http.iter().chain(steps) {
            let (status, body) = send(&state, &call.method, &call.path).await;
            http.push(HttpRecord {
                method: call.method.clone(),
                path: call.path.clone(),
                status,
                body,
            });
        }
        let observed = Observed {
            http,
            ..Observed::default()
        };
        let actual = harness::normalize::normalize(observed, &normalize_ctx());
        assert_eq!(actual.http, scenario.expected.unwrap().http, "{name}");
    }

    #[tokio::test]
    async fn disabled_by_default_not_found() {
        answers_like_its_golden("disabled_by_default_not_found", |_| {}).await;
    }

    #[tokio::test]
    async fn enabled_1_not_enabled() {
        answers_like_its_golden("enabled_1_not_enabled", |_| {}).await;
    }

    #[tokio::test]
    async fn enabled_capital_true_not_enabled() {
        answers_like_its_golden("enabled_capital_true_not_enabled", |_| {}).await;
    }

    #[tokio::test]
    async fn enabled_empty_not_enabled() {
        answers_like_its_golden("enabled_empty_not_enabled", |_| {}).await;
    }

    #[tokio::test]
    async fn enabled_yes_not_enabled() {
        answers_like_its_golden("enabled_yes_not_enabled", |_| {}).await;
    }

    #[tokio::test]
    async fn enabled_true_serves_metrics() {
        answers_like_its_golden("enabled_true_serves_metrics", |_| {}).await;
    }

    #[tokio::test]
    async fn enabled_true_second_scrape_does_not_count_metrics_path() {
        answers_like_its_golden(
            "enabled_true_second_scrape_does_not_count_metrics_path",
            |_| {},
        )
        .await;
    }

    #[tokio::test]
    async fn enabled_true_unknown_path_counted() {
        answers_like_its_golden("enabled_true_unknown_path_counted", |_| {}).await;
    }

    #[tokio::test]
    async fn rate_limit_headers_set_gauges_by_installation() {
        // The delivery's GitHub responses (plan 2b) set the gauges; here the test does.
        answers_like_its_golden("rate_limit_headers_set_gauges_by_installation", |metrics| {
            metrics.set_ratelimit(176_535.0, Some(4321.0), Some(5000.0));
        })
        .await;
    }

    #[tokio::test]
    async fn rate_limit_headers_absent_gauges_nan() {
        answers_like_its_golden("rate_limit_headers_absent_gauges_nan", |metrics| {
            metrics.set_ratelimit(176_535.0, None, None);
        })
        .await;
    }

    #[tokio::test]
    async fn nan_gauge_is_exposed() {
        let state = enabled();
        state.metrics.set_ratelimit(7.0, None, Some(5000.0));
        let body = scrape(&state).await;
        assert!(
            body.contains("github_ratelimit_remaining_total{installationId=\"7\"} NaN\n"),
            "{body}"
        );
        assert!(
            body.contains("github_ratelimit_limit_total{installationId=\"7\"} 5000\n"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn gauges_label_the_installation_as_javascript_strings_it() {
        // String(payload.installation.id) for ids past 2^53 and past 1e21.
        let state = enabled();
        state
            .metrics
            .set_ratelimit(9_007_199_254_740_993.0, Some(1.0), None);
        state.metrics.set_ratelimit(1e21, Some(2.0), None);
        let body = scrape(&state).await;
        for line in [
            "github_ratelimit_remaining_total{installationId=\"9007199254740992\"} 1\n",
            "github_ratelimit_remaining_total{installationId=\"1e+21\"} 2\n",
        ] {
            assert!(body.contains(line), "{body}");
        }
    }

    #[tokio::test]
    async fn metrics_path_is_not_counted() {
        let state = enabled();
        for (method, uri, status) in [
            ("GET", "/metrics", 200),
            ("HEAD", "/metrics", 200),
            ("GET", "/metrics/", 200),
            ("GET", "/metrics?x=1", 200),
            ("OPTIONS", "/metrics", 200),
            ("POST", "/metrics", 404),
            // `//metrics` is not the route, but its label is `/metrics`.
            ("GET", "//metrics", 404),
        ] {
            assert_eq!(send(&state, method, uri).await.0, status, "{method} {uri}");
        }
        assert_eq!(scrape(&state).await, "");
        // The route label keeps the case, so only the exact spelling is skipped.
        assert_eq!(send(&state, "GET", "/METRICS").await.0, 200);
        let body = scrape(&state).await;
        assert!(
            body.contains(
                "http_requests_total{method=\"GET\",route=\"/METRICS\",status=\"2XX\"} 1\n"
            ),
            "{body}"
        );
    }

    #[tokio::test]
    async fn requests_answered_before_the_middleware_leave_no_sample() {
        let state = enabled();
        for uri in ["/", "/probot?x=1", "/probot/static/robot.svg"] {
            assert_eq!(send(&state, "GET", uri).await.0, 404, "{uri}");
        }
        assert_eq!(scrape(&state).await, "");
    }

    #[tokio::test]
    async fn null_pathname_targets_get_the_404_page_uncounted() {
        // JavaScript ends the process on these targets (BUG-065); the port answers
        // finalhandler's 404 and counts nothing (decision 2 C3, decision 10 check (c)).
        let state = enabled();
        for uri in ["//user@host", "//user@host?x=1", "//a%zz@host/c"] {
            let (status, body) = send(&state, "GET", uri).await;
            assert_eq!(status, 404, "{uri}");
            assert!(body.contains("<pre>Cannot GET //"), "{uri}: {body}");
        }
        assert_eq!(scrape(&state).await, "");
    }

    #[tokio::test]
    async fn bracketed_hosts_answer_like_js() {
        // Measured in mergeable-js-sut:6f55264: the webhook middleware's `new URL` rejects a
        // non-IPv6 host with `[` or `]` (422, before the metrics middleware); an IPv6 host
        // reaches it and is counted as `/`.
        let state = enabled();
        for uri in [
            "//a@[x/c",
            "//a@b[/c",
            "//a@]/c",
            "//a@b]/c",
            "//a@[/c",
            "//a@[::1/c",
            "//a@[::1]x/c",
            "//a@[::1]:x/c",
        ] {
            assert_eq!(send(&state, "GET", uri).await.0, 422, "{uri}");
        }
        assert_eq!(scrape(&state).await, "");
        for uri in ["//a@[::1]", "//a@[::1]?x"] {
            assert_eq!(send(&state, "GET", uri).await.0, 404, "{uri}");
        }
        let body = scrape(&state).await;
        assert!(
            body.contains("http_requests_total{method=\"GET\",route=\"/\",status=\"4XX\"} 2\n"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn metrics_route_is_served_only_when_enabled() {
        let disabled = state(&[]);
        assert_eq!(send(&disabled, "GET", "/metrics").await.0, 404);
        assert_eq!(send(&disabled, "GET", "/nope").await.0, 404);
        disabled.metrics.set_ratelimit(1.0, Some(1.0), Some(1.0));
        assert!(!disabled.metrics.render().contains("http_requests_total"));
    }

    #[tokio::test]
    async fn counted_requests_carry_route_method_and_status_class() {
        let state = state(&[
            ("ENABLE_METRICS_ENDPOINT", "true"),
            ("ENABLE_GITHUB_RATELIMIT_ENDPOINT", "true"),
        ]);
        for (method, uri) in [
            ("GET", "/repos/1/x"),
            ("POST", "/repos/2/x?y=1"),
            ("OPTIONS", "/ping"),
            ("OPTIONS", "/github-ratelimit/1"),
        ] {
            send(&state, method, uri).await;
        }
        let body = scrape(&state).await;
        for line in [
            "http_requests_total{method=\"GET\",route=\"/repos/#val/x\",status=\"4XX\"} 1\n",
            "http_requests_total{method=\"POST\",route=\"/repos/#val/x\",status=\"4XX\"} 1\n",
            "http_requests_total{method=\"OPTIONS\",route=\"/ping\",status=\"2XX\"} 1\n",
            "http_requests_total{method=\"OPTIONS\",route=\"/github-ratelimit/#val\",status=\"2XX\"} 1\n",
            "http_request_duration_seconds_count{method=\"GET\",route=\"/repos/#val/x\",status=\"4XX\"} 1\n",
        ] {
            assert!(body.contains(line), "{line}{body}");
        }
    }

    #[tokio::test]
    async fn scrapes_are_written_like_node() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        // Measured in mergeable-js-sut:6f55264.
        let cases: [(&str, &[&str]); 3] = [
            (
                "GET",
                &[
                    "X-Powered-By",
                    "Content-Type",
                    "Date",
                    "Connection",
                    "Keep-Alive",
                    "Content-Length",
                ],
            ),
            (
                "HEAD",
                &[
                    "X-Powered-By",
                    "Content-Type",
                    "Date",
                    "Connection",
                    "Keep-Alive",
                ],
            ),
            (
                "OPTIONS",
                &[
                    "X-Powered-By",
                    "Allow",
                    "Content-Type",
                    "Content-Length",
                    "ETag",
                    "Date",
                    "Connection",
                    "Keep-Alive",
                ],
            ),
        ];
        for (method, names) in cases {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let app = router(enabled());
            tokio::spawn(async move { crate::connection::serve(listener, app).await });
            let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
            let request =
                format!("{method} /metrics HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut response = Vec::new();
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(1),
                stream.read_to_end(&mut response),
            )
            .await;
            let response = String::from_utf8(response).unwrap();
            let (head, _) = response.split_once("\r\n\r\n").unwrap();
            let actual: Vec<&str> = head
                .lines()
                .skip(1)
                .map(|line| line.split_once(':').unwrap().0)
                .collect();
            let mut expected: Vec<&str> = names.to_vec();
            // "Connection: close" replaces Node's keep-alive pair.
            expected.retain(|name| *name != "Keep-Alive");
            assert_eq!(actual, expected, "{method}: {head}");
            if method != "OPTIONS" {
                assert!(
                    head.contains("\r\nContent-Type: text/plain; version=0.0.4; charset=utf-8\r\n"),
                    "{head}"
                );
            }
        }
    }

    /// Name, HELP text, type, label names and bucket bounds of a registered family; a histogram
    /// without bounds is one that is never observed.
    type Family<'a> = (
        &'a str,
        &'a str,
        MetricType,
        &'a [&'a str],
        Option<&'a [f64]>,
    );

    #[tokio::test]
    async fn all_six_families_are_registered() {
        let state = enabled();
        let metrics = &state.metrics;
        let duration_bounds = [
            0.05,
            0.087_500_000_000_000_01,
            0.153_125,
            0.267_968_750_000_000_03,
            0.468_945_312_500_000_04,
            0.820_654_296_875_000_1,
            1.436_145_019_531_250_2,
            2.513_253_784_179_688,
        ];
        let request = ["route", "method", "status"];
        let expected: [Family; 6] = [
            (
                "github_ratelimit_remaining_total",
                "The total amount of Rate Limit requests remaining",
                MetricType::GAUGE,
                &["installationId"],
                None,
            ),
            (
                "github_ratelimit_limit_total",
                "The total amount of Rate Limit requests limit",
                MetricType::GAUGE,
                &["installationId"],
                None,
            ),
            (
                "http_request_duration_seconds",
                "Duration of HTTP requests in seconds",
                MetricType::HISTOGRAM,
                &request,
                Some(&duration_bounds),
            ),
            (
                "http_requests_total",
                "Counter for total requests received",
                MetricType::COUNTER,
                &request,
                None,
            ),
            (
                "http_request_length_bytes",
                "Content-Length of HTTP request",
                MetricType::HISTOGRAM,
                &request,
                None,
            ),
            (
                "http_response_length_bytes",
                "Content-Length of HTTP response",
                MetricType::HISTOGRAM,
                &request,
                None,
            ),
        ];
        metrics.set_ratelimit(1.0, Some(1.0), Some(1.0));
        let with_body = Request::builder()
            .method("POST")
            .uri("/nope")
            .header("content-length", "3")
            .body(Body::from("abc"))
            .unwrap();
        router(state.clone()).oneshot(with_body).await.unwrap();
        for (method, uri) in [("GET", "/nope"), ("OPTIONS", "/ping"), ("GET", "/metrics")] {
            send(&state, method, uri).await;
        }
        let collectors = metrics.collectors();
        assert_eq!(collectors.len(), expected.len());
        for (collector, (name, help, kind, labels, bounds)) in collectors.iter().zip(expected) {
            let desc = collector.desc()[0];
            assert_eq!(desc.fq_name, name);
            assert_eq!(desc.help, help, "{name}");
            assert_eq!(desc.variable_labels, labels, "{name}");
            let family = &collector.collect()[0];
            assert_eq!(family.get_field_type(), kind, "{name}");
            // The two length histograms have no buckets in the middleware, so no request leaves a
            // sample in them (decision 10 check (d)).
            if kind == MetricType::HISTOGRAM && bounds.is_none() {
                assert!(family.get_metric().is_empty(), "{name} was observed");
                continue;
            }
            let actual_bounds: Option<Vec<f64>> = (kind == MetricType::HISTOGRAM).then(|| {
                family.get_metric()[0]
                    .get_histogram()
                    .get_bucket()
                    .iter()
                    .map(prometheus::proto::Bucket::upper_bound)
                    .collect()
            });
            assert_eq!(actual_bounds.as_deref(), bounds, "{name}");
        }
    }

    #[test]
    fn status_classes_follow_normalize_status_code() {
        for (status, class) in [
            (101, "5XX"),
            (200, "2XX"),
            (299, "2XX"),
            (301, "3XX"),
            (399, "3XX"),
            (400, "4XX"),
            (499, "4XX"),
            (500, "5XX"),
            (599, "5XX"),
        ] {
            assert_eq!(status_class(status), class, "{status}");
        }
    }

    #[test]
    fn route_labels_match_normalize_path() {
        // normalizePath(originalUrl) of express-prometheus-middleware 1.2.0, run in
        // mergeable-js-sut:6f55264 for each target; None where it throws.
        let cases: &[(&str, Option<&str>)] = &[
            ("/", Some("/")),
            ("/a/1/b", Some("/a/#val/b")),
            ("/-1", Some("/#val")),
            ("/1.5", Some("/1.5")),
            ("/+1", Some("/+1")),
            ("/2024-01-01", Some("/#val")),
            ("/24-01-01", Some("/#val")),
            ("/2024-1-01", Some("/2024-1-01")),
            ("/123e4567-e89b-12d3-a456-426614174000", Some("/#val")),
            ("/123E4567-E89B-12D3-A456-426614174000", Some("/#val")),
            (
                "/123e4567-E89B-12d3-a456-426614174000",
                Some("/123e4567-E89B-12d3-a456-426614174000"),
            ),
            ("/abcdef1", Some("/#val")),
            ("/ABCDEF1", Some("/#val")),
            ("/abcdeF1", Some("/abcdeF1")),
            ("/abcdef", Some("/abcdef")),
            ("/deadbeefcafe", Some("/#val")),
            (
                "/eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                Some("/#val"),
            ),
            (
                "/eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                Some(
                    "/eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                ),
            ),
            (
                "/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
                Some("/#val"),
            ),
            (
                "/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
                Some("/#val"),
            ),
            ("/abcd{16.5,}", Some("/#val")),
            ("/abcd{16.5,}x", Some("/#val")),
            (
                "/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
                Some("/#val"),
            ),
            ("/x@y<z", Some("/x@y%3Cz")),
            ("/a<b", Some("/a<b")),
            ("/a\\b", Some("/a/b")),
            ("/a\\b?c\\d", Some("/a/b")),
            ("///x", Some("/x")),
            ("/x?y=1", Some("/x")),
            ("//x", Some("/x")),
            ("/a//b/", Some("/a/b")),
            ("/%31", Some("/%31")),
            ("/a%20b", Some("/a%20b")),
            ("*", Some("/*")),
            ("http://h/p<q", Some("/p%3Cq")),
            ("http://h", Some("/")),
            ("/a`b", Some("/a`b")),
            ("/a\"b", Some("/a\"b")),
            ("/a'b", Some("/a'b")),
            ("/a{b}", Some("/a{b}")),
            ("/a|b", Some("/a|b")),
            ("/a^b", Some("/a^b")),
            ("/a@b{c}", Some("/a@b%7Bc%7D")),
            ("/@", Some("/@")),
            ("/github-ratelimit/1", Some("/github-ratelimit/#val")),
            ("/github-ratelimit/%zz", Some("/github-ratelimit/%zz")),
            ("/metrics", Some("/metrics")),
            ("/metrics/", Some("/metrics")),
            ("/METRICS", Some("/METRICS")),
            ("//a@b/c", Some("/c")),
            ("//a@b", None),
            ("//a@b?x", None),
            ("/abc{16.5,}", Some("/abc{16.5,}")),
            ("/ab@cd/12", Some("/ab@cd/#val")),
            ("/x?a@b", Some("/x")),
            ("/a\\b@c", Some("/a/b@c")),
            ("///a@b", Some("/a@b")),
            ("http://h/a\\b", Some("/a/b")),
            ("HTTP://h/a<b", Some("/a%3Cb")),
            ("http://h?x", Some("/")),
            ("http://u@h/1", Some("/#val")),
            ("/@!", Some("/@!")),
            ("/@\"", Some("/@%22")),
            ("/@$", Some("/@$")),
            ("/@%", Some("/@%")),
            ("/@&", Some("/@&")),
            ("/@'", Some("/@%27")),
            ("/@(", Some("/@(")),
            ("/@)", Some("/@)")),
            ("/@*", Some("/@*")),
            ("/@+", Some("/@+")),
            ("/@,", Some("/@,")),
            ("/@-", Some("/@-")),
            ("/@.", Some("/@.")),
            ("/@0", Some("/@0")),
            ("/@1", Some("/@1")),
            ("/@2", Some("/@2")),
            ("/@3", Some("/@3")),
            ("/@4", Some("/@4")),
            ("/@5", Some("/@5")),
            ("/@6", Some("/@6")),
            ("/@7", Some("/@7")),
            ("/@8", Some("/@8")),
            ("/@9", Some("/@9")),
            ("/@:", Some("/@:")),
            ("/@;", Some("/@;")),
            ("/@<", Some("/@%3C")),
            ("/@=", Some("/@=")),
            ("/@>", Some("/@%3E")),
            ("/@@", Some("/@@")),
            ("/@A", Some("/@A")),
            ("/@B", Some("/@B")),
            ("/@C", Some("/@C")),
            ("/@D", Some("/@D")),
            ("/@E", Some("/@E")),
            ("/@F", Some("/@F")),
            ("/@G", Some("/@G")),
            ("/@H", Some("/@H")),
            ("/@I", Some("/@I")),
            ("/@J", Some("/@J")),
            ("/@K", Some("/@K")),
            ("/@L", Some("/@L")),
            ("/@M", Some("/@M")),
            ("/@N", Some("/@N")),
            ("/@O", Some("/@O")),
            ("/@P", Some("/@P")),
            ("/@Q", Some("/@Q")),
            ("/@R", Some("/@R")),
            ("/@S", Some("/@S")),
            ("/@T", Some("/@T")),
            ("/@U", Some("/@U")),
            ("/@V", Some("/@V")),
            ("/@W", Some("/@W")),
            ("/@X", Some("/@X")),
            ("/@Y", Some("/@Y")),
            ("/@Z", Some("/@Z")),
            ("/@[", Some("/@[")),
            ("/@\\", Some("/@")),
            ("/@]", Some("/@]")),
            ("/@^", Some("/@%5E")),
            ("/@_", Some("/@_")),
            ("/@`", Some("/@%60")),
            ("/@a", Some("/@a")),
            ("/@b", Some("/@b")),
            ("/@c", Some("/@c")),
            ("/@d", Some("/@d")),
            ("/@e", Some("/@e")),
            ("/@f", Some("/@f")),
            ("/@g", Some("/@g")),
            ("/@h", Some("/@h")),
            ("/@i", Some("/@i")),
            ("/@j", Some("/@j")),
            ("/@k", Some("/@k")),
            ("/@l", Some("/@l")),
            ("/@m", Some("/@m")),
            ("/@n", Some("/@n")),
            ("/@o", Some("/@o")),
            ("/@p", Some("/@p")),
            ("/@q", Some("/@q")),
            ("/@r", Some("/@r")),
            ("/@s", Some("/@s")),
            ("/@t", Some("/@t")),
            ("/@u", Some("/@u")),
            ("/@v", Some("/@v")),
            ("/@w", Some("/@w")),
            ("/@x", Some("/@x")),
            ("/@y", Some("/@y")),
            ("/@z", Some("/@z")),
            ("/@{", Some("/@%7B")),
            ("/@|", Some("/@%7C")),
            ("/@}", Some("/@%7D")),
            ("/@~", Some("/@~")),
            // `//user@host` targets, the authority ending at url.parse's non-host characters.
            ("//a@b;x/y", Some("/;x/y")),
            ("//a@b%20/c", Some("/%20/c")),
            ("//a@b'q/c", Some("/%27q/c")),
            ("//a@b:80/c", Some("/c")),
            ("//a@b!c/d", Some("/d")),
            ("//a@b,c/d", Some("/d")),
            ("//a@b/c", Some("/c")),
            ("//a@b", None),
            ("//a@b?x", None),
            ("//a@b;x", Some("/;x")),
            ("//a@b@c/d", Some("/d")),
            ("//a%zz@b/c", None),
            ("//a@B/c", Some("/c")),
            ("//a@b:x/c", Some("/:x/c")),
            ("//a@[::1]/c", Some("/c")),
            ("//a@b.c-d_e+f/g", Some("/g")),
            ("//a@b~c/d", Some("/d")),
            ("//a@b*c/d", Some("/d")),
            ("//a@b$c/d", Some("/d")),
            ("//a@b=c/d", Some("/d")),
            ("//a@b(c/d", Some("/d")),
            ("//a@b&c/d", Some("/d")),
            ("//a@b\"c/d", Some("/%22c/d")),
            ("//a@b<c/d", Some("/%3Cc/d")),
            ("//a@b{c}/d", Some("/%7Bc%7D/d")),
            ("//a@b|c/d", Some("/%7Cc/d")),
            ("//a@b^c/d", Some("/%5Ec/d")),
            ("//a@b`c/d", Some("/%60c/d")),
            ("//a@b\\c/d", Some("/c/d")),
            (
                "//a@hhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhh/c",
                Some("/c"),
            ),
            ("//a@b:c:d/e", Some("/:c:d/e")),
            ("//a@:80/c", Some("/c")),
            ("//a@b..c/d", Some("/d")),
            ("//a@-b/c", Some("/c")),
            // Bracketed hosts: a non-IPv6 hostname with `[` or `]` throws ERR_INVALID_URL; an IPv6
            // host puts a `/` before the rest.
            ("//a@[x/c", None),
            ("//a@b[/c", None),
            ("//a@]/c", None),
            ("//a@b]/c", None),
            ("//a@[/c", None),
            ("//a@[::1/c", None),
            ("//a@[::1]x/c", None),
            ("//a@[::1]:x/c", None),
            ("//a@[::1]", Some("/")),
            ("//a@[::1]?x", Some("/")),
            ("//a@[::1]:80/c", Some("/c")),
            ("//a@[::1]:80", Some("/")),
            ("//a@[]/c", Some("/c")),
        ];
        let mut mismatches = Vec::new();
        let mut rejected = Vec::new();
        for (target, label) in cases {
            // hyper answers a target `http::Uri` rejects with a 400 before any route
            // (decision 4 item 1), so it never gets a label.
            let Ok(uri) = target.parse::<Uri>() else {
                rejected.push(*target);
                continue;
            };
            if route_label(&uri).as_deref() != *label {
                mismatches.push(format!("{target}: {:?} != {label:?}", route_label(&uri)));
            }
        }
        assert!(mismatches.is_empty(), "{mismatches:#?}");
        assert_eq!(
            rejected,
            [
                "/x@y<z",
                "/a<b",
                "http://h/p<q",
                "/a`b",
                "HTTP://h/a<b",
                "/@<",
                "/@>",
                "/@`",
                "//a@b<c/d",
                "//a@b`c/d"
            ]
        );
    }
}
