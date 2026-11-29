//! Scenario runner: one test per scenario file under `harness/scenarios`.
//!
//! `MERGEABLE_SUT` selects the system under test: `rust` (default) or `js`
//! (the reference app in Docker, image from `cargo xtask js-image`). Until
//! phase 2 there is no Rust SUT, so with `rust` every scenario is skipped
//! with one message. Each scenario's run is compared with its golden; a
//! scenario without one fails. The schema examples under `_examples/` have
//! no golden and are not run.
//!
//! At most `MERGEABLE_JOBS` scenarios (default 4, `harness::run::DEFAULT_JOBS`)
//! run at the same time; `--test-threads` overrides it. libtest-mimic does
//! not read `RUST_TEST_THREADS`.

use std::path::Path;

use harness::compare::{Side, compare, report};
use harness::run::{JOBS_VAR, is_example, run_scenario_with_logs, scenario_jobs, sut_log_tail};
use harness::scenario::{Scenario, load_all};
use harness::sut::{JsSut, Sut};
use libtest_mimic::{Arguments, Failed, Trial};

fn main() {
    let mut args = Arguments::from_args();
    if args.test_threads.is_none() {
        let jobs = scenario_jobs(std::env::var(JOBS_VAR).ok().as_deref())
            .unwrap_or_else(|error| panic!("{error}"));
        args.test_threads = Some(jobs);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("scenarios");
    let scenarios: Vec<Scenario> = load_all(&root)
        .unwrap_or_else(|error| panic!("loading scenarios: {error}"))
        .into_iter()
        .filter(|scenario| !is_example(&scenario.id))
        .collect();
    let sut = std::env::var("MERGEABLE_SUT").unwrap_or_else(|_| "rust".to_owned());
    let trials = match sut.as_str() {
        "rust" => {
            eprintln!(
                "MERGEABLE_SUT=rust: no Rust SUT exists yet (phase 2); skipping all {} scenarios",
                scenarios.len()
            );
            Vec::new()
        }
        "js" => scenarios
            .into_iter()
            .map(|scenario| {
                Trial::test(scenario.id.clone(), move || {
                    run_against(&scenario, &JsSut, Side::Reference)
                })
            })
            .collect(),
        other => panic!("MERGEABLE_SUT must be `rust` or `js`, not `{other}`"),
    };
    libtest_mimic::run(&args, trials).exit();
}

/// Runs `scenario` against `sut` and compares the run with its golden as
/// `side`. A failure message ends with the SUT's last log lines.
fn run_against(scenario: &Scenario, sut: &impl Sut, side: Side) -> Result<(), Failed> {
    let expected = scenario.expected.as_ref().ok_or_else(|| {
        format!(
            "no expected golden; record one with `cargo xtask record --filter {}`",
            scenario.id
        )
    })?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (actual, logs) = runtime
        .block_on(run_scenario_with_logs(scenario, sut))
        .map_err(|error| format!("{error:#}"))?;
    compare(expected, &actual, side)
        .map_err(|mismatches| format!("{}{}", report(&mismatches), sut_log_tail(&logs)).into())
}
