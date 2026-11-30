//! The system under test: launching it, and waiting until it has gone quiet.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use std::fmt::Write as _;

use anyhow::{Context as _, bail};

use crate::docker::{
    self, Container, CoverageVolume, Forward, JS_SUT_IMAGE, Network, RELAY_GITHUB_PORT,
    RELAY_JIRA_PORT, RELAY_PROXY_PORT, RELAY_WEB_PORT, RUST_SUT_IMAGE, Relay, SUT_PORT,
};
use crate::keys::test_private_key_pem;
use crate::observe::{FakeIdentity, Fakes, HostView, IDENTITY_PATH};
use crate::scenario::Redis;
use crate::webhook::WEBHOOK_SECRET;

/// GitHub App id the SUT is configured with (`APP_ID`).
pub const APP_ID: &str = "1";

/// Default time without a new request after which the SUT counts as quiet.
pub const DEFAULT_SETTLE: Duration = Duration::from_millis(300);
/// Default longest wait for quiescence.
pub const DEFAULT_MAX_WAIT: Duration = Duration::from_secs(15);

/// Resources of killed earlier runs are removed once they are this old.
const STALE_AFTER: Duration = Duration::from_mins(10);
/// Longest wait for the SUT to answer `GET /ping` after start.
const BOOT_TIMEOUT: Duration = Duration::from_secs(60);
/// Times the identity check asks again when a port gave no HTTP answer at all.
const IDENTITY_ATTEMPTS: usize = 3;
/// Longest a single request to the SUT may take; Probot answers 202 after 9 s.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// Environment and wiring a SUT is started with.
#[derive(Debug, Clone, Default)]
pub struct SutEnv {
    /// Environment variables of the SUT process, exactly.
    pub vars: BTreeMap<String, String>,
    /// Where to copy the SUT's V8 coverage files on [`RunningSut::stop`].
    pub coverage_dir: Option<PathBuf>,
    /// Services on the host the SUT reaches through the relay.
    pub forwards: Vec<Forward>,
    /// What each forwarded relay port must answer at [`IDENTITY_PATH`]; checked
    /// by [`RunningSut::verify_fakes`].
    pub identities: Vec<FakeIdentity>,
    /// A Redis to start on the run's internal network.
    pub redis: Option<Redis>,
}

impl SutEnv {
    /// The environment the harness always gives a SUT container, JS or Rust,
    /// plus the relay forwards to `fakes`. `now` is the frozen clock
    /// (`MERGEABLE_TEST_NOW`). `NODE_ENV` is set for both because mergeable
    /// reads it. Callers add the scenario's variables to `vars` afterwards.
    ///
    /// # Errors
    /// Fails when the test private key cannot be produced or a fake's port is unknown.
    pub fn for_container(fakes: &Fakes, now: &str) -> anyhow::Result<Self> {
        let vars = [
            ("APP_ID", APP_ID),
            ("PRIVATE_KEY", test_private_key_pem()?),
            (
                "WEBHOOK_SECRET",
                &format!("{WEBHOOK_SECRET}-{}", docker::run_id()),
            ),
            ("GHE_HOST", &format!("relay:{RELAY_GITHUB_PORT}")),
            ("GHE_PROTOCOL", "http"),
            // Jira as the JS side reaches it: jira-client takes no port from
            // mergeable (jira.js:54-59), so the relay listens on port 80. A
            // scenario can only blank JIRA_HOST with "", which behaves like
            // unset for the process.env checks.
            ("JIRA_PROTOCOL", "http"),
            ("JIRA_HOST", "relay"),
            ("MERGEABLE_TEST_NOW", now),
            ("NODE_ENV", "production"),
            ("LOG_LEVEL", "warn"),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
        let forwards = vec![
            Forward {
                relay_port: RELAY_GITHUB_PORT,
                host_port: local_port(&fakes.github.base(HostView::Local))?,
            },
            Forward {
                relay_port: RELAY_JIRA_PORT,
                host_port: local_port(&fakes.jira.base(HostView::Local))?,
            },
            Forward {
                relay_port: RELAY_WEB_PORT,
                host_port: local_port(&fakes.web.base(HostView::Local))?,
            },
            Forward {
                relay_port: RELAY_PROXY_PORT,
                host_port: local_port(&fakes.proxy.base(HostView::Local))?,
            },
        ];
        Ok(Self {
            vars,
            coverage_dir: None,
            forwards,
            identities: fakes.identities(),
            redis: None,
        })
    }
}

fn local_port(base: &str) -> anyhow::Result<u16> {
    base.rsplit_once(':')
        .and_then(|(_, port)| port.parse().ok())
        .with_context(|| format!("no port in {base}"))
}

/// A way of starting the system under test.
pub trait Sut {
    /// Starts the SUT and returns once it answers requests.
    fn start(&self, env: SutEnv) -> impl Future<Output = anyhow::Result<RunningSut>> + Send;

    /// How the SUT reaches the fakes.
    fn host_view(&self) -> HostView;
}

/// The reference app in Docker (`cargo xtask js-image`).
#[derive(Debug, Clone, Copy, Default)]
pub struct JsSut;

impl Sut for JsSut {
    async fn start(&self, env: SutEnv) -> anyhow::Result<RunningSut> {
        start_in_container(JS_SUT_IMAGE, env).await
    }

    fn host_view(&self) -> HostView {
        HostView::Container
    }
}

/// The Rust app in Docker (`cargo xtask rust-image`), in the same topology
/// as [`JsSut`].
#[derive(Debug, Clone, Copy, Default)]
pub struct RustSut;

impl Sut for RustSut {
    /// Starts the Rust SUT with `MERGEABLE_TEST_DISABLE_RETRY=true` added to `env`: its
    /// GitHub client then neither retries nor throttles, as `harness/js-sut/run.cjs` runs the
    /// JS app, so no request waits on a timer (see [`wait_quiescent`]).
    async fn start(&self, mut env: SutEnv) -> anyhow::Result<RunningSut> {
        if env.coverage_dir.is_some() {
            bail!("the Rust SUT writes no V8 coverage; coverage runs use the JS SUT");
        }
        env.vars
            .insert("MERGEABLE_TEST_DISABLE_RETRY".to_owned(), "true".to_owned());
        start_in_container(RUST_SUT_IMAGE, env).await
    }

    fn host_view(&self) -> HostView {
        HostView::Container
    }
}

/// Starts `image` as the SUT on a fresh internal network behind a relay, after
/// the scenario's Redis, and returns once it answers `GET /ping`.
async fn start_in_container(image: &str, env: SutEnv) -> anyhow::Result<RunningSut> {
    static CLEANED: AtomicBool = AtomicBool::new(false);
    if !CLEANED.swap(true, Ordering::Relaxed) {
        docker::remove_stale(STALE_AFTER).await;
    }
    let run_id = docker::run_id();
    let mut running = RunningSut::new(Network::create(&run_id).await?);
    let network = running.network.as_ref().context("network")?;
    if env.coverage_dir.is_some() {
        running.coverage = Some(CoverageVolume::create(&run_id).await?);
    }
    running.identities = env.identities.clone();
    running.webhook_secret = env
        .vars
        .get("WEBHOOK_SECRET")
        .cloned()
        .unwrap_or_else(|| WEBHOOK_SECRET.to_owned());
    if let Some(redis) = &env.redis {
        running.redis =
            Some(docker::start_redis(network, &run_id, redis.requirepass.as_deref()).await?);
    }
    let relay = Relay::start(network, &run_id, &env.forwards, &[]).await?;
    running.relay = Some(relay);
    running.verify_fakes().await?;
    running.container = Some(
        docker::start_sut(
            network,
            &run_id,
            image,
            &env.vars,
            running.coverage.as_ref(),
        )
        .await?,
    );
    running.coverage_dir = env.coverage_dir;
    running.wait_for_ping().await?;
    Ok(running)
}

/// A started SUT. Dropping it removes everything it created: the SUT, relay
/// and Redis containers first, then the coverage volume and the network.
pub struct RunningSut {
    container: Option<Container>,
    relay: Option<Relay>,
    redis: Option<Container>,
    coverage: Option<CoverageVolume>,
    coverage_dir: Option<PathBuf>,
    network: Option<Network>,
    identities: Vec<FakeIdentity>,
    webhook_secret: String,
}

impl RunningSut {
    fn new(network: Network) -> Self {
        Self {
            container: None,
            relay: None,
            redis: None,
            coverage: None,
            coverage_dir: None,
            network: Some(network),
            identities: Vec::new(),
            webhook_secret: WEBHOOK_SECRET.to_owned(),
        }
    }

    /// The secret this SUT verifies webhook deliveries with; unique per run.
    #[must_use]
    pub fn webhook_secret(&self) -> &str {
        &self.webhook_secret
    }

    /// Checks from inside the Docker network that every relay port forwarded
    /// to a fake leads to this run's fake: each must answer its identity token
    /// at [`IDENTITY_PATH`]. Call it before the SUT starts and after every
    /// quiescence wait. A mismatch is a harness error (another server answers
    /// on the host port, see `FAKE_PORT_RANGE`) and must never be recorded.
    ///
    /// Residual window: a shadow that appears and disappears again within one
    /// trigger's quiescence window is not detected, and on macOS a later
    /// `SO_REUSEADDR` bind on `127.0.0.1:P` by another process can still
    /// shadow a fake after it was bound. A lasting shadow fails at the next check.
    ///
    /// # Errors
    /// Fails on a mismatch or when the relay cannot be asked.
    pub async fn verify_fakes(&self) -> anyhow::Result<()> {
        let relay = self.relay.as_ref().context("SUT stopped")?;
        for attempt in 0..IDENTITY_ATTEMPTS {
            let urls: Vec<String> = self
                .identities
                .iter()
                .map(|identity| format!("http://127.0.0.1:{}{IDENTITY_PATH}", identity.relay_port))
                .collect();
            let script = "for url in \"$@\"; do wget -q -T 3 -O - \"$url\" 2>&1 | head -c 200 | tr '\\n' ' '; echo; done";
            let mut cmd = vec!["sh", "-c", script, "sh"];
            cmd.extend(urls.iter().map(String::as_str));
            let output = relay.container().exec(&cmd).await?;
            let checked =
                check_identities(&self.identities, &String::from_utf8_lossy(&output.stdout));
            match checked {
                Err(mismatch) if mismatch.transient && attempt + 1 < IDENTITY_ATTEMPTS => {}
                other => return other.map_err(Into::into),
            }
        }
        bail!("no identity check attempts configured")
    }

    /// Checks that the relay accepted every connection the SUT opened to it.
    /// A dropped connection attempt is retried only after the client's
    /// retransmission timeout, so its request can arrive after the quiescence
    /// wait or not at all: the run's recording is incomplete. The counter
    /// covers the relay's whole life, so one check after the last trigger
    /// covers every trigger of the run.
    ///
    /// # Errors
    /// Fails when the relay dropped a connection attempt or cannot be asked.
    pub async fn verify_relay_accepted(&self) -> anyhow::Result<()> {
        let relay = self.relay.as_ref().context("SUT stopped")?;
        let drops = relay.listen_drops().await?;
        if drops > 0 {
            bail!(
                "harness error: the relay dropped {drops} connection attempt(s) because a listener's accept queue was full; a request of this run may be missing or late, so the run must not be recorded"
            );
        }
        Ok(())
    }

    /// The SUT container, for diagnostics and tests.
    #[must_use]
    pub fn sut_container(&self) -> Option<&Container> {
        self.container.as_ref()
    }

    /// The Redis container of a scenario with `redis:`, for diagnostics and tests.
    #[must_use]
    pub fn redis_container(&self) -> Option<&Container> {
        self.redis.as_ref()
    }

    /// The relay container, for diagnostics and tests that tamper with the network path.
    #[must_use]
    pub fn relay_container(&self) -> Option<&Container> {
        self.relay.as_ref().map(Relay::container)
    }

    /// The SUT's stdout and stderr so far.
    ///
    /// # Errors
    /// Fails when docker cannot read the logs.
    pub async fn logs(&self) -> anyhow::Result<String> {
        self.container.as_ref().context("SUT stopped")?.logs().await
    }

    /// Exit code of the SUT process if it has exited, `None` while it runs.
    ///
    /// A crash after the delivery response (an unhandled rejection, say) shows
    /// up only here: the fakes just record fewer requests. Run orchestration
    /// must call this after every `wait_quiescent` and after a failed delivery,
    /// and put the value observed after the last wait into the run's
    /// observation (`Expected::sut_exited`) so that a death is compared and
    /// recorded like any other behaviour.
    ///
    /// # Errors
    /// Fails when the SUT was stopped or docker cannot inspect it.
    pub async fn exited(&self) -> anyhow::Result<Option<i64>> {
        self.container
            .as_ref()
            .context("SUT stopped")?
            .exit_code()
            .await
    }

    /// Stops the SUT and removes its resources. With a coverage directory the
    /// SUT is stopped gracefully first and its V8 coverage files are copied there.
    ///
    /// # Errors
    /// Fails when stopping the SUT or copying the coverage files fails;
    /// resources are removed regardless.
    pub async fn stop(mut self) -> anyhow::Result<()> {
        if let (Some(dir), Some(volume), Some(container)) = (
            self.coverage_dir.take(),
            self.coverage.as_ref(),
            self.container.as_ref(),
        ) {
            container.stop().await?;
            volume.copy_to(&dir).await?;
        }
        Ok(())
    }

    /// Sends one HTTP request to the SUT and returns its response.
    ///
    /// The request travels inside the Docker network: `docker exec` into this
    /// run's relay container, which connects to `sut:3000`. Nothing is
    /// published on the host, so no other server can answer for the SUT and
    /// no port forwarding of the Docker VM is involved.
    ///
    /// # Errors
    /// Fails when the SUT does not answer with a well-formed HTTP response
    /// within 30 s (including when it died before answering).
    pub async fn request(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> anyhow::Result<SutResponse> {
        self.request_port(SUT_PORT, method, path, headers, body)
            .await
    }

    /// Advances the SUT's fake clock by `ms` milliseconds through the
    /// preload's control server (scheduler mode, see
    /// `harness/js-sut/preload.cjs`), which fires the due intervals.
    ///
    /// # Errors
    /// Fails when the control server does not answer 200.
    pub async fn tick(&self, ms: u64) -> anyhow::Result<()> {
        let response = self
            .request_port(
                crate::run::CONTROL_PORT,
                "POST",
                &format!("/__harness/tick?ms={ms}"),
                &[],
                b"",
            )
            .await?;
        if response.status != 200 {
            bail!(
                "tick {ms} ms answered {}: {} (is the scheduler mode on?)",
                response.status,
                response.body
            );
        }
        Ok(())
    }

    async fn request_port(
        &self,
        port: u16,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> anyhow::Result<SutResponse> {
        let relay = self.relay.as_ref().context("SUT stopped")?;
        let raw = relay
            .container()
            .exec_with_input(
                // -t 0.1: exit right after the SUT closes; stdin stays open
                // meanwhile because Node aborts a half-closed request.
                &["socat", "-t", "0.1", "-", &format!("TCP:sut:{port}")],
                &http_request(port, method, path, headers, body),
                REQUEST_TIMEOUT,
            )
            .await?;
        parse_response(&raw).with_context(|| format!("{method} {path} on the SUT"))
    }

    async fn wait_for_ping(&self) -> anyhow::Result<()> {
        let deadline = Instant::now() + BOOT_TIMEOUT;
        loop {
            let problem = match self.request("GET", "/ping", &[], b"").await {
                Ok(response) if (200..300).contains(&response.status) => return Ok(()),
                Ok(response) => bail!(
                    "harness error: GET /ping answered {}: not this run's SUT\n{}",
                    response.status,
                    self.logs().await.unwrap_or_default()
                ),
                Err(error) => format!("{error:#}"),
            };
            if let Some(code) = self.exited().await? {
                bail!(
                    "SUT exited with code {code} during start\n{}",
                    self.logs().await.unwrap_or_default()
                );
            }
            if Instant::now() >= deadline {
                bail!(
                    "SUT did not answer GET /ping successfully within {BOOT_TIMEOUT:?} ({problem})\n{}",
                    self.logs().await.unwrap_or_default()
                );
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

/// An HTTP response of the SUT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SutResponse {
    /// Status code.
    pub status: u16,
    /// Body as text.
    pub body: String,
}

/// An HTTP/1.0 request: the SUT answers without chunking and closes the connection.
fn http_request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Vec<u8> {
    let mut head = format!("{method} {path} HTTP/1.0\r\nHost: sut:{port}\r\n");
    for (name, value) in headers {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    if !body.is_empty() {
        let _ = write!(head, "content-length: {}\r\n", body.len());
    }
    head.push_str("\r\n");
    let mut request = head.into_bytes();
    request.extend_from_slice(body);
    request
}

fn parse_response(raw: &[u8]) -> anyhow::Result<SutResponse> {
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .context("no complete HTTP response head")?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let status = head
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("HTTP/"))
        .and_then(|rest| rest.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .with_context(|| format!("malformed HTTP status line in {head:?}"))?;
    if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        bail!("chunked response to an HTTP/1.0 request");
    }
    Ok(SutResponse {
        status,
        body: String::from_utf8_lossy(&raw[split + 4..]).into_owned(),
    })
}

impl Drop for RunningSut {
    fn drop(&mut self) {
        drop(self.container.take());
        drop(self.relay.take());
        drop(self.redis.take());
        drop(self.coverage.take());
        drop(self.network.take());
    }
}

/// Compares the answers read from the relay (one line per identity, in order)
/// with the expected tokens.
fn check_identities(expected: &[FakeIdentity], output: &str) -> Result<(), IdentityMismatch> {
    let mut answers = output.lines();
    for identity in expected {
        let answer = answers.next().unwrap_or("").trim();
        if answer != identity.token {
            // wget reports its own failures as "wget: ..."; an HTTP error
            // status is "wget: server returned error", which is an answer.
            let transient = (answer.is_empty() || answer.starts_with("wget:"))
                && !answer.contains("server returned error");
            return Err(IdentityMismatch {
                transient,
                message: format!(
                    "harness error: relay port {} answered {answer:?} instead of this run's fake; another server answers on the host port the relay forwards to, or the host is too slow",
                    identity.relay_port
                ),
            });
        }
    }
    Ok(())
}

/// A relay port that did not answer its identity token.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
struct IdentityMismatch {
    /// No HTTP answer arrived (timeout, refused): worth asking again. A wrong
    /// answer is final.
    transient: bool,
    message: String,
}

/// The fakes still received requests when the wait ran out.
#[derive(Debug, thiserror::Error)]
#[error("fakes were not quiet for the settle time within {max:?}")]
pub struct QuiescenceTimeout {
    /// The wait that ran out.
    pub max: Duration,
}

async fn request_count(fakes: &Fakes) -> usize {
    fakes.github.recorded().await.len()
        + fakes.jira.recorded().await.len()
        + fakes.web.recorded().await.len()
        + fakes.proxy.recorded().await.len()
}

/// Waits until no fake has received a request for `settle`, at most `max`.
///
/// Call it after every trigger: the SUT becoming ready (startup traffic such as
/// the scheduler's `GET /app/installations`), each delivery response, each tick
/// response and each `HttpCall` response. Counting requests until they pause is
/// a sound completion signal only because both SUTs run with GitHub retries and
/// throttling disabled: the JS SUT with Octokit's (see `harness/js-sut/README.md`), the
/// Rust SUT with `MERGEABLE_TEST_DISABLE_RETRY=true` (see [`RustSut`]). No request is
/// ever deferred by a timer. @octokit/webhooks 12.1.2 awaits the handlers before
/// answering, so the delivery response normally arrives after the SUT's work.
/// After 9 s it answers 202 `still processing` instead; the run fails on that
/// answer as a harness error (an overloaded host, not app behaviour) and never
/// records it, see `check_not_still_processing` in `run.rs`.
///
/// # Errors
/// Returns [`QuiescenceTimeout`] when requests keep arriving until `max` has passed.
pub async fn wait_quiescent(
    fakes: &Fakes,
    settle: Duration,
    max: Duration,
) -> Result<(), QuiescenceTimeout> {
    let start = Instant::now();
    let mut seen = request_count(fakes).await;
    let mut last_change = start;
    loop {
        tokio::time::sleep(POLL_INTERVAL).await;
        let count = request_count(fakes).await;
        let now = Instant::now();
        if count != seen {
            seen = count;
            last_change = now;
        } else if now.duration_since(last_change) >= settle {
            return Ok(());
        }
        if now.duration_since(start) >= max {
            return Err(QuiescenceTimeout { max });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Scenario;

    fn empty_scenario() -> Scenario {
        serde_json::from_value(serde_json::json!({})).unwrap()
    }

    async fn get(url: &str) {
        reqwest::get(url).await.unwrap();
    }

    #[tokio::test]
    async fn waits_for_late_requests() {
        let fakes = Fakes::start(&empty_scenario()).await;
        let url = format!("{}/late", fakes.github.base(HostView::Local));
        let late = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            get(&url).await;
            tokio::time::sleep(Duration::from_millis(250)).await;
            get(&url).await;
        });
        wait_quiescent(&fakes, Duration::from_millis(300), Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(fakes.github.recorded().await.len(), 2);
        late.await.unwrap();
    }

    #[tokio::test]
    async fn quiet_fakes_settle_after_the_settle_time() {
        let fakes = Fakes::start(&empty_scenario()).await;
        let start = Instant::now();
        wait_quiescent(&fakes, Duration::from_millis(100), Duration::from_secs(5))
            .await
            .unwrap();
        assert!(start.elapsed() >= Duration::from_millis(100));
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn continuous_traffic_times_out() {
        let fakes = Fakes::start(&empty_scenario()).await;
        let url = format!("{}/busy", fakes.web.base(HostView::Local));
        let busy = tokio::spawn(async move {
            loop {
                get(&url).await;
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        });
        let result = wait_quiescent(
            &fakes,
            Duration::from_millis(200),
            Duration::from_millis(600),
        )
        .await;
        busy.abort();
        assert!(result.is_err());
    }

    fn identity(relay_port: u16, token: &str) -> FakeIdentity {
        FakeIdentity {
            relay_port,
            token: token.to_owned(),
        }
    }

    #[test]
    fn matching_identities_pass() {
        let expected = [identity(8080, "a"), identity(8081, "b")];
        assert!(check_identities(&expected, "a\nb\n").is_ok());
    }

    #[test]
    fn foreign_answer_is_a_harness_error_naming_the_port() {
        let expected = [identity(8080, "a"), identity(8081, "b")];
        let error = check_identities(&expected, "a\nHTTP/1.0 404 Cannot POST\n").unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("8081") && message.contains("Cannot POST"),
            "{message}"
        );
    }

    #[test]
    fn only_missing_http_answers_are_transient() {
        let expected = [identity(8080, "a")];
        for answer in [
            "",
            "wget: download timed out",
            "wget: can't connect to remote host",
        ] {
            assert!(
                check_identities(&expected, answer).unwrap_err().transient,
                "{answer}"
            );
        }
        for answer in [
            "wget: server returned error: HTTP/1.1 404 Not Found",
            "other",
        ] {
            assert!(
                !check_identities(&expected, answer).unwrap_err().transient,
                "{answer}"
            );
        }
    }

    #[test]
    fn missing_answer_is_a_harness_error() {
        assert!(check_identities(&[identity(8080, "a")], "").is_err());
    }

    #[test]
    fn request_is_http_1_0_with_length_and_close() {
        let bytes = http_request(SUT_PORT, "POST", "/x", &[("x-a", "b")], b"{}");
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            "POST /x HTTP/1.0\r\nHost: sut:3000\r\nx-a: b\r\ncontent-length: 2\r\n\r\n{}"
        );
    }

    #[test]
    fn response_status_and_body_are_parsed() {
        let raw = b"HTTP/1.1 202 Accepted\r\ncontent-type: text/plain\r\n\r\nstill processing";
        let response = parse_response(raw).unwrap();
        assert_eq!(response.status, 202);
        assert_eq!(response.body, "still processing");
    }

    #[test]
    fn empty_or_malformed_responses_are_errors() {
        assert!(parse_response(b"").is_err());
        assert!(parse_response(b"garbage").is_err());
        assert!(
            parse_response(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n0\r\n\r\n")
                .is_err()
        );
    }

    #[test]
    fn local_port_is_read_from_the_base_url() {
        assert_eq!(local_port("http://127.0.0.1:41234").unwrap(), 41234);
        assert!(local_port("nonsense").is_err());
    }
}
