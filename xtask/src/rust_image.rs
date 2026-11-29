//! `cargo xtask rust-image`: builds the Rust SUT image from the workspace.

use std::path::Path;
use std::process::Command;

use harness::docker::RUST_SUT_IMAGE;

const DOCKERFILE: &str = "harness/rust-sut/Dockerfile";

/// Runs `docker build` from `root` with `BuildKit`, which the Dockerfile's
/// cache mounts need.
pub fn run(root: &Path) -> Result<(), String> {
    let args = build_args();
    eprintln!("==> docker {}", args.join(" "));
    let status = Command::new("docker")
        .args(args)
        .env("DOCKER_BUILDKIT", "1")
        .current_dir(root)
        .status()
        .map_err(|e| format!("xtask rust-image: docker could not start: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("xtask rust-image: docker build failed ({status})"))
    }
}

fn build_args() -> [&'static str; 6] {
    ["build", "-f", DOCKERFILE, "-t", RUST_SUT_IMAGE, "."]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_dev_tag_from_the_repository_root() {
        assert_eq!(
            build_args(),
            [
                "build",
                "-f",
                "harness/rust-sut/Dockerfile",
                "-t",
                "mergeable-rust-sut:dev",
                "."
            ]
        );
    }
}
