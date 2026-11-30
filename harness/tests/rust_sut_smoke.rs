//! Smoke tests of the Rust SUT image and its isolation (phase-2a plan Task 5).
//! They need Docker and the image from `cargo xtask rust-image`.

use std::process::Output;

use harness::docker::{self, LABEL, RELAY_IMAGE};
use harness::observe::Fakes;
use harness::scenario::Scenario;
use harness::sut::{RunningSut, RustSut, Sut as _, SutEnv};

const TEST_NOW: &str = "2024-01-01T00:00:00Z";

/// Starts the Rust SUT with the harness environment plus `vars`. The fakes
/// must outlive the SUT: the relay forwards to them.
async fn start_rust_sut(vars: &[(&str, &str)]) -> (Fakes, RunningSut) {
    start_rust_sut_with(serde_json::json!({}), vars).await
}

/// [`start_rust_sut`] with the fakes serving `scenario`'s stubs.
async fn start_rust_sut_with(
    scenario: serde_json::Value,
    vars: &[(&str, &str)],
) -> (Fakes, RunningSut) {
    let scenario: Scenario = serde_json::from_value(scenario).unwrap();
    let fakes = Fakes::start(&scenario).await;
    let mut env = SutEnv::for_container(&fakes, TEST_NOW).unwrap();
    env.vars.extend(
        vars.iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    );
    let sut = RustSut.start(env).await.unwrap();
    (fakes, sut)
}

/// Runs `script` in a relay-image container that shares the SUT's network
/// namespace: the runtime image runs only the binary.
async fn run_in_sut_namespace(sut: &RunningSut, script: &str) -> Output {
    let name = format!("mh-probe-{}", docker::run_id());
    let network = format!("container:{}", sut.sut_container().unwrap().name());
    docker::docker_output(&[
        "run",
        "--rm",
        "--name",
        &name,
        "--label",
        LABEL,
        "--network",
        &network,
        "--entrypoint",
        "sh",
        RELAY_IMAGE,
        "-c",
        script,
    ])
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "needs docker"]
async fn rust_sut_answers_ping_through_the_relay() {
    let (_fakes, sut) = start_rust_sut(&[]).await;
    let response = sut.request("GET", "/ping", &[], b"").await.unwrap();
    assert_eq!((response.status, response.body.as_str()), (200, "PONG"));

    // Like the JS SUT, it publishes nothing and is attached to the run's
    // internal network alone.
    let container = sut.sut_container().unwrap().name();
    let ports = docker::docker(&["port", container]).await.unwrap();
    assert_eq!(ports.trim(), "");
    let networks = docker::docker(&[
        "inspect",
        "--format",
        "{{range $name, $_ := .NetworkSettings.Networks}}{{$name}} {{end}}",
        container,
    ])
    .await
    .unwrap();
    let networks: Vec<&str> = networks.split_whitespace().collect();
    assert_eq!(networks.len(), 1, "{networks:?}");
    assert!(networks[0].starts_with("mh-net-"), "{networks:?}");
}

#[tokio::test]
#[ignore = "needs docker"]
async fn rust_sut_cannot_reach_internet() {
    let (_fakes, sut) = start_rust_sut(&[]).await;
    // The ping shows that the sidecar sits in the SUT's namespace, and the
    // connect to the SUT's port that the probe can succeed; then come the JS
    // SUT's probes: api.github.com, and an IP literal that needs no DNS.
    let output = run_in_sut_namespace(
        &sut,
        "wget -q -T 3 -O - http://127.0.0.1:3000/ping; echo; \
         for target in 127.0.0.1:3000 api.github.com:443 1.1.1.1:443; do \
         if socat -T 3 /dev/null TCP:$target,connect-timeout=3 2>/dev/null; \
         then echo reached; else echo failed; fi; done",
    )
    .await;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        ["PONG", "reached", "failed", "failed"],
        "{stdout} {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
#[ignore = "needs docker"]
async fn rust_sut_retry_and_throttling_are_disabled() {
    // The counterpart of js_sut_octokit_throttling_and_retry_are_disabled: RustSut::start sets
    // MERGEABLE_TEST_DISABLE_RETRY=true, and the test-hooks image reads it.
    let (_fakes, sut) = start_rust_sut(&[("LOG_LEVEL", "info")]).await;
    let logs = sut.logs().await.unwrap();
    assert!(
        logs.contains("github: retries and throttling disabled"),
        "{logs}"
    );
}

#[tokio::test]
#[ignore = "needs docker"]
async fn rust_sut_requests_a_stubbed_502_once() {
    // The requests behind rust_sut_retry_and_throttling_are_disabled: production retries a 502
    // three times (plugin-retry), so the endpoint would answer after four requests.
    let stubs = serde_json::json!({"stubs": [{
        "request": {"method": "GET", "path": "/rate_limit"},
        "responses": [{"status": 502, "body": {"message": "Bad Gateway"}}],
    }]});
    let (fakes, sut) =
        start_rust_sut_with(stubs, &[("ENABLE_GITHUB_RATELIMIT_ENDPOINT", "true")]).await;

    let response = sut
        .request("GET", "/github-ratelimit/1", &[], b"")
        .await
        .unwrap();

    assert_eq!(
        (response.status, response.body.as_str()),
        (200, "\"installation error: Bad Gateway\"")
    );
    let paths: Vec<String> = fakes
        .github
        .recorded()
        .await
        .into_iter()
        .map(|request| format!("{} {}", request.method, request.path))
        .collect();
    assert_eq!(
        paths,
        ["POST /app/installations/1/access_tokens", "GET /rate_limit"]
    );
}

#[tokio::test]
#[ignore = "needs docker"]
async fn rust_sut_trusts_the_os_ca_store() {
    // The image installs ca-certificates; with an empty store the SUT logs an error at startup.
    let (_fakes, sut) = start_rust_sut(&[]).await;
    let logs = sut.logs().await.unwrap();
    assert!(!logs.contains("OS CA store holds no certificate"), "{logs}");
}

#[tokio::test]
#[ignore = "needs docker"]
async fn rust_sut_uses_the_frozen_clock() {
    let (_fakes, sut) = start_rust_sut(&[("LOG_LEVEL", "info")]).await;
    let logs = sut.logs().await.unwrap();
    assert!(
        logs.contains(&format!("clock: fixed at {TEST_NOW}")),
        "{logs}"
    );
}
