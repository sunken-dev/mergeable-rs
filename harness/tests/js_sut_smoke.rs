//! Smoke tests of the JS SUT image and its isolation (plan Task 2).
//! They need Docker and the image from `cargo xtask js-image`.

use std::collections::BTreeMap;
use std::process::Output;
use std::time::{Duration, Instant};

use harness::docker::{
    self, Container, CoverageVolume, Forward, JS_SUT_IMAGE, Network, RELAY_GITHUB_PORT, Relay,
    SUT_PORT,
};
use harness::keys::test_private_key_pem;
use harness::observe::Fakes;
use harness::observe::HostView;
use harness::run::run_scenario;
use harness::scenario::{Redis, Scenario};
use harness::sut::{DEFAULT_MAX_WAIT, DEFAULT_SETTLE, JsSut, Sut as _, SutEnv, wait_quiescent};
use harness::webhook::{self, deliver, deliver_raw};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TEST_NOW: &str = "2024-01-02T03:04:05Z";
const BOOT_TIMEOUT: Duration = Duration::from_secs(60);

/// SUT plus relay (and optionally a coverage volume) on a fresh internal
/// network; fields drop in declaration order, so both containers are gone
/// before the volume and the network are removed.
struct Topology {
    sut: Container,
    relay: Relay,
    coverage: Option<CoverageVolume>,
    network: Network,
}

impl Topology {
    async fn start(outbound: &[Forward]) -> Self {
        Self::start_with(outbound, false).await
    }

    async fn start_with(outbound: &[Forward], with_coverage: bool) -> Self {
        let run_id = docker::run_id();
        let network = Network::create(&run_id).await.unwrap();
        let coverage = if with_coverage {
            Some(CoverageVolume::create(&run_id).await.unwrap())
        } else {
            None
        };
        let relay = Relay::start(&network, &run_id, outbound, &[SUT_PORT])
            .await
            .unwrap();
        let env = BTreeMap::from([
            ("APP_ID".to_owned(), "1".to_owned()),
            (
                "PRIVATE_KEY".to_owned(),
                test_private_key_pem().unwrap().to_owned(),
            ),
            ("WEBHOOK_SECRET".to_owned(), "harness-secret".to_owned()),
            ("MERGEABLE_TEST_NOW".to_owned(), TEST_NOW.to_owned()),
        ]);
        let sut = docker::start_sut(&network, &run_id, JS_SUT_IMAGE, &env, coverage.as_ref())
            .await
            .unwrap();
        Self {
            sut,
            relay,
            coverage,
            network,
        }
    }

    fn base_url(&self) -> String {
        format!(
            "http://127.0.0.1:{}",
            self.relay.host_port(SUT_PORT).unwrap()
        )
    }

    /// Polls `GET /ping` through the relay until the SUT answers.
    async fn wait_for_ping(&self) -> reqwest::Response {
        let client = reqwest::Client::new();
        let url = format!("{}/ping", self.base_url());
        let deadline = Instant::now() + BOOT_TIMEOUT;
        loop {
            match client
                .get(&url)
                .timeout(Duration::from_secs(2))
                .send()
                .await
            {
                Ok(response) => return response,
                Err(_) if Instant::now() < deadline => {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                Err(error) => panic!(
                    "SUT did not answer {url} within {BOOT_TIMEOUT:?}: {error}\n{}",
                    self.sut.logs().await.unwrap_or_default()
                ),
            }
        }
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}

async fn run_in_image(env: &[(&str, &str)], cmd: &[&str]) -> Output {
    let env_args: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let mut args = vec![
        "run",
        "--rm",
        "--pull",
        "never",
        "--network",
        "none",
        "--label",
        docker::LABEL,
    ];
    for e in &env_args {
        args.extend(["--env", e.as_str()]);
    }
    args.push(JS_SUT_IMAGE);
    args.extend_from_slice(cmd);
    docker::docker_output(&args).await.unwrap()
}

#[tokio::test]
#[ignore = "needs docker"]
async fn js_sut_boots_and_answers_ping() {
    let topology = Topology::start(&[]).await;
    let response = topology.wait_for_ping().await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.text().await.unwrap(), "PONG");
}

#[tokio::test]
#[ignore = "needs docker"]
async fn js_sut_loads_probot_default_app_from_app_dir() {
    let topology = Topology::start(&[]).await;
    topology.wait_for_ping().await;
    let page = reqwest::get(format!("{}/probot", topology.base_url()))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("@mergeability/mergeable"), "{page}");
}

/// Opens `COUNT` connections to `relay:PORT` at once and keeps them open
/// briefly; a connection the listener's accept queue cannot hold stays pending.
const CONNECTION_BURST_SCRIPT: &str = r"
const net = require('node:net')
const count = Number(process.env.COUNT)
for (let i = 0; i < count; i++) {
  const socket = net.connect(Number(process.env.PORT), 'relay')
  socket.on('error', () => {})
  setTimeout(() => socket.destroy(), 500)
}
";

async fn connection_burst(topology: &Topology, port: u16, count: usize) {
    let output = topology
        .sut
        .exec(&[
            "env",
            &format!("PORT={port}"),
            &format!("COUNT={count}"),
            "node",
            "-e",
            CONNECTION_BURST_SCRIPT,
        ])
        .await
        .unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
}

#[tokio::test]
#[ignore = "needs docker"]
async fn relay_counts_the_connections_its_listeners_dropped() {
    let topology = Topology::start(&[]).await;
    assert_eq!(topology.relay.listen_drops().await.unwrap(), 0);

    // A listener that accepts one connection and then none while that one
    // lasts: its accept queue (backlog 1) fills up and later connection
    // attempts are dropped.
    let output = topology
        .relay
        .container()
        .exec(&[
            "sh",
            "-c",
            "socat TCP-LISTEN:9999,fork,backlog=1,max-children=1 EXEC:'sleep 30' >/dev/null 2>&1 &",
        ])
        .await
        .unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    tokio::time::sleep(Duration::from_millis(500)).await;
    connection_burst(&topology, 9999, 8).await;

    assert!(topology.relay.listen_drops().await.unwrap() > 0);
}

#[tokio::test]
#[ignore = "needs docker"]
async fn relay_accepts_a_burst_of_connections_without_drops() {
    let listener = harness::observe::bind_fake_listener();
    let host_port = listener.local_addr().unwrap().port();
    let _fake = MockServer::builder().listener(listener).start().await;
    let topology = Topology::start(&[Forward {
        relay_port: RELAY_GITHUB_PORT,
        host_port,
    }])
    .await;

    connection_burst(&topology, RELAY_GITHUB_PORT, 64).await;

    assert_eq!(topology.relay.listen_drops().await.unwrap(), 0);
}

#[tokio::test]
#[ignore = "needs docker"]
async fn js_sut_ping_through_relay() {
    let topology = Topology::start(&[]).await;
    let response = topology.wait_for_ping().await;
    assert_eq!(response.text().await.unwrap(), "PONG");

    // The relay's published port is the only way in: the SUT publishes nothing
    // and is attached to the internal network alone.
    let ports = docker::docker(&["port", topology.sut.name()])
        .await
        .unwrap();
    assert_eq!(ports.trim(), "");
    let networks = docker::docker(&[
        "inspect",
        "--format",
        "{{range $name, $_ := .NetworkSettings.Networks}}{{$name}} {{end}}",
        topology.sut.name(),
    ])
    .await
    .unwrap();
    assert_eq!(networks.trim(), topology.network.name());
}

#[tokio::test]
#[ignore = "needs docker"]
async fn js_sut_cannot_reach_internet() {
    let topology = Topology::start(&[]).await;
    let output = topology
        .sut
        .exec(&[
            "node",
            "-e",
            "fetch('https://api.github.com', { signal: AbortSignal.timeout(3000) })\
             .then((r) => { console.log('reached', r.status) }, (e) => { console.log('failed', String(e.cause ?? e)); process.exit(1) })",
        ])
        .await
        .unwrap();
    let stdout = text(&output.stdout);
    assert!(
        !output.status.success(),
        "SUT reached the internet: {stdout}"
    );
    assert!(
        stdout.starts_with("failed"),
        "{stdout} {}",
        text(&output.stderr)
    );

    // The same connect attempt to an IP literal, so no DNS lookup is involved.
    let output = topology
        .sut
        .exec(&[
            "node",
            "-e",
            "const socket = require('node:net').connect(443, '1.1.1.1');\
             socket.setTimeout(3000, () => { console.log('failed timeout'); process.exit(1) });\
             socket.on('connect', () => { console.log('reached'); process.exit(0) });\
             socket.on('error', (e) => { console.log('failed', e.code); process.exit(1) })",
        ])
        .await
        .unwrap();
    let stdout = text(&output.stdout);
    assert!(
        !output.status.success(),
        "SUT reached the internet: {stdout}"
    );
    assert!(
        stdout.starts_with("failed"),
        "{stdout} {}",
        text(&output.stderr)
    );
}

#[tokio::test]
#[ignore = "needs docker"]
async fn js_sut_reaches_fake_through_relay() {
    let listener = harness::observe::bind_fake_listener();
    let host_port = listener.local_addr().unwrap().port();
    let fake = MockServer::builder().listener(listener).start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/zen"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Design for failure."))
        .expect(1)
        .mount(&fake)
        .await;

    let topology = Topology::start(&[Forward {
        relay_port: RELAY_GITHUB_PORT,
        host_port,
    }])
    .await;
    let output = topology
        .sut
        .exec(&[
            "node",
            "-e",
            "fetch('http://relay:8080/api/v3/zen').then((r) => r.text()).then(console.log)",
        ])
        .await
        .unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "Design for failure.");
    fake.verify().await;
}

/// Three label writes through an installation Octokit built the way Probot
/// builds it in `run.cjs` (`Probot.defaults({ Octokit })`, `auth(1)`), against a local
/// server; prints the elapsed milliseconds. `OCTOKIT=reference` uses the
/// object-form defaults of the reference's own tests instead of `HarnessOctokit`.
const OCTOKIT_TIMING_SCRIPT: &str = r#"
const { createRequire } = require('node:module')
const http = require('node:http')
const appRequire = createRequire('/app/package.json')
const { Probot, ProbotOctokit } = appRequire('probot')
const { HarnessOctokit } = require('/harness/run.cjs')
const server = http.createServer((req, res) => {
  req.resume()
  const body = req.url.endsWith('/access_tokens')
    ? '{"token":"t","expires_at":"2099-01-01T00:00:00Z"}'
    : '{}'
  req.on('end', () => { res.writeHead(201, { 'content-type': 'application/json' }); res.end(body) })
})
server.listen(0, '127.0.0.1', async () => {
  const P = Probot.defaults({
    appId: 1,
    privateKey: process.env.PRIVATE_KEY,
    baseUrl: 'http://127.0.0.1:' + server.address().port,
    logLevel: 'fatal',
    Octokit: process.env.OCTOKIT === 'reference'
      ? ProbotOctokit.defaults({ retry: { enabled: false }, throttle: { enabled: false } })
      : HarnessOctokit
  })
  const octokit = await new P().auth(1)
  await octokit.request('GET /repos/o/r')
  const start = performance.now()
  for (let i = 0; i < 3; i++) {
    await octokit.request('POST /repos/o/r/issues/1/labels', { labels: ['x'] })
  }
  console.log(Math.round(performance.now() - start))
  server.close()
})
"#;

async fn three_writes_ms(octokit: &str) -> u64 {
    let output = run_in_image(
        &[
            ("MERGEABLE_TEST_NOW", TEST_NOW),
            ("PRIVATE_KEY", test_private_key_pem().unwrap()),
            ("OCTOKIT", octokit),
        ],
        &[
            "node",
            "--require",
            "/harness/preload.cjs",
            "-e",
            OCTOKIT_TIMING_SCRIPT,
        ],
    )
    .await;
    assert!(output.status.success(), "{}", text(&output.stderr));
    text(&output.stdout).parse().unwrap()
}

#[tokio::test]
#[ignore = "needs docker"]
async fn js_sut_octokit_throttling_and_retry_are_disabled() {
    // Control: the object-form defaults the reference's tests use are overridden
    // by Probot's throttle options, so writes get spaced by Bottleneck (>= 1 s).
    let reference_ms = three_writes_ms("reference").await;
    eprintln!("three writes, reference object-form defaults: {reference_ms} ms");
    assert!(
        reference_ms >= 1500,
        "control did not throttle: {reference_ms} ms"
    );
    let harness_ms = three_writes_ms("harness").await;
    eprintln!("three writes, HarnessOctokit: {harness_ms} ms");
    assert!(
        harness_ms < 500,
        "HarnessOctokit still throttles: {harness_ms} ms"
    );
}

#[tokio::test]
#[ignore = "needs docker"]
async fn preload_freezes_clock() {
    let output = run_in_image(
        &[("MERGEABLE_TEST_NOW", TEST_NOW)],
        &[
            "node",
            "--require",
            "/harness/preload.cjs",
            "-e",
            "console.log(new Date().toISOString())",
        ],
    )
    .await;
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "2024-01-02T03:04:05.000Z");
}

#[tokio::test]
#[ignore = "needs docker"]
async fn preload_clock_does_not_advance_on_its_own() {
    let output = run_in_image(
        &[("MERGEABLE_TEST_NOW", TEST_NOW)],
        &[
            "node",
            "--require",
            "/harness/preload.cjs",
            "-e",
            "const start = Date.now(); setTimeout(() => console.log(Date.now() - start), 200)",
        ],
    )
    .await;
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "0");
}

#[tokio::test]
#[ignore = "needs docker"]
async fn preload_requires_test_now() {
    let output = run_in_image(
        &[],
        &["node", "--require", "/harness/preload.cjs", "-e", ""],
    )
    .await;
    assert!(!output.status.success());
    assert!(
        text(&output.stderr).contains("MERGEABLE_TEST_NOW must be set"),
        "{}",
        text(&output.stderr)
    );
}

#[tokio::test]
#[ignore = "needs docker"]
async fn preload_scheduler_tick_advances_clock_and_intervals() {
    let script = "let fired = 0; setInterval(() => { fired += 1 }, 60000);\
        fetch('http://127.0.0.1:9100/__harness/tick?ms=60000', { method: 'POST' })\
        .then((r) => r.text())\
        .then((body) => { console.log(body, new Date().toISOString(), fired); process.exit(0) })";
    let output = run_in_image(
        &[
            ("MERGEABLE_TEST_NOW", TEST_NOW),
            ("MERGEABLE_TEST_FAKE_TIMERS", "scheduler"),
            ("HARNESS_CONTROL_PORT", "9100"),
        ],
        &["node", "--require", "/harness/preload.cjs", "-e", script],
    )
    .await;
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "2024-01-02T03:05:05.000Z 2024-01-02T03:05:05.000Z 1"
    );
}

#[tokio::test]
#[ignore = "needs docker"]
async fn preload_writes_coverage_on_sigterm() {
    let topology = Topology::start_with(&[], true).await;
    topology.wait_for_ping().await;
    topology.sut.stop().await.unwrap();

    let dest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/harness/coverage-test")
        .join(docker::run_id());
    topology
        .coverage
        .as_ref()
        .unwrap()
        .copy_to(&dest)
        .await
        .unwrap();
    let files: Vec<_> = std::fs::read_dir(&dest)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            name.starts_with("coverage-") && name.ends_with(".json")
        })
        .collect();
    let covers_app = files.iter().any(|f| {
        std::fs::read_to_string(f)
            .unwrap()
            .contains("\"file:///app/index.js\"")
    });
    std::fs::remove_dir_all(&dest).unwrap();
    assert!(covers_app, "no coverage of /app/index.js in {files:?}");
}

fn scenario(value: serde_json::Value) -> Scenario {
    serde_json::from_value(value).unwrap()
}

async fn start_js_sut(fakes: &Fakes) -> harness::sut::RunningSut {
    let sut = JsSut
        .start(SutEnv::for_container(fakes, TEST_NOW).unwrap())
        .await
        .unwrap();
    wait_quiescent(fakes, DEFAULT_SETTLE, DEFAULT_MAX_WAIT)
        .await
        .unwrap();
    sut
}

#[tokio::test]
#[ignore = "needs docker"]
async fn js_sut_accepts_signed_delivery() {
    let fakes = Fakes::start(&scenario(serde_json::json!({}))).await;
    let sut = start_js_sut(&fakes).await;
    let result = deliver(
        &sut,
        "d-1",
        "ping",
        &serde_json::json!({"zen": "Keep it logically awesome."}),
    )
    .await
    .unwrap();
    assert_eq!(result.status, 200, "{result:?}");
}

#[tokio::test]
#[ignore = "needs docker"]
async fn js_sut_rejects_bad_signature() {
    let fakes = Fakes::start(&scenario(serde_json::json!({}))).await;
    let sut = start_js_sut(&fakes).await;
    let body = br#"{"zen":"Keep it logically awesome."}"#;
    let wrong = webhook::sign(body, "not-the-secret");
    let result = deliver_raw(&sut, "d-2", "ping", body, &wrong)
        .await
        .unwrap();
    assert_eq!(result.status, 400);
    assert_eq!(
        result.body,
        r#"{"error":"Error: [@octokit/webhooks] signature does not match event payload and secret"}"#
    );
    assert!(
        fakes.github.recorded().await.is_empty(),
        "rejected delivery caused GitHub traffic"
    );
}

const PR_FIXTURE: &str = "../reference/mergeable/__fixtures__/e2e/pr.payload.json";

fn json_stub(method: &str, path: &str, status: u16, body: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "request": {"method": method, "path": path},
        "responses": [{"status": status, "body": body}],
    })
}

/// A scenario where one `pull_request.edited` delivery makes a check-run
/// create and update, a comment and a label write; the comment POST answers
/// `comment_status` and the labels PUT answers `labels_status`.
fn writes_scenario(comment_status: u16, labels_status: u16) -> Scenario {
    let repo = "/repos/shine2lay/MergeableTest";
    let config = "version: 2\nmergeable:\n  - when: pull_request.edited\n    validate:\n      - do: title\n        must_include:\n          regex: 'never-in-title'\n    fail:\n      - do: checks\n        status: 'failure'\n      - do: comment\n        payload:\n          body: 'Title is wrong'\n      - do: labels\n        add: ['needs-title']\n";
    scenario(serde_json::json!({
        "files": [
            {"repo": "shine2lay/MergeableTest", "path": ".github/mergeable.yml", "content": config},
            {"repo": "shine2lay/.github", "path": ".github/mergeable.settings.yml", "content": "version: 1\nmergeable:\n  use_config_from_pull_request: true\n  use_config_cache: false\n  use_org_as_default_config: false\n"},
        ],
        "stubs": [
            json_stub("POST", &format!("{repo}/check-runs"), 201, &serde_json::json!({"id": 4})),
            json_stub("PATCH", &format!("{repo}/check-runs/4"), 200, &serde_json::json!({"id": 4})),
            json_stub("GET", &format!("{repo}/pulls/49/files"), 200, &serde_json::json!([])),
            json_stub("GET", &format!("{repo}/issues/49/comments"), 200, &serde_json::json!([])),
            json_stub("POST", &format!("{repo}/issues/49/comments"), comment_status, &serde_json::json!({"id": 9})),
            json_stub("GET", &format!("{repo}/issues/49/labels"), 200, &serde_json::json!([])),
            json_stub("PUT", &format!("{repo}/issues/49/labels"), labels_status, &serde_json::json!([])),
        ],
    }))
}

fn pr_payload() -> serde_json::Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(PR_FIXTURE);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[tokio::test]
#[ignore = "needs docker"]
async fn records_series_of_writes_and_comment() {
    let fakes = Fakes::start(&writes_scenario(201, 201)).await;
    let sut = start_js_sut(&fakes).await;
    let started = Instant::now();
    let result = deliver(&sut, "d-3", "pull_request", &pr_payload())
        .await
        .unwrap();
    wait_quiescent(&fakes, DEFAULT_SETTLE, DEFAULT_MAX_WAIT)
        .await
        .unwrap();
    let elapsed = started.elapsed();

    assert_eq!(result.status, 200, "{result:?}");
    // The four writes run concurrently, so only their set is stable.
    let mut writes = write_calls(&fakes).await;
    writes.sort();
    assert_eq!(
        writes,
        [
            "PATCH /repos/shine2lay/MergeableTest/check-runs/4",
            "POST /repos/shine2lay/MergeableTest/check-runs",
            "POST /repos/shine2lay/MergeableTest/issues/49/comments",
            "PUT /repos/shine2lay/MergeableTest/issues/49/labels",
        ]
    );
    let recorded = fakes.github.recorded().await;
    let comment = recorded
        .iter()
        .find(|r| r.method == "POST" && r.path.ends_with("/issues/49/comments"))
        .unwrap();
    let body = comment.body.as_ref().unwrap()["body"].as_str().unwrap();
    assert!(body.contains("Title is wrong"), "{body}");
    assert!(
        fakes.github.unmatched().await.is_empty(),
        "{:?}",
        fakes.github.unmatched().await
    );
    assert_eq!(
        sut.exited().await.unwrap(),
        None,
        "SUT died: {}",
        sut.logs().await.unwrap()
    );
    // Throttled, Octokit spaces writes by 1 s and the comment by 3 s, so these
    // four writes would take well over 5 s; unthrottled they take ~0.4 s.
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
}

#[tokio::test]
#[ignore = "needs docker"]
async fn js_sut_does_not_retry_failed_writes() {
    let fakes = Fakes::start(&writes_scenario(201, 500)).await;
    let sut = start_js_sut(&fakes).await;
    let started = Instant::now();
    deliver(&sut, "d-4", "pull_request", &pr_payload())
        .await
        .unwrap();
    wait_quiescent(&fakes, DEFAULT_SETTLE, DEFAULT_MAX_WAIT)
        .await
        .unwrap();

    let label_writes = write_calls(&fakes)
        .await
        .iter()
        .filter(|call| call.starts_with("PUT ") && call.ends_with("/issues/49/labels"))
        .count();
    assert_eq!(
        label_writes, 1,
        "a 500 answer must be hit exactly once (retry off)"
    );
    // With retry on, Octokit retries a 500 three times after 1 s, 4 s and 9 s.
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}

async fn write_calls(fakes: &Fakes) -> Vec<String> {
    fakes
        .github
        .recorded()
        .await
        .iter()
        .filter(|r| r.method != "GET" && !r.path.ends_with("/access_tokens"))
        .map(|r| format!("{} {}", r.method, r.path))
        .collect()
}

#[tokio::test]
#[ignore = "needs docker"]
async fn js_sut_stop_copies_coverage_to_coverage_dir() {
    let fakes = Fakes::start(&scenario(serde_json::json!({}))).await;
    let dest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/harness/coverage-test")
        .join(docker::run_id());
    let mut env = SutEnv::for_container(&fakes, TEST_NOW).unwrap();
    env.coverage_dir = Some(dest.clone());
    let sut = JsSut.start(env).await.unwrap();
    sut.stop().await.unwrap();

    let files = std::fs::read_dir(&dest).unwrap().count();
    std::fs::remove_dir_all(&dest).unwrap();
    assert!(files > 0, "no coverage files copied");
}

#[tokio::test]
#[ignore = "needs docker"]
async fn js_sut_exit_is_detected_when_comment_write_fails() {
    let fakes = Fakes::start(&writes_scenario(500, 201)).await;
    let sut = start_js_sut(&fakes).await;
    assert_eq!(sut.exited().await.unwrap(), None);
    // The unhandled rejection of the failed comment write kills the SUT, so the
    // delivery may or may not get an answer.
    let _ = deliver(&sut, "d-5", "pull_request", &pr_payload()).await;
    wait_quiescent(&fakes, DEFAULT_SETTLE, DEFAULT_MAX_WAIT)
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut code = sut.exited().await.unwrap();
    while code.is_none() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
        code = sut.exited().await.unwrap();
    }
    assert!(
        code.is_some_and(|code| code != 0),
        "expected a non-zero exit code, got {code:?}"
    );
    assert!(
        !sut.logs().await.unwrap().is_empty(),
        "logs stay readable after exit"
    );
}

const FOREIGN_ANSWER: &str = "foreign-server-answer";

/// A server on all interfaces (reachable from containers on every platform)
/// that answers every request with [`FOREIGN_ANSWER`].
async fn foreign_server() -> MockServer {
    let server = MockServer::builder()
        .listener(harness::observe::bind_fake_listener())
        .start()
        .await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(200).set_body_string(FOREIGN_ANSWER))
        .mount(&server)
        .await;
    server
}

fn assert_foreign_answer_detected(message: &str) {
    assert!(
        message.contains("harness error")
            && message.contains("8080")
            && message.contains(FOREIGN_ANSWER),
        "{message}"
    );
}

#[tokio::test]
#[ignore = "needs docker"]
async fn js_sut_start_fails_when_a_forwarded_port_is_answered_by_something_else() {
    let fakes = Fakes::start(&scenario(serde_json::json!({}))).await;
    let foreign = foreign_server().await;
    let mut env = SutEnv::for_container(&fakes, TEST_NOW).unwrap();
    env.forwards[0].host_port = foreign.address().port();
    let error = JsSut.start(env).await.err().expect("start must fail");
    assert_foreign_answer_detected(&format!("{error:#}"));
}

#[tokio::test]
#[ignore = "needs docker"]
async fn js_sut_start_passes_identity_check_for_own_fakes() {
    let fakes = Fakes::start(&scenario(serde_json::json!({}))).await;
    let sut = start_js_sut(&fakes).await;
    sut.verify_fakes().await.unwrap();
}

#[tokio::test]
#[ignore = "needs docker"]
async fn shadow_appearing_after_start_is_caught_by_the_next_check() {
    let fakes = Fakes::start(&scenario(serde_json::json!({}))).await;
    let sut = start_js_sut(&fakes).await;
    sut.verify_fakes().await.unwrap();

    // Replace the relay's GitHub listener with one that forwards to a foreign
    // server, as a late shadow would. The pattern is anchored so that it
    // matches the listener only, not this shell's own command line.
    let foreign = foreign_server().await;
    let listener = format!("socat TCP-LISTEN:{RELAY_GITHUB_PORT},fork,reuseaddr");
    let script = format!(
        "pkill -f '^{listener}'; {listener} TCP:host.docker.internal:{} & sleep 0.3; pgrep -f '^{listener} TCP:host.docker.internal:{}'",
        foreign.address().port(),
        foreign.address().port()
    );
    let relay = sut.relay_container().unwrap();
    let output = relay.exec(&["sh", "-c", &script]).await.unwrap();
    assert!(output.status.success(), "the new listener is not running");

    let error = sut.verify_fakes().await.unwrap_err();
    assert_foreign_answer_detected(&format!("{error:#}"));
}

fn smoke_title() -> Scenario {
    harness::scenario::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("scenarios/e2e/smoke_title.yml"),
    )
    .unwrap()
}

#[tokio::test]
#[ignore = "needs docker"]
async fn redis_is_reachable_only_inside_the_run_and_holds_mergeables_cache() {
    let mut scenario = smoke_title();
    for file in &mut scenario.files {
        file.content = file
            .content
            .replace("use_config_cache: false", "use_config_cache: true");
    }
    let fakes = Fakes::start(&scenario).await;
    let mut env = SutEnv::for_container(&fakes, TEST_NOW).unwrap();
    for (name, value) in [
        ("CACHE_STORAGE", "redis"),
        ("CACHE_REDIS_HOST", "redis"),
        ("CACHE_REDIS_PORT", "6379"),
    ] {
        env.vars.insert(name.to_owned(), value.to_owned());
    }
    // CACHE_REDIS_HOST doubles as the password (lib/cache/cache.js:10).
    env.redis = Some(Redis {
        requirepass: Some("redis".to_owned()),
    });
    let sut = JsSut.start(env).await.unwrap();
    wait_quiescent(&fakes, DEFAULT_SETTLE, DEFAULT_MAX_WAIT)
        .await
        .unwrap();
    let redis = sut
        .redis_container()
        .expect("redis started")
        .name()
        .to_owned();
    assert_eq!(docker::docker(&["port", &redis]).await.unwrap().trim(), "");
    let networks = docker::docker(&[
        "inspect",
        "--format",
        "{{range $name, $_ := .NetworkSettings.Networks}}{{$name}} {{end}}",
        &redis,
    ])
    .await
    .unwrap();
    let networks: Vec<&str> = networks.split_whitespace().collect();
    assert!(
        matches!(networks[..], [network] if network.starts_with("mh-net-")),
        "{networks:?}"
    );

    let payload =
        harness::fixtures::build_payload(&scenario.events[0], &fakes, HostView::Container).unwrap();
    let result = deliver(&sut, "d-redis", "pull_request", &payload)
        .await
        .unwrap();
    assert_eq!(result.status, 200, "{result:?}");
    wait_quiescent(&fakes, DEFAULT_SETTLE, DEFAULT_MAX_WAIT)
        .await
        .unwrap();
    let keys = sut
        .redis_container()
        .unwrap()
        .exec(&["redis-cli", "--no-auth-warning", "-a", "redis", "KEYS", "*"])
        .await
        .unwrap();
    let keys = String::from_utf8_lossy(&keys.stdout);
    assert!(
        keys.lines()
            .any(|key| key.starts_with("shine2lay/MergeableTest")),
        "{keys:?}\n{}",
        sut.logs().await.unwrap_or_default()
    );
}

/// Scheduler on (development mode: 2 s interval, no first-run delay) for
/// the smoke test's repository, with `steps`.
fn scheduler_scenario(steps: &serde_json::Value) -> Scenario {
    let mut scenario = smoke_title();
    scenario.events.clear();
    scenario.expected = None;
    let config =
        "version: 2\nmergeable:\n  - when: schedule.repository\n    validate: []\n    pass: []\n";
    for file in &mut scenario.files {
        if file.path == ".github/mergeable.yml" {
            config.clone_into(&mut file.content);
        }
    }
    for (name, value) in [
        ("MERGEABLE_SCHEDULER", "true"),
        ("DISABLE_DELAY", "true"),
        ("NODE_ENV", "development"),
    ] {
        scenario.env.insert(name.to_owned(), value.to_owned());
    }
    let mut extra: Scenario = serde_json::from_value(serde_json::json!({
        "stubs": [
            json_stub("GET", "/app/installations", 200, &serde_json::json!([
                {"id": 176_535, "account": {"login": "shine2lay", "type": "User"}}
            ])),
            json_stub("GET", "/installation/repositories", 200, &serde_json::json!({
                "total_count": 1,
                "repositories": [{"id": 1, "name": "MergeableTest", "full_name": "shine2lay/MergeableTest", "owner": {"login": "shine2lay"}}]
            })),
        ],
        "steps": steps,
    }))
    .unwrap();
    scenario.stubs.append(&mut extra.stubs);
    scenario.steps = extra.steps;
    scenario
}

fn config_reads(run: &harness::expected::Expected) -> usize {
    run.requests
        .iter()
        .filter(|r| r.method == "GET" && r.path.ends_with("/contents/.github%2Fmergeable.yml"))
        .count()
}

#[tokio::test]
#[ignore = "needs docker"]
async fn scheduler_tick_fires_the_interval_once_per_period() {
    let startup = run_scenario(&scheduler_scenario(&serde_json::json!([])), &JsSut)
        .await
        .unwrap();
    let ticked = run_scenario(
        &scheduler_scenario(&serde_json::json!([{"tick": 2000}, {"tick": 1999}, {"tick": 1}])),
        &JsSut,
    )
    .await
    .unwrap();
    assert!(config_reads(&startup) >= 1, "{startup:?}");
    assert_eq!(
        config_reads(&ticked),
        config_reads(&startup) * 3,
        "{ticked:?}"
    );
}

#[tokio::test]
#[ignore = "needs docker"]
async fn http_step_sends_headers_and_body_signed_on_request() {
    let call = |sign: bool| {
        serde_json::json!({"http": {
            "method": "POST",
            "path": "/api/github/webhooks",
            "headers": {"x-github-event": "ping", "x-github-delivery": "d-http", "content-type": "application/json"},
            "body": "{\"zen\":\"Keep it logically awesome.\",\"hook_id\":1}",
            "sign": sign,
        }})
    };
    let scenario: Scenario =
        serde_json::from_value(serde_json::json!({"steps": [call(true), call(false)]})).unwrap();
    let result = run_scenario(&scenario, &JsSut).await.unwrap();
    assert_eq!(result.http[0].status, 200, "{:?}", result.http);
    assert_eq!(result.http[1].status, 400, "{:?}", result.http);
    assert!(
        result.http[1].body.contains("signature"),
        "{:?}",
        result.http
    );
}

#[tokio::test]
#[ignore = "needs docker"]
async fn webhook_proxy_is_inert_without_the_dev_only_smee_client() {
    let scenario: Scenario = serde_json::from_value(serde_json::json!({
        "env": {"WEBHOOK_PROXY_URL": "{{fake_proxy}}/mergeable"},
        "steps": [{"http": {"method": "GET", "path": "/ping"}}],
    }))
    .unwrap();
    let result = run_scenario(&scenario, &JsSut).await.unwrap();
    assert_eq!(result.proxy_requests, Vec::new());
    assert_eq!(result.http[0].status, 200, "{:?}", result.http);

    // The same at the SUT level: the proxy is reachable through the relay
    // (identity check at start), Probot only warns, and nothing connects.
    let fakes = Fakes::start(&scenario).await;
    let mut env = SutEnv::for_container(&fakes, TEST_NOW).unwrap();
    env.vars.insert(
        "WEBHOOK_PROXY_URL".to_owned(),
        format!("{}/mergeable", fakes.proxy.base(HostView::Container)),
    );
    let sut = JsSut.start(env).await.unwrap();
    wait_quiescent(&fakes, DEFAULT_SETTLE, DEFAULT_MAX_WAIT)
        .await
        .unwrap();
    sut.verify_fakes().await.unwrap();
    assert_eq!(fakes.proxy.recorded().await, Vec::new());
    let logs = sut.logs().await.unwrap();
    assert!(logs.contains("smee-client"), "{logs}");
}
