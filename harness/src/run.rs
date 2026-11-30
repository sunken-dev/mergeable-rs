//! Runs one scenario end-to-end against a SUT and normalizes what it did.
//!
//! Order of a run: start the fakes, the scenario's Redis if any, and the
//! SUT, wait until the startup traffic is over, then fire the triggers: the
//! scenario's `steps` (deliveries, scheduler ticks and HTTP calls) in order,
//! or the `http` calls that come before the events, every delivery, then the
//! remaining `http` calls. After each trigger the run waits until the fakes
//! are quiet (a quiescence timeout fails the run) and checks whether the SUT
//! has exited. After the last trigger it keeps checking for
//! `FINAL_EXIT_GRACE`: an exit seen then counts as an exit during the last
//! trigger (decision 2 C3: the marker also applies when the exit is detected
//! after the response arrived).
//!
//! The SUT is started with [`SutEnv::for_container`], then the preload's scheduler
//! mode when the scenario ticks or turns the scheduler on, then the
//! scenario's `env` on top. App JWTs are validated against the clock from
//! `now` to `now` plus every tick.
//!
//! A run fails when
//! - a fake received a request nothing answers;
//! - a stub with differing responses served two of them within one trigger
//!   (concurrent requests of a trigger make the assignment a race);
//! - the SUT's output contains `panicked at ` (a Rust panic);
//! - a delivery or HTTP call fails while the SUT is still running;
//! - the relay dropped a connection attempt of the SUT (a request may be
//!   missing or late, [`RunningSut::verify_relay_accepted`]);
//! - any trigger follows the one during which the SUT exited.
//!
//! The error of a run that fails after the SUT started ends with the last
//! [`LOG_TAIL_LINES`] lines of the SUT's output.
//!
//! SUT exits (design section 5.4, divergence decisions 2 and 3). The
//! trigger during which the SUT exits gets the fixed response `<sut-exited>`
//! (status 0), whatever it answered, and the exit code is part of the result
//! (`Expected::sut_exited`). [`record_scenario`] records such a scenario
//! [`CRASH_RUNS`] times and accepts it only when
//! - the scenario names its bug in `bugs:`;
//! - every run matches the golden ([`golden_from_runs`]) built from the
//!   first: all requests are identical except extra exact copies of a
//!   `racy_reads` request beyond its declared `floor`, whose number lies in
//!   the declared `[min, max]` range, and each of the `floor` deterministic
//!   copies arrives before the failing write, the GitHub write that arrives
//!   last in every run ([`ensure_consistent`]). Recording is refused when
//!   a run's copies are outside `[floor + min, floor + max]`, there is no
//!   failing write, the last write differs between runs, or a deterministic
//!   copy did not precede it in every run;
//! - no timer-driven work can still be running at the crash (decision 2 C1):
//!   every earlier trigger reached quiescence (guaranteed, a timeout fails the
//!   run), the scenario has no scheduler tick (the crash is its last trigger,
//!   so a tick would come before it), and with `MERGEABLE_SCHEDULER=true` the
//!   first scheduler run is not on a random real-time delay (`DISABLE_DELAY`
//!   non-empty, scheduler/index.js:16; with it, the first run happens during
//!   startup and later runs only on ticks).
//!
//! `racy_reads` may only be declared by scenarios in which the SUT exits.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail};

use crate::compare::{Side, arrival_positions, compare, report};
use crate::expected::{
    DeliveryResult, Expected, ExpectedRequest, HttpRecord, OrderingConstraint, RacyRead,
};
use crate::fixtures::build_payload;
use crate::normalize::{FAKE_GITHUB, FAKE_JIRA, FAKE_PROXY, FAKE_WEB, NormalizeCtx, normalize};
use crate::observe::{Fakes, HostView, Observed, RecordedRequest};
use crate::scenario::{Delivery, HttpCall, Scenario, Step};
use crate::sut::{DEFAULT_MAX_WAIT, DEFAULT_SETTLE, RunningSut, Sut, SutEnv, wait_quiescent};
use crate::webhook::{deliver, sign};

/// Injected clock of a scenario without `now`.
pub const DEFAULT_NOW: &str = "2024-01-01T00:00:00Z";

/// How long a SUT whose delivery or HTTP call failed may take to show up as exited.
const EXIT_GRACE: Duration = Duration::from_secs(2);
/// How long after the last trigger's quiet window an exit still counts as an
/// exit during that trigger. Every run waits for it, minus the time the
/// checks after the last trigger take.
const FINAL_EXIT_GRACE: Duration = Duration::from_millis(500);

/// Scenarios the test runner runs at the same time when neither
/// `--test-threads` nor [`JOBS_VAR`] is given. Each run starts a JS SUT
/// container (40 to 90 MiB); the default libtest thread count, one per CPU,
/// starts enough of them to get SUTs OOM-killed in a small Docker VM
/// (2 CPUs, 1.9 GiB).
pub const DEFAULT_JOBS: usize = 4;

/// Environment variable of the scenario test runner that mirrors
/// `cargo xtask record --jobs`.
pub const JOBS_VAR: &str = "MERGEABLE_JOBS";

/// Number of scenarios the test runner runs at the same time, from the value
/// of [`JOBS_VAR`]; [`DEFAULT_JOBS`] when it is unset.
///
/// # Errors
/// Fails when the value is not a positive integer.
pub fn scenario_jobs(value: Option<&str>) -> Result<usize, String> {
    let Some(value) = value else {
        return Ok(DEFAULT_JOBS);
    };
    match value.trim().parse::<usize>() {
        Ok(jobs) if jobs > 0 => Ok(jobs),
        _ => Err(format!(
            "{JOBS_VAR} must be a positive integer, not `{value}`"
        )),
    }
}

/// Whether `id` names a schema example (`_examples/...`): those have no
/// golden and are neither recorded nor run.
#[must_use]
pub fn is_example(id: &str) -> bool {
    id.starts_with("_examples/")
}

/// File name of the port ratchet in the harness directory.
pub const PORT_RATCHET: &str = "port-passing.txt";

/// Whether the ratchet (`harness/port-passing.txt`) lists scenario `id` as one
/// the port must pass. Each line is an exact scenario id, a prefix ending in
/// `/`, or `*` for every scenario; `#` starts a comment and blank lines are
/// ignored.
#[must_use]
pub fn port_listed(id: &str, ratchet: &str) -> bool {
    ratchet
        .lines()
        .map(|line| line.split_once('#').map_or(line, |(entry, _)| entry).trim())
        .filter(|entry| !entry.is_empty())
        .any(|entry| entry == "*" || entry == id || (entry.ends_with('/') && id.starts_with(entry)))
}

/// Runs `scenario` against `sut` and returns the normalized result.
///
/// # Errors
/// Fails when the SUT cannot be started, a fake receives a request nothing
/// answers, the fakes do not go quiet, a delivery or HTTP call fails while
/// the SUT is still running, or the fixture of a delivery cannot be read.
/// Once the SUT has started, the error ends with [`sut_log_tail`].
pub async fn run_scenario(scenario: &Scenario, sut: &impl Sut) -> anyhow::Result<Expected> {
    Ok(run(scenario, sut, None).await?.0)
}

/// [`run_scenario`], and also returns the SUT's output (stdout and stderr).
///
/// # Errors
/// As [`run_scenario`].
pub async fn run_scenario_with_logs(
    scenario: &Scenario,
    sut: &impl Sut,
) -> anyhow::Result<(Expected, String)> {
    run(scenario, sut, None).await
}

/// [`run_scenario`], and afterwards copies the SUT's V8 coverage files into
/// `coverage_dir` (JS SUT only).
///
/// # Errors
/// As [`run_scenario`], or when the coverage files cannot be copied.
pub async fn run_scenario_with_coverage(
    scenario: &Scenario,
    sut: &impl Sut,
    coverage_dir: &Path,
) -> anyhow::Result<Expected> {
    Ok(run(scenario, sut, Some(coverage_dir)).await?.0)
}

/// A harness action the SUT reacts to.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Trigger<'a> {
    Http(&'a HttpCall),
    /// The delivery and its ordinal among the scenario's deliveries.
    Delivery(usize, &'a Delivery),
    /// Milliseconds to advance the SUT's fake clock by.
    Tick(u64),
}

impl Trigger<'_> {
    fn name(&self) -> String {
        match self {
            Self::Http(call) => format!("{} {}", call.method, call.path),
            Self::Delivery(index, delivery) => {
                format!("delivery-{} ({})", index + 1, delivery.event)
            }
            Self::Tick(ms) => format!("tick {ms} ms"),
        }
    }
}

/// The scenario's triggers in order: its `steps`, or the `http` calls that
/// come before the events, every delivery, then the remaining `http` calls.
fn triggers(scenario: &Scenario) -> Vec<Trigger<'_>> {
    if !scenario.steps.is_empty() {
        let mut deliveries = 0;
        return scenario
            .steps
            .iter()
            .map(|step| match step {
                Step::Delivery(delivery) => {
                    deliveries += 1;
                    Trigger::Delivery(deliveries - 1, delivery)
                }
                Step::Tick(ms) => Trigger::Tick(*ms),
                Step::Http(call) => Trigger::Http(call),
            })
            .collect();
    }
    let (before, after): (Vec<&HttpCall>, Vec<&HttpCall>) =
        scenario.http.iter().partition(|call| !call.after_events);
    before
        .into_iter()
        .map(Trigger::Http)
        .chain(
            scenario
                .events
                .iter()
                .enumerate()
                .map(|(index, delivery)| Trigger::Delivery(index, delivery)),
        )
        .chain(after.into_iter().map(Trigger::Http))
        .collect()
}

/// Port of the preload's control server inside the SUT container.
pub const CONTROL_PORT: u16 = 9100;

/// Environment for the preload's scheduler mode, given before the scenario's
/// `env`: set when the scenario turns the scheduler on or ticks the clock.
fn fake_timer_vars(scenario: &Scenario) -> Vec<(String, String)> {
    if scheduler_on(scenario) || scenario.has_ticks() {
        vec![
            (
                "MERGEABLE_TEST_FAKE_TIMERS".to_owned(),
                "scheduler".to_owned(),
            ),
            ("HARNESS_CONTROL_PORT".to_owned(), CONTROL_PORT.to_string()),
        ]
    } else {
        Vec::new()
    }
}

/// Whether the scenario turns mergeable's scheduler on (lib/mergeable.js:80).
fn scheduler_on(scenario: &Scenario) -> bool {
    scenario
        .env
        .get("MERGEABLE_SCHEDULER")
        .is_some_and(|value| value == "true")
}

/// The scenario's `env` with every fake placeholder (`{{fake_github}}`,
/// `{{fake_jira}}`, `{{fake_web}}`, `{{fake_proxy}}`) replaced by that
/// fake's base URL as the SUT sees it.
fn scenario_env(scenario: &Scenario, fakes: &Fakes, view: HostView) -> Vec<(String, String)> {
    let bases = [
        (FAKE_GITHUB, fakes.github.base(view)),
        (FAKE_JIRA, fakes.jira.base(view)),
        (FAKE_WEB, fakes.web.base(view)),
        (FAKE_PROXY, fakes.proxy.base(view)),
    ];
    scenario
        .env
        .iter()
        .map(|(name, value)| {
            let value = bases
                .iter()
                .fold(value.clone(), |value, (placeholder, base)| {
                    value.replace(placeholder, base)
                });
            (name.clone(), value)
        })
        .collect()
}

/// Milliseconds the scenario's ticks advance the clock by in total.
fn tick_total_ms(scenario: &Scenario) -> u64 {
    scenario
        .steps
        .iter()
        .map(|step| match step {
            Step::Tick(ms) => *ms,
            Step::Delivery(_) | Step::Http(_) => 0,
        })
        .sum()
}

/// Runs `scenario` once; returns the normalized result and the SUT's output
/// (stdout and stderr), which ends with the crash report when the SUT exited.
pub(crate) async fn run(
    scenario: &Scenario,
    sut: &impl Sut,
    coverage_dir: Option<&Path>,
) -> anyhow::Result<(Expected, String)> {
    let now = match scenario.now {
        Some(now) => now,
        None => DEFAULT_NOW.parse().context("parsing DEFAULT_NOW")?,
    };
    let fakes = Fakes::start(scenario).await;
    let mut env = SutEnv::for_container(&fakes, &now.to_string())?;
    env.vars.extend(fake_timer_vars(scenario));
    env.vars
        .extend(scenario_env(scenario, &fakes, sut.host_view()));
    env.redis.clone_from(&scenario.redis);
    env.coverage_dir = coverage_dir.map(Path::to_path_buf);
    let running = sut.start(env).await?;
    let (observed, output) = match observe(scenario, sut, &fakes, &running).await {
        Ok(result) => result,
        Err(error) => {
            let logs = running
                .logs()
                .await
                .unwrap_or_else(|error| format!("<logs unavailable: {error:#}>"));
            return Err(anyhow::anyhow!("{error:#}{}", sut_log_tail(&logs)));
        }
    };
    running.stop().await?;
    let mut ctx = NormalizeCtx::new(&fakes, now)?;
    ctx.clock_end = now
        .checked_add(jiff::SignedDuration::from_millis(
            i64::try_from(tick_total_ms(scenario)).context("ticks overflow the clock")?,
        ))
        .context("ticks overflow the clock")?;
    Ok((normalize(observed, &ctx), output))
}

/// Fires the scenario's triggers at the started SUT and collects what the
/// fakes saw; returns the observation and the SUT's output.
async fn observe(
    scenario: &Scenario,
    sut: &impl Sut,
    fakes: &Fakes,
    running: &RunningSut,
) -> anyhow::Result<(Observed, String)> {
    let triggers = triggers(scenario);

    let mut observed = Observed::default();
    let mut exited = settle(fakes, running, "SUT start").await?;
    let mut settled_at = Instant::now();
    let mut crashed_during = exited.map(|_| "SUT start".to_owned());
    let mut last = None;
    for (number, trigger) in triggers.iter().enumerate() {
        if let Some(crash) = &crashed_during {
            bail!(
                "{} comes after the SUT exited during {crash}; a crash must end the scenario",
                trigger.name()
            );
        }
        fakes.begin_trigger(number + 1);
        let before = RecordedSoFar::of(&observed);
        exited = fire(fakes, running, sut, trigger, &mut observed).await?;
        settled_at = Instant::now();
        last = Some((trigger, before));
        if exited.is_some() {
            crashed_during = Some(trigger.name());
        }
    }
    running.verify_relay_accepted().await?;
    if exited.is_none() {
        exited = wait_for_exit(running, settled_at + FINAL_EXIT_GRACE).await?;
        if exited.is_some()
            && let Some((trigger, before)) = last
        {
            mark_exited(trigger, before, &mut observed);
        }
    }
    observed.sut_exited = exited;

    let output = running.logs().await?;
    check_no_panic(&output)?;
    let unmatched = [
        fakes.github.unmatched().await,
        fakes.jira.unmatched().await,
        fakes.web.unmatched().await,
        fakes.proxy.unmatched().await,
    ]
    .concat();
    if !unmatched.is_empty() {
        bail!("requests no stub answers:\n{}", describe(&unmatched));
    }
    let conflicts = fakes.sequence_conflicts();
    if !conflicts.is_empty() {
        bail!(
            "sequenced stubs whose order is a race:\n  {}",
            conflicts.join("\n  ")
        );
    }
    observed.requests = fakes.github.recorded().await;
    observed.jira_requests = fakes.jira.recorded().await;
    observed.web_requests = fakes.web.recorded().await;
    observed.proxy_requests = fakes.proxy.recorded().await;
    Ok((observed, output))
}

/// Lines of the SUT's output a failure message ends with.
pub const LOG_TAIL_LINES: usize = 200;

/// The end of a failure message: the last [`LOG_TAIL_LINES`] lines of the
/// SUT's output (`logs`) under a heading.
#[must_use]
pub fn sut_log_tail(logs: &str) -> String {
    let lines: Vec<&str> = logs.lines().collect();
    let tail = &lines[lines.len().saturating_sub(LOG_TAIL_LINES)..];
    format!(
        "\n\n--- last {} of {} lines of the SUT's logs ---\n{}",
        tail.len(),
        lines.len(),
        tail.join("\n")
    )
}

/// Sends one trigger, records its response and settles. When the SUT exits
/// during the trigger, whether it answered or not, the response is recorded
/// as the `<sut-exited>` marker. Returns the SUT's exit code, if any.
async fn fire(
    fakes: &Fakes,
    running: &RunningSut,
    sut: &impl Sut,
    trigger: &Trigger<'_>,
    observed: &mut Observed,
) -> anyhow::Result<Option<i64>> {
    let name = trigger.name();
    let before = RecordedSoFar::of(observed);
    let answered = match trigger {
        Trigger::Http(call) => http_call(running, call)
            .await
            .map(|record| observed.http.push(record)),
        Trigger::Delivery(index, delivery) => {
            let payload = build_payload(delivery, fakes, sut.host_view())?;
            let id = format!("delivery-{}", index + 1);
            match deliver(running, &id, &delivery.event, &payload).await {
                Ok(result) => {
                    check_not_still_processing(&result).with_context(|| name.clone())?;
                    observed.deliveries.push(result);
                    Ok(())
                }
                Err(error) => Err(error),
            }
        }
        Trigger::Tick(ms) => running.tick(*ms).await,
    };
    if let Err(error) = answered
        && wait_for_exit(running, Instant::now() + EXIT_GRACE)
            .await?
            .is_none()
    {
        return Err(error.context(format!("{name} failed while the SUT is running")));
    }
    let exited = settle(fakes, running, &name).await?;
    if exited.is_some() {
        mark_exited(trigger, before, observed);
    }
    Ok(exited)
}

/// How many HTTP and delivery responses were recorded before a trigger.
#[derive(Debug, Clone, Copy)]
struct RecordedSoFar {
    http: usize,
    deliveries: usize,
}

impl RecordedSoFar {
    fn of(observed: &Observed) -> Self {
        Self {
            http: observed.http.len(),
            deliveries: observed.deliveries.len(),
        }
    }
}

/// Replaces the response of `trigger`, recorded after `before` (if it
/// answered at all), with the `<sut-exited>` marker.
fn mark_exited(trigger: &Trigger<'_>, before: RecordedSoFar, observed: &mut Observed) {
    match trigger {
        Trigger::Http(call) => {
            observed.http.truncate(before.http);
            observed
                .http
                .push(HttpRecord::sut_exited(&call.method, &call.path));
        }
        Trigger::Delivery(..) => {
            observed.deliveries.truncate(before.deliveries);
            observed.deliveries.push(DeliveryResult::sut_exited());
        }
        Trigger::Tick(_) => {}
    }
}

/// Fails on Probot's answer to a delivery whose handlers ran past its 9 s
/// timeout (@octokit/webhooks 12.1.2 answers 202 `still processing`): that
/// is load on the harness host, not app behaviour, and must never be recorded.
fn check_not_still_processing(result: &DeliveryResult) -> anyhow::Result<()> {
    if result.status == 202 && result.body == "still processing\n" {
        bail!(
            "harness error: the SUT answered 202 `still processing`, its handlers ran past Probot's 9 s timeout; the harness host is overloaded, retry with a lower --jobs (MERGEABLE_JOBS for the scenario tests)"
        );
    }
    Ok(())
}

/// Waits until the fakes are quiet after `trigger`, then returns the SUT's exit code, if any.
async fn settle(fakes: &Fakes, sut: &RunningSut, trigger: &str) -> anyhow::Result<Option<i64>> {
    wait_quiescent(fakes, DEFAULT_SETTLE, DEFAULT_MAX_WAIT)
        .await
        .with_context(|| format!("after {trigger}"))?;
    sut.verify_fakes()
        .await
        .with_context(|| format!("after {trigger}"))?;
    sut.exited().await
}

/// The SUT's exit code once it has exited, polling until `deadline`: a SUT
/// that dies while answering is reported as exited slightly later.
async fn wait_for_exit(sut: &RunningSut, deadline: Instant) -> anyhow::Result<Option<i64>> {
    loop {
        let code = sut.exited().await?;
        if code.is_some() || Instant::now() >= deadline {
            return Ok(code);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The headers and body of a harness HTTP call, its body padded to `pad_body_to`; with
/// `sign`, the body's `x-hub-signature-256` under `secret` is added.
#[must_use]
pub fn http_call_parts(call: &HttpCall, secret: &str) -> (Vec<(String, String)>, Vec<u8>) {
    let mut body = call.body.clone().unwrap_or_default().into_bytes();
    if let Some(size) = call.pad_body_to {
        body.resize(size.max(body.len()), b' ');
    }
    let mut headers: Vec<(String, String)> = call
        .headers
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    if call.sign {
        headers.push(("x-hub-signature-256".to_owned(), sign(&body, secret)));
    }
    (headers, body)
}

/// Makes one harness HTTP call and returns its response.
async fn http_call(sut: &RunningSut, call: &HttpCall) -> anyhow::Result<HttpRecord> {
    let (headers, body) = http_call_parts(call, sut.webhook_secret());
    let headers: Vec<(&str, &str)> = headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let response = sut
        .request(&call.method, &call.path, &headers, &body)
        .await?;
    Ok(HttpRecord {
        method: call.method.clone(),
        path: call.path.clone(),
        status: response.status,
        body: response.body,
    })
}

/// Number of recordings of a scenario in which the SUT exits.
pub const CRASH_RUNS: usize = 5;

/// The outcome of recording a scenario.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    /// The golden to write: the first run, carrying the scenario's
    /// `racy_reads` declaration instead of the requests it covers.
    pub golden: Expected,
    /// Every run as observed; each one matches `golden`.
    pub runs: Vec<Expected>,
}

/// Why a scenario could not be recorded.
#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    /// The SUT exited in every run, but the scenario breaks a crash rule
    /// ([`check_crash_rules`]).
    #[error("{reason:#}")]
    CrashRuleRefused {
        /// The broken rule.
        reason: anyhow::Error,
        /// The SUT's output (stdout and stderr) in the first run, ending with
        /// its crash report.
        sut_output: String,
    },
    /// The SUT exited in some runs only.
    #[error("crash is not reproducible: the SUT exited in {exits} of {runs} runs")]
    NotReproducible {
        /// Runs in which the SUT exited.
        exits: usize,
        /// Runs made.
        runs: usize,
    },
    /// The runs differ from the golden built from the first ([`ensure_consistent`]).
    #[error("{0:#}")]
    RunsDiffer(anyhow::Error),
    /// Any other failure: a run failed, `racy_reads` are declared for a SUT
    /// that does not exit, or the declared reads do not fit the runs
    /// ([`golden_from_runs`]).
    #[error("{0:#}")]
    Harness(anyhow::Error),
}

/// Records `scenario` against `sut`.
///
/// Every scenario is run twice. Two surviving runs that agree are the
/// recording. Otherwise (a run exited, or the runs differ) it is run
/// [`CRASH_RUNS`] times in total: the SUT must exit in all runs or in none
/// ("crash is not reproducible" otherwise), a crash must satisfy
/// [`check_crash_rules`], and every run must match the golden built from the
/// first ([`ensure_consistent`]). A crash that shows up only after two equal
/// surviving runs is not detected.
///
/// # Errors
/// A [`RecordError`]: as [`run_scenario`], or when a crash rule is broken,
/// the runs disagree, the crash is not reproducible, or a scenario declares
/// `racy_reads` but its SUT does not exit.
pub async fn record_scenario(
    scenario: &Scenario,
    sut: &impl Sut,
    coverage_dir: Option<&Path>,
) -> Result<Recording, RecordError> {
    record_runs(scenario, |index| {
        run(scenario, sut, if index == 0 { coverage_dir } else { None })
    })
    .await
}

/// [`record_scenario`] with `run_once(n)` making its n-th run (0-based) and
/// returning its result and the SUT's output.
///
/// # Errors
/// As [`record_scenario`].
async fn record_runs<F, Fut>(scenario: &Scenario, mut run_once: F) -> Result<Recording, RecordError>
where
    F: FnMut(usize) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<(Expected, String)>>,
{
    let (first, sut_output) = run_once(0).await.map_err(RecordError::Harness)?;
    let mut runs = vec![first, run_once(1).await.map_err(RecordError::Harness)?.0];
    let stable_survival = runs.iter().all(|run| run.sut_exited.is_none())
        && compare(&runs[0], &runs[1], Side::Reference).is_ok();
    if !stable_survival {
        while runs.len() < CRASH_RUNS {
            runs.push(run_once(runs.len()).await.map_err(RecordError::Harness)?.0);
        }
    }
    let exits = runs.iter().filter(|run| run.sut_exited.is_some()).count();
    if exits > 0 && exits < runs.len() {
        return Err(RecordError::NotReproducible {
            exits,
            runs: runs.len(),
        });
    }
    if exits > 0 {
        check_crash_rules(scenario)
            .map_err(|reason| RecordError::CrashRuleRefused { reason, sut_output })?;
    } else if !scenario.racy_reads.is_empty() {
        return Err(RecordError::Harness(anyhow::anyhow!(
            "racy_reads is only for scenarios in which the SUT exits, and this SUT did not"
        )));
    }
    let golden = golden_from_runs(&runs, &scenario.racy_reads).map_err(RecordError::Harness)?;
    ensure_consistent(&golden, &runs).map_err(RecordError::RunsDiffer)?;
    Ok(Recording { golden, runs })
}

/// The golden of a recording: the first run, with
/// - for each `reads` declaration, only its declared `floor` of copies (the
///   first to arrive) as ordinary requests; later copies are extras the
///   declaration's range covers. Ordering constraints are re-indexed (those on
///   a removed copy are dropped) and the declarations stored;
/// - when the SUT exited and reads are declared, each deterministic copy
///   constrained to arrive before the failing write: the GitHub write (not
///   GET or HEAD) that arrives last in every run.
///
/// # Errors
/// Fails when a run's copies of a declared read are outside
/// `[floor + min, floor + max]`, or the deterministic copies cannot be pinned
/// before the failing write: there is no write, the last write differs
/// between runs, or a deterministic copy did not precede it in every run.
///
/// # Panics
/// When `runs` is empty.
pub fn golden_from_runs(runs: &[Expected], reads: &[RacyRead]) -> anyhow::Result<Expected> {
    for (number, run) in runs.iter().enumerate() {
        for read in reads {
            let copies = run.requests.iter().filter(|r| read.matches(r)).count();
            let (low, high) = (read.floor + read.min, read.floor + read.max);
            if !(low..=high).contains(&copies) {
                bail!(
                    "run {} sent {copies} copies of racy read {} {}; floor {} plus {} to {} extra allows {low} to {high}",
                    number + 1,
                    read.method,
                    read.path,
                    read.floor,
                    read.min,
                    read.max
                );
            }
        }
    }
    let mut golden = runs[0].clone();
    let mut kept_copies = vec![0; reads.len()];
    let mut new_index = Vec::with_capacity(golden.requests.len());
    let mut kept = Vec::new();
    for request in std::mem::take(&mut golden.requests) {
        let extra = reads
            .iter()
            .position(|read| read.matches(&request))
            .is_some_and(|read| {
                kept_copies[read] += 1;
                kept_copies[read] > reads[read].floor
            });
        if extra {
            new_index.push(None);
        } else {
            new_index.push(Some(kept.len()));
            kept.push(request);
        }
    }
    golden.requests = kept;
    golden.ordering = golden
        .ordering
        .iter()
        .filter_map(|constraint| {
            Some(OrderingConstraint {
                before: (*new_index.get(constraint.before)?)?,
                after: (*new_index.get(constraint.after)?)?,
            })
        })
        .collect();
    golden.racy_reads = reads.to_vec();
    if golden.sut_exited.is_some() && !reads.is_empty() {
        derive_write_ordering(&mut golden, runs)?;
    }
    Ok(golden)
}

fn describe_request(request: &ExpectedRequest) -> String {
    format!("{} {}", request.method, request.path)
}

/// Constrains each deterministic copy of a declared racy read in a crash
/// golden to arrive before the failing write: the GitHub write (a request
/// other than GET or HEAD) that arrives last in every run. Positions are those
/// [`arrival_positions`] binds, so a deterministic copy is the first to
/// arrive. Without the constraint, a run sending only the racy extra after the
/// write would pass for the deterministic read before it (gatekeeper decision
/// 3, amended). No other request and no earlier write is constrained: the order
/// between different requests is not compared elsewhere either.
///
/// # Errors
/// Fails when there is no write, the last write differs between runs, or a
/// deterministic copy did not arrive before the failing write in every run.
fn derive_write_ordering(golden: &mut Expected, runs: &[Expected]) -> anyhow::Result<()> {
    let is_write = |request: &ExpectedRequest| !matches!(request.method.as_str(), "GET" | "HEAD");
    let positions: Vec<Vec<Option<usize>>> = runs
        .iter()
        .map(|run| arrival_positions(&golden.requests, &run.requests))
        .collect();
    let last_write = |run: &[Option<usize>]| {
        golden
            .requests
            .iter()
            .enumerate()
            .filter(|(_, request)| is_write(request))
            .max_by_key(|(index, _)| run[*index])
            .map(|(index, _)| index)
    };
    let Some(failing) = last_write(&positions[0]) else {
        bail!(
            "racy reads are declared but the crash has no failing write (no GitHub write request)"
        );
    };
    if let Some(number) = positions
        .iter()
        .position(|run| last_write(run) != Some(failing))
    {
        bail!(
            "the failing write is not the same in every run: {} is the last write of run 1 but not of run {}",
            describe_request(&golden.requests[failing]),
            number + 1
        );
    }
    let deterministic: Vec<usize> = (0..golden.requests.len())
        .filter(|&index| {
            golden
                .racy_reads
                .iter()
                .any(|read| read.matches(&golden.requests[index]))
        })
        .collect();
    for before in deterministic {
        if let Some(number) = positions
            .iter()
            .position(|run| !matches!((run[before], run[failing]), (Some(b), Some(a)) if b < a))
        {
            bail!(
                "the deterministic copy of racy read {} did not arrive before the failing write {} in run {}",
                describe_request(&golden.requests[before]),
                describe_request(&golden.requests[failing]),
                number + 1
            );
        }
        let constraint = OrderingConstraint {
            before,
            after: failing,
        };
        if !golden.ordering.contains(&constraint) {
            golden.ordering.push(constraint);
        }
    }
    Ok(())
}

/// Checks the rules for a scenario whose SUT exits.
///
/// # Errors
/// Fails when a rule is broken.
pub fn check_crash_rules(scenario: &Scenario) -> anyhow::Result<()> {
    if scenario.bugs.is_empty() {
        bail!("the SUT exits in this scenario, so `bugs:` must name the BUGS.md entry it pins");
    }
    if scenario.has_ticks() {
        bail!(
            "the SUT exits in a scenario with a scheduler tick, and a crash is its last trigger: timer work of the tick may still run at the crash"
        );
    }
    let delay_disabled = scenario
        .env
        .get("DISABLE_DELAY")
        .is_some_and(|value| !value.is_empty());
    if scheduler_on(scenario) && !delay_disabled {
        bail!(
            "the SUT exits in a scenario with MERGEABLE_SCHEDULER=true whose first scheduler run waits a random real-time delay (DISABLE_DELAY unset or empty, scheduler/index.js:16): timer work may still run at the crash"
        );
    }
    Ok(())
}

/// Checks that every run of a scenario matches its golden: requests no
/// racy-read declaration covers are identical across runs, and each
/// declared read's count is within its range in every run.
///
/// # Errors
/// Fails naming the runs that differ.
pub fn ensure_consistent(golden: &Expected, runs: &[Expected]) -> anyhow::Result<()> {
    let differences: Vec<String> = runs
        .iter()
        .enumerate()
        .filter_map(|(index, run)| {
            compare(golden, run, Side::Reference)
                .err()
                .map(|mismatches| format!("run {}:\n{}", index + 1, report(&mismatches)))
        })
        .collect();
    if differences.is_empty() {
        Ok(())
    } else {
        bail!(
            "the {} runs of the scenario differ from the golden of run 1:\n{}",
            runs.len(),
            differences.join("\n\n")
        )
    }
}

/// Fails when the SUT's output shows a Rust panic.
fn check_no_panic(logs: &str) -> anyhow::Result<()> {
    match logs.lines().find(|line| line.contains("panicked at ")) {
        Some(line) => bail!("the SUT panicked: {}", line.trim()),
        None => Ok(()),
    }
}

fn describe(requests: &[RecordedRequest]) -> String {
    requests
        .iter()
        .map(|request| format!("  {} {}", request.method, request.path))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::HttpCall;
    use crate::sut::JsSut;

    const REPO: &str = "/repos/shine2lay/MergeableTest";
    const SETTINGS: &str = "version: 1\nmergeable:\n  use_config_from_pull_request: true\n  use_config_cache: false\n  use_org_as_default_config: false\n";

    fn scenario(value: serde_json::Value) -> Scenario {
        serde_json::from_value(value).unwrap()
    }

    fn stub(method: &str, path: &str, status: u16, body: &serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "request": {"method": method, "path": format!("{REPO}{path}")},
            "responses": [{"status": status, "body": body}],
        })
    }

    #[test]
    fn port_listed_matches_ids_prefixes_star_and_comments() {
        let ratchet = "# scenarios the port must pass\n\
                       runtime/ping/\n\
                       \n\
                       filters/author/exact_match  # one scenario\n\
                       #runtime/webhook/\n";
        assert!(port_listed("runtime/ping/ping_returns_pong", ratchet));
        assert!(port_listed("filters/author/exact_match", ratchet));
        assert!(!port_listed("filters/author/exact_match_2", ratchet));
        assert!(!port_listed("filters/author", ratchet));
        assert!(!port_listed("runtime/pings/x", ratchet));
        assert!(!port_listed("runtime/webhook/signed", ratchet));
        assert!(!port_listed("# scenarios the port must pass", ratchet));
        assert!(!port_listed("anything", ""));
        assert!(port_listed("anything/at/all", "# all of them\n*\n"));
    }

    #[test]
    fn log_tail_keeps_the_last_lines_under_a_heading() {
        let logs = (1..=250)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let tail = sut_log_tail(&logs);
        assert!(
            tail.starts_with("\n\n--- last 200 of 250 lines of the SUT's logs ---\nline 51\n"),
            "{tail}"
        );
        assert!(tail.ends_with("\nline 250"), "{tail}");
        assert!(!tail.contains("line 50\n"), "{tail}");
        assert_eq!(
            sut_log_tail("only\n"),
            "\n\n--- last 1 of 1 lines of the SUT's logs ---\nonly"
        );
    }

    fn pr_edited() -> serde_json::Value {
        serde_json::json!({"event": "pull_request", "fixture": "pr.payload"})
    }

    /// A failing comment POST is an unhandled rejection that kills the JS app.
    /// processWorkflow's concurrent `removeErrorComments` GET may or may not be
    /// sent before the exit; [`comment_reads`] declares it. The comments stub
    /// lists no comment, so no old (error) comment is deleted: such DELETEs
    /// would race the exit too.
    fn comment_crash(events: usize, bugs: &[&str]) -> Scenario {
        let config = "version: 2\nmergeable:\n  - when: pull_request.edited\n    validate:\n      - do: title\n        must_include:\n          regex: 'never-in-title'\n    fail:\n      - do: comment\n        payload:\n          body: 'Title is wrong'\n";
        scenario(serde_json::json!({
            "bugs": bugs,
            "files": [
                {"repo": "shine2lay/MergeableTest", "path": ".github/mergeable.yml", "content": config},
                {"repo": "shine2lay/.github", "path": ".github/mergeable.settings.yml", "content": SETTINGS},
            ],
            "stubs": [
                stub("GET", "/pulls/49/files", 200, &serde_json::json!([])),
                stub("GET", "/issues/49/comments", 200, &serde_json::json!([])),
                stub("POST", "/issues/49/comments", 500, &serde_json::json!({"message": "boom"})),
            ],
            "events": vec![pr_edited(); events],
        }))
    }

    /// The racing `removeErrorComments` copy of the comment action's GET
    /// (`comment.js:7`, which stays a deterministic golden request).
    fn comment_reads() -> RacyRead {
        RacyRead {
            method: "GET".into(),
            path: format!("{REPO}/issues/49/comments"),
            query: std::collections::BTreeMap::new(),
            headers: std::collections::BTreeMap::from([
                ("accept".into(), "application/vnd.github.v3+json".into()),
                (
                    "authorization".into(),
                    "token <installation-token:176535>".into(),
                ),
            ]),
            floor: 1,
            min: 0,
            max: 1,
            reason: "floor 1: the comment action's own GET (comment.js:7); extra: processWorkflow.js:162 removeErrorComments -> comment.js:49-56 races the unawaited comment POST (comment.js:65-75)".into(),
        }
    }

    /// `merge` (not awaited by the action) answered 500 on a review event,
    /// which the comment action does not handle: an unhandled rejection with
    /// no concurrent work, so the JS app exits the same way every run.
    fn merge_crash(bugs: &[&str]) -> Scenario {
        let config = "version: 2\nmergeable:\n  - when: pull_request_review.submitted\n    validate:\n      - do: title\n        must_exclude:\n          regex: 'never-in-title'\n    pass:\n      - do: merge\n";
        scenario(serde_json::json!({
            "bugs": bugs,
            "files": [
                {"repo": "shine2lay/MergeableTest", "path": ".github/mergeable.yml", "content": config},
                {"repo": "shine2lay/.github", "path": ".github/mergeable.settings.yml", "content": SETTINGS},
            ],
            "stubs": [
                stub("GET", "/pulls/49/files", 200, &serde_json::json!([])),
                stub("GET", "/pulls/49/merge", 404, &serde_json::json!({"message": "Not Found"})),
                stub("GET", "/pulls/49", 200, &serde_json::json!({"number": 49, "state": "open", "mergeable_state": "clean"})),
                stub("PUT", "/pulls/49/merge", 500, &serde_json::json!({"message": "boom"})),
            ],
            "events": [{
                "event": "pull_request_review",
                "fixture": "pr.payload",
                "patch": {"action": "submitted", "review": {"id": 1, "state": "approved", "user": {"login": "reviewer"}}},
            }],
        }))
    }

    fn result(status: u16) -> Expected {
        Expected {
            requests: Vec::new(),
            jira_requests: Vec::new(),
            web_requests: Vec::new(),
            proxy_requests: Vec::new(),
            deliveries: vec![DeliveryResult {
                status,
                body: "ok".into(),
            }],
            http: Vec::new(),
            ordering: Vec::new(),
            sut_exited: None,
            racy_reads: Vec::new(),
        }
    }

    fn steps_scenario(env: &serde_json::Value, steps: &serde_json::Value) -> Scenario {
        scenario(serde_json::json!({"bugs": ["BUG-X"], "env": env, "steps": steps}))
    }

    #[test]
    fn steps_are_the_triggers_in_their_order() {
        let scenario = steps_scenario(
            &serde_json::json!({}),
            &serde_json::json!([
                {"http": {"method": "GET", "path": "/ping"}},
                {"tick": 2000},
                {"delivery": {"event": "pull_request", "fixture": "pr.payload"}},
                {"tick": 500},
                {"delivery": {"event": "issues", "fixture": "pr.payload"}},
            ]),
        );
        let names: Vec<String> = triggers(&scenario).iter().map(Trigger::name).collect();
        assert_eq!(
            names,
            [
                "GET /ping",
                "tick 2000 ms",
                "delivery-1 (pull_request)",
                "tick 500 ms",
                "delivery-2 (issues)"
            ]
        );
        assert_eq!(tick_total_ms(&scenario), 2500);
    }

    #[test]
    fn legacy_triggers_keep_their_order() {
        let scenario = scenario(serde_json::json!({
            "events": [pr_edited()],
            "http": [
                {"method": "GET", "path": "/after", "after_events": true},
                {"method": "GET", "path": "/before"},
            ],
        }));
        let names: Vec<String> = triggers(&scenario).iter().map(Trigger::name).collect();
        assert_eq!(
            names,
            ["GET /before", "delivery-1 (pull_request)", "GET /after"]
        );
        assert_eq!(tick_total_ms(&scenario), 0);
    }

    #[test]
    fn scheduler_or_ticks_turn_on_the_preload_scheduler_mode() {
        let mode = vec![
            (
                "MERGEABLE_TEST_FAKE_TIMERS".to_owned(),
                "scheduler".to_owned(),
            ),
            ("HARNESS_CONTROL_PORT".to_owned(), CONTROL_PORT.to_string()),
        ];
        let scheduler_on = steps_scenario(
            &serde_json::json!({"MERGEABLE_SCHEDULER": "true"}),
            &serde_json::json!([]),
        );
        assert_eq!(fake_timer_vars(&scheduler_on), mode);
        let ticks = steps_scenario(&serde_json::json!({}), &serde_json::json!([{"tick": 1}]));
        assert_eq!(fake_timer_vars(&ticks), mode);
        for env in [
            serde_json::json!({}),
            serde_json::json!({"MERGEABLE_SCHEDULER": "1"}),
        ] {
            let off = steps_scenario(&env, &serde_json::json!([]));
            assert_eq!(fake_timer_vars(&off), Vec::new());
        }
    }

    #[test]
    fn http_call_sends_its_headers_and_body_and_signs_on_request() {
        let call: HttpCall = serde_json::from_value(serde_json::json!({
            "method": "POST",
            "path": "/api/github/webhooks",
            "headers": {"x-github-event": "ping"},
            "body": "{\"zen\":\"x\"}",
            "sign": true,
        }))
        .unwrap();
        let (headers, body) = http_call_parts(&call, "secret");
        assert_eq!(body, br#"{"zen":"x"}"#);
        assert_eq!(
            headers,
            [
                ("x-github-event".to_owned(), "ping".to_owned()),
                (
                    "x-hub-signature-256".to_owned(),
                    crate::webhook::sign(br#"{"zen":"x"}"#, "secret")
                ),
            ]
        );
        let unsigned = HttpCall {
            sign: false,
            ..call
        };
        assert_eq!(
            http_call_parts(&unsigned, "secret").0,
            [("x-github-event".to_owned(), "ping".to_owned())]
        );
    }

    #[test]
    fn http_call_pads_its_body_before_signing() {
        let call: HttpCall = serde_json::from_value(serde_json::json!({
            "method": "POST",
            "path": "/api/github/webhooks",
            "body": "{}",
            "pad_body_to": 6,
            "sign": true,
        }))
        .unwrap();
        let (headers, body) = http_call_parts(&call, "secret");
        assert_eq!(body, b"{}    ");
        assert_eq!(headers[0].1, crate::webhook::sign(b"{}    ", "secret"));
        let shorter = HttpCall {
            pad_body_to: Some(1),
            ..call
        };
        assert_eq!(http_call_parts(&shorter, "secret").1, b"{}");
    }

    #[test]
    fn crash_with_the_scheduler_needs_no_delay_and_no_ticks() {
        let crash = |env: serde_json::Value, steps: serde_json::Value| {
            check_crash_rules(&steps_scenario(&env, &steps))
        };
        let delivery =
            serde_json::json!([{"delivery": {"event": "pull_request", "fixture": "pr.payload"}}]);
        for disable_delay in ["true", "false", "1"] {
            assert!(
                crash(
                    serde_json::json!({"MERGEABLE_SCHEDULER": "true", "DISABLE_DELAY": disable_delay}),
                    delivery.clone()
                )
                .is_ok(),
                "{disable_delay}"
            );
        }
        for env in [
            serde_json::json!({"MERGEABLE_SCHEDULER": "true"}),
            serde_json::json!({"MERGEABLE_SCHEDULER": "true", "DISABLE_DELAY": ""}),
        ] {
            let error = crash(env, delivery.clone()).unwrap_err().to_string();
            assert!(error.contains("DISABLE_DELAY"), "{error}");
        }
        let error = crash(
            serde_json::json!({"MERGEABLE_SCHEDULER": "true", "DISABLE_DELAY": "true"}),
            serde_json::json!([{"tick": 1000}, {"delivery": {"event": "pull_request", "fixture": "pr.payload"}}]),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("tick"), "{error}");
    }

    fn get(path: &str) -> ExpectedRequest {
        ExpectedRequest {
            method: "GET".into(),
            path: path.into(),
            query: std::collections::BTreeMap::new(),
            headers: std::collections::BTreeMap::new(),
            body: None,
        }
    }

    fn with_requests(paths: &[&str]) -> Expected {
        Expected {
            requests: paths.iter().map(|path| get(path)).collect(),
            ..result(200)
        }
    }

    fn crashed() -> Expected {
        Expected {
            deliveries: vec![DeliveryResult::sut_exited()],
            sut_exited: Some(1),
            ..result(200)
        }
    }

    /// Records `scenario` with runs taken from `sequence` in order; returns
    /// the outcome and how many runs were made.
    async fn record_sequence(
        scenario: &Scenario,
        sequence: &[Expected],
    ) -> (Result<Recording, RecordError>, usize) {
        let made = std::cell::Cell::new(0);
        let outcome = record_runs(scenario, |index| {
            made.set(made.get() + 1);
            let run = sequence[index.min(sequence.len() - 1)].clone();
            async move { Ok((run, format!("output of run {index}"))) }
        })
        .await;
        (outcome, made.get())
    }

    #[tokio::test]
    async fn recording_errors_say_which_rule_refused_the_scenario() {
        let (outcome, _) =
            record_sequence(&comment_crash(1, &["BUG-003"]), &[result(200), crashed()]).await;
        assert!(
            matches!(
                outcome,
                Err(RecordError::NotReproducible { exits: 4, runs: 5 })
            ),
            "{outcome:?}"
        );
        let (outcome, _) = record_sequence(&comment_crash(1, &[]), &[crashed()]).await;
        assert!(
            matches!(
                &outcome,
                Err(RecordError::CrashRuleRefused { sut_output, .. }) if sut_output == "output of run 0"
            ),
            "{outcome:?}"
        );
        let (outcome, _) =
            record_sequence(&comment_crash(1, &[]), &[result(200), result(500)]).await;
        assert!(
            matches!(outcome, Err(RecordError::RunsDiffer(_))),
            "{outcome:?}"
        );
        let outcome = record_runs(&comment_crash(1, &[]), |_| async {
            Err(anyhow::anyhow!("quiescence timeout"))
        })
        .await;
        assert!(
            matches!(outcome, Err(RecordError::Harness(_))),
            "{outcome:?}"
        );
        let mut declared = comment_crash(1, &["BUG-003"]);
        declared.racy_reads = vec![comment_reads()];
        let (outcome, _) = record_sequence(&declared, &[result(200), result(200)]).await;
        assert!(
            matches!(outcome, Err(RecordError::Harness(_))),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn stable_survival_is_recorded_from_two_runs() {
        let (outcome, made) =
            record_sequence(&comment_crash(1, &[]), &[result(200), result(200)]).await;
        let recording = outcome.unwrap();
        assert_eq!(made, 2);
        assert_eq!(recording.runs, [result(200), result(200)]);
        assert_eq!(recording.golden, result(200));
    }

    #[tokio::test]
    async fn crash_in_only_some_runs_is_not_reproducible() {
        let survive_then_crash = [result(200), crashed()];
        let crash_then_survive = [crashed(), crashed(), result(200)];
        for sequence in [&survive_then_crash[..], &crash_then_survive[..]] {
            let (outcome, made) = record_sequence(&comment_crash(1, &["BUG-003"]), sequence).await;
            let error = format!("{:#}", outcome.unwrap_err());
            assert!(error.contains("crash is not reproducible"), "{error}");
            assert_eq!(made, CRASH_RUNS);
        }
    }

    #[tokio::test]
    async fn surviving_first_run_with_crashing_second_takes_the_crash_path() {
        let (outcome, made) =
            record_sequence(&comment_crash(1, &[]), &[result(200), crashed()]).await;
        let error = format!("{:#}", outcome.unwrap_err());
        assert_eq!(made, CRASH_RUNS);
        assert!(error.contains("crash is not reproducible"), "{error}");
        assert!(error.contains("4 of 5"), "{error}");
    }

    #[tokio::test]
    async fn crash_in_every_run_follows_the_crash_rules() {
        let (outcome, made) = record_sequence(&comment_crash(1, &[]), &[crashed()]).await;
        assert!(format!("{:#}", outcome.unwrap_err()).contains("bugs:"));
        assert_eq!(made, CRASH_RUNS);
        let (outcome, made) = record_sequence(&comment_crash(1, &["BUG-003"]), &[crashed()]).await;
        assert_eq!(outcome.unwrap().runs.len(), CRASH_RUNS);
        assert_eq!(made, CRASH_RUNS);
    }

    #[tokio::test]
    async fn differing_surviving_runs_are_refused_after_all_runs() {
        let (outcome, made) =
            record_sequence(&comment_crash(1, &[]), &[result(200), result(500)]).await;
        let error = format!("{:#}", outcome.unwrap_err());
        assert_eq!(made, CRASH_RUNS);
        assert!(error.contains("run 2:"), "{error}");
    }

    #[tokio::test]
    async fn fake_placeholders_in_env_values_are_replaced() {
        let scenario = steps_scenario(
            &serde_json::json!({
                "WEBHOOK_PROXY_URL": "{{fake_proxy}}/mergeable",
                "BOTH": "{{fake_github}} {{fake_jira}} {{fake_web}}",
                "PLAIN": "value",
            }),
            &serde_json::json!([]),
        );
        let fakes = Fakes::start(&scenario).await;
        for view in [HostView::Container, HostView::Local] {
            let env: std::collections::BTreeMap<String, String> =
                scenario_env(&scenario, &fakes, view).into_iter().collect();
            assert_eq!(
                env["WEBHOOK_PROXY_URL"],
                format!("{}/mergeable", fakes.proxy.base(view))
            );
            assert_eq!(
                env["BOTH"],
                format!(
                    "{} {} {}",
                    fakes.github.base(view),
                    fakes.jira.base(view),
                    fakes.web.base(view)
                )
            );
            assert_eq!(env["PLAIN"], "value");
        }
        assert_eq!(fakes.proxy.base(HostView::Container), "http://relay:8083");
    }

    #[test]
    fn scenario_jobs_default_and_reject_non_positive_values() {
        assert_eq!(scenario_jobs(None), Ok(DEFAULT_JOBS));
        assert_eq!(scenario_jobs(Some("2")), Ok(2));
        for bad in ["0", "-1", "", "four"] {
            let error = scenario_jobs(Some(bad)).unwrap_err();
            assert!(error.contains(JOBS_VAR), "{error}");
        }
    }

    #[test]
    fn still_processing_answer_is_a_harness_error() {
        let slow = DeliveryResult {
            status: 202,
            body: "still processing\n".into(),
        };
        let error = check_not_still_processing(&slow).unwrap_err().to_string();
        assert!(error.contains("--jobs") && error.contains("9 s"), "{error}");
        for fine in [
            DeliveryResult {
                status: 200,
                body: "ok\n".into(),
            },
            DeliveryResult {
                status: 202,
                body: "accepted".into(),
            },
            DeliveryResult::sut_exited(),
        ] {
            assert!(check_not_still_processing(&fine).is_ok(), "{fine:?}");
        }
    }

    #[test]
    fn examples_are_recognised_by_id_prefix() {
        assert!(is_example("_examples/minimal"));
        assert!(!is_example("e2e/_examples/minimal"));
        assert!(!is_example("e2e/smoke_title"));
    }

    #[test]
    fn rust_panic_in_logs_fails_the_run() {
        let panic =
            "thread 'tokio-runtime-worker' panicked at src/handler.rs:12:5:\nindex out of bounds";
        let error = check_no_panic(panic).unwrap_err().to_string();
        assert!(error.contains("panicked at src/handler.rs"), "{error}");
        for ordinary in [
            "",
            "TypeError: Cannot read properties of undefined (reading 'x')\n    at validate (/app/lib/a.js:1:2)",
            "ERROR: the request panicked the server",
            "Error: panicked",
        ] {
            assert!(check_no_panic(ordinary).is_ok(), "{ordinary}");
        }
    }

    #[test]
    fn crash_scenario_must_name_a_bug() {
        let error = check_crash_rules(&comment_crash(1, &[]))
            .unwrap_err()
            .to_string();
        assert!(error.contains("bugs:"), "{error}");
        assert!(check_crash_rules(&comment_crash(1, &["BUG-003"])).is_ok());
    }

    #[test]
    fn identical_runs_pass_and_a_differing_run_is_named() {
        let golden = result(200);
        assert!(ensure_consistent(&golden, &[result(200), result(200), result(200)]).is_ok());
        let error = format!(
            "{:#}",
            ensure_consistent(
                &golden,
                &[result(200), result(200), result(500), result(200)]
            )
            .unwrap_err()
        );
        assert!(error.contains("run 3"), "{error}");
        assert!(
            !error.contains("\nrun 2:") && !error.contains("\nrun 1:"),
            "{error}"
        );
        assert!(error.contains("500"), "{error}");
    }

    #[tokio::test]
    #[ignore = "needs docker"]
    async fn crashing_scenario_still_leaves_coverage_files() {
        let dir = std::env::temp_dir().join(format!("mh-crash-cov-{}", crate::docker::run_id()));
        let result = run_scenario_with_coverage(&merge_crash(&["BUG-003"]), &JsSut, &dir).await;
        let files = std::fs::read_dir(&dir).map_or(0, |entries| {
            entries
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .count()
        });
        let _ = std::fs::remove_dir_all(&dir);
        let observed = result.unwrap();
        assert_eq!(observed.deliveries, [DeliveryResult::sut_exited()]);
        assert!(files > 0, "no V8 coverage files from the crashed SUT");
    }

    fn req(method: &str, path: &str) -> ExpectedRequest {
        ExpectedRequest {
            method: method.into(),
            ..get(path)
        }
    }

    const C: &str = "/c";

    /// `GET /c` with no headers, as [`req`] builds it.
    fn c_read(floor: usize, min: usize, max: usize) -> RacyRead {
        RacyRead {
            method: "GET".into(),
            path: C.into(),
            query: std::collections::BTreeMap::new(),
            headers: std::collections::BTreeMap::new(),
            floor,
            min,
            max,
            reason: "x.js:1".into(),
        }
    }

    fn crash_run(requests: &[(&str, &str)]) -> Expected {
        Expected {
            requests: requests.iter().map(|(m, p)| req(m, p)).collect(),
            ..crashed()
        }
    }

    fn paths(run: &Expected) -> Vec<String> {
        run.requests
            .iter()
            .map(|r| format!("{} {}", r.method, r.path))
            .collect()
    }

    #[test]
    fn golden_keeps_the_declared_floor_of_a_racy_read() {
        let runs = [
            crash_run(&[("GET", "/a"), ("GET", C), ("POST", C)]),
            crash_run(&[("GET", "/a"), ("GET", C), ("POST", C), ("GET", C)]),
            crash_run(&[("GET", "/a"), ("GET", C), ("GET", C), ("POST", C)]),
        ];
        let golden = golden_from_runs(&runs, &[c_read(1, 0, 1)]).unwrap();
        assert_eq!(paths(&golden), ["GET /a", "GET /c", "POST /c"]);
        assert_eq!(golden.racy_reads, [c_read(1, 0, 1)]);
        assert!(ensure_consistent(&golden, &runs).is_ok());

        let always_extra = [runs[1].clone(), runs[2].clone()];
        let golden = golden_from_runs(&always_extra, &[c_read(1, 0, 1)]).unwrap();
        assert_eq!(paths(&golden), ["GET /a", "GET /c", "POST /c"]);
        assert!(ensure_consistent(&golden, &runs[..1]).is_ok());
    }

    #[test]
    fn golden_floor_may_be_zero() {
        let runs = [
            crash_run(&[("GET", "/a"), ("POST", C)]),
            crash_run(&[("GET", "/a"), ("POST", C), ("GET", C)]),
        ];
        let golden = golden_from_runs(&runs, &[c_read(0, 0, 1)]).unwrap();
        assert_eq!(paths(&golden), ["GET /a", "POST /c"]);
        assert!(ensure_consistent(&golden, &runs).is_ok());
    }

    #[test]
    fn copies_outside_floor_plus_range_are_refused() {
        for (requests, count) in [
            (&[("GET", "/a"), ("POST", C)][..], 0),
            (&[("GET", C), ("POST", C), ("GET", C), ("GET", C)][..], 3),
        ] {
            let runs = [crash_run(&[("GET", C), ("POST", C)]), crash_run(requests)];
            let error = format!(
                "{:#}",
                golden_from_runs(&runs, &[c_read(1, 0, 1)]).unwrap_err()
            );
            assert!(
                error.contains("run 2")
                    && error.contains(&format!("{count} copies"))
                    && error.contains("1 to 2"),
                "{error}"
            );
        }
    }

    #[test]
    fn crash_golden_orders_deterministic_racy_copies_before_the_failing_write_only() {
        let runs = [
            crash_run(&[
                ("GET", "/a"),
                ("GET", C),
                ("PATCH", "/w"),
                ("POST", C),
                ("GET", C),
            ]),
            crash_run(&[("GET", C), ("GET", "/a"), ("PATCH", "/w"), ("POST", C)]),
        ];
        let golden = golden_from_runs(&runs, &[c_read(1, 0, 1)]).unwrap();
        assert_eq!(paths(&golden), ["GET /a", "GET /c", "PATCH /w", "POST /c"]);
        let order = |before, after| OrderingConstraint { before, after };
        assert_eq!(golden.ordering, [order(1, 3)]);

        let no_racy = [
            crash_run(&[("GET", "/a"), ("POST", C)]),
            crash_run(&[("POST", C), ("GET", "/a")]),
        ];
        assert_eq!(golden_from_runs(&no_racy, &[]).unwrap().ordering, []);
        let surviving = [with_requests(&["/a", C]), with_requests(&["/a", C])].map(|mut run| {
            run.requests.push(req("POST", C));
            run
        });
        assert_eq!(
            golden_from_runs(&surviving, &[c_read(1, 0, 0)])
                .unwrap()
                .ordering,
            []
        );
    }

    #[test]
    fn deterministic_copy_not_before_the_failing_write_in_every_run_is_refused() {
        let runs = [
            crash_run(&[("GET", C), ("POST", C)]),
            crash_run(&[("POST", C), ("GET", C)]),
        ];
        let error = format!(
            "{:#}",
            golden_from_runs(&runs, &[c_read(1, 0, 1)]).unwrap_err()
        );
        assert!(
            error.contains("run 2") && error.contains("GET /c") && error.contains("POST /c"),
            "{error}"
        );
    }

    #[test]
    fn failing_write_must_be_the_last_write_in_every_run() {
        let runs = [
            crash_run(&[("GET", C), ("PATCH", "/w"), ("POST", C)]),
            crash_run(&[("GET", C), ("POST", C), ("PATCH", "/w")]),
        ];
        let error = format!(
            "{:#}",
            golden_from_runs(&runs, &[c_read(1, 0, 1)]).unwrap_err()
        );
        assert!(error.contains("failing write"), "{error}");
        let no_write = [crash_run(&[("GET", C)]), crash_run(&[("GET", C)])];
        let error = format!(
            "{:#}",
            golden_from_runs(&no_write, &[c_read(1, 0, 1)]).unwrap_err()
        );
        assert!(error.contains("failing write"), "{error}");
    }

    #[test]
    fn undeclared_variation_across_runs_is_refused() {
        let runs = [
            crash_run(&[("GET", "/a"), ("GET", C), ("POST", C)]),
            crash_run(&[("GET", "/a"), ("GET", C), ("POST", C), ("GET", C)]),
        ];
        let golden = golden_from_runs(&runs, &[]).unwrap();
        let error = format!("{:#}", ensure_consistent(&golden, &runs).unwrap_err());
        assert!(
            error.contains("run 2") && error.contains("extra GitHub request GET"),
            "{error}"
        );

        let golden = golden_from_runs(&runs, &[c_read(1, 0, 1)]).unwrap();
        let three = crash_run(&[
            ("GET", "/a"),
            ("GET", C),
            ("POST", C),
            ("GET", C),
            ("GET", C),
        ]);
        let error = format!("{:#}", ensure_consistent(&golden, &[three]).unwrap_err());
        assert!(
            error.contains("racy read GET") && error.contains("got 2"),
            "{error}"
        );
    }

    #[tokio::test]
    #[ignore = "needs docker"]
    async fn deterministic_crash_is_recorded_as_marker_identically_across_five_runs() {
        let recording = record_scenario(&merge_crash(&["BUG-003"]), &JsSut, None)
            .await
            .unwrap();
        let runs = &recording.runs;
        assert_eq!(runs.len(), CRASH_RUNS);
        assert_eq!(recording.golden.requests, runs[0].requests);
        for run in runs {
            assert_eq!(run.deliveries, [DeliveryResult::sut_exited()]);
            assert!(
                run.sut_exited.is_some_and(|code| code != 0),
                "{:?}",
                run.sut_exited
            );
            assert_eq!(run, &runs[0]);
        }
    }

    #[tokio::test]
    #[ignore = "needs docker"]
    async fn racy_comment_crash_records_with_declared_reads() {
        let mut scenario = comment_crash(1, &["BUG-003"]);
        scenario.racy_reads = vec![comment_reads()];
        let recording = record_scenario(&scenario, &JsSut, None).await.unwrap();
        let comments = format!("{REPO}/issues/49/comments");
        let counts: Vec<usize> = recording
            .runs
            .iter()
            .map(|run| {
                run.requests
                    .iter()
                    .filter(|r| r.method == "GET" && r.path == comments)
                    .count()
            })
            .collect();
        eprintln!("comment GETs per run: {counts:?}");
        assert_eq!(recording.golden.racy_reads, [comment_reads()]);
        let golden = &recording.golden;
        let get = golden
            .requests
            .iter()
            .position(|r| r.path == comments && r.method == "GET");
        let post = golden
            .requests
            .iter()
            .position(|r| r.path == comments && r.method == "POST");
        let (Some(get), Some(post)) = (get, post) else {
            panic!("golden lacks the deterministic GET or the POST: {golden:?}");
        };
        assert_eq!(
            golden
                .requests
                .iter()
                .filter(|r| r.path == comments && r.method == "GET")
                .count(),
            1
        );
        assert!(golden.ordering.contains(&OrderingConstraint {
            before: get,
            after: post
        }));
        assert_eq!(recording.golden.deliveries, [DeliveryResult::sut_exited()]);
    }

    #[tokio::test]
    #[ignore = "needs docker"]
    async fn racy_reads_without_a_crash_are_refused() {
        let mut scenario = merge_crash(&["BUG-003"]);
        scenario.stubs.pop();
        scenario.stubs.push(
            serde_json::from_value(stub(
                "PUT",
                "/pulls/49/merge",
                200,
                &serde_json::json!({"merged": true}),
            ))
            .unwrap(),
        );
        scenario.racy_reads = vec![comment_reads()];
        let error = format!(
            "{:#}",
            record_scenario(&scenario, &JsSut, None).await.unwrap_err()
        );
        assert!(
            error.contains("racy_reads is only for scenarios in which the SUT exits"),
            "{error}"
        );
    }

    /// The JS SUT, killed `after` its start returned.
    struct KilledAfter(Duration);

    impl Sut for KilledAfter {
        async fn start(&self, env: SutEnv) -> anyhow::Result<RunningSut> {
            let running = JsSut.start(env).await?;
            let name = running
                .sut_container()
                .context("SUT container")?
                .name()
                .to_owned();
            let after = self.0;
            tokio::spawn(async move {
                tokio::time::sleep(after).await;
                let _ = crate::docker::docker(&["kill", &name]).await;
            });
            Ok(running)
        }

        fn host_view(&self) -> HostView {
            JsSut.host_view()
        }
    }

    #[tokio::test]
    #[ignore = "needs docker"]
    async fn exit_after_the_last_quiet_window_marks_the_last_trigger() {
        let scenario = scenario(serde_json::json!({
            "http": [{"method": "GET", "path": "/ping"}],
        }));
        // The run settles after its start and after the ping, two quiet
        // windows plus the checks after each: about 1 s after the start, at
        // least 0.8 s. A kill landing in an earlier wait is marked the same way.
        let observed = run_scenario(&scenario, &KilledAfter(Duration::from_millis(1100)))
            .await
            .unwrap();
        assert_eq!(observed.http, [HttpRecord::sut_exited("GET", "/ping")]);
        assert!(observed.sut_exited.is_some(), "{:?}", observed.sut_exited);
    }

    #[tokio::test]
    #[ignore = "needs docker"]
    async fn trigger_after_a_crash_fails_the_run() {
        let error = format!(
            "{:#}",
            run_scenario(&comment_crash(2, &["BUG-003"]), &JsSut)
                .await
                .unwrap_err()
        );
        assert!(error.contains("after the SUT exited"), "{error}");
    }

    #[tokio::test]
    #[ignore = "needs docker"]
    async fn unmatched_request_fails_the_run_naming_it() {
        let scenario = scenario(serde_json::json!({"events": [pr_edited()]}));
        let error = format!("{:#}", run_scenario(&scenario, &JsSut).await.unwrap_err());
        assert!(error.contains("requests no stub answers"), "{error}");
        assert!(
            error
                .contains("GET /repos/shine2lay/.github/contents/.github%2Fmergeable.settings.yml"),
            "{error}"
        );
    }
}
