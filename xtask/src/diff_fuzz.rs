//! `cargo xtask diff-fuzz`: differential fuzzing of two SUTs (design section
//! 5.5, item 5).
//!
//! Each of `--jobs` workers generates scenarios with
//! [`harness::fuzz::scenario_strategy`], seeded from `--seed` and the worker's
//! number, until `--duration` is up. A case is recorded against SUT A as
//! `cargo xtask record` records a scenario, then run once against SUT B and
//! compared with SUT A's golden. Each case ends as
//! - agreement;
//! - refusal: SUT A crashes and the crash rules refuse the case (it names no
//!   bug, `harness::run::RecordError::CrashRuleRefused`), counted by reason;
//! - harness error: the case does not load (a generator bug) or SUT A's run
//!   fails (a request no stub answers, a quiescence timeout, ...);
//! - mismatch: SUT B differs from the golden, SUT B's run fails, or SUT A's
//!   own runs disagree. A mismatch is shrunk to the simplest case that still
//!   mismatches and written to `<out>/<hash>.yml` without `expected`.
//!
//! The log (stderr) names the seed, so a run can be repeated.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use harness::compare::{Side, compare, report};
use harness::expected::Expected;
use harness::fuzz::{case_file, render, runner, scenario_strategy, shrink};
use harness::run::{RecordError, Recording, record_scenario, run_scenario};
use harness::scenario::{Scenario, parse};
use harness::sut::JsSut;
use proptest::strategy::{Strategy as _, ValueTree as _};

/// A system under test.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum SutKind {
    /// The reference app in Docker.
    Js,
    /// The Rust port (phase 2).
    Rust,
}

/// Options of `cargo xtask diff-fuzz`.
#[derive(clap::Args)]
pub struct Args {
    /// How long to generate new cases, e.g. `30m`, `90s` or `1h`.
    #[arg(long, value_parser = parse_duration)]
    duration: Duration,
    /// The SUT whose recording is the golden.
    #[arg(long, value_enum)]
    sut_a: SutKind,
    /// The SUT compared with SUT A's golden.
    #[arg(long, value_enum)]
    sut_b: SutKind,
    /// Number of cases run at the same time.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u16).range(1..))]
    jobs: u16,
    /// Seed of the generators; taken from the clock when absent.
    #[arg(long)]
    seed: Option<u64>,
    /// Most cases run while shrinking one mismatch.
    #[arg(long, default_value_t = 16)]
    shrink_runs: usize,
    /// Directory for mismatching cases [default: harness/scenarios/fuzz].
    #[arg(long, value_name = "DIR")]
    out: Option<PathBuf>,
}

/// Parses `<number><unit>` with unit `s`, `m` or `h`.
fn parse_duration(text: &str) -> Result<Duration, String> {
    [('s', 1), ('m', 60), ('h', 3600)]
        .into_iter()
        .find_map(|(unit, seconds)| Some((text.strip_suffix(unit)?, seconds)))
        .and_then(|(number, seconds)| number.parse::<u64>().ok()?.checked_mul(seconds))
        .map(Duration::from_secs)
        .ok_or_else(|| format!("`{text}`: give a number with unit s, m or h, e.g. 30m"))
}

/// How one case ended.
#[derive(Debug, PartialEq)]
enum Outcome {
    Agree,
    /// SUT A crashes and the crash rules refuse the case (it names no bug).
    Refused(String),
    /// The SUTs disagree, or SUT A with itself; the report says how.
    Mismatch(String),
    /// The harness or the generator failed: the case does not load, or SUT
    /// A's run fails. Fails the fuzz run.
    HarnessError(String),
}

/// The outcome of a case, given SUT A's recording and SUT B's run.
fn judge(
    recording: Result<Recording, RecordError>,
    run_b: impl FnOnce() -> anyhow::Result<Expected>,
) -> Outcome {
    let recording = match recording {
        Ok(recording) => recording,
        Err(error @ RecordError::CrashRuleRefused(_)) => {
            return Outcome::Refused(error.to_string());
        }
        Err(error @ (RecordError::RunsDiffer(_) | RecordError::NotReproducible { .. })) => {
            return Outcome::Mismatch(format!("SUT A disagrees with itself: {error}"));
        }
        Err(error @ RecordError::Harness(_)) => return Outcome::HarnessError(error.to_string()),
    };
    match run_b() {
        Err(error) => Outcome::Mismatch(format!("SUT B's run failed: {error:#}")),
        Ok(run) => match compare(&recording.golden, &run, Side::Reference) {
            Ok(()) => Outcome::Agree,
            Err(mismatches) => Outcome::Mismatch(report(&mismatches)),
        },
    }
}

/// Loads a generated case as a scenario file is loaded and judges it with
/// `judge_loaded`; a case that does not load is a generator bug.
fn load_and_judge(text: &str, judge_loaded: impl FnOnce(&Scenario) -> Outcome) -> Outcome {
    match parse(text, Path::new("fuzz/case.yml"), "fuzz/case".to_owned()) {
        Ok(loaded) => judge_loaded(&loaded),
        Err(error) => Outcome::HarnessError(format!("generated scenario does not load: {error}")),
    }
}

/// Runs one generated case: records it against SUT A and compares SUT B's
/// run with that golden.
fn evaluate(runtime: &tokio::runtime::Runtime, scenario: &Scenario) -> Outcome {
    load_and_judge(&render(scenario), |loaded| {
        judge(
            runtime.block_on(record_scenario(loaded, &JsSut, None)),
            || runtime.block_on(run_scenario(loaded, &JsSut)),
        )
    })
}

/// Counts of a fuzz run.
#[derive(Default)]
struct Tally {
    agreed: usize,
    /// Crash-rule refusals by reason.
    refused: BTreeMap<String, usize>,
    mismatches: Vec<PathBuf>,
    /// `<case>: <error>` of each harness error.
    harness_errors: Vec<String>,
}

impl Tally {
    fn cases(&self) -> usize {
        self.agreed
            + self.refused.values().sum::<usize>()
            + self.mismatches.len()
            + self.harness_errors.len()
    }

    /// Whether the run found nothing to fix: no mismatch and no harness error.
    fn passed(&self) -> bool {
        self.mismatches.is_empty() && self.harness_errors.is_empty()
    }
}

/// The reason a refusal is counted under: the message's first line.
fn reason(message: &str) -> String {
    message.lines().next().unwrap_or_default().to_owned()
}

struct Run<'a> {
    args: &'a Args,
    seed: u64,
    deadline: Instant,
    out: PathBuf,
    tally: Mutex<Tally>,
}

impl Run<'_> {
    fn tally(&self) -> std::sync::MutexGuard<'_, Tally> {
        self.tally
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Generates and runs cases until the deadline.
    fn work(&self, worker: u16) -> Result<(), String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let mut runner = runner(self.seed, u64::from(worker));
        let strategy = scenario_strategy();
        for number in 1.. {
            if Instant::now() >= self.deadline {
                break;
            }
            let case = format!("case {worker}.{number}");
            let mut tree = strategy
                .new_tree(&mut runner)
                .map_err(|reason| reason.to_string())?;
            match evaluate(&runtime, &tree.current()) {
                Outcome::Agree => {
                    eprintln!("{case}: agree");
                    self.tally().agreed += 1;
                }
                Outcome::Refused(message) => {
                    eprintln!("{case}: refused: {message}");
                    *self.tally().refused.entry(reason(&message)).or_default() += 1;
                }
                Outcome::HarnessError(message) => {
                    eprintln!("{case}: HARNESS ERROR: {message}");
                    self.tally()
                        .harness_errors
                        .push(format!("{case}: {message}"));
                }
                Outcome::Mismatch(first) => {
                    eprintln!("{case}: MISMATCH, shrinking:\n{first}");
                    let (simplest, report) = shrink(
                        &mut tree,
                        first,
                        self.args.shrink_runs,
                        |candidate| match evaluate(&runtime, candidate) {
                            Outcome::Mismatch(report) => Some(report),
                            Outcome::Agree | Outcome::Refused(_) | Outcome::HarnessError(_) => None,
                        },
                    );
                    let path = self.write_case(&simplest, &case, &report)?;
                    eprintln!("{case}: mismatch written to {}", path.display());
                    self.tally().mismatches.push(path);
                }
            }
        }
        Ok(())
    }

    fn write_case(&self, scenario: &Scenario, case: &str, report: &str) -> Result<PathBuf, String> {
        let notes = format!(
            "diff-fuzz {:?} vs {:?}, seed {}, {case}:\n{report}",
            self.args.sut_a, self.args.sut_b, self.seed
        );
        let (name, text) = case_file(scenario, &notes);
        let path = self.out.join(format!("{name}.yml"));
        fs::create_dir_all(&self.out)
            .and_then(|()| fs::write(&path, text))
            .map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(path)
    }
}

/// Runs `cargo xtask diff-fuzz`; fails on any mismatch.
pub fn run(root: &Path, args: &Args) -> ExitCode {
    if [args.sut_a, args.sut_b].contains(&SutKind::Rust) {
        eprintln!("xtask diff-fuzz: no Rust SUT exists yet (phase 2); use --sut-a js --sut-b js");
        return ExitCode::FAILURE;
    }
    let seed = args.seed.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs())
    });
    let run = Run {
        args,
        seed,
        deadline: Instant::now() + args.duration,
        out: args
            .out
            .clone()
            .unwrap_or_else(|| root.join("harness/scenarios/fuzz")),
        tally: Mutex::new(Tally::default()),
    };
    eprintln!(
        "xtask diff-fuzz: seed {seed}, {} jobs, {:?} vs {:?} for {:?}",
        args.jobs, args.sut_a, args.sut_b, args.duration
    );
    let errors: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..args.jobs)
            .map(|worker| {
                let run = &run;
                scope.spawn(move || run.work(worker))
            })
            .collect();
        workers
            .into_iter()
            .filter_map(|worker| match worker.join() {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(error),
                Err(_) => Some("a worker panicked".to_owned()),
            })
            .collect()
    });
    let tally = run.tally();
    eprintln!(
        "xtask diff-fuzz: seed {seed}: {} cases, {} agreed, {} refused, {} mismatched, {} harness errors",
        tally.cases(),
        tally.agreed,
        tally.refused.values().sum::<usize>(),
        tally.mismatches.len(),
        tally.harness_errors.len()
    );
    for (reason, count) in &tally.refused {
        eprintln!("  refused {count}x: {reason}");
    }
    for path in &tally.mismatches {
        eprintln!("  mismatch: {}", path.display());
    }
    for error in &tally.harness_errors {
        eprintln!("  harness error: {}", reason(error));
    }
    for error in &errors {
        eprintln!("  worker error: {error}");
    }
    if tally.passed() && errors.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness::expected::DeliveryResult;

    fn expected(status: u16) -> Expected {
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

    fn refused(error: RecordError) -> Result<Recording, RecordError> {
        Err(error)
    }

    fn recorded(status: u16) -> Recording {
        Recording {
            golden: expected(status),
            runs: vec![expected(status), expected(status)],
        }
    }

    #[test]
    fn durations_take_seconds_minutes_or_hours() {
        assert_eq!(parse_duration("90s"), Ok(Duration::from_secs(90)));
        assert_eq!(parse_duration("30m"), Ok(Duration::from_mins(30)));
        assert_eq!(parse_duration("1h"), Ok(Duration::from_hours(1)));
        for bad in [
            "30",
            "m",
            "",
            "1.5h",
            "-1m",
            "30d",
            "30é",
            "99999999999999999h",
        ] {
            assert!(parse_duration(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn equal_runs_agree() {
        assert_eq!(
            judge(Ok(recorded(200)), || Ok(expected(200))),
            Outcome::Agree
        );
    }

    #[test]
    fn differing_run_of_sut_b_is_a_mismatch() {
        let Outcome::Mismatch(report) = judge(Ok(recorded(200)), || Ok(expected(500))) else {
            panic!("expected a mismatch");
        };
        assert!(report.contains("500"), "{report}");
    }

    #[test]
    fn failed_run_of_sut_b_is_a_mismatch() {
        let outcome = judge(Ok(recorded(200)), || {
            Err(anyhow::anyhow!("quiescence timeout"))
        });
        assert_eq!(
            outcome,
            Outcome::Mismatch("SUT B's run failed: quiescence timeout".to_owned())
        );
    }

    #[test]
    fn crash_rule_refusal_is_counted_without_running_sut_b() {
        let outcome = judge(
            refused(RecordError::CrashRuleRefused(anyhow::anyhow!(
                "the SUT exits in this scenario, so `bugs:` must name the BUGS.md entry it pins"
            ))),
            || panic!("SUT B must not run"),
        );
        assert!(
            matches!(&outcome, Outcome::Refused(reason) if reason.contains("bugs:")),
            "{outcome:?}"
        );
    }

    #[test]
    fn harness_failure_of_sut_a_is_a_harness_error() {
        let outcome = judge(
            refused(RecordError::Harness(anyhow::anyhow!(
                "requests no stub answers:\n  GET /x"
            ))),
            || panic!("SUT B must not run"),
        );
        assert_eq!(
            outcome,
            Outcome::HarnessError("requests no stub answers:\n  GET /x".to_owned())
        );
        assert_eq!(
            reason("requests no stub answers:\n  GET /x"),
            "requests no stub answers:"
        );
    }

    #[test]
    fn sut_a_disagreeing_with_itself_is_a_mismatch() {
        for error in [
            RecordError::RunsDiffer(anyhow::anyhow!("run 2: delivery 0 differs")),
            RecordError::NotReproducible { exits: 2, runs: 5 },
        ] {
            let message = error.to_string();
            let outcome = judge(refused(error), || panic!("SUT B must not run"));
            assert!(
                matches!(&outcome, Outcome::Mismatch(report) if report.contains(&message)),
                "{outcome:?}"
            );
        }
    }

    #[test]
    fn generated_scenario_that_does_not_load_is_a_harness_error() {
        let outcome = load_and_judge("events: [", |_| panic!("must not run"));
        assert!(
            matches!(&outcome, Outcome::HarnessError(message) if message.contains("does not load")),
            "{outcome:?}"
        );
    }

    #[test]
    fn only_crash_rule_refusals_leave_the_exit_code_alone() {
        let mut tally = Tally {
            agreed: 3,
            ..Tally::default()
        };
        tally.refused.insert("crash without bugs:".to_owned(), 1);
        assert!(tally.passed());
        tally
            .harness_errors
            .push("case 0.1: quiescence timeout".to_owned());
        assert!(!tally.passed());
        let mismatched = Tally {
            mismatches: vec![PathBuf::from("x.yml")],
            ..Tally::default()
        };
        assert!(!mismatched.passed());
    }
}
