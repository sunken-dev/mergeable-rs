//! Retries and throttling of installation requests against a wiremock GitHub, in paused time.

mod support;

use std::time::Duration;

use mergeable_github::{Error, GitHub, Installation, RetryPolicy};
use serde::Deserialize;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use support::{VirtualClock, drive};

const TOKEN_PATH: &str = "/app/installations/9/access_tokens";
const NOW: i64 = 1_700_000_000;
const ON: RetryPolicy = RetryPolicy { enabled: true };

#[derive(Debug, Deserialize)]
struct Thing {}

fn installation(server: &MockServer, policy: RetryPolicy) -> Installation {
    let key = harness::keys::test_private_key_pem().unwrap().to_owned();
    GitHub::new(
        server.uri(),
        42.0,
        key,
        VirtualClock::at_second(NOW),
        policy,
    )
    .unwrap()
    .installation(9.0)
}

async fn mount_token(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .respond_with(ResponseTemplate::new(201).set_body_raw(
            r#"{"token":"t-9","expires_at":"2099-01-01T00:00:00Z"}"#,
            "application/json; charset=utf-8",
        ))
        .mount(server)
        .await;
}

async fn mount_get(server: &MockServer, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path("/x"))
        .respond_with(response)
        .mount(server)
        .await;
}

fn json(status: u16, body: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_raw(body.to_owned(), "application/json; charset=utf-8")
}

fn secs(seconds: &[u64]) -> Vec<Duration> {
    seconds.iter().copied().map(Duration::from_secs).collect()
}

/// `GET /x` with `policy`; returns its error and the arrival times of every request, the
/// token request first.
async fn get_x(server: &MockServer, policy: RetryPolicy) -> (Error, Vec<Duration>) {
    let installation = installation(server, policy);
    let (result, arrivals) =
        drive(server, async move { installation.get::<Thing>("/x").await }).await;
    (result.unwrap_err(), arrivals)
}

#[tokio::test(start_paused = true)]
async fn retries_502_three_times_with_plugin_retry_delays() {
    // @octokit/plugin-retry 6.0.1 (dist-node/index.js:44-47, 57-63, 87-93): up to 3 retries,
    // (retryCount + 1)^2 s apart. Measured in mergeable-js-sut:6f55264: 0, 1, 5 and 14 s.
    let server = MockServer::start().await;
    mount_token(&server).await;
    mount_get(&server, json(502, r#"{"message":"Bad Gateway"}"#)).await;

    let (error, arrivals) = get_x(&server, ON).await;

    assert_eq!(
        (error.status(), error.to_string()),
        (Some(502), "Bad Gateway".to_owned())
    );
    assert_eq!(arrivals, secs(&[0, 0, 1, 5, 14]));
}

#[tokio::test(start_paused = true)]
async fn does_not_retry_listed_statuses() {
    // 401 is left out: auth-app retries it while the token is new (tests/client.rs).
    for status in [400, 403, 404, 422, 451] {
        let server = MockServer::start().await;
        mount_token(&server).await;
        mount_get(&server, json(status, r#"{"message":"no"}"#)).await;

        let (error, arrivals) = get_x(&server, ON).await;

        assert_eq!(
            (error.status(), arrivals.len()),
            (Some(status), 2),
            "{status}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn primary_rate_limit_is_retried_three_times_after_reset() {
    // plugin-throttling 8.2.0 (dist-node/index.js:210-235) waits until one second after
    // x-ratelimit-reset; Probot 13.0.2's onRateLimit retries while retryCount <= 2
    // (lib/octokit/get-octokit-throttle-options.js:12-20). The reset here is 2 s ahead, so the
    // first retry waits 3 s and the later ones, past the reset, none.
    let server = MockServer::start().await;
    mount_token(&server).await;
    mount_get(
        &server,
        json(403, r#"{"message":"API rate limit exceeded"}"#)
            .insert_header("x-ratelimit-remaining", "0")
            .insert_header("x-ratelimit-reset", (NOW + 2).to_string()),
    )
    .await;

    let (error, arrivals) = get_x(&server, ON).await;

    assert_eq!(error.status(), Some(403));
    assert_eq!(arrivals, secs(&[0, 0, 3, 3, 3]));
}

#[tokio::test(start_paused = true)]
async fn rate_limited_error_in_the_body_is_a_primary_rate_limit() {
    let server = MockServer::start().await;
    mount_token(&server).await;
    mount_get(
        &server,
        json(403, r#"{"message":"x","errors":[{"type":"RATE_LIMITED"}]}"#),
    )
    .await;

    let (_, arrivals) = get_x(&server, ON).await;

    assert_eq!(arrivals, secs(&[0, 0, 0, 0, 0]));
}

#[tokio::test(start_paused = true)]
async fn too_many_requests_is_retried_like_a_server_error() {
    // plugin-throttling only handles 403s; a 429 falls to plugin-retry, retry-after unread.
    // Measured in mergeable-js-sut:6f55264.
    let server = MockServer::start().await;
    mount_token(&server).await;
    mount_get(
        &server,
        json(429, r#"{"message":"too many"}"#).insert_header("retry-after", "2"),
    )
    .await;

    let (error, arrivals) = get_x(&server, ON).await;

    assert_eq!(error.status(), Some(429));
    assert_eq!(arrivals, secs(&[0, 0, 1, 5, 14]));
}

#[tokio::test(start_paused = true)]
async fn secondary_rate_limit_is_not_retried() {
    // Probot 13.0.2's onSecondaryRateLimit (lib/octokit/get-octokit-throttle-options.js:21-24)
    // returns nothing.
    let server = MockServer::start().await;
    mount_token(&server).await;
    mount_get(
        &server,
        json(
            403,
            r#"{"message":"You have exceeded a secondary rate limit"}"#,
        )
        .insert_header("retry-after", "1")
        .insert_header("x-ratelimit-remaining", "0"),
    )
    .await;

    let (error, arrivals) = get_x(&server, ON).await;

    assert_eq!(error.status(), Some(403));
    assert_eq!(arrivals, secs(&[0, 0]));
}

#[tokio::test(start_paused = true)]
async fn failed_token_request_is_retried_with_the_request() {
    // auth-app mints the token inside the retry hook. Measured in mergeable-js-sut:6f55264:
    // four token requests at 0, 1, 5 and 14 s.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .respond_with(json(502, r#"{"message":"bad"}"#))
        .mount(&server)
        .await;

    let (error, arrivals) = get_x(&server, ON).await;

    assert_eq!(error.status(), Some(502));
    assert_eq!(arrivals, secs(&[0, 1, 5, 14]));
}

#[tokio::test(start_paused = true)]
async fn switch_off_means_one_attempt_and_no_spacing() {
    let server = MockServer::start().await;
    mount_token(&server).await;
    mount_get(&server, json(502, r#"{"message":"Bad Gateway"}"#)).await;

    let (error, arrivals) = get_x(&server, RetryPolicy { enabled: false }).await;

    assert_eq!(error.status(), Some(502));
    assert_eq!(arrivals, secs(&[0, 0]));
}
