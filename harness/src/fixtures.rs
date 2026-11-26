//! Shared webhook payload fixtures (`harness/fixtures/payloads/<name>.json`).
//!
//! A delivery's payload is its fixture with the delivery's JSON merge patch
//! (RFC 7396) applied, then every `{{fake_github}}` and `{{fake_web}}` in a string
//! value replaced by the base URL of the fake GitHub or the fake web host as the
//! SUT sees it (`{{fake_web}}` serves `diff_url` and similar).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context as _;

use crate::normalize::{FAKE_GITHUB, FAKE_WEB};
use crate::observe::{Fakes, HostView};
use crate::scenario::Delivery;

/// Directory holding the GitHub response fixtures (`<name>.json`).
#[must_use]
pub fn github_fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/github")
}

/// Directory holding the stub presets (`<name>.yml`).
#[must_use]
pub fn stubset_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/stubsets")
}

/// Directory holding the payload fixtures.
#[must_use]
pub fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/payloads")
}

/// The payload of `delivery` for a SUT reaching the fake GitHub through `view`.
///
/// # Errors
/// Fails when the fixture cannot be read or is not JSON.
pub fn build_payload(
    delivery: &Delivery,
    fakes: &Fakes,
    view: HostView,
) -> anyhow::Result<serde_json::Value> {
    let path = fixture_dir().join(format!("{}.json", delivery.fixture));
    let text =
        fs::read_to_string(&path).with_context(|| format!("reading fixture {}", path.display()))?;
    let mut payload: serde_json::Value = serde_json::from_str(&text)
        .with_context(|| format!("parsing fixture {}", path.display()))?;
    json_patch::merge(&mut payload, &delivery.patch);
    replace_in_strings(&mut payload, FAKE_GITHUB, &fakes.github.base(view));
    replace_in_strings(&mut payload, FAKE_WEB, &fakes.web.base(view));
    Ok(payload)
}

/// Replaces `from` by `to` in every string value; object keys stay as they are.
fn replace_in_strings(value: &mut serde_json::Value, from: &str, to: &str) {
    match value {
        serde_json::Value::String(text) if text.contains(from) => *text = text.replace(from, to),
        serde_json::Value::Array(items) => {
            for item in items {
                replace_in_strings(item, from, to);
            }
        }
        serde_json::Value::Object(map) => {
            for item in map.values_mut() {
                replace_in_strings(item, from, to);
            }
        }
        _ => {}
    }
}

/// Every message of `instance` failing the vendored response schema
/// `schemas/<description>/<schema>.schema.json` of both `ghes-3.23` and
/// `api.github.com`; empty when it validates.
#[cfg(test)]
pub(crate) fn schema_errors(schema: &str, instance: &serde_json::Value) -> Vec<String> {
    let mut errors = Vec::new();
    for description in ["ghes-3.23", "api.github.com"] {
        let path = github_fixture_dir().join(format!("schemas/{description}/{schema}.schema.json"));
        let schema: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let validator = jsonschema::draft4::options()
            .should_validate_formats(true)
            .build(&schema)
            .unwrap();
        errors.extend(
            validator
                .iter_errors(instance)
                .map(|error| format!("{description}: {}: {error}", error.instance_path())),
        );
    }
    errors
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::observe::scenario_from_yaml;

    fn delivery(fixture: &str, patch: serde_json::Value) -> Delivery {
        Delivery {
            event: "pull_request".into(),
            fixture: fixture.into(),
            patch,
        }
    }

    async fn fake() -> Fakes {
        Fakes::start(&scenario_from_yaml("{}")).await
    }

    #[tokio::test]
    async fn empty_patch_gives_the_fixture_unchanged() {
        let fake = fake().await;
        let payload = build_payload(
            &delivery("pr.payload", json!({})),
            &fake,
            HostView::Container,
        )
        .unwrap();
        let text = std::fs::read_to_string(fixture_dir().join("pr.payload.json")).unwrap();
        let fixture: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(payload, fixture);
        assert_eq!(payload["action"], "edited");
    }

    #[tokio::test]
    async fn patch_merges_replaces_and_removes() {
        let fake = fake().await;
        let patch = json!({
            "action": "opened",
            "pull_request": {"title": "New title", "body": null, "labels": [{"name": "a"}]},
            "extra": {"nested": 1},
        });
        let payload =
            build_payload(&delivery("pr.payload", patch), &fake, HostView::Container).unwrap();
        assert_eq!(payload["action"], "opened");
        assert_eq!(payload["pull_request"]["title"], "New title");
        assert!(payload["pull_request"].get("body").is_none());
        assert_eq!(payload["pull_request"]["labels"], json!([{"name": "a"}]));
        assert_eq!(payload["pull_request"]["number"], 49);
        assert_eq!(payload["extra"], json!({"nested": 1}));
    }

    #[tokio::test]
    async fn fake_github_placeholder_is_replaced_for_the_view() {
        let fake = fake().await;
        let patch = json!({
            "pull_request": {"url": "{{fake_github}}/repos/o/r/pulls/49"},
            "list": ["{{fake_github}}", "x {{fake_github}} {{fake_github}}"],
            "{{fake_github}}": "keys are left alone",
            "other": "{{fake_jira}}",
        });
        for view in [HostView::Container, HostView::Local] {
            let base = fake.github.base(view);
            let payload =
                build_payload(&delivery("pr.payload", patch.clone()), &fake, view).unwrap();
            assert_eq!(
                payload["pull_request"]["url"],
                format!("{base}/repos/o/r/pulls/49")
            );
            assert_eq!(payload["list"], json!([base, format!("x {base} {base}")]));
            assert_eq!(payload["{{fake_github}}"], "keys are left alone");
            assert_eq!(payload["other"], "{{fake_jira}}");
        }
    }

    #[tokio::test]
    async fn fake_web_placeholder_is_replaced_for_the_view() {
        let fake = fake().await;
        let patch = json!({"pull_request": {"diff_url": "{{fake_web}}/o/r/pull/49.diff"}});
        for view in [HostView::Container, HostView::Local] {
            let payload =
                build_payload(&delivery("pr.payload", patch.clone()), &fake, view).unwrap();
            assert_eq!(
                payload["pull_request"]["diff_url"],
                format!("{}/o/r/pull/49.diff", fake.web.base(view))
            );
        }
    }

    #[tokio::test]
    async fn unknown_fixture_is_an_error_naming_it() {
        let fake = fake().await;
        let error = build_payload(&delivery("nope", json!({})), &fake, HostView::Container)
            .unwrap_err()
            .to_string();
        assert!(error.contains("nope.json"), "{error}");
    }
}
