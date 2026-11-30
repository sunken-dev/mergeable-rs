//! Project automation, invoked as `cargo xtask <command>`.

mod corpora;
mod coverage;
mod diff_fuzz;
mod github_schemas;
mod js_image;
mod record;
mod rust_image;
mod traceability;

use std::io::{BufRead as _, BufReader};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use clap::{ArgGroup, Parser, Subcommand};
use harness::docker::RUST_SUT_IMAGE;
use harness::run::{PORT_RATCHET, port_listed};

#[derive(Parser)]
#[command(about = "Project automation")]
struct Cli {
    #[command(subcommand)]
    command: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Run every check CI runs; stop at the first failing step.
    #[command(group(ArgGroup::new("docker").args(["with_js", "with_rust"]).multiple(true)))]
    Ci {
        /// Also run the checks that need Docker (JS image, docker tests).
        #[arg(long)]
        with_js: bool,
        /// Also build the Rust SUT image and run its docker tests and the ratchet (needs Docker).
        #[arg(long)]
        with_rust: bool,
        /// Number of scenarios `record --check` and the scenario tests run at the same time.
        #[arg(long, default_value_t = 1, requires = "docker", value_parser = clap::value_parser!(u16).range(1..))]
        jobs: u16,
    },
    /// Build the JS SUT image (`mergeable-js-sut:<short reference commit>`).
    JsImage,
    /// Build the Rust SUT image (`mergeable-rust-sut:dev`, with the test-hooks feature).
    RustImage,
    /// Run every scenario against the Rust SUT and print the unlisted ones
    /// that pass and the listed ones that fail (needs the Rust image).
    PortStatus,
    /// Run scenarios against the JS SUT and write their goldens (needs the JS image).
    Record(record::Args),
    /// Download the pinned GitHub REST description and vendor the response
    /// schemas of the GitHub fixtures (manual step; needs network).
    GithubSchemas,
    /// Run all scenarios under V8 coverage and fail on unjustified uncovered JS lines/branches.
    Coverage(coverage::Args),
    /// Evaluate the library differential corpora in the JS image and write their results.
    Corpora(corpora::Args),
    /// Generate scenarios, run them against two SUTs and write the cases where they differ.
    DiffFuzz(diff_fuzz::Args),
    /// Check that TRACEABILITY.md maps every JS test case and doc-coverage.md every doc page.
    Traceability,
}

struct Step {
    name: &'static str,
    program: &'static str,
    args: Vec<String>,
    env: Vec<(&'static str, String)>,
}

fn step(name: &'static str, args: &[&str]) -> Step {
    Step {
        name,
        program: "cargo",
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        env: Vec::new(),
    }
}

/// Steps that need Docker. The docker tests are those of the harness library
/// and `js_sut_smoke`; the Rust SUT's (`rust_sut_smoke`) need the Rust image.
/// The scenario tests run every scenario against the JS SUT
/// (`MERGEABLE_JOBS` at a time). `record --check` runs twice: a scenario
/// whose SUT crashes only on some runs can pass a single check (plan Task 18
/// step 1).
fn js_steps(jobs: u16) -> Vec<Step> {
    let jobs = jobs.to_string();
    let record_check = ["xtask", "record", "--check", "--jobs", jobs.as_str()];
    vec![
        step("js-image", &["xtask", "js-image"]),
        step(
            "docker-tests",
            &[
                "test",
                "--locked",
                "--package",
                "harness",
                "--lib",
                "--test",
                "js_sut_smoke",
                "--",
                "--ignored",
            ],
        ),
        Step {
            env: vec![
                ("MERGEABLE_SUT", "js".to_owned()),
                ("MERGEABLE_JOBS", jobs.clone()),
            ],
            ..step(
                "js-scenarios",
                &[
                    "test",
                    "--locked",
                    "--package",
                    "harness",
                    "--test",
                    "scenarios",
                ],
            )
        },
        step("record-check", &record_check),
        step("record-check-again", &record_check),
        step("corpora-check", &["xtask", "corpora", "--check"]),
    ]
}

/// Steps that need Docker and the Rust image: the Rust docker tests, then
/// the scenario tests against the Rust SUT, which run the ratchet's scenarios
/// (`MERGEABLE_JOBS` at a time) and ignore the others.
fn rust_steps(jobs: u16) -> Vec<Step> {
    vec![
        step("rust-image", &["xtask", "rust-image"]),
        step(
            "rust-docker-tests",
            &[
                "test",
                "--locked",
                "--package",
                "harness",
                "--test",
                "rust_sut_smoke",
                "--",
                "--ignored",
            ],
        ),
        Step {
            env: vec![
                ("MERGEABLE_SUT", "rust".to_owned()),
                ("MERGEABLE_JOBS", jobs.to_string()),
            ],
            ..step(
                "rust-scenarios",
                &[
                    "test",
                    "--locked",
                    "--package",
                    "harness",
                    "--test",
                    "scenarios",
                ],
            )
        },
    ]
}

fn ci_steps(with_js: bool, with_rust: bool, jobs: u16) -> Vec<Step> {
    let mut steps = vec![
        step("fmt", &["fmt", "--all", "--check"]),
        step(
            "clippy",
            &[
                "clippy",
                "--locked",
                "--workspace",
                "--all-targets",
                "--all-features",
                "--",
                "-D",
                "warnings",
            ],
        ),
        step(
            "clippy-default-features",
            &[
                "clippy",
                "--locked",
                "--workspace",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
        ),
        step("test", &["test", "--locked", "--workspace"]),
        step(
            "test-all-features",
            &["test", "--locked", "--workspace", "--all-features"],
        ),
        step("deny", &["deny", "check"]),
        Step {
            env: vec![("RUSTDOCFLAGS", "-D warnings".to_owned())],
            ..step("doc", &["doc", "--workspace", "--no-deps"])
        },
        step("traceability", &["xtask", "traceability"]),
    ];
    if with_rust {
        steps.extend(rust_steps(jobs));
    }
    if with_js {
        steps.extend(js_steps(jobs));
    }
    steps
}

/// Outcomes of libtest's `test <name> ... ok|FAILED` lines; other outcomes
/// (`ignored`) and other lines are left out.
fn test_outcomes(stdout: &str) -> Vec<(&str, bool)> {
    stdout
        .lines()
        .filter_map(|line| line.strip_prefix("test ")?.rsplit_once(" ... "))
        .filter_map(|(name, outcome)| match outcome.trim() {
            "ok" => Some((name.trim_end(), true)),
            "FAILED" => Some((name.trim_end(), false)),
            _ => None,
        })
        .collect()
}

/// The scenarios that pass but are not in the ratchet, and the ones in the
/// ratchet that fail.
fn ratchet_drift<'a>(outcomes: &[(&'a str, bool)], ratchet: &str) -> (Vec<&'a str>, Vec<&'a str>) {
    let mut unlisted_passing = Vec::new();
    let mut listed_failing = Vec::new();
    for &(id, passed) in outcomes {
        match (port_listed(id, ratchet), passed) {
            (false, true) => unlisted_passing.push(id),
            (true, false) => listed_failing.push(id),
            _ => {}
        }
    }
    (unlisted_passing, listed_failing)
}

/// Whether `cargo test` ended as a finished test run: 0 when every test
/// passed, 101 when some failed. Any other exit means the run itself failed.
fn test_run_finished(code: Option<i32>) -> bool {
    matches!(code, Some(0 | 101))
}

/// `cargo xtask port-status`: runs the Rust arm with `--include-ignored`
/// against the existing `mergeable-rust-sut:dev` image (it does not rebuild
/// it), echoing its output, then prints where the ratchet is out of date.
fn port_status(root: &Path) -> ExitCode {
    eprintln!(
        "xtask port-status: using the existing image {RUST_SUT_IMAGE}; run `cargo xtask rust-image` first to test the current sources"
    );
    let ratchet_path = root.join("harness").join(PORT_RATCHET);
    let ratchet = match std::fs::read_to_string(&ratchet_path) {
        Ok(ratchet) => ratchet,
        Err(e) => {
            eprintln!(
                "xtask port-status: cannot read {}: {e}",
                ratchet_path.display()
            );
            return ExitCode::FAILURE;
        }
    };
    let child = Command::new("cargo")
        .args([
            "test",
            "--locked",
            "--package",
            "harness",
            "--test",
            "scenarios",
            "--",
            "--include-ignored",
        ])
        .env("MERGEABLE_SUT", "rust")
        .current_dir(root)
        .stdout(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => {
            eprintln!("xtask port-status: cargo could not start: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut stdout = String::new();
    if let Some(pipe) = child.stdout.take() {
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
            println!("{line}");
            stdout.push_str(&line);
            stdout.push('\n');
        }
    }
    match child.wait() {
        Ok(status) if test_run_finished(status.code()) => {}
        Ok(status) => {
            eprintln!("xtask port-status: the scenario tests did not finish ({status})");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("xtask port-status: waiting for cargo failed: {e}");
            return ExitCode::FAILURE;
        }
    }
    let outcomes = test_outcomes(&stdout);
    if outcomes.is_empty() {
        eprintln!("xtask port-status: the scenario tests reported no outcome");
        return ExitCode::FAILURE;
    }
    let (unlisted_passing, listed_failing) = ratchet_drift(&outcomes, &ratchet);
    println!(
        "\nport-status: {} scenarios ran; unlisted that pass: {}; listed that fail: {}",
        outcomes.len(),
        unlisted_passing.len(),
        listed_failing.len()
    );
    for (heading, ids) in [
        ("unlisted scenarios that pass", &unlisted_passing),
        ("listed scenarios that fail", &listed_failing),
    ] {
        if !ids.is_empty() {
            println!("{heading}:");
            for id in ids {
                println!("  {id}");
            }
        }
    }
    ExitCode::SUCCESS
}

fn run_steps(steps: &[Step]) -> ExitCode {
    for step in steps {
        eprintln!(
            "==> {}: {} {}",
            step.name,
            step.program,
            step.args.join(" ")
        );
        let status = Command::new(step.program)
            .args(&step.args)
            .envs(step.env.iter().map(|(key, value)| (key, value)))
            .status();
        match status {
            Ok(s) if s.success() => {}
            Ok(_) => {
                eprintln!("xtask ci: step '{}' failed", step.name);
                return ExitCode::FAILURE;
            }
            Err(e) => {
                eprintln!("xtask ci: step '{}' could not start: {e}", step.name);
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives inside the workspace")
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Task::Ci {
            with_js,
            with_rust,
            jobs,
        } => run_steps(&ci_steps(with_js, with_rust, jobs)),
        Task::PortStatus => port_status(workspace_root()),
        Task::Record(args) => record::run(&workspace_root().join("harness/scenarios"), &args),
        Task::Coverage(args) => coverage::run(workspace_root(), &args),
        Task::Corpora(args) => corpora::run(workspace_root(), &args),
        Task::DiffFuzz(args) => diff_fuzz::run(workspace_root(), &args),
        Task::Traceability => traceability::run(workspace_root()),
        Task::GithubSchemas => match github_schemas::run(workspace_root()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("{message}");
                ExitCode::FAILURE
            }
        },
        Task::JsImage => {
            let root = workspace_root();
            match js_image::run(root) {
                Ok(()) => ExitCode::SUCCESS,
                Err(message) => {
                    eprintln!("{message}");
                    ExitCode::FAILURE
                }
            }
        }
        Task::RustImage => match rust_image::run(workspace_root()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("{message}");
                ExitCode::FAILURE
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(with_js: bool) -> Vec<&'static str> {
        ci_steps(with_js, false, 1).iter().map(|s| s.name).collect()
    }

    #[test]
    fn ci_runs_the_eight_checks_in_order() {
        assert_eq!(
            names(false),
            [
                "fmt",
                "clippy",
                "clippy-default-features",
                "test",
                "test-all-features",
                "deny",
                "doc",
                "traceability"
            ]
        );
        let steps = ci_steps(false, false, 1);
        assert_eq!(
            steps[4].args,
            ["test", "--locked", "--workspace", "--all-features"]
        );
        assert!(!steps[2].args.contains(&"--all-features".to_owned()));
    }

    #[test]
    fn with_js_builds_the_image_then_runs_the_docker_and_scenario_tests_record_twice_and_corpora_checks()
     {
        assert_eq!(
            names(true),
            [
                "fmt",
                "clippy",
                "clippy-default-features",
                "test",
                "test-all-features",
                "deny",
                "doc",
                "traceability",
                "js-image",
                "docker-tests",
                "js-scenarios",
                "record-check",
                "record-check-again",
                "corpora-check"
            ]
        );
        let steps = ci_steps(true, false, 1);
        assert_eq!(steps[7].args, ["xtask", "traceability"]);
        assert_eq!(
            steps[9].args,
            [
                "test",
                "--locked",
                "--package",
                "harness",
                "--lib",
                "--test",
                "js_sut_smoke",
                "--",
                "--ignored"
            ]
        );
        assert_eq!(
            steps[10].args,
            [
                "test",
                "--locked",
                "--package",
                "harness",
                "--test",
                "scenarios"
            ]
        );
        assert_eq!(
            steps[11].args,
            ["xtask", "record", "--check", "--jobs", "1"]
        );
        assert_eq!(steps[12].args, steps[11].args);
        assert_eq!(steps[13].args, ["xtask", "corpora", "--check"]);
    }

    #[test]
    fn jobs_reach_both_record_checks_and_the_js_scenario_tests() {
        let steps = ci_steps(true, false, 4);
        let scenarios = steps.iter().find(|s| s.name == "js-scenarios").unwrap();
        assert_eq!(
            scenarios.env,
            [
                ("MERGEABLE_SUT", "js".to_owned()),
                ("MERGEABLE_JOBS", "4".to_owned())
            ]
        );
        for name in ["record-check", "record-check-again"] {
            let step = steps.iter().find(|s| s.name == name).unwrap();
            assert_eq!(step.args, ["xtask", "record", "--check", "--jobs", "4"]);
        }
    }

    #[test]
    fn ci_with_rust_adds_image_docker_tests_and_scenarios() {
        let steps = ci_steps(false, true, 4);
        let rust_names: Vec<&str> = steps.iter().map(|s| s.name).collect();
        assert_eq!(
            rust_names[8..],
            ["rust-image", "rust-docker-tests", "rust-scenarios"]
        );
        assert_eq!(steps[8].args, ["xtask", "rust-image"]);
        assert_eq!(
            steps[9].args,
            [
                "test",
                "--locked",
                "--package",
                "harness",
                "--test",
                "rust_sut_smoke",
                "--",
                "--ignored"
            ]
        );
        assert_eq!(
            steps[10].args,
            [
                "test",
                "--locked",
                "--package",
                "harness",
                "--test",
                "scenarios"
            ]
        );
        assert_eq!(
            steps[10].env,
            [
                ("MERGEABLE_SUT", "rust".to_owned()),
                ("MERGEABLE_JOBS", "4".to_owned())
            ]
        );
        let both: Vec<&str> = ci_steps(true, true, 1).iter().map(|s| s.name).collect();
        assert_eq!(both[8..11], rust_names[8..]);
        assert_eq!(both[11..], names(true)[8..]);
    }

    #[test]
    fn jobs_need_with_js_or_with_rust_and_must_be_positive() {
        let jobs = |args: &[&str]| match Cli::try_parse_from(args).map(|cli| cli.command) {
            Ok(Task::Ci {
                with_js,
                with_rust,
                jobs,
            }) => Ok((with_js, with_rust, jobs)),
            Ok(_) => panic!("not the ci command"),
            Err(error) => Err(error.kind()),
        };
        assert_eq!(jobs(&["xtask", "ci"]), Ok((false, false, 1)));
        assert_eq!(
            jobs(&["xtask", "ci", "--with-js", "--jobs", "4"]),
            Ok((true, false, 4))
        );
        assert_eq!(
            jobs(&["xtask", "ci", "--with-rust", "--jobs", "4"]),
            Ok((false, true, 4))
        );
        assert_eq!(
            jobs(&["xtask", "ci", "--with-rust", "--with-js", "--jobs", "2"]),
            Ok((true, true, 2))
        );
        assert!(jobs(&["xtask", "ci", "--jobs", "4"]).is_err());
        assert!(jobs(&["xtask", "ci", "--with-js", "--jobs", "0"]).is_err());
    }

    #[test]
    fn only_exit_codes_0_and_101_are_finished_test_runs() {
        assert!(test_run_finished(Some(0)));
        assert!(test_run_finished(Some(101)));
        assert!(!test_run_finished(Some(1)));
        assert!(!test_run_finished(None));
    }

    #[test]
    fn test_outcomes_are_read_from_libtest_lines() {
        let stdout = "running 3 tests\n\
                      test runtime/ping/a      ... ok\n\
                      test runtime/ping/b ... FAILED\n\
                      test filters/x      ... ignored\n\
                      test result: FAILED. 1 passed; 1 failed\n";
        assert_eq!(
            test_outcomes(stdout),
            [("runtime/ping/a", true), ("runtime/ping/b", false)]
        );
    }

    #[test]
    fn ratchet_drift_lists_unlisted_passes_and_listed_failures() {
        let outcomes = [
            ("runtime/ping/a", true),
            ("runtime/ping/b", false),
            ("filters/x", true),
            ("filters/y", false),
        ];
        assert_eq!(
            ratchet_drift(&outcomes, "runtime/ping/\n"),
            (vec!["filters/x"], vec!["runtime/ping/b"])
        );
        assert_eq!(
            ratchet_drift(&outcomes, "*"),
            (vec![], vec!["runtime/ping/b", "filters/y"])
        );
    }

    #[test]
    fn doc_step_denies_rustdoc_warnings() {
        let steps = ci_steps(false, false, 1);
        let doc = steps.iter().find(|s| s.name == "doc").unwrap();
        assert_eq!(doc.env, [("RUSTDOCFLAGS", "-D warnings".to_owned())]);
    }
}
