//! Project automation, invoked as `cargo xtask <command>`.

mod corpora;
mod coverage;
mod diff_fuzz;
mod github_schemas;
mod js_image;
mod record;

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
    },
    /// Build the JS SUT image (`mergeable-js-sut:<short reference commit>`).
    JsImage,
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
}

struct Step {
    name: &'static str,
    program: &'static str,
    args: &'static [&'static str],
    env: &'static [(&'static str, &'static str)],
}

const fn step(name: &'static str, args: &'static [&'static str]) -> Step {
    Step {
        name,
        program: "cargo",
        args,
        env: &[],
    }
}

/// Steps that need Docker; extended as the JS harness gains commands.
fn js_steps() -> Vec<Step> {
    vec![
        step("js-image", &["xtask", "js-image"]),
        step(
            "docker-tests",
            &[
                "test",
                "--locked",
                "--package",
                "harness",
                "--",
                "--ignored",
            ],
        ),
        step("record-check", &["xtask", "record", "--check"]),
        step("corpora-check", &["xtask", "corpora", "--check"]),
    ]
}

fn ci_steps(with_js: bool) -> Vec<Step> {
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
        step("test", &["test", "--locked", "--workspace"]),
        step("deny", &["deny", "check"]),
        Step {
            env: &[("RUSTDOCFLAGS", "-D warnings")],
            ..step("doc", &["doc", "--workspace", "--no-deps"])
        },
    ];
    if with_js {
        steps.extend(js_steps());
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
            .args(step.args)
            .envs(step.env.iter().copied())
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
        Task::Ci { with_js } => run_steps(&ci_steps(with_js)),
        Task::Record(args) => record::run(&workspace_root().join("harness/scenarios"), &args),
        Task::Coverage(args) => coverage::run(workspace_root(), &args),
        Task::Corpora(args) => corpora::run(workspace_root(), &args),
        Task::DiffFuzz(args) => diff_fuzz::run(workspace_root(), &args),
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(with_js: bool) -> Vec<&'static str> {
        ci_steps(with_js).iter().map(|s| s.name).collect()
    }

    #[test]
    fn ci_runs_the_five_checks_in_order() {
        assert_eq!(names(false), ["fmt", "clippy", "test", "deny", "doc"]);
    }

    #[test]
    fn with_js_builds_the_image_then_runs_the_docker_tests_record_and_corpora_checks() {
        assert_eq!(
            names(true),
            [
                "fmt",
                "clippy",
                "test",
                "deny",
                "doc",
                "js-image",
                "docker-tests",
                "record-check",
                "corpora-check"
            ]
        );
        let steps = ci_steps(true);
        assert_eq!(
            steps[6].args,
            [
                "test",
                "--locked",
                "--package",
                "harness",
                "--",
                "--ignored"
            ]
        );
        assert_eq!(steps[7].args, ["xtask", "record", "--check"]);
        assert_eq!(steps[8].args, ["xtask", "corpora", "--check"]);
    }

    #[test]
    fn doc_step_denies_rustdoc_warnings() {
        let steps = ci_steps(false);
        let doc = steps.iter().find(|s| s.name == "doc").unwrap();
        assert_eq!(doc.env, [("RUSTDOCFLAGS", "-D warnings")]);
    }
}
