//! `cargo xtask record`: runs scenarios against the JS SUT and writes their goldens.
//!
//! A scenario in which the SUT exits is recorded several times and must
//! satisfy the crash rules of `harness::run` (bugs, `racy_reads`, identical
//! runs). Their scheduler rule rejects every crashing scenario with
//! `MERGEABLE_SCHEDULER=true`; that is stricter than the rule itself (only a
//! crash after a tick) and a known coverage gap, not the policy.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use harness::compare::{Side, compare, report};
use harness::expected::Expected;
use harness::run::{Recording, is_example, record_scenario};
use harness::scenario::{Scenario, load, load_all, write_expected};
use harness::sut::JsSut;

/// Options of `cargo xtask record`.
#[derive(clap::Args)]
pub struct Args {
    /// Only scenarios whose id matches this glob (`*` matches any text, `/` included; `?` one character).
    #[arg(long)]
    filter: Option<String>,
    /// Replace goldens that differ from the new recording.
    #[arg(long, conflicts_with = "check")]
    accept: bool,
    /// Compare with the goldens only; write nothing and fail on any difference or missing golden.
    #[arg(long)]
    check: bool,
    /// Copy the SUT's V8 coverage files of each scenario into `<dir>/<scenario id>/`.
    #[arg(long, value_name = "DIR")]
    coverage: Option<PathBuf>,
    /// Number of scenarios run at the same time.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u16).range(1..))]
    jobs: u16,
}

/// What to do with a scenario after its recording.
#[derive(Debug, PartialEq)]
enum Decision {
    /// The golden matches the recording; it stays as it is.
    Unchanged,
    /// Write the recording as golden; `replaces` an existing, different one.
    Write { replaces: bool },
    /// The golden differs and may not be replaced; the report says how.
    Differs(String),
    /// `--check` found no golden.
    Missing,
}

/// Decides on one recording (several runs when the SUT exits). A golden that
/// matches every run and declares the same `racy_reads` is kept even when its
/// text differs (request order, say), so re-recording does not churn the
/// files; otherwise the recording's golden is the one written.
fn decide(golden: Option<&Expected>, recording: &Recording, accept: bool, check: bool) -> Decision {
    let runs = &recording.runs;
    match golden {
        None if check => Decision::Missing,
        None => Decision::Write { replaces: false },
        Some(golden) => {
            let mut differences: Vec<String> = runs
                .iter()
                .enumerate()
                .filter_map(|(index, run)| {
                    compare(golden, run, Side::Reference)
                        .err()
                        .map(|mismatches| format!("run {}:\n{}", index + 1, report(&mismatches)))
                })
                .collect();
            if golden.racy_reads != recording.golden.racy_reads {
                differences.push(
                    "the scenario's racy_reads declaration differs from the golden's".to_owned(),
                );
            }
            if differences.is_empty() {
                Decision::Unchanged
            } else if accept {
                Decision::Write { replaces: true }
            } else {
                Decision::Differs(differences.join("\n\n"))
            }
        }
    }
}

/// Glob match of a whole scenario id: `*` matches any text, `?` one character.
fn glob_matches(pattern: &str, id: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let id: Vec<char> = id.chars().collect();
    let (mut p, mut i) = (0, 0);
    let mut backtrack = None;
    while i < id.len() {
        match pattern.get(p) {
            Some('*') => {
                backtrack = Some((p, i));
                p += 1;
            }
            Some(&c) if c == '?' || c == id[i] => {
                p += 1;
                i += 1;
            }
            _ => match backtrack {
                Some((star, matched)) => {
                    p = star + 1;
                    i = matched + 1;
                    backtrack = Some((star, matched + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// Runs `cargo xtask record` for the scenarios below `root`.
pub fn run(root: &Path, args: &Args) -> ExitCode {
    let scenarios = match load_all(root) {
        Ok(scenarios) => scenarios,
        Err(error) => {
            eprintln!("xtask record: {error}");
            return ExitCode::FAILURE;
        }
    };
    let selected: Vec<Scenario> = scenarios
        .into_iter()
        .filter(|scenario| !is_example(&scenario.id))
        .filter(|scenario| {
            args.filter
                .as_deref()
                .is_none_or(|filter| glob_matches(filter, &scenario.id))
        })
        .collect();
    if selected.is_empty() {
        eprintln!("xtask record: no scenario matches");
        return ExitCode::FAILURE;
    }
    let failures = record_all(root, &selected, args);
    eprintln!(
        "xtask record: {} scenarios, {} failed",
        selected.len(),
        failures.len()
    );
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        for id in failures {
            eprintln!("  failed: {id}");
        }
        ExitCode::FAILURE
    }
}

/// Records the scenarios on `args.jobs` threads; returns the ids that failed.
fn record_all(root: &Path, scenarios: &[Scenario], args: &Args) -> Vec<String> {
    let next = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..args.jobs {
            scope.spawn(|| {
                while let Some(scenario) = scenarios.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let outcome = record_one(root, scenario, args);
                    match &outcome {
                        Ok(status) => eprintln!("{}: {status}", scenario.id),
                        Err(message) => {
                            eprintln!("{}: FAILED\n{message}", scenario.id);
                            failures
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .push(scenario.id.clone());
                        }
                    }
                }
            });
        }
    });
    let mut failures = failures
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    failures.sort();
    failures
}

/// Records one scenario; `Ok` describes what happened to its golden.
fn record_one(root: &Path, scenario: &Scenario, args: &Args) -> Result<&'static str, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let coverage = args.coverage.as_ref().map(|dir| dir.join(&scenario.id));
    let recording = runtime
        .block_on(record_scenario(scenario, &JsSut, coverage.as_deref()))
        .map_err(|error| format!("{error:#}"))?;
    let path = root.join(format!("{}.yml", scenario.id));
    match decide(
        scenario.expected.as_ref(),
        &recording,
        args.accept,
        args.check,
    ) {
        Decision::Unchanged => Ok("unchanged"),
        Decision::Missing => Err("no golden; record it without --check".to_owned()),
        Decision::Differs(report) => Err(format!(
            "differs from its golden{}:\n{report}",
            if args.check {
                ""
            } else {
                "; not replaced without --accept"
            }
        )),
        Decision::Write { replaces } => {
            write_golden(&path, &recording.golden)?;
            Ok(if replaces {
                "golden replaced"
            } else {
                "golden recorded"
            })
        }
    }
}

/// Writes the golden and checks that it reads back exactly.
fn write_golden(path: &Path, recorded: &Expected) -> Result<(), String> {
    write_expected(path, recorded).map_err(|error| error.to_string())?;
    let reread = load(path).map_err(|error| error.to_string())?;
    if reread.expected.as_ref() == Some(recorded) {
        Ok(())
    } else {
        Err(format!(
            "{}: the written golden does not read back as recorded",
            path.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness::expected::{DeliveryResult, RacyRead};

    fn expected(status: u16) -> Expected {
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

    fn single(run: &Expected) -> Recording {
        Recording {
            golden: run.clone(),
            runs: vec![run.clone()],
        }
    }

    #[test]
    fn changed_racy_reads_declaration_is_a_difference() {
        let read = RacyRead {
            method: "GET".into(),
            path: "/x".into(),
            query: std::collections::BTreeMap::new(),
            headers: std::collections::BTreeMap::new(),
            floor: 0,
            min: 0,
            max: 1,
            reason: "x.js:1".into(),
        };
        let golden = Expected {
            racy_reads: vec![read.clone()],
            ..expected(200)
        };
        let recording = Recording {
            golden: Expected {
                racy_reads: vec![RacyRead { max: 2, ..read }],
                ..expected(200)
            },
            runs: vec![expected(200)],
        };
        let Decision::Differs(report) = decide(Some(&golden), &recording, false, true) else {
            panic!("expected a difference");
        };
        assert!(report.contains("racy_reads"), "{report}");
        assert_eq!(
            decide(Some(&golden), &recording, true, false),
            Decision::Write { replaces: true }
        );
    }

    #[test]
    fn new_golden_is_written_unless_checking() {
        let recorded = expected(200);
        assert_eq!(
            decide(None, &single(&recorded), false, false),
            Decision::Write { replaces: false }
        );
        assert_eq!(
            decide(None, &single(&recorded), false, true),
            Decision::Missing
        );
    }

    #[test]
    fn matching_golden_is_kept() {
        let recorded = expected(200);
        for (accept, check) in [(false, false), (true, false), (false, true)] {
            assert_eq!(
                decide(Some(&expected(200)), &single(&recorded), accept, check),
                Decision::Unchanged
            );
        }
    }

    #[test]
    fn differing_golden_is_replaced_only_with_accept() {
        let golden = expected(200);
        let recorded = expected(500);
        assert_eq!(
            decide(Some(&golden), &single(&recorded), true, false),
            Decision::Write { replaces: true }
        );
        for check in [false, true] {
            let Decision::Differs(report) = decide(Some(&golden), &single(&recorded), false, check)
            else {
                panic!("expected a difference");
            };
            assert!(report.contains("delivery 0"), "{report}");
            assert!(report.contains("500"), "{report}");
        }
    }

    #[test]
    fn every_run_of_a_crash_recording_is_checked_against_the_golden() {
        let golden = expected(200);
        let runs = [expected(200), expected(500), expected(200)];
        let recording = Recording {
            golden: runs[0].clone(),
            runs: runs.to_vec(),
        };
        let Decision::Differs(report) = decide(Some(&golden), &recording, false, true) else {
            panic!("expected a difference");
        };
        assert!(report.contains("run 2:"), "{report}");
        assert!(
            !report.contains("run 1:") && !report.contains("run 3:"),
            "{report}"
        );
    }

    #[test]
    fn filter_is_a_whole_id_glob() {
        for (pattern, id) in [
            ("e2e/*", "e2e/smoke_title"),
            ("e2e/smoke_title", "e2e/smoke_title"),
            ("*title", "e2e/smoke_title"),
            ("*", "validators/title/a"),
            ("validators/*/a", "validators/title/a"),
            ("e2e/smoke_?itle", "e2e/smoke_title"),
            ("*/*", "a/b/c"),
        ] {
            assert!(glob_matches(pattern, id), "{pattern} should match {id}");
        }
        for (pattern, id) in [
            ("e2e", "e2e/smoke_title"),
            ("e2e/*", "other/e2e/x"),
            ("*title", "e2e/title_x"),
            ("e2e/smoke_?itle", "e2e/smoke_itle"),
            ("", "a"),
        ] {
            assert!(
                !glob_matches(pattern, id),
                "{pattern} should not match {id}"
            );
        }
    }
}
