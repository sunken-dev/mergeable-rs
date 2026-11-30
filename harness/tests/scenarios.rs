//! Scenario runner: one test per scenario file under `harness/scenarios`.
//!
//! `MERGEABLE_SUT` selects the system under test, both in Docker:
//! - `rust`: the port (image from `cargo xtask rust-image`; the runner stops
//!   at once without it). The scenarios the ratchet `harness/port-passing.txt`
//!   lists are tests; the others are ignored tests, which `--include-ignored`
//!   runs. Runs are compared as `Side::Port`.
//! - `js`: the reference app (image from `cargo xtask js-image`), compared as
//!   `Side::Reference`.
//!
//! Unset, no scenario runs, so `cargo test` needs no Docker. Each scenario's
//! run is compared with its golden; a scenario without one fails, and a
//! failure message ends with the SUT's last log lines. The schema examples
//! under `_examples/` have no golden and are not run.
//!
//! At most `MERGEABLE_JOBS` scenarios (default 4, `harness::run::DEFAULT_JOBS`)
//! run at the same time; `--test-threads` overrides it. libtest-mimic does
//! not read `RUST_TEST_THREADS`.

use std::path::Path;

use harness::compare::{Side, compare, report};
use harness::docker::RUST_SUT_IMAGE;
use harness::run::{
    JOBS_VAR, PORT_RATCHET, is_example, port_listed, run_scenario_with_logs, scenario_jobs,
    sut_log_tail,
};
use harness::scenario::{Scenario, load_all};
use harness::sut::{JsSut, RustSut, Sut};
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
    let sut = std::env::var("MERGEABLE_SUT").ok();
    let trials = match sut.as_deref() {
        None => {
            eprintln!(
                "MERGEABLE_SUT is unset: skipping all {} scenarios; set it to `rust` or `js` (needs Docker)",
                scenarios.len()
            );
            Vec::new()
        }
        Some("rust") => {
            require_rust_image();
            let ratchet =
                std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(PORT_RATCHET))
                    .unwrap_or_else(|error| panic!("reading {PORT_RATCHET}: {error}"));
            scenarios
                .into_iter()
                .map(|scenario| {
                    let listed = port_listed(&scenario.id, &ratchet);
                    let side = Side::Port {
                        undefined: scenario.undefined,
                    };
                    Trial::test(scenario.id.clone(), move || {
                        run_against(&scenario, &RustSut, side)
                    })
                    .with_ignored_flag(!listed)
                })
                .collect()
        }
        Some("js") => scenarios
            .into_iter()
            .map(|scenario| {
                Trial::test(scenario.id.clone(), move || {
                    run_against(&scenario, &JsSut, Side::Reference)
                })
            })
            .collect(),
        Some(other) => panic!("MERGEABLE_SUT must be `rust` or `js`, not `{other}`"),
    };
    libtest_mimic::run(&args, trials).exit();
}

/// Exits at once when the Rust SUT image is missing, instead of failing
/// every scenario.
fn require_rust_image() {
    let found = std::process::Command::new("docker")
        .args(["image", "inspect", RUST_SUT_IMAGE])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !found {
        eprintln!(
            "MERGEABLE_SUT=rust: image {RUST_SUT_IMAGE} not found; run `cargo xtask rust-image` first"
        );
        std::process::exit(1);
    }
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
