//! `cargo xtask js-image`: builds the JS SUT image from the pinned reference.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::Path;
use std::process::Command;

use harness::docker::{JS_SUT_IMAGE, REFERENCE_COMMIT};

const DOCKERFILE: &str = "harness/js-sut/Dockerfile";
const REFERENCE_DIR: &str = "reference/mergeable";
/// Path of an npmrc (registry mirror and credentials) handed to `npm ci` as a build secret.
const NPMRC_VAR: &str = "JS_IMAGE_NPMRC";
/// Variable of the docker child process that carries the expanded npmrc to `BuildKit`.
const NPMRC_CHILD_VAR: &str = "MERGEABLE_JS_SUT_NPMRC";
/// CA bundle for a TLS-intercepting proxy, handed to `npm ci` as a build secret.
const CA_VAR: &str = "NODE_EXTRA_CA_CERTS";

/// Checks the reference checkout, then runs `docker build` from `root`.
pub fn run(root: &Path) -> Result<(), String> {
    let head = git(root, &["rev-parse", "HEAD"])?;
    let porcelain = git(root, &["status", "--porcelain"])?;
    if let Some(problem) = reference_problem(&head, &porcelain) {
        return Err(problem);
    }
    let npmrc = expanded_npmrc(std::env::var_os(NPMRC_VAR))?;
    let ca = std::env::var_os(CA_VAR).filter(|p| !p.is_empty());
    let args = build_args(npmrc.is_some(), ca.as_deref());
    eprintln!("==> docker {}", args.join(" "));
    let mut docker = Command::new("docker");
    docker.args(&args).current_dir(root);
    if let Some(content) = &npmrc {
        docker.env(NPMRC_CHILD_VAR, content);
    }
    let status = docker
        .status()
        .map_err(|e| format!("xtask js-image: docker could not start: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("xtask js-image: docker build failed ({status})"))
    }
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root.join(REFERENCE_DIR))
        .args(args)
        .output()
        .map_err(|e| format!("xtask js-image: git could not start: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "xtask js-image: git {} in {REFERENCE_DIR} failed (run `git submodule update --init`): {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn reference_problem(head: &str, porcelain: &str) -> Option<String> {
    if head.trim() != REFERENCE_COMMIT {
        return Some(format!(
            "xtask js-image: {REFERENCE_DIR} is at {}, expected {REFERENCE_COMMIT}",
            head.trim()
        ));
    }
    if !porcelain.trim().is_empty() {
        return Some(format!(
            "xtask js-image: {REFERENCE_DIR} has local changes:\n{}",
            porcelain.trim_end()
        ));
    }
    None
}

/// Reads the npmrc named by `JS_IMAGE_NPMRC` and expands its environment
/// references from the host environment, as host npm would. The result stays in
/// memory: it reaches `BuildKit` only through the docker child's environment.
fn expanded_npmrc(path: Option<OsString>) -> Result<Option<String>, String> {
    let Some(path) = path.filter(|p| !p.is_empty()) else {
        return Ok(None);
    };
    let text = fs::read_to_string(&path).map_err(|e| {
        format!(
            "xtask js-image: cannot read {NPMRC_VAR} file {}: {e}",
            Path::new(&path).display()
        )
    })?;
    Ok(Some(expand_env_refs(&text, |name| {
        std::env::var(name).ok()
    })))
}

/// npm's npmrc substitution (`@npmcli/config` `lib/env-replace.js`): `${NAME}`
/// becomes the variable's value and stays literal when it is unset; `${NAME?}`
/// becomes empty when unset. A run of backslashes before `${` is halved; an odd
/// run escapes the reference, which is then kept literally.
fn expand_env_refs(text: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut after_backslash = false;
    while let Some(c) = rest.chars().next() {
        if !after_backslash
            && (c == '\\' || c == '$')
            && let Some((replacement, len)) = env_ref_at(rest, &lookup)
        {
            out.push_str(&replacement);
            rest = &rest[len..];
            after_backslash = false;
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
        after_backslash = c == '\\';
    }
    out
}

/// Matches `\\*\$\{([^${}?]+)(\?)?\}` at the start of `s`; returns the
/// replacement and the matched length.
fn env_ref_at(s: &str, lookup: impl Fn(&str) -> Option<String>) -> Option<(String, usize)> {
    let escapes = s.len() - s.trim_start_matches('\\').len();
    let after = s[escapes..].strip_prefix("${")?;
    let name_len = after.find(['$', '{', '}', '?']).filter(|&n| n > 0)?;
    let name = &after[..name_len];
    let tail = &after[name_len..];
    let (optional, close) = match tail.strip_prefix('?') {
        Some(t) => (true, t),
        None => (false, tail),
    };
    close.strip_prefix('}')?;
    let len = escapes + 2 + name_len + usize::from(optional) + 1;
    let replacement = if escapes % 2 == 1 {
        s[escapes.div_ceil(2)..len].to_owned()
    } else {
        let value = lookup(name).unwrap_or_else(|| {
            if optional {
                String::new()
            } else {
                format!("${{{name}}}")
            }
        });
        "\\".repeat(escapes / 2) + &value
    };
    Some((replacement, len))
}

fn build_args(with_npmrc: bool, ca_bundle: Option<&OsStr>) -> Vec<String> {
    let mut args: Vec<String> = ["build", "--file", DOCKERFILE, "--tag", JS_SUT_IMAGE]
        .map(String::from)
        .to_vec();
    if with_npmrc {
        args.push("--secret".into());
        args.push(format!("id=npmrc,env={NPMRC_CHILD_VAR}"));
    }
    if let Some(path) = ca_bundle {
        args.push("--secret".into());
        args.push(format!(
            "id=node_extra_ca_certs,src={}",
            path.to_string_lossy()
        ));
    }
    args.push(".".into());
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_pinned_tag_from_the_repository_root() {
        assert_eq!(
            build_args(false, None),
            [
                "build",
                "--file",
                "harness/js-sut/Dockerfile",
                "--tag",
                "mergeable-js-sut:6f55264",
                "."
            ]
        );
    }

    #[test]
    fn passes_npmrc_by_env_var_name_and_ca_bundle_by_path() {
        let args = build_args(true, Some(OsStr::new("/etc/ca.pem")));
        assert_eq!(
            args[5..],
            [
                "--secret",
                "id=npmrc,env=MERGEABLE_JS_SUT_NPMRC",
                "--secret",
                "id=node_extra_ca_certs,src=/etc/ca.pem",
                "."
            ]
        );
    }

    #[test]
    fn unset_or_empty_npmrc_path_means_no_npmrc() {
        assert_eq!(expanded_npmrc(None), Ok(None));
        assert_eq!(expanded_npmrc(Some(OsString::new())), Ok(None));
    }

    #[test]
    fn unreadable_npmrc_error_names_only_the_path() {
        let err = expanded_npmrc(Some("/nonexistent/npmrc".into())).unwrap_err();
        assert!(
            err.starts_with("xtask js-image: cannot read JS_IMAGE_NPMRC file /nonexistent/npmrc:"),
            "{err}"
        );
    }

    fn env(name: &str) -> Option<String> {
        match name {
            "TOKEN" => Some("t0k3n".into()),
            "HOST" => Some("registry.example".into()),
            _ => None,
        }
    }

    #[test]
    fn text_without_references_is_unchanged() {
        let text =
            "registry=https://registry.example/\nstrict-ssl=true\n$TOKEN {TOKEN} ${} ${A{B}\n";
        assert_eq!(expand_env_refs(text, env), text);
    }

    #[test]
    fn set_reference_is_replaced() {
        assert_eq!(
            expand_env_refs("//r/:_authToken=${TOKEN}", env),
            "//r/:_authToken=t0k3n"
        );
    }

    #[test]
    fn unset_reference_stays_literal() {
        assert_eq!(
            expand_env_refs("_authToken=${MISSING}", env),
            "_authToken=${MISSING}"
        );
    }

    #[test]
    fn optional_reference_is_empty_when_unset_and_replaced_when_set() {
        assert_eq!(
            expand_env_refs("a=${MISSING?};b=${TOKEN?}", env),
            "a=;b=t0k3n"
        );
    }

    #[test]
    fn multiple_references_are_all_replaced() {
        assert_eq!(
            expand_env_refs("//${HOST}/:_authToken=${TOKEN}\nx=${TOKEN}${MISSING}", env),
            "//registry.example/:_authToken=t0k3n\nx=t0k3n${MISSING}"
        );
    }

    #[test]
    fn backslash_escapes_follow_npm() {
        assert_eq!(expand_env_refs(r"\${TOKEN}", env), "${TOKEN}");
        assert_eq!(expand_env_refs(r"\\${TOKEN}", env), r"\t0k3n");
        assert_eq!(expand_env_refs(r"\\\${TOKEN}", env), r"\${TOKEN}");
        assert_eq!(expand_env_refs(r"a\b${TOKEN}", env), r"a\bt0k3n");
    }

    #[test]
    fn accepts_a_clean_checkout_of_the_pinned_commit() {
        assert_eq!(
            reference_problem(&format!("{REFERENCE_COMMIT}\n"), ""),
            None
        );
    }

    #[test]
    fn rejects_another_commit() {
        let problem = reference_problem("0123456789\n", "").unwrap();
        assert!(
            problem.contains("expected 6f552642173530981daf7bd8a0ba8483c6f0f882"),
            "{problem}"
        );
    }

    #[test]
    fn rejects_local_changes() {
        let problem = reference_problem(REFERENCE_COMMIT, " M package-lock.json\n").unwrap();
        assert!(problem.contains("M package-lock.json"), "{problem}");
    }
}
