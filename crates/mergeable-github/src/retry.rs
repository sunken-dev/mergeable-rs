//! Retries and throttling of installation requests, as Probot 13.0.2's Octokit makes them in
//! `mergeable-js-sut:6f55264`.
//!
//! Octokit's request hooks nest as `@octokit/plugin-retry` 6.0.1 (outermost), then
//! `@octokit/plugin-throttling` 8.2.0, then `@octokit/auth-app` 6.0.4, which mints the
//! installation token and sends the request (`probot/lib/octokit/probot-octokit.js:29` plugs
//! throttling in before retry, and a hook registered later wraps the earlier ones). So a retry
//! runs the throttling again, and a failed token request is retried like the request itself.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use mergeable_core::clock::Clock;
use regex::Regex;
use reqwest::Method;
use reqwest::header::HeaderMap;
use tokio::sync::Semaphore;
use tokio::time::Instant;

use crate::error::{Body, Error};
use mergeable_core::js::string_to_number;

use crate::js::{JsonValue, to_int32};

/// Whether installation requests are retried and throttled.
///
/// Enabled, a request is handled as Probot 13.0.2's Octokit handles it in
/// `mergeable-js-sut:6f55264`:
/// - `@octokit/plugin-retry` 6.0.1 retries a failure with a status of 400 or more, except 400,
///   401, 403, 404, 422 and 451, up to 3 times after 1, 4 and 9 s; a request without a response
///   counts as status 500, and a failed token request is retried with the request;
/// - `@octokit/plugin-throttling` 8.2.0 with Probot's handlers retries a 403 primary rate
///   limit up to 3 times, one second after `x-ratelimit-reset`, and never a secondary one; a
///   429 is left to plugin-retry;
/// - per installation, writes start at least 1 s apart, writes that notify (comments, issues,
///   pull requests, merges, reviews, ...) 3 s apart, searches 2 s apart, and at most 10
///   requests run at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// `false` turns off what `@octokit/plugin-retry` and `@octokit/plugin-throttling` do,
    /// as the harness runs the JS app (`harness/js-sut/run.cjs`: `retry` and `throttle` with
    /// `enabled: false`): one attempt, no spacing, no concurrency limit. auth-app's 401
    /// retries stay.
    pub enabled: bool,
}

/// A failed request as the retry and throttling hooks see it.
#[derive(Debug)]
pub(crate) struct Failure {
    /// The error the request ends with.
    pub(crate) error: Error,
    /// For a response plugin-throttling takes for a primary rate limit
    /// (`x-ratelimit-remaining: 0`, or a body `errors` entry of type `RATE_LIMITED`), its
    /// `x-ratelimit-reset` as `~~` reads it.
    pub(crate) rate_limit_reset: Option<i32>,
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self {
            error,
            rate_limit_reset: None,
        }
    }
}

/// `~~x-ratelimit-reset` of an error response plugin-throttling takes for a primary rate limit
/// when it is a 403 (`dist-node/index.js:210-215`): `x-ratelimit-remaining` is `"0"`, or the
/// body's `errors` holds an entry of type `RATE_LIMITED`. Headers are read as `fetch` joins
/// repeated ones, with `", "`.
pub(crate) fn rate_limit_reset(headers: &HeaderMap, body: &Body) -> Option<i32> {
    let header = |name: &str| {
        let values: Vec<String> = headers
            .get_all(name)
            .iter()
            .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
            .collect();
        (!values.is_empty()).then(|| values.join(", "))
    };
    let limited =
        header("x-ratelimit-remaining").as_deref() == Some("0") || has_rate_limited_error(body);
    limited.then(|| {
        to_int32(header("x-ratelimit-reset").map_or(f64::NAN, |reset| string_to_number(&reset)))
    })
}

/// `(error.response.data?.errors ?? []).some((error) => error.type === "RATE_LIMITED")`. Where
/// that expression throws (`errors` is no array, or an entry before the match is `null`),
/// plugin-throttling's handler fails and the request is not retried, so this is `false`.
fn has_rate_limited_error(body: &Body) -> bool {
    let Body::Json(text) = body else {
        return false;
    };
    let Ok(data) = serde_json::from_str::<JsonValue>(text) else {
        return false;
    };
    let Some(JsonValue::Array(errors)) = data.get("errors") else {
        return false;
    };
    for error in errors {
        match error {
            JsonValue::Null => return false,
            error if matches!(error.get("type"), Some(JsonValue::String(kind)) if kind == "RATE_LIMITED") =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// The Bottleneck limiters plugin-throttling keeps for one installation: Probot gives every
/// installation's Octokit the throttle id `String(installationId)`
/// (`probot/lib/octokit/get-authenticated-octokit.js:26`), and the groups are keyed by it.
#[derive(Debug)]
pub(crate) struct Limits {
    global: Semaphore,
    write: Spacing,
    notifications: Spacing,
    search: Spacing,
}

impl Limits {
    pub(crate) fn new() -> Self {
        // plugin-throttling dist-node/index.js:114-138 (createGroups).
        Self {
            global: Semaphore::new(CONCURRENCY),
            write: Spacing::new(Duration::from_secs(1)),
            notifications: Spacing::new(Duration::from_secs(3)),
            search: Spacing::new(Duration::from_secs(2)),
        }
    }
}

/// A Bottleneck limiter with `maxConcurrent: 1` and `minTime` whose jobs do nothing: each job
/// starts `minTime` after the one before it at the earliest (`bottleneck/light.js:606-621`,
/// `__register__`). Waiting jobs start in arrival order; Bottleneck's priorities, which let a
/// rate-limit retry pass queued jobs, are not kept.
#[derive(Debug)]
struct Spacing {
    min_time: Duration,
    next: Mutex<Option<Instant>>,
}

impl Spacing {
    fn new(min_time: Duration) -> Self {
        Self {
            min_time,
            next: Mutex::new(None),
        }
    }

    async fn wait(&self) {
        let wait = {
            let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
            let now = Instant::now();
            let wait = next.map_or(Duration::ZERO, |next| next.saturating_duration_since(now));
            *next = Some(now + wait + self.min_time);
            wait
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }
}

/// Which of plugin-throttling's groups a request goes through
/// (`dist-node/index.js:47-66`, `doRequest`).
#[derive(Debug, PartialEq, Eq)]
struct Route {
    write: bool,
    notifies: bool,
    search: bool,
}

impl Route {
    /// The groups for `method` and `path`, an expanded route without the API base, as the
    /// route template Octokit classifies has none. Octokit classifies the template, before its
    /// parameters are filled in; the expanded path differs from it only where a parameter
    /// holds `/` or a dot segment (`.`, `..`), which `new URL` would resolve.
    fn of(method: &Method, path: &str) -> Self {
        let pathname = path.split(['?', '#']).next().unwrap_or_default();
        let write = method != Method::GET && method != Method::HEAD;
        Self {
            write,
            notifies: write && NOTIFYING_ROUTES.is_match(pathname),
            search: method == Method::GET && pathname.starts_with("/search/"),
        }
    }
}

/// The routes plugin-throttling spaces 3 s apart as comment writes, matched as its
/// `routeMatcher` matches them (`dist-node/index.js:81-108`): a parameter matches any text,
/// slashes included, and the last segment may go on with anything but `/`.
static NOTIFYING_ROUTES: LazyLock<Regex> = LazyLock::new(|| {
    const PATHS: [&str; 17] = [
        "/orgs/{org}/invitations",
        "/orgs/{org}/invitations/{invitation_id}",
        "/orgs/{org}/teams/{team_slug}/discussions",
        "/orgs/{org}/teams/{team_slug}/discussions/{discussion_number}/comments",
        "/repos/{owner}/{repo}/collaborators/{username}",
        "/repos/{owner}/{repo}/commits/{commit_sha}/comments",
        "/repos/{owner}/{repo}/issues",
        "/repos/{owner}/{repo}/issues/{issue_number}/comments",
        "/repos/{owner}/{repo}/pulls",
        "/repos/{owner}/{repo}/pulls/{pull_number}/comments",
        "/repos/{owner}/{repo}/pulls/{pull_number}/comments/{comment_id}/replies",
        "/repos/{owner}/{repo}/pulls/{pull_number}/merge",
        "/repos/{owner}/{repo}/pulls/{pull_number}/requested_reviewers",
        "/repos/{owner}/{repo}/pulls/{pull_number}/reviews",
        "/repos/{owner}/{repo}/releases",
        "/teams/{team_id}/discussions",
        "/teams/{team_id}/discussions/{discussion_number}/comments",
    ];
    let alternatives: Vec<String> = PATHS
        .iter()
        .map(|path| {
            let segments: Vec<&str> = path
                .split('/')
                .map(|segment| {
                    if segment.starts_with('{') {
                        "(?:.+?)"
                    } else {
                        segment
                    }
                })
                .collect();
            format!("(?:{})", segments.join("/"))
        })
        .collect();
    Regex::new(&format!("(?i)^(?:{})[^/]*$", alternatives.join("|")))
        .expect("the notifying routes form a valid pattern")
});

/// The statuses `@octokit/plugin-retry` does not retry (`dist-node/index.js:91`).
const DO_NOT_RETRY: [u16; 6] = [400, 401, 403, 404, 422, 451];
/// plugin-retry's `retries` (`dist-node/index.js:92`).
const RETRIES: u32 = 3;
/// Probot's `onRateLimit` retries while `retryCount <= 2`
/// (`probot/lib/octokit/get-octokit-throttle-options.js:15`).
const MAX_RATE_LIMIT_RETRY_COUNT: u32 = 2;
/// The concurrency of plugin-throttling's `global` group per installation.
const CONCURRENCY: usize = 10;

/// What plugin-throttling takes for a secondary rate limit (`dist-node/index.js:199`).
static SECONDARY_RATE_LIMIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?-u:\b)secondary rate(?-u:\b)").expect("a valid pattern"));

/// Runs one request, whose every try is `attempt`, under `policy`: with it enabled,
/// `@octokit/plugin-retry` 6.0.1 around `@octokit/plugin-throttling` 8.2.0 with Probot
/// 13.0.2's rate-limit handlers; disabled, `attempt` once.
///
/// plugin-retry (`dist-node/index.js:40-69`) retries a request error with a status of 400 or
/// more outside [`DO_NOT_RETRY`] up to 3 times, waiting `(retryCount + 1)^2` s first. A
/// request without a response is a status-500 error there, so it is retried too. plugin-retry
/// and plugin-throttling share `options.request.retryCount`: plugin-retry sets it to its try
/// count after each failure and plugin-throttling to its own rate-limit retry count on each
/// 403, and plugin-retry's wait reads it.
pub(crate) async fn run<T, F, Fut>(
    policy: RetryPolicy,
    limits: &Limits,
    clock: &dyn Clock,
    method: &Method,
    path: &str,
    mut attempt: F,
) -> Result<T, Error>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, Failure>>,
{
    if !policy.enabled {
        return attempt().await.map_err(|failure| failure.error);
    }
    let mut throttle = Throttle {
        route: Route::of(method, path),
        limits,
        clock,
        rate_limit_retries: 0,
    };
    let mut retry_count: Option<u32> = None;
    let mut tries: u32 = 0;
    loop {
        let error = match throttle.run(&mut attempt, &mut retry_count).await {
            Ok(value) => return Ok(value),
            Err(error) => error,
        };
        let retryable = error
            .status()
            .is_some_and(|status| status >= 400 && !DO_NOT_RETRY.contains(&status));
        let wait = (retry_count.unwrap_or(0) + 1).pow(2);
        retry_count = Some(tries + 1);
        if !retryable || tries >= RETRIES {
            return Err(error);
        }
        tries += 1;
        tokio::time::sleep(Duration::from_secs(wait.into())).await;
    }
}

/// plugin-throttling's `wrapRequest` and `doRequest` for one request (`dist-node/index.js:44-78`)
/// with its `failed` handler (`dist-node/index.js:188-237`).
struct Throttle<'a> {
    route: Route,
    limits: &'a Limits,
    clock: &'a dyn Clock,
    /// The count plugin-throttling keeps on the request function, which outlives plugin-retry's
    /// tries.
    rate_limit_retries: u32,
}

impl Throttle<'_> {
    async fn run<T, F, Fut>(
        &mut self,
        attempt: &mut F,
        retry_count: &mut Option<u32>,
    ) -> Result<T, Error>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, Failure>>,
    {
        loop {
            if self.route.write {
                self.limits.write.wait().await;
                if self.route.notifies {
                    self.limits.notifications.wait().await;
                }
            }
            if self.route.search {
                self.limits.search.wait().await;
            }
            // A rate-limit retry is a job of weight 0, which no concurrency limit holds back.
            let permit = if self.rate_limit_retries == 0 {
                Some(
                    self.limits
                        .global
                        .acquire()
                        .await
                        .expect("the semaphore is never closed"),
                )
            } else {
                None
            };
            let result = attempt().await;
            drop(permit);
            let failure = match result {
                Ok(value) => return Ok(value),
                Err(failure) => failure,
            };
            if failure.error.status() != Some(403) {
                return Err(failure.error);
            }
            *retry_count = Some(self.rate_limit_retries);
            let Some(wait) = self.rate_limit_wait(&failure) else {
                return Err(failure.error);
            };
            self.rate_limit_retries += 1;
            tokio::time::sleep(wait).await;
        }
    }

    /// How long to wait before retrying a 403, or `None` when it is not retried: a secondary
    /// rate limit, which Probot's `onSecondaryRateLimit` does not retry, a 403 that is no
    /// rate limit, or a primary rate limit retried thrice already. A primary rate limit waits
    /// `max(ceil((reset * 1000 - Date.now()) / 1000) + 1, 0)` s.
    fn rate_limit_wait(&self, failure: &Failure) -> Option<Duration> {
        if SECONDARY_RATE_LIMIT.is_match(&failure.error.to_string()) {
            return None;
        }
        let reset = failure.rate_limit_reset?;
        if self.rate_limit_retries > MAX_RATE_LIMIT_RETRY_COUNT {
            return None;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "Date.now() is a JavaScript number, exact below 2^53 ms"
        )]
        let now_ms = self.clock.now().as_millisecond() as f64;
        let seconds = (((f64::from(reset) * 1000.0 - now_ms) / 1000.0).ceil() + 1.0).max(0.0);
        Some(Duration::from_secs_f64(seconds))
    }
}

/// Per-installation [`Limits`] by throttle group, created on first use.
#[derive(Debug, Default)]
pub(crate) struct LimitsByInstallation(Mutex<HashMap<String, Arc<Limits>>>);

impl LimitsByInstallation {
    pub(crate) fn get(&self, group: &str) -> Arc<Limits> {
        Arc::clone(
            self.lock()
                .entry(group.to_owned())
                .or_insert_with(|| Arc::new(Limits::new())),
        )
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Arc<Limits>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::time::Duration;

    use jiff::Timestamp;
    use mergeable_core::clock::Clock;
    use reqwest::Method;
    use tokio::time::Instant;

    use super::{Failure, Limits, RetryPolicy, run};
    use crate::error::Error;

    const NOW: i64 = 1_700_000_000;
    const ON: RetryPolicy = RetryPolicy { enabled: true };
    const OFF: RetryPolicy = RetryPolicy { enabled: false };

    /// A clock that follows paused time from `NOW`.
    #[derive(Debug)]
    struct PausedClock(Instant);

    impl Clock for PausedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_second(NOW)
                .unwrap()
                .checked_add(self.0.elapsed())
                .unwrap()
        }
    }

    fn clock() -> Arc<PausedClock> {
        Arc::new(PausedClock(Instant::now()))
    }

    fn http(status: u16, message: &str) -> Failure {
        Error::Http {
            status,
            message: message.to_owned(),
            url: "http://github.test/x".to_owned(),
        }
        .into()
    }

    /// A 403 that plugin-throttling takes for a primary rate limit resetting at `reset`.
    fn rate_limited(reset: i64) -> Failure {
        Failure {
            rate_limit_reset: Some(i32::try_from(reset).unwrap()),
            ..http(403, "API rate limit exceeded")
        }
    }

    fn secs(seconds: &[u64]) -> Vec<Duration> {
        seconds.iter().copied().map(Duration::from_secs).collect()
    }

    /// Runs one request whose `n`th attempt answers `answer(n)`, and returns its result and the
    /// paused time at which each attempt started.
    async fn attempts(
        policy: RetryPolicy,
        limits: &Limits,
        method: Method,
        path: &str,
        answer: impl Fn(usize) -> Result<(), Failure>,
    ) -> (Result<(), Error>, Vec<Duration>) {
        let start = Instant::now();
        let clock = clock();
        let times = RefCell::new(Vec::new());
        let result = run(policy, limits, clock.as_ref(), &method, path, || {
            let mut times = times.borrow_mut();
            let answer = answer(times.len());
            times.push(start.elapsed());
            async move { answer }
        })
        .await;
        (result, times.into_inner())
    }

    async fn failing(
        policy: RetryPolicy,
        failure: fn() -> Failure,
    ) -> (Option<u16>, Vec<Duration>) {
        let (result, times) = attempts(policy, &Limits::new(), Method::GET, "/repos/o/r", |_| {
            Err(failure())
        })
        .await;
        (result.unwrap_err().status(), times)
    }

    #[tokio::test(start_paused = true)]
    async fn retries_502_three_times_with_plugin_retry_delays() {
        // plugin-retry waits (retryCount + 1)^2 s before retry retryCount + 1, up to 3 retries.
        assert_eq!(
            failing(ON, || http(502, "Bad Gateway")).await,
            (Some(502), secs(&[0, 1, 5, 14]))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn does_not_retry_listed_statuses() {
        for status in [304, 400, 401, 403, 404, 422, 451] {
            let (result, times) = attempts(ON, &Limits::new(), Method::GET, "/x", |_| {
                Err(http(status, "no"))
            })
            .await;
            assert_eq!(
                (result.unwrap_err().status(), times),
                (Some(status), secs(&[0]))
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn other_failed_requests_are_retried_like_a_502() {
        // Measured in mergeable-js-sut:6f55264: 405, 429 and a connection that closes
        // without an answer (a status-500 RequestError) are each requested 4 times, at 0, 1, 5
        // and 14 s.
        for failure in [
            || http(405, "Method Not Allowed"),
            || http(429, "too many"),
            || http(429, "You have exceeded a secondary rate limit"),
            || http(500, ""),
            || Failure {
                rate_limit_reset: Some(0),
                ..http(429, "too many")
            },
            || Error::Transport("connection closed".to_owned()).into(),
        ] {
            assert_eq!(failing(ON, failure).await.1, secs(&[0, 1, 5, 14]));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn errors_without_a_request_are_not_retried() {
        for failure in [
            || Error::AppKey("bad key".to_owned()).into(),
            || Error::Decode("bad body".to_owned()).into(),
        ] {
            assert_eq!(failing(ON, failure).await, (None, secs(&[0])));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn primary_rate_limit_is_retried_three_times_after_reset() {
        // Probot's onRateLimit retries while retryCount <= 2, after x-ratelimit-reset plus one
        // second; measured in mergeable-js-sut:6f55264 with a reset 1 s ahead: 4 requests.
        let start = Instant::now();
        let (result, times) = attempts(ON, &Limits::new(), Method::GET, "/x", |_| {
            let now = NOW + i64::try_from(start.elapsed().as_secs()).unwrap();
            Err(rate_limited(now + 2))
        })
        .await;
        assert_eq!(result.unwrap_err().status(), Some(403));
        assert_eq!(times, secs(&[0, 3, 6, 9]));
    }

    #[tokio::test(start_paused = true)]
    async fn a_past_reset_retries_at_once() {
        // A RATE_LIMITED body without x-ratelimit-reset reads as reset 0.
        assert_eq!(
            failing(ON, || rate_limited(0)).await,
            (Some(403), secs(&[0, 0, 0, 0]))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn secondary_rate_limit_is_not_retried() {
        // Probot's onSecondaryRateLimit returns nothing, so no 403 naming a secondary rate limit
        // is retried, whatever its headers.
        assert_eq!(
            failing(ON, || Failure {
                rate_limit_reset: Some(0),
                ..http(
                    403,
                    "You have exceeded a Secondary Rate limit for this endpoint"
                )
            })
            .await,
            (Some(403), secs(&[0]))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn writes_are_spaced_like_plugin_throttling() {
        // Measured in mergeable-js-sut:6f55264: the writes 1 s apart, the read at once, and the
        // merge, a write that notifies, 3 s after the first notifying write it is the first of.
        let limits = Limits::new();
        let request = |method, path| attempts(ON, &limits, method, path, |_| Ok(()));
        let ((_, labels), (_, update), (_, read), (_, unlabel), (_, merge)) = tokio::join!(
            request(Method::POST, "/repos/o/r/issues/1/labels"),
            request(Method::PATCH, "/repos/o/r/pulls/1"),
            request(Method::GET, "/repos/o/r"),
            request(Method::DELETE, "/repos/o/r/issues/1/labels/a"),
            request(Method::PUT, "/repos/o/r/pulls/1/merge"),
        );
        assert_eq!(
            [labels, update, read, unlabel, merge].concat(),
            secs(&[0, 1, 0, 2, 3])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn comment_writes_are_spaced_like_plugin_throttling() {
        // Measured in mergeable-js-sut:6f55264: comments and new issues 3 s apart, after
        // their 1 s write spacing.
        let limits = Limits::new();
        let request = |path| attempts(ON, &limits, Method::POST, path, |_| Ok(()));
        let ((_, first), (_, second), (_, labels), (_, issue)) = tokio::join!(
            request("/repos/o/r/issues/1/comments"),
            request("/repos/o/r/issues/2/comments"),
            request("/repos/o/r/issues/1/labels"),
            request("/repos/o/r/issues"),
        );
        assert_eq!([first, second, labels, issue].concat(), secs(&[0, 3, 2, 6]));
    }

    #[tokio::test(start_paused = true)]
    async fn a_retried_comment_write_waits_for_its_spacing() {
        // Measured in mergeable-js-sut:6f55264: a comment answered 502 is sent at 0, 3, 7
        // and 16 s, its first retry held to 3 s after the first comment.
        let (_, times) = attempts(
            ON,
            &Limits::new(),
            Method::POST,
            "/repos/o/r/issues/1/comments",
            |_| Err(http(502, "")),
        )
        .await;
        assert_eq!(times, secs(&[0, 3, 7, 16]));
    }

    #[tokio::test(start_paused = true)]
    async fn searches_are_spaced_two_seconds_apart() {
        let limits = Limits::new();
        let request = |path| attempts(ON, &limits, Method::GET, path, |_| Ok(()));
        let ((_, first), (_, second)) =
            tokio::join!(request("/search/issues?q=a"), request("/search/issues?q=b"));
        assert_eq!([first, second].concat(), secs(&[0, 2]));
    }

    #[tokio::test(start_paused = true)]
    async fn each_installation_is_spaced_on_its_own() {
        let (one, two) = (Limits::new(), Limits::new());
        let request = |limits| {
            attempts(
                ON,
                limits,
                Method::POST,
                "/repos/o/r/issues/1/comments",
                |_| Ok(()),
            )
        };
        let ((_, first), (_, second)) = tokio::join!(request(&one), request(&two));
        assert_eq!([first, second].concat(), secs(&[0, 0]));
    }

    #[test]
    fn notifying_routes_match_like_plugin_throttling() {
        use super::Route;
        let route = |method, path| Route::of(&method, path);
        for path in [
            "/repos/o/r/issues",
            "/REPOS/o/r/Issues",
            "/repos/o/r/issues/1/comments",
            "/repos/o/r/issuesX",
            "/repos/o/r/s/issues/1/comments",
            "/repos/o/r/pulls/1/merge?x=1",
            "/repos/o/r/pulls/1/requested_reviewers",
            "/orgs/o/invitations/5",
        ] {
            assert!(route(Method::POST, path).notifies, "{path}");
        }
        for path in [
            "/repos/o/r/issues/1/labels",
            "/repos/o/r/issues/",
            "/repos/o/r/pulls/1",
            "/repos/o/r/check-runs",
            "/api/v3/repos/o/r/issues",
        ] {
            assert!(!route(Method::POST, path).notifies, "{path}");
        }
        assert!(!route(Method::GET, "/repos/o/r/issues").notifies);
        assert!(!route(Method::HEAD, "/repos/o/r").write);
        assert!(route(Method::GET, "/search/issues").search);
        assert!(!route(Method::POST, "/search/issues").search);
    }

    #[tokio::test(start_paused = true)]
    async fn at_most_ten_requests_of_an_installation_run_at_once() {
        let limits = Arc::new(Limits::new());
        let clock = clock();
        let start = Instant::now();
        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..11 {
            let (limits, clock) = (Arc::clone(&limits), Arc::clone(&clock));
            tasks.spawn(async move {
                let mut started = None;
                run(ON, &limits, clock.as_ref(), &Method::GET, "/x", || {
                    started = Some(start.elapsed());
                    async {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        Ok::<(), Failure>(())
                    }
                })
                .await
                .unwrap();
                started.unwrap()
            });
        }
        let mut times = tasks.join_all().await;
        times.sort();
        assert_eq!(times, secs(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]));
    }

    #[tokio::test(start_paused = true)]
    async fn rate_limit_retries_do_not_wait_for_the_concurrency_limit() {
        // A rate-limit retry is a Bottleneck job of weight 0 (plugin-throttling
        // dist-node/index.js:53).
        let limits = Arc::new(Limits::new());
        let clock = clock();
        let start = Instant::now();
        let limited = {
            let (limits, clock) = (Arc::clone(&limits), Arc::clone(&clock));
            tokio::spawn(async move {
                let mut times = Vec::new();
                let _ = run(ON, &limits, clock.as_ref(), &Method::GET, "/x", || {
                    times.push(start.elapsed());
                    let answer = if times.len() == 1 {
                        Err(rate_limited(NOW + 2))
                    } else {
                        Ok(())
                    };
                    async move { answer }
                })
                .await;
                times
            })
        };
        tokio::task::yield_now().await;
        for _ in 0..10 {
            let (limits, clock) = (Arc::clone(&limits), Arc::clone(&clock));
            tokio::spawn(async move {
                run(ON, &limits, clock.as_ref(), &Method::GET, "/y", || async {
                    tokio::time::sleep(Duration::from_secs(100)).await;
                    Ok::<(), Failure>(())
                })
                .await
            });
        }
        assert_eq!(limited.await.unwrap(), secs(&[0, 3]));
    }

    #[tokio::test(start_paused = true)]
    async fn switch_off_means_one_attempt_and_no_spacing() {
        assert_eq!(
            failing(OFF, || http(502, "")).await,
            (Some(502), secs(&[0]))
        );
        assert_eq!(
            failing(OFF, || rate_limited(NOW + 2)).await,
            (Some(403), secs(&[0]))
        );
        let limits = Limits::new();
        let request = |path| attempts(OFF, &limits, Method::POST, path, |_| Ok(()));
        let ((_, first), (_, second), (_, search)) = tokio::join!(
            request("/repos/o/r/issues/1/comments"),
            request("/repos/o/r/issues/1/comments"),
            attempts(OFF, &limits, Method::GET, "/search/issues", |_| Ok(())),
        );
        assert_eq!([first, second, search].concat(), secs(&[0, 0, 0]));
    }
}
