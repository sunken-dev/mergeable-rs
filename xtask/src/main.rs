//! Project automation, invoked as `cargo xtask <command>`.

mod corpora;
mod coverage;
mod diff_fuzz;
mod github_schemas;
mod js_image;
mod record;
mod rust_image;
mod traceability;

use std::path::Path;
use std::process::{Command, ExitCode};

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(about = "Project automation")]
struct Cli {
    #[command(subcommand)]
    command: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Run every check CI runs; stop at the first failing step.
    Ci {
        /// Also run the checks that need Docker (JS image, docker tests).
        #[arg(long)]
        with_js: bool,
        /// Number of scenarios `record --check` and the JS scenario tests run at the same time.
        #[arg(long, default_value_t = 1, requires = "with_js", value_parser = clap::value_parser!(u16).range(1..))]
        jobs: u16,
    },
    /// Build the JS SUT image (`mergeable-js-sut:<short reference commit>`).
    JsImage,
    /// Build the Rust SUT image (`mergeable-rust-sut:dev`, with the test-hooks feature).
    RustImage,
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

fn ci_steps(with_js: bool, jobs: u16) -> Vec<Step> {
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
    if with_js {
        steps.extend(js_steps(jobs));
    }
    steps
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
        Task::Ci { with_js, jobs } => run_steps(&ci_steps(with_js, jobs)),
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
        ci_steps(with_js, 1).iter().map(|s| s.name).collect()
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
        let steps = ci_steps(false, 1);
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
        let steps = ci_steps(true, 1);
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
        let steps = ci_steps(true, 4);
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
    fn jobs_need_with_js_and_must_be_positive() {
        let jobs = |args: &[&str]| match Cli::try_parse_from(args).map(|cli| cli.command) {
            Ok(Task::Ci { with_js, jobs }) => Ok((with_js, jobs)),
            Ok(_) => panic!("not the ci command"),
            Err(error) => Err(error.kind()),
        };
        assert_eq!(jobs(&["xtask", "ci"]), Ok((false, 1)));
        assert_eq!(
            jobs(&["xtask", "ci", "--with-js", "--jobs", "4"]),
            Ok((true, 4))
        );
        assert!(jobs(&["xtask", "ci", "--jobs", "4"]).is_err());
        assert!(jobs(&["xtask", "ci", "--with-js", "--jobs", "0"]).is_err());
    }

    #[test]
    fn doc_step_denies_rustdoc_warnings() {
        let steps = ci_steps(false, 1);
        let doc = steps.iter().find(|s| s.name == "doc").unwrap();
        assert_eq!(doc.env, [("RUSTDOCFLAGS", "-D warnings".to_owned())]);
    }
}
