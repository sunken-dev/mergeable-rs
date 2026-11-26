//! The system under test: launching it, and waiting until it has gone quiet.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail};

use crate::docker::{
    self, Container, CoverageVolume, Forward, JS_SUT_IMAGE, Network, RELAY_GITHUB_PORT,
    RELAY_JIRA_PORT, RELAY_WEB_PORT, Relay, SUT_PORT,
};
use crate::keys::test_private_key_pem;
use crate::observe::{Fakes, HostView};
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
const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// Environment and wiring a SUT is started with.
#[derive(Debug, Clone, Default)]
pub struct SutEnv {
    /// Environment variables of the SUT process, exactly.
    pub vars: BTreeMap<String, String>,
    /// Where to copy the SUT's V8 coverage files on [`RunningSut::stop`].
    pub coverage_dir: Option<PathBuf>,
    /// Services on the host the SUT reaches through the relay (JS SUT only).
    pub forwards: Vec<Forward>,
}

impl SutEnv {
    /// The environment the harness always gives the JS SUT, plus the relay
    /// forwards to `fakes`. `now` is the frozen clock (`MERGEABLE_TEST_NOW`).
    /// Callers add the scenario's variables to `vars` afterwards.
    ///
    /// # Errors
    /// Fails when the test private key cannot be produced or a fake's port is unknown.
    pub fn for_js(fakes: &Fakes, now: &str) -> anyhow::Result<Self> {
        let vars = [
            ("APP_ID", APP_ID),
            ("PRIVATE_KEY", test_private_key_pem()?),
            ("WEBHOOK_SECRET", WEBHOOK_SECRET),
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
        ];
        Ok(Self {
            vars,
            coverage_dir: None,
            forwards,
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
        let relay = Relay::start(network, &run_id, &env.forwards, &[SUT_PORT]).await?;
        let host_port = relay
            .host_port(SUT_PORT)
            .context("relay did not publish the SUT port")?;
        running.relay = Some(relay);
        running.container = Some(
            docker::start_sut(
                network,
                &run_id,
                JS_SUT_IMAGE,
                &env.vars,
                running.coverage.as_ref(),
            )
            .await?,
        );
        running.coverage_dir = env.coverage_dir;
        running.base_url = format!("http://127.0.0.1:{host_port}");
        running.wait_for_ping().await?;
        Ok(running)
    }

    fn host_view(&self) -> HostView {
        HostView::Container
    }
}

/// A started SUT. Dropping it removes everything it created: the SUT and relay
/// containers first, then the coverage volume and the network.
pub struct RunningSut {
    /// Where the harness reaches the SUT.
    pub base_url: String,
    container: Option<Container>,
    relay: Option<Relay>,
    coverage: Option<CoverageVolume>,
    coverage_dir: Option<PathBuf>,
    network: Option<Network>,
}

impl RunningSut {
    fn new(network: Network) -> Self {
        Self {
            base_url: String::new(),
            container: None,
            relay: None,
            coverage: None,
            coverage_dir: None,
            network: Some(network),
        }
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

    async fn wait_for_ping(&self) -> anyhow::Result<()> {
        let client = reqwest::Client::new();
        let url = format!("{}/ping", self.base_url);
        let deadline = Instant::now() + BOOT_TIMEOUT;
        loop {
            let problem = match client
                .get(&url)
                .timeout(Duration::from_secs(2))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return Ok(()),
                Ok(response) => format!("answered {}", response.status()),
                Err(error) => error.to_string(),
            };
            if let Some(code) = self.exited().await? {
                bail!(
                    "SUT exited with code {code} during start\n{}",
                    self.logs().await.unwrap_or_default()
                );
            }
            if Instant::now() >= deadline {
                bail!(
                    "SUT did not answer {url} successfully within {BOOT_TIMEOUT:?} ({problem})\n{}",
                    self.logs().await.unwrap_or_default()
                );
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

impl Drop for RunningSut {
    fn drop(&mut self) {
        drop(self.container.take());
        drop(self.relay.take());
        drop(self.coverage.take());
        drop(self.network.take());
    }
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
}

/// Waits until no fake has received a request for `settle`, at most `max`.
///
/// Call it after every trigger: the SUT becoming ready (startup traffic such as
/// the scheduler's `GET /app/installations`), each delivery response, each tick
/// response and each `HttpCall` response. Counting requests until they pause is
/// a sound completion signal only because the JS SUT runs with Octokit
/// throttling and retry disabled (see `harness/js-sut/README.md`): no request is
/// ever deferred by a timer. @octokit/webhooks 12.1.2 awaits the handlers before
/// answering, so the delivery response normally arrives after the SUT's work;
/// it answers 202 `still processing` after 9 s, and that response is recorded
/// as such while the wait starts only after it.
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

    #[test]
    fn local_port_is_read_from_the_base_url() {
        assert_eq!(local_port("http://127.0.0.1:41234").unwrap(), 41234);
        assert!(local_port("nonsense").is_err());
    }
}
