//! Runs one scenario end-to-end against a SUT and normalizes what it did.
//!
//! Order of a run: start the fakes and the SUT, wait until the startup
//! traffic is over, then fire the triggers: the `http` calls that come before
//! the events, every delivery, then the remaining `http` calls. After each
//! trigger the run waits until the fakes are quiet (a quiescence timeout
//! fails the run) and checks whether the SUT has exited.
//!
//! The SUT is started with [`SutEnv::for_js`] and the scenario's `env` on top.
//!
//! A run fails when
//! - a fake received a request nothing answers;
//! - a stub with differing responses served two of them within one trigger
//!   (concurrent requests of a trigger make the assignment a race);
//! - the SUT's output contains `panicked at ` (a Rust panic);
//! - a delivery or HTTP call fails while the SUT is still running;
//! - any trigger follows the one during which the SUT exited.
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
//! - no timer-driven work can still be running at the crash: every earlier
//!   trigger reached quiescence (guaranteed, a timeout fails the run) and the
//!   scheduler is off (`MERGEABLE_SCHEDULER` is not `true`).
//!
//! `racy_reads` may only be declared by scenarios in which the SUT exits.
//!
//! Rejecting every crashing scenario with `MERGEABLE_SCHEDULER=true` is
//! stricter than the rule (reject a crash after a scheduler tick): ticks are
//! not triggers of this harness yet. It is a known coverage gap, not the policy.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail};

use crate::compare::{Side, arrival_positions, compare, report};
use crate::expected::{
    DeliveryResult, Expected, ExpectedRequest, HttpRecord, OrderingConstraint, RacyRead,
};
use crate::fixtures::build_payload;
use crate::normalize::{NormalizeCtx, normalize};
use crate::observe::{Fakes, Observed, RecordedRequest};
use crate::scenario::{Delivery, HttpCall, Scenario};
use crate::sut::{DEFAULT_MAX_WAIT, DEFAULT_SETTLE, RunningSut, Sut, SutEnv, wait_quiescent};
use crate::webhook::deliver;

/// Injected clock of a scenario without `now`.
pub const DEFAULT_NOW: &str = "2024-01-01T00:00:00Z";

/// How long a SUT whose delivery or HTTP call failed may take to show up as exited.
const EXIT_GRACE: Duration = Duration::from_secs(2);

/// Whether `id` names a schema example (`_examples/...`): those have no
/// golden and are neither recorded nor run.
#[must_use]
pub fn is_example(id: &str) -> bool {
    id.starts_with("_examples/")
}

/// Runs `scenario` against `sut` and returns the normalized result.
///
/// # Errors
/// Fails when the SUT cannot be started, a fake receives a request nothing
/// answers, the fakes do not go quiet, a delivery or HTTP call fails while
/// the SUT is still running, or the fixture of a delivery cannot be read.
pub async fn run_scenario(scenario: &Scenario, sut: &impl Sut) -> anyhow::Result<Expected> {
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
    run(scenario, sut, Some(coverage_dir)).await
}

/// A harness action the SUT reacts to.
enum Trigger<'a> {
    Http(&'a HttpCall),
    Delivery(usize, &'a Delivery),
}

impl Trigger<'_> {
    fn name(&self) -> String {
        match self {
            Self::Http(call) => format!("{} {}", call.method, call.path),
            Self::Delivery(index, delivery) => {
                format!("delivery-{} ({})", index + 1, delivery.event)
            }
        }
    }
}

async fn run(
    scenario: &Scenario,
    sut: &impl Sut,
    coverage_dir: Option<&Path>,
) -> anyhow::Result<Expected> {
    let now = match scenario.now {
        Some(now) => now,
        None => DEFAULT_NOW.parse().context("parsing DEFAULT_NOW")?,
    };
    let fakes = Fakes::start(scenario).await;
    let mut env = SutEnv::for_js(&fakes, &now.to_string())?;
    env.vars.extend(scenario.env.clone());
    env.coverage_dir = coverage_dir.map(Path::to_path_buf);
    let running = sut.start(env).await?;

    let (before, after): (Vec<&HttpCall>, Vec<&HttpCall>) =
        scenario.http.iter().partition(|call| !call.after_events);
    let triggers: Vec<Trigger<'_>> = before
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
        .collect();

    let mut observed = Observed::default();
    let mut exited = settle(&fakes, &running, "SUT start").await?;
    let mut crashed_during = exited.map(|_| "SUT start".to_owned());
    for (number, trigger) in triggers.iter().enumerate() {
        if let Some(crash) = &crashed_during {
            bail!(
                "{} comes after the SUT exited during {crash}; a crash must end the scenario",
                trigger.name()
            );
        }
        fakes.begin_trigger(number + 1);
        exited = fire(&fakes, &running, sut, trigger, &mut observed).await?;
        if exited.is_some() {
            crashed_during = Some(trigger.name());
        }
    }
    observed.sut_exited = exited;

    check_no_panic(&running.logs().await?)?;
    let unmatched = [
        fakes.github.unmatched().await,
        fakes.jira.unmatched().await,
        fakes.web.unmatched().await,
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
    running.stop().await?;
    Ok(normalize(observed, &NormalizeCtx::new(&fakes, now)?))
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
    let (http_before, deliveries_before) = (observed.http.len(), observed.deliveries.len());
    let answered = match trigger {
        Trigger::Http(call) => http_call(running, call)
            .await
            .map(|record| observed.http.push(record)),
        Trigger::Delivery(index, delivery) => {
            let payload = build_payload(delivery, fakes, sut.host_view())?;
            let id = format!("delivery-{}", index + 1);
            deliver(running, &id, &delivery.event, &payload)
                .await
                .map(|result| observed.deliveries.push(result))
        }
    };
    if let Err(error) = answered
        && wait_for_exit(running).await?.is_none()
    {
        return Err(error.context(format!("{name} failed while the SUT is running")));
    }
    let exited = settle(fakes, running, &name).await?;
    if exited.is_some() {
        match trigger {
            Trigger::Http(call) => {
                observed.http.truncate(http_before);
                observed
                    .http
                    .push(HttpRecord::sut_exited(&call.method, &call.path));
            }
            Trigger::Delivery(..) => {
                observed.deliveries.truncate(deliveries_before);
                observed.deliveries.push(DeliveryResult::sut_exited());
            }
        }
    }
    Ok(exited)
}

/// Waits until the fakes are quiet after `trigger`, then returns the SUT's exit code, if any.
async fn settle(fakes: &Fakes, sut: &RunningSut, trigger: &str) -> anyhow::Result<Option<i64>> {
    wait_quiescent(fakes, DEFAULT_SETTLE, DEFAULT_MAX_WAIT)
        .await
        .with_context(|| format!("after {trigger}"))?;
    sut.exited().await
}

/// The SUT's exit code once it has exited, polling up to [`EXIT_GRACE`]:
/// a SUT that dies while answering is reported as exited slightly later.
async fn wait_for_exit(sut: &RunningSut) -> anyhow::Result<Option<i64>> {
    let deadline = Instant::now() + EXIT_GRACE;
    loop {
        let code = sut.exited().await?;
        if code.is_some() || Instant::now() >= deadline {
            return Ok(code);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Makes one harness HTTP call and returns its response.
async fn http_call(sut: &RunningSut, call: &HttpCall) -> anyhow::Result<HttpRecord> {
    let method = reqwest::Method::from_bytes(call.method.as_bytes())
        .with_context(|| format!("invalid HTTP method {}", call.method))?;
    let response = reqwest::Client::new()
        .request(method, format!("{}{}", sut.base_url, call.path))
        .timeout(DEFAULT_MAX_WAIT)
        .send()
        .await?;
    let status = response.status().as_u16();
    let body = response
        .text()
        .await
        .context("reading HTTP call response")?;
    Ok(HttpRecord {
        method: call.method.clone(),
        path: call.path.clone(),
        status,
        body,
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
/// As [`run_scenario`], or when a crash rule is broken, the runs disagree,
/// the crash is not reproducible, or a scenario declares `racy_reads` but its
/// SUT does not exit.
pub async fn record_scenario(
    scenario: &Scenario,
    sut: &impl Sut,
    coverage_dir: Option<&Path>,
) -> anyhow::Result<Recording> {
    record_runs(scenario, |index| {
        run(scenario, sut, if index == 0 { coverage_dir } else { None })
    })
    .await
}

/// [`record_scenario`] with `run_once(n)` making its n-th run (0-based).
///
/// # Errors
/// As [`record_scenario`].
async fn record_runs<F, Fut>(scenario: &Scenario, mut run_once: F) -> anyhow::Result<Recording>
where
    F: FnMut(usize) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<Expected>>,
{
    let mut runs = vec![run_once(0).await?, run_once(1).await?];
    let stable_survival = runs.iter().all(|run| run.sut_exited.is_none())
        && compare(&runs[0], &runs[1], Side::Reference).is_ok();
    if !stable_survival {
        while runs.len() < CRASH_RUNS {
            runs.push(run_once(runs.len()).await?);
        }
    }
    let exits = runs.iter().filter(|run| run.sut_exited.is_some()).count();
    if exits > 0 && exits < runs.len() {
        bail!(
            "crash is not reproducible: the SUT exited in {exits} of {} runs",
            runs.len()
        );
    }
    if exits > 0 {
        check_crash_rules(scenario)?;
    } else if !scenario.racy_reads.is_empty() {
        bail!("racy_reads is only for scenarios in which the SUT exits, and this SUT did not");
    }
    let golden = golden_from_runs(&runs, &scenario.racy_reads)?;
    ensure_consistent(&golden, &runs)?;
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
    if scenario
        .env
        .get("MERGEABLE_SCHEDULER")
        .is_some_and(|value| value == "true")
    {
        bail!(
            "the SUT exits in a scenario with MERGEABLE_SCHEDULER=true: scheduler work may still run at the crash"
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
            "the {} runs of a scenario in which the SUT exits differ from the golden of run 1:\n{}",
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
    fn crash_scenario_must_not_run_the_scheduler() {
        let mut scenario = comment_crash(1, &["BUG-003"]);
        scenario
            .env
            .insert("MERGEABLE_SCHEDULER".into(), "true".into());
        let error = check_crash_rules(&scenario).unwrap_err().to_string();
        assert!(error.contains("MERGEABLE_SCHEDULER"), "{error}");
        scenario
            .env
            .insert("MERGEABLE_SCHEDULER".into(), "false".into());
        assert!(check_crash_rules(&scenario).is_ok());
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
    ) -> (anyhow::Result<Recording>, usize) {
        let made = std::cell::Cell::new(0);
        let outcome = record_runs(scenario, |index| {
            made.set(made.get() + 1);
            let run = sequence[index.min(sequence.len() - 1)].clone();
            async move { Ok(run) }
        })
        .await;
        (outcome, made.get())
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
