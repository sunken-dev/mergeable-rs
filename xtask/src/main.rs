//! Project automation, invoked as `cargo xtask <command>`.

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
        /// Also run the JS/Docker checks once they exist.
        #[arg(long)]
        with_js: bool,
    },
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

const NO_JS_STEPS: &str = "xtask ci --with-js: no JS steps available yet";

/// Steps that need Docker and Node; extended as the JS harness gains commands.
fn js_steps() -> Vec<Step> {
    Vec::new()
}

fn ci_steps(with_js: bool) -> Result<Vec<Step>, &'static str> {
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
        let js = js_steps();
        if js.is_empty() {
            return Err(NO_JS_STEPS);
        }
        steps.extend(js);
    }
    Ok(steps)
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

fn main() -> ExitCode {
    match Cli::parse().command {
        Task::Ci { with_js } => match ci_steps(with_js) {
            Ok(steps) => run_steps(&steps),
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
        ci_steps(with_js).unwrap().iter().map(|s| s.name).collect()
    }

    #[test]
    fn ci_runs_the_five_checks_in_order() {
        assert_eq!(names(false), ["fmt", "clippy", "test", "deny", "doc"]);
    }

    #[test]
    fn with_js_fails_while_no_js_steps_exist() {
        assert_eq!(ci_steps(true).err(), Some(NO_JS_STEPS));
    }

    #[test]
    fn doc_step_denies_rustdoc_warnings() {
        let steps = ci_steps(false).unwrap();
        let doc = steps.iter().find(|s| s.name == "doc").unwrap();
        assert_eq!(doc.env, [("RUSTDOCFLAGS", "-D warnings")]);
    }
}
