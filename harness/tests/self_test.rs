//! Mutation self-tests of normalization and comparison (design section 5.7):
//! deliberately broken runs must be detected, and no rule may mask a near miss.

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use harness::compare::{Host, Mismatch, Side, compare};
use harness::expected::{
    DeliveryResult, Expected, ExpectedRequest, HttpRecord, OrderingConstraint, RacyRead,
};
use harness::keys::test_private_key_pem;
use harness::normalize::{
    FAKE_GITHUB, FAKE_JIRA, FAKE_WEB, NormalizeCtx, RULES, Rule, normalize, normalize_with,
};
use harness::observe::{Observed, RecordedRequest, TrafficClass};
use harness::run::golden_from_runs;
use rsa::PrivateKey;
use rsa::pkcs1::DecodeRsaPrivateKey as _;
use rsa::pkcs1v15::SigningKey;
use rsa::signature::{SignatureEncoding as _, Signer as _};
use serde_json::json;
use sha2::Sha256;

const NOW: i64 = 1_704_067_200; // 2024-01-01T00:00:00Z
const PATCH_INDEX: usize = 4;

fn harness_key() -> PrivateKey {
    PrivateKey::from_pkcs1_pem(test_private_key_pem().unwrap()).unwrap()
}

fn ctx() -> NormalizeCtx {
    NormalizeCtx {
        fake_bases: vec![
            ("http://127.0.0.1:4001".into(), FAKE_GITHUB),
            ("http://relay:8080".into(), FAKE_GITHUB),
            ("http://127.0.0.1:4002".into(), FAKE_JIRA),
            ("http://relay".into(), FAKE_JIRA),
            ("http://127.0.0.1:4003".into(), FAKE_WEB),
            ("http://relay:8082".into(), FAKE_WEB),
        ],
        app_id: "1".into(),
        app_key: harness_key().to_public_key(),
        now: jiff::Timestamp::from_second(NOW).unwrap(),
        clock_end: jiff::Timestamp::from_second(NOW).unwrap(),
    }
}

fn app_jwt(key: &PrivateKey) -> String {
    let encode = |value: serde_json::Value| URL_SAFE_NO_PAD.encode(value.to_string());
    let input = format!(
        "{}.{}",
        encode(json!({"alg": "RS256", "typ": "JWT"})),
        encode(json!({"iat": NOW - 30, "exp": NOW + 570, "iss": "1"}))
    );
    let signature = SigningKey::<Sha256>::new(key.clone()).sign(input.as_bytes());
    format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature.to_bytes()))
}

fn request(method: &str, path: &str, auth: &str) -> RecordedRequest {
    RecordedRequest {
        method: method.into(),
        path: path.into(),
        api_prefix: true,
        query: BTreeMap::new(),
        headers: BTreeMap::from([
            ("accept".into(), "application/vnd.github.v3+json".into()),
            ("authorization".into(), auth.into()),
            ("user-agent".into(), "probot/12 octokit-core.js/3".into()),
            ("x-github-request-id".into(), "1234".into()),
        ]),
        body: None,
        class: TrafficClass::Behaviour,
        response_body: None,
    }
}

const TOKEN: &str = "token harness-installation-token-1";

fn check_run_text(text: &str) -> serde_json::Value {
    json!({
        "status": "completed",
        "conclusion": "success",
        "completed_at": "2024-01-01T00:00:00.000Z",
        "output": {"title": "Mergeable Run has been Completed!", "summary": "1 validations were run", "text": text},
    })
}

/// A realistic pull-request run: token exchange, config fetch, check-run
/// create and update, a comment, a Jira lookup and a diff fetch.
fn observed() -> Observed {
    let mut token = request("POST", "/app/installations/1/access_tokens", "bearer x");
    token.class = TrafficClass::Auth;
    let mut config = request(
        "GET",
        "/repos/octo/repo/contents/.github%2Fmergeable.yml",
        TOKEN,
    );
    config.query.insert("ref".into(), vec!["main".into()]);
    let mut create = request("POST", "/repos/octo/repo/check-runs", TOKEN);
    create.body = Some(json!({"name": "Mergeable", "head_sha": "abc", "status": "in_progress"}));
    create.response_body = Some(json!({"id": 7}));
    let mut update = request("PATCH", "/repos/octo/repo/check-runs/7", TOKEN);
    update.body = Some(check_run_text(
        " * :heavy_exclamation_mark: ***Cannot read properties of undefined (reading 'x')***\n\
         \x20* :heavy_exclamation_mark: ***The 'foo' option is not supported for 'title' validator, please see README for all available options***\n",
    ));
    let mut comment = request("POST", "/repos/octo/repo/issues/1/comments", TOKEN);
    comment.body = Some(json!({"body": "diff at http://relay:8082/octo/repo/pull/1.diff"}));
    let mut jira = request("GET", "/rest/api/2/issue/ABC-1", "Basic dXNlcjpwYXNz");
    jira.headers.remove("accept");
    let mut diff = request("GET", "/octo/repo/pull/1.diff", "");
    diff.headers.clear();
    Observed {
        requests: vec![
            token,
            request(
                "GET",
                "/app/installations",
                &format!("bearer {}", app_jwt(&harness_key())),
            ),
            config,
            create,
            update,
            comment,
        ],
        jira_requests: vec![jira],
        web_requests: vec![diff],
        proxy_requests: Vec::new(),
        deliveries: vec![DeliveryResult {
            status: 200,
            body: "ok".into(),
        }],
        http: vec![HttpRecord {
            method: "GET".into(),
            path: "/metrics".into(),
            status: 200,
            body: "mergeable_events_total 1".into(),
        }],
        sut_exited: None,
    }
}

fn golden() -> Expected {
    normalize(observed(), &ctx())
}

/// Index of the check-run update in the normalized (auth-free) requests.
fn update_index() -> usize {
    PATCH_INDEX - 1
}

fn mismatches(expected: &Expected, actual: &Expected) -> Vec<Mismatch> {
    compare(expected, actual, Side::Reference).expect_err("the difference was not detected")
}

fn find_body_diff(found: &[Mismatch]) -> &str {
    found
        .iter()
        .find_map(|mismatch| match mismatch {
            Mismatch::BodyDiff { diff, .. } => Some(diff.as_str()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no BodyDiff in {found:?}"))
}

/// Normalizes the realistic run and a copy changed by `change`; the change must
/// show up as a mismatch.
fn near_miss(change: impl FnOnce(&mut Observed)) -> (Expected, Vec<Mismatch>) {
    let mut changed = observed();
    change(&mut changed);
    let actual = normalize(changed, &ctx());
    let found = mismatches(&golden(), &actual);
    (actual, found)
}

/// Like [`near_miss`] for two check-run texts; returns the normalized second text.
fn text_near_miss(base: &str, changed: &str) -> String {
    let with_text = |text: &str| {
        let mut run = observed();
        run.requests[PATCH_INDEX].body = Some(check_run_text(text));
        normalize(run, &ctx())
    };
    let actual = with_text(changed);
    find_body_diff(&mismatches(&with_text(base), &actual));
    actual.requests[update_index()].body.as_ref().unwrap()["output"]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn golden_is_stable_and_compares_equal() {
    assert_eq!(golden(), golden());
    assert_eq!(compare(&golden(), &golden(), Side::Reference), Ok(()));
    assert_eq!(golden().ordering.len(), 1);
}

#[test]
fn detects_missing_request() {
    let mut actual = golden();
    let removed = actual.requests.remove(update_index());
    let found = mismatches(&golden(), &actual);
    assert!(
        found.contains(&Mismatch::Missing {
            host: Host::Github,
            request: removed
        }),
        "{found:?}"
    );
}

#[test]
fn detects_extra_request() {
    let mut actual = golden();
    let extra = ExpectedRequest {
        method: "DELETE".into(),
        path: "/repos/octo/repo/issues/1/labels/wip".into(),
        query: BTreeMap::new(),
        headers: BTreeMap::new(),
        body: None,
    };
    actual.requests.push(extra.clone());
    assert_eq!(
        mismatches(&golden(), &actual),
        [Mismatch::Extra {
            host: Host::Github,
            request: extra
        }]
    );
}

#[test]
fn detects_changed_body() {
    let mut actual = golden();
    actual.requests[update_index()].body.as_mut().unwrap()["output"]["title"] = json!("changed");
    let found = mismatches(&golden(), &actual);
    assert!(
        find_body_diff(&found).contains("body/output/title"),
        "{found:?}"
    );
}

#[test]
fn detects_duplicate_request() {
    let mut actual = golden();
    let duplicate = actual.web_requests[0].clone();
    actual.web_requests.push(duplicate.clone());
    assert_eq!(
        mismatches(&golden(), &actual),
        [Mismatch::Extra {
            host: Host::Web,
            request: duplicate
        }]
    );
}

#[test]
fn detects_changed_delivery_status() {
    let mut actual = golden();
    actual.deliveries[0].status = 500;
    assert_eq!(
        mismatches(&golden(), &actual),
        [Mismatch::Delivery {
            index: 0,
            expected: golden().deliveries[0].clone(),
            actual: actual.deliveries[0].clone(),
        }]
    );
}

/// Two runs differing only in the check-run conclusion, normalized with `rules`.
fn canary(rules: &[Rule]) -> Result<(), Vec<Mismatch>> {
    let mut failed = observed();
    failed.requests[PATCH_INDEX].body.as_mut().unwrap()["conclusion"] = json!("failure");
    compare(
        &normalize_with(observed(), &ctx(), rules),
        &normalize_with(failed, &ctx(), rules),
        Side::Reference,
    )
}

#[test]
fn canary_detects_conclusion_change() {
    let found = canary(RULES).expect_err("RULES mask the conclusion change");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        find_body_diff(&found).contains("body/conclusion"),
        "{found:?}"
    );
}

fn blank_all_strings(observed: &mut Observed, _: &NormalizeCtx) {
    fn blank(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::String(text) => text.clear(),
            serde_json::Value::Array(items) => items.iter_mut().for_each(blank),
            serde_json::Value::Object(map) => map.values_mut().for_each(blank),
            _ => {}
        }
    }
    for request in &mut observed.requests {
        request.body.iter_mut().for_each(blank);
    }
}

#[test]
fn over_broad_rule_fails_canary() {
    let mut rules = RULES.to_vec();
    rules.push(Rule {
        name: "blank_all_strings",
        reason: "test-only rule that masks every body string",
        apply: blank_all_strings,
    });
    assert_eq!(
        canary(&rules),
        Ok(()),
        "the canary must expose masking rules"
    );
}

#[test]
fn every_rule_has_a_near_miss_test() {
    let source = include_str!("self_test.rs");
    let missing: Vec<_> = RULES
        .iter()
        .filter(|rule| !source.contains(&format!("fn rule_{}_near_miss_kept()", rule.name)))
        .map(|rule| rule.name)
        .collect();
    assert!(
        missing.is_empty(),
        "rules without a near-miss test: {missing:?}"
    );
}

#[test]
fn rule_drop_auth_traffic_near_miss_kept() {
    let (_, found) = near_miss(|run| {
        let mut token = request("POST", "/app/installations/1/access_tokens", TOKEN);
        token.class = TrafficClass::Behaviour;
        run.requests.push(token);
    });
    assert!(
        matches!(&found[..], [Mismatch::Extra { host: Host::Github, request }] if request.path == "/app/installations/1/access_tokens"),
        "{found:?}"
    );
}

#[test]
fn rule_keep_behaviour_headers_near_miss_kept() {
    let (_, found) = near_miss(|run| {
        run.requests[2]
            .headers
            .insert("accept".into(), "application/vnd.github.v3.raw".into());
        run.requests[3]
            .headers
            .insert("content-type".into(), "text/plain".into());
    });
    assert_eq!(found.len(), 2, "{found:?}");
    let diffs: String = found
        .iter()
        .map(|mismatch| find_body_diff(std::slice::from_ref(mismatch)))
        .collect();
    assert!(
        diffs.contains("header accept") && diffs.contains("header content-type"),
        "{diffs}"
    );
}

#[test]
fn rule_installation_token_near_miss_kept() {
    for (token, normalized) in [
        (
            "token harness-installation-token-2",
            "token <installation-token:2>",
        ),
        (
            "token harness-installation-token-",
            "token harness-installation-token-",
        ),
        ("token ghs_realtoken", "token ghs_realtoken"),
    ] {
        let (actual, found) = near_miss(|run| {
            run.requests[PATCH_INDEX]
                .headers
                .insert("authorization".into(), token.into());
        });
        assert!(
            find_body_diff(&found).contains("header authorization"),
            "{found:?}"
        );
        assert_eq!(
            actual.requests[update_index()].headers["authorization"],
            normalized
        );
    }
}

#[test]
fn rule_app_jwt_near_miss_kept() {
    let foreign = format!(
        "bearer {}",
        app_jwt(&PrivateKey::new(&mut rand::rng(), 1024).unwrap())
    );
    let (actual, found) = near_miss(|run| {
        run.requests[1]
            .headers
            .insert("authorization".into(), foreign.clone());
    });
    assert!(
        find_body_diff(&found).contains("header authorization"),
        "{found:?}"
    );
    assert_eq!(actual.requests[0].headers["authorization"], foreign);
}

#[test]
fn rule_api_prefix_near_miss_kept() {
    let (_, found) = near_miss(|run| run.requests[PATCH_INDEX].api_prefix = false);
    assert!(
        found.iter().any(|mismatch| matches!(mismatch, Mismatch::Extra { request, .. } if request.path == "<no-api-prefix>/repos/octo/repo/check-runs/7")),
        "{found:?}"
    );
}

#[test]
fn percent_encoded_and_raw_paths_differ() {
    let (_, found) = near_miss(|run| {
        run.requests[2].path = "/repos/octo/repo/contents/.github/mergeable.yml".into();
    });
    assert!(
        found.iter().any(|mismatch| matches!(mismatch, Mismatch::Extra { request, .. } if request.path == "/repos/octo/repo/contents/.github/mergeable.yml")),
        "{found:?}"
    );
    assert!(
        found.iter().any(|mismatch| matches!(mismatch, Mismatch::Missing { request, .. } if request.path == "/repos/octo/repo/contents/.github%2Fmergeable.yml")),
        "{found:?}"
    );
}

#[test]
fn rule_fake_host_near_miss_kept() {
    let text = text_near_miss(
        "see http://127.0.0.1:40011/a and http://example.com:4001/a",
        "see http://127.0.0.1:40012/a and http://example.com:4001/b",
    );
    assert_eq!(
        text,
        "see http://127.0.0.1:40012/a and http://example.com:4001/b"
    );
}

#[test]
fn rule_js_error_near_miss_kept() {
    let base = " * :heavy_exclamation_mark: ***Cannot read properties of undefined (reading 'x')***\n\
                \x20* :heavy_exclamation_mark: ***The 'a' option is not supported for 'title' validator***\n\
                \x20* :x: ***a.map is not a function***\n\
                note: a.map is not a function\n";
    let changed = " * :heavy_exclamation_mark: ***Cannot read properties of undefined (reading 'x')***\n\
                   \x20* :heavy_exclamation_mark: ***The 'b' option is not supported for 'title' validator***\n\
                   \x20* :x: ***b.map is not a function***\n\
                   note: b.map is not a function\n";
    assert_eq!(
        text_near_miss(base, changed),
        " * :heavy_exclamation_mark: ***<js-error>***\n\
         \x20* :heavy_exclamation_mark: ***The 'b' option is not supported for 'title' validator***\n\
         \x20* :x: ***b.map is not a function***\n\
         note: b.map is not a function\n"
    );
}

/// The golden check-run text of a run whose JS validator threw a V8 error,
/// compared with the same run where the error site holds `site`.
fn compare_error_site(site: &str) -> Result<(), Vec<Mismatch>> {
    let text = |description: &str, error: &str| {
        format!(
            " * :heavy_exclamation_mark: ***{description}***\n\
             \x20      Input : x\n\
             \x20      Error : {error}\n"
        )
    };
    let with_text = |text: String| {
        let mut run = observed();
        run.requests[PATCH_INDEX].body = Some(check_run_text(&text));
        normalize(run, &ctx())
    };
    let golden = with_text(text(
        "Cannot read properties of undefined (reading 'x')",
        "TypeError: Cannot read properties of undefined (reading 'x')",
    ));
    compare(&golden, &with_text(site.to_owned()), Side::Reference)
}

#[test]
fn js_error_golden_matches_any_message_at_the_error_sites() {
    let rust = " * :heavy_exclamation_mark: ***no field `x` on undefined value***\n\
                \x20      Input : x\n\
                \x20      Error : validator panicked: missing field x\n";
    assert_eq!(compare_error_site(rust), Ok(()));
}

#[test]
fn js_error_golden_rejects_mergeable_authored_text_at_the_site() {
    for description in [
        "Input type invalid, expected string as input",
        "The 'foo' option is not supported for 'title' validator, please see README for all available options",
        "Failed to run the test because 'regex' is not provided for 'must_include' option. Please check README for more information about configuration",
    ] {
        let site = format!(
            " * :heavy_exclamation_mark: ***{description}***\n\
             \x20      Input : x\n\
             \x20      Error : some error\n"
        );
        find_body_diff(&compare_error_site(&site).expect_err(description));
    }
    for description in ["UnSupportedSettingError", "TeamNotFoundError"] {
        let site = format!(
            " * :heavy_exclamation_mark: ***{description}***\n\
             \x20      Input : x\n\
             \x20      Error : some error\n"
        );
        find_body_diff(&compare_error_site(&site).expect_err(description));
    }
    // reference lib/validators/validator.js:86,92, lib/filters/filter.js:67,73,
    // lib/github/api.js:252, lib/register.js:56 (rendered by err.toString()).
    for error in [
        "UnSupportedSettingError: validator/title: foo option is not supported",
        "UnSupportedSettingError: filter/payload: pull_request.title is expected to be of type: object",
        "UnSupportedSettingError: validator/title: begins_with.match is expected to be of type: string,array",
        "TeamNotFoundError: org/team",
        "Error: Validators have thrown TypeError: x is not a function",
    ] {
        let site = format!(
            " * :heavy_exclamation_mark: ***validator panicked***\n\
             \x20      Input : x\n\
             \x20      Error : {error}\n"
        );
        find_body_diff(&compare_error_site(&site).expect_err(error));
    }
    let success = " * :heavy_check_mark: ***title does not begin with wip***\n\
                   \x20      Input : x\n\
                   \x20      Error : some error\n";
    find_body_diff(&compare_error_site(success).expect_err("success description matched"));
}

#[test]
fn js_error_golden_rejects_a_missing_or_multi_line_error() {
    for site in [
        " * :heavy_exclamation_mark: ******\n       Input : x\n       Error : e\n",
        " * :heavy_exclamation_mark: ***a\nb***\n       Input : x\n       Error : e\n",
        " * :heavy_exclamation_mark: ***e***\n       Input : x\n",
    ] {
        find_body_diff(&compare_error_site(site).expect_err(site));
    }
}

#[test]
fn golden_without_error_rejects_an_error_at_that_place() {
    let mut run = observed();
    run.requests[PATCH_INDEX].body = Some(check_run_text(" * :heavy_check_mark: ***title ok***\n"));
    let golden = normalize(run.clone(), &ctx());
    run.requests[PATCH_INDEX].body = Some(check_run_text(
        " * :heavy_exclamation_mark: ***Cannot read properties of undefined (reading 'x')***\n",
    ));
    find_body_diff(&mismatches(&golden, &normalize(run, &ctx())));
}

#[test]
fn rule_js_error_name_near_miss_kept() {
    let base =
        " * :heavy_exclamation_mark: ***Error***\nnote: TypeError\n * :x: ***RangeError***\n";
    let changed =
        " * :heavy_exclamation_mark: ***Error***\nnote: RangeError\n * :x: ***TypeError***\n";
    assert_eq!(text_near_miss(base, changed), changed);
}

/// The check-run text of mergeable's internal-error path (reference
/// lib/flex/lib/processWorkflow.js) with the fenced `stack`.
fn internal_error_text(stack: &str) -> String {
    format!(
        " * :heavy_exclamation_mark: ***Internal error!***\n\
         \x20      Error : This is a mergeable bug, please report it on our issue tracker: https://github.com/mergeability/mergeable/issues/new\n\n\
         FENCE\n{stack}\nFENCE\n\n\n"
    )
    .replace("FENCE", "```")
}

#[test]
fn rule_js_stack_near_miss_kept() {
    let frame =
        |line: u32| format!("note:\n    at validate (/app/lib/validators/title.js:{line}:3)\n");
    assert_eq!(text_near_miss(&frame(1), &frame(2)), frame(2));
    let changed = internal_error_text("TypeError: x is not a function\n    at a (b.js:1:1)")
        .replace("issues/new", "issues/old");
    text_near_miss(
        &internal_error_text("TypeError: x is not a function\n    at a (b.js:1:1)"),
        &changed,
    );
}

fn compare_internal_error(actual_stack: &str) -> Result<(), Vec<Mismatch>> {
    let with_text = |text: String| {
        let mut run = observed();
        run.requests[PATCH_INDEX].body = Some(check_run_text(&text));
        normalize(run, &ctx())
    };
    compare(
        &with_text(internal_error_text(
            "TypeError: Cannot read properties of undefined (reading 'x')\n    at validate (/app/lib/validators/title.js:12:3)",
        )),
        &with_text(internal_error_text(actual_stack)),
        Side::Reference,
    )
}

#[test]
fn js_stack_golden_matches_any_rust_error_and_stack() {
    assert_eq!(compare_internal_error("validator crashed"), Ok(()));
    assert_eq!(
        compare_internal_error("validator crashed\nbacktrace:\n  0: mergeable::run"),
        Ok(())
    );
}

#[test]
fn js_stack_golden_rejects_mergeable_authored_header() {
    find_body_diff(
        &compare_internal_error("Validators have thrown x").expect_err("mergeable text matched"),
    );
}

#[test]
fn rule_node_module_error_near_miss_kept() {
    let site = |module: &str, path: &str| {
        format!(
            "note: Cannot find module '{module}'\n\
             \x20* :x: ***Cannot find module '{module}'***\n\
             \x20* :heavy_exclamation_mark: ***Error occurred: \n\
             - Cannot find module 'x'\nRequire stack:\n- {path} \n\
             - Input type invalid, expected string as input \n***\n"
        )
    };
    let changed = site("b", "lib/b.js");
    assert_eq!(text_near_miss(&site("a", "lib/a.js"), &changed), changed);
}

/// Normalized check-run text with an `Error occurred` description listing `items`.
fn and_or_error(items: &[&str]) -> Expected {
    let body: String = items.iter().flat_map(|item| ["- ", item, " \n"]).collect();
    let mut run = observed();
    run.requests[PATCH_INDEX].body = Some(check_run_text(&format!(
        " * :heavy_exclamation_mark: ***Error occurred: \n{body}***\n       Input : some title\n"
    )));
    normalize(run, &ctx())
}

#[test]
fn and_or_js_error_golden_matches_any_runtime_message_per_item() {
    let golden = and_or_error(&[
        "Input type invalid, expected string as input",
        "Cannot find module './options/team'\nRequire stack:\n- /app/lib/validators/options_processor/options.js\n- /app/index.js",
    ]);
    let rust = and_or_error(&[
        "Input type invalid, expected string as input",
        "unknown option 'team'",
    ]);
    assert_eq!(
        compare(&golden, &rust, Side::Port { undefined: false }),
        Ok(())
    );
    for wrong in [
        and_or_error(&[
            "Input type invalid, expected string as input",
            "Failed to run the test",
        ]),
        and_or_error(&[
            "Input type invalid, expected array as input",
            "unknown option 'team'",
        ]),
        and_or_error(&["Input type invalid, expected string as input"]),
    ] {
        find_body_diff(&mismatches(&golden, &wrong));
    }
}

#[test]
fn and_or_mergeable_authored_item_next_to_v8_item_kept() {
    let items = |authored: &str| {
        format!(
            " * :heavy_exclamation_mark: ***Error occurred: \n\
             - x is not a function \n\
             - {authored} \n***\n"
        )
    };
    let changed = items("Input type invalid, expected array as input");
    assert_eq!(
        text_near_miss(
            &items("Input type invalid, expected string as input"),
            &changed
        ),
        changed.replace("x is not a function", "<js-error>")
    );
}

#[test]
fn and_or_v8_item_golden_matches_any_runtime_message() {
    let golden = and_or_error(&[
        "Cannot read properties of undefined (reading 'x')",
        "TypeError",
    ]);
    let rust = and_or_error(&["no field x", "validator failed"]);
    assert_eq!(
        compare(&golden, &rust, Side::Port { undefined: false }),
        Ok(())
    );
    find_body_diff(&mismatches(
        &golden,
        &and_or_error(&["no field x", "Failed to run the test"]),
    ));
}

/// The normalized run whose comment is mergeable's action-error comment
/// (reference lib/flex/lib/processWorkflow.js:138-145) ending with `error`.
fn action_error(error: &str) -> Expected {
    let mut run = observed();
    run.requests[5].body = Some(json!({"body": format!(
        "####  :x: Error Occurred while executing an Action \n\n \
         If you believe this is an unexpected error, please report it on our issue tracker: https://github.com/mergeability/mergeable/issues/new \n\
         ##### Error Details \n\
         -------------------- \n\
         {error}"
    )}));
    normalize(run, &ctx())
}

#[test]
fn action_error_golden_matches_any_port_message() {
    let golden =
        action_error("TypeError: Cannot read properties of undefined (reading 'toUpperCase')");
    for port in ["author team lookup failed: no such field", "TypeError"] {
        assert_eq!(
            compare(
                &golden,
                &action_error(port),
                Side::Port { undefined: false }
            ),
            Ok(()),
            "{port}"
        );
    }
    for wrong in [
        "UnSupportedSettingError: Unknown mode, supported modes are add",
        "TeamNotFoundError: org/team",
        "Failed to run the test",
    ] {
        find_body_diff(&mismatches(&golden, &action_error(wrong)));
    }
}

#[test]
fn action_error_mergeable_text_near_miss_kept() {
    let (actual, found) = near_miss(|run| {
        run.requests[5].body = Some(
            json!({"body": "##### Error Details \n-------------------- \nTypeError: Cannot read properties of undefined (reading 'x')"}),
        );
    });
    find_body_diff(&found);
    assert_eq!(
        actual.requests[4].body.as_ref().unwrap()["body"],
        "##### Error Details \n-------------------- \nTypeError: Cannot read properties of undefined (reading 'x')"
    );
    let golden = action_error("UnSupportedSettingError: Unknown mode, supported modes are add");
    let changed =
        action_error("UnSupportedSettingError: Unknown mode, supported modes are add, delete");
    find_body_diff(&mismatches(&golden, &changed));
}

/// Normalized check-run text whose errored description is `description`.
fn errored_description(description: &str) -> Expected {
    let mut run = observed();
    run.requests[PATCH_INDEX].body = Some(check_run_text(&format!(
        " * :heavy_exclamation_mark: ***{description}***\n       Input : \n"
    )));
    normalize(run, &ctx())
}

#[test]
fn unsupported_validator_golden_matches_the_ports_own_message() {
    let golden = errored_description(
        "Unsupported validator Error: Cannot find module './validators/missing'\nRequire stack:\n- /app/lib/register.js\n- /app/index.js",
    );
    assert_eq!(
        compare(
            &golden,
            &errored_description("Unsupported validator unknown validator 'missing'"),
            Side::Port { undefined: false }
        ),
        Ok(())
    );
    for wrong in [
        "Unsupported validator Failed to run the test",
        "Unsupported filter unknown validator 'missing'",
        "Unsupported validator ",
    ] {
        find_body_diff(&mismatches(&golden, &errored_description(wrong)));
    }
}

/// Normalized run whose completed check run has the given `summary`.
fn check_run_summary(summary: &str) -> Expected {
    let mut run = observed();
    run.requests[PATCH_INDEX].body = Some(
        json!({"output": {"title": "Invalid Filters or Validators or Actions", "summary": summary}}),
    );
    normalize(run, &ctx())
}

#[test]
fn register_error_golden_matches_the_ports_own_message() {
    let golden = check_run_summary(
        "Error: Validators have thrown Error: Cannot find module './validators/missing'\nRequire stack:\n- /app/lib/register.js\n- /app/index.js",
    );
    assert_eq!(
        compare(
            &golden,
            &check_run_summary("Error: Validators have thrown unknown validator 'missing'"),
            Side::Port { undefined: false }
        ),
        Ok(())
    );
    for wrong in [
        "Error: Filters have thrown unknown validator 'missing'",
        "Error: Validators have thrown Failed to run the test",
        "Error: Validators have thrown ",
        "Validators have thrown unknown validator 'missing'",
    ] {
        find_body_diff(&mismatches(&golden, &check_run_summary(wrong)));
    }
}

/// Normalized run whose completed check run reports the GitHub API error
/// `error` in the invalid-configuration summary (reference
/// lib/configuration/configuration.js:202-205).
fn github_api_error(error: &str) -> Expected {
    check_run_summary(&format!(
        "Errors were found in the configuration (.github/mergeable.yml):\n\
         - Github API Error occurred while fetching the config file at .github/mergeable.yml \n Error from api: {error}\n\n\
         See the [documentation](https://github.com/mergeability/mergeable) for details on configuration."
    ))
}

#[test]
fn github_api_error_golden_matches_the_ports_own_message() {
    let golden = github_api_error("TypeError: Cannot read properties of null (reading 'version')");
    assert_eq!(
        compare(
            &golden,
            &github_api_error("config file missing at the head commit"),
            Side::Port { undefined: false }
        ),
        Ok(())
    );
    for wrong in ["Failed to run the test", "", "a\n- b"] {
        find_body_diff(&mismatches(&golden, &github_api_error(wrong)));
    }
}

#[test]
fn rule_config_plugin_error_near_miss_kept() {
    let plugin = |url: &str| {
        format!(
            "Error: [@probot/octokit-plugin-config] Configuration could not be parsed from {url} (invalid YAML)"
        )
    };
    let changed = format!("note: {}", plugin("b"));
    assert_eq!(
        text_near_miss(&format!("note: {}", plugin("a")), &changed),
        changed
    );
    let golden = github_api_error(&plugin("a"));
    assert_eq!(
        compare(&golden, &github_api_error(&plugin("b")), Side::Reference),
        Ok(())
    );
}

#[test]
fn config_plugin_golden_matches_the_ports_own_message() {
    let golden = github_api_error(
        "Error: [@probot/octokit-plugin-config] Configuration could not be parsed from u (invalid YAML)",
    );
    assert_eq!(
        compare(
            &golden,
            &github_api_error(
                "default-branch config is not valid YAML: mapping values are not allowed"
            ),
            Side::Port { undefined: false }
        ),
        Ok(())
    );
    for wrong in [
        "Failed to run the test",
        "",
        "a\n- b",
        "Validators have thrown x",
    ] {
        find_body_diff(&mismatches(&golden, &github_api_error(wrong)));
    }
}

/// Normalized run whose delivery got a 500 with `body` (Probot's handler-error response).
fn handler_error_response(body: &str) -> Expected {
    let mut run = observed();
    run.deliveries[0] = DeliveryResult {
        status: 500,
        body: body.to_owned(),
    };
    normalize(run, &ctx())
}

/// Normalized run whose completed check run is the "Invalid Filters" one of
/// reference lib/flex/lib/processWorkflow.js:47-79 with `summary`.
fn invalid_filters(summary: &str) -> Expected {
    let mut run = observed();
    run.requests[PATCH_INDEX].body = Some(
        json!({"status": "completed", "conclusion": "cancelled", "output": {"title": "Invalid Filters", "summary": summary}}),
    );
    normalize(run, &ctx())
}

#[test]
fn octokit_error_golden_matches_the_ports_own_message() {
    let port = Side::Port { undefined: false };
    let golden = handler_error_response(
        r#"{"error":"HttpError: Server Error - https://docs.github.com/rest"}"#,
    );
    assert_eq!(
        compare(
            &golden,
            &handler_error_response(r#"{"error":"GitHub answered 500 for POST /check-runs"}"#),
            port
        ),
        Ok(())
    );
    for wrong in [
        r#"{"error":"Error: Validators have thrown x"}"#,
        r#"{"error":""}"#,
        r#"{"error":"a\nb"}"#,
        r#"{"error":"x","more":1}"#,
    ] {
        let found = compare(&golden, &handler_error_response(wrong), port).expect_err(wrong);
        assert!(
            matches!(found[..], [Mismatch::Delivery { .. }]),
            "{found:?}"
        );
    }
    let golden = invalid_filters("HttpError: Server Error - https://docs.github.com/rest");
    assert_eq!(
        compare(
            &golden,
            &invalid_filters("GitHub answered 500 for GET /topics"),
            port
        ),
        Ok(())
    );
    for wrong in ["Failed to run the test", "", "a\nb"] {
        find_body_diff(&mismatches(&golden, &invalid_filters(wrong)));
    }
    let golden = invalid_filters("TypeError: x is not a function");
    assert_eq!(
        compare(&golden, &invalid_filters("no topics field"), port),
        Ok(())
    );
}

#[test]
fn rule_octokit_error_near_miss_kept() {
    let changed = "note: HttpError: Server Error - https://docs.github.com/b";
    assert_eq!(
        text_near_miss(
            "note: HttpError: Server Error - https://docs.github.com/a",
            changed
        ),
        changed
    );
    let golden = handler_error_response(r#"{"error":"HttpError: a","extra":1}"#);
    let found = compare(
        &golden,
        &handler_error_response(r#"{"error":"HttpError: b","extra":1}"#),
        Side::Reference,
    )
    .expect_err("envelope with extra key masked");
    assert!(
        matches!(found[..], [Mismatch::Delivery { .. }]),
        "{found:?}"
    );
}

/// Asserts that a golden made from library `error` text matches the port's own
/// message, and not mergeable text, at each of the six text error sites.
fn assert_library_error_matches_port_message_at_every_site(error: &str) {
    let port = Side::Port { undefined: false };
    let error_line = |error: &str| {
        let mut run = observed();
        run.requests[PATCH_INDEX].body = Some(check_run_text(&format!(
            " * :heavy_exclamation_mark: ***x***\n       Error : {error}\n"
        )));
        normalize(run, &ctx())
    };
    let stack = |header: &str| {
        let mut run = observed();
        run.requests[PATCH_INDEX].body = Some(check_run_text(&internal_error_text(&format!(
            "{header}\n    at f (/app/lib/github/api.js:1:1)"
        ))));
        normalize(run, &ctx())
    };
    let sites: [&dyn Fn(&str) -> Expected; 6] = [
        &errored_description,
        &|item: &str| and_or_error(&[item]),
        &error_line,
        &stack,
        &action_error,
        &github_api_error,
    ];
    for (index, site) in sites.iter().enumerate() {
        let golden = site(error);
        assert_eq!(
            compare(&golden, &site("GitHub answered 500"), port),
            Ok(()),
            "site {index}"
        );
        find_body_diff(&mismatches(&golden, &site("Failed to run the test")));
    }
}

#[test]
fn octokit_error_golden_matches_the_ports_own_message_at_every_site() {
    assert_library_error_matches_port_message_at_every_site(
        "HttpError: Server Error - https://docs.github.com/rest",
    );
}

#[test]
fn redis_error_golden_matches_the_ports_own_message_at_every_site() {
    assert_library_error_matches_port_message_at_every_site(
        "ReplyError: WRONGPASS invalid username-password pair or user is disabled.",
    );
}

#[test]
fn rule_redis_error_near_miss_kept() {
    let changed = "note: ReplyError: WRONGPASS b";
    assert_eq!(
        text_near_miss("note: ReplyError: WRONGPASS a", changed),
        changed
    );
    let golden = github_api_error("ReplyError: WRONGPASS a");
    assert_eq!(
        compare(
            &golden,
            &github_api_error("ReplyError: NOAUTH b"),
            Side::Reference
        ),
        Ok(())
    );
    find_body_diff(&mismatches(
        &golden,
        &github_api_error("Failed to run the test"),
    ));
}

#[test]
fn rule_yaml_error_near_miss_kept() {
    let changed =
        "- Invalid YML format > bad\n- Invalid Configuration B\nInvalid YML format: other";
    assert_eq!(
        text_near_miss(
            "- Invalid YML format > bad\n- Invalid Configuration A\nInvalid YML format: other",
            changed
        ),
        "- Invalid YML format > <yaml-error>\n- Invalid Configuration B\nInvalid YML format: other"
    );
    assert_eq!(
        text_near_miss("Invalid YML format: one", "Invalid YML format: two"),
        "Invalid YML format: two"
    );
}

#[test]
fn rule_format_date_space_near_miss_kept() {
    let changed = "at 3:04\u{202f}PM, Jan 5, 2024, 3:04\u{202f}XM";
    assert_eq!(
        text_near_miss("at 3:04 PM, Jan 5, 2024, 3:04 XM", changed),
        changed
    );
}

const COMMENTS: &str = "/repos/octo/repo/issues/1/comments";

/// The realistic run with `before` comment GETs before the comment POST and
/// `after` comment GETs after it.
fn comment_gets(before: usize, after: usize) -> Expected {
    let mut run = observed();
    let post = run
        .requests
        .iter()
        .position(|r| r.method == "POST" && r.path == COMMENTS)
        .unwrap();
    for _ in 0..before {
        run.requests.insert(post, request("GET", COMMENTS, TOKEN));
    }
    for _ in 0..after {
        run.requests.push(request("GET", COMMENTS, TOKEN));
    }
    normalize(run, &ctx())
}

fn position(run: &Expected, method: &str) -> usize {
    run.requests
        .iter()
        .position(|r| r.method == method && r.path == COMMENTS)
        .unwrap()
}

/// The normalized comment GET as a racy-read declaration.
fn comment_read(min: usize, max: usize) -> RacyRead {
    let run = comment_gets(1, 0);
    let get = &run.requests[position(&run, "GET")];
    RacyRead {
        method: get.method.clone(),
        path: get.path.clone(),
        query: get.query.clone(),
        headers: get.headers.clone(),
        floor: 1,
        min,
        max,
        reason: "processWorkflow.js:162 removeErrorComments -> comment.js:49-56".into(),
    }
}

/// One deterministic comment GET before the POST, ordered before it, plus
/// 0 to 1 racy extra copies.
fn racy_golden() -> Expected {
    let mut golden = comment_gets(1, 0);
    let constraint = OrderingConstraint {
        before: position(&golden, "GET"),
        after: position(&golden, "POST"),
    };
    golden.ordering.push(constraint);
    golden.racy_reads = vec![comment_read(0, 1)];
    golden
}

const SIDES: [Side; 2] = [Side::Reference, Side::Port { undefined: false }];

#[test]
fn racy_extras_within_range_match_on_both_sides() {
    for (before, after) in [(1, 0), (1, 1), (2, 0)] {
        for side in SIDES {
            assert_eq!(
                compare(&racy_golden(), &comment_gets(before, after), side),
                Ok(()),
                "{before} {after} {side:?}"
            );
        }
    }
}

#[test]
fn racy_cleanup_get_alone_breaks_the_ordering() {
    let golden = racy_golden();
    for side in SIDES {
        let found = compare(&golden, &comment_gets(0, 1), side).unwrap_err();
        assert_eq!(
            found,
            [Mismatch::Order(golden.ordering.last().unwrap().clone())],
            "{side:?}"
        );
    }
}

#[test]
fn racy_extras_above_max_are_a_mismatch() {
    for side in SIDES {
        let found = compare(&racy_golden(), &comment_gets(1, 2), side).unwrap_err();
        assert_eq!(
            found,
            [Mismatch::RacyReadCount {
                read: comment_read(0, 1),
                actual: 2,
            }],
            "{side:?}"
        );
    }
}

#[test]
fn missing_deterministic_read_is_missing_even_when_racy() {
    for side in SIDES {
        let found = compare(&racy_golden(), &comment_gets(0, 0), side).unwrap_err();
        assert!(
            matches!(&found[..], [Mismatch::Missing { request, .. }] if request.method == "GET" && request.path == COMMENTS),
            "{found:?}"
        );
    }
}

#[test]
fn racy_copy_with_other_query_or_header_is_not_counted() {
    let with_extra = |change: fn(&mut RecordedRequest)| {
        let mut run = observed();
        let post = run
            .requests
            .iter()
            .position(|r| r.method == "POST" && r.path == COMMENTS)
            .unwrap();
        run.requests.insert(post, request("GET", COMMENTS, TOKEN));
        let mut extra = request("GET", COMMENTS, TOKEN);
        change(&mut extra);
        run.requests.push(extra);
        normalize(run, &ctx())
    };
    let changes: [fn(&mut RecordedRequest); 2] = [
        |r| {
            r.query.insert("page".into(), vec!["2".into()]);
        },
        |r| {
            r.headers
                .insert("accept".into(), "application/vnd.github.raw".into());
        },
    ];
    for change in changes {
        for side in SIDES {
            let found = compare(&racy_golden(), &with_extra(change), side).unwrap_err();
            assert!(
                matches!(&found[..], [Mismatch::Extra { request, .. }] if request.path == COMMENTS),
                "{found:?}"
            );
        }
    }
}

/// A crash run: config GET, `before` comment GETs, the failing comment POST,
/// then `after` comment GETs.
fn crash_with_gets(before: usize, after: usize) -> Expected {
    Expected {
        sut_exited: Some(1),
        ..comment_gets(before, after)
    }
}

#[test]
fn derived_crash_ordering_constrains_only_declared_racy_reads() {
    let runs = [
        crash_with_gets(1, 0),
        crash_with_gets(1, 1),
        crash_with_gets(2, 0),
    ];
    let golden = golden_from_runs(&runs, &[comment_read(0, 1)]).unwrap();
    let get = position(&golden, "GET");
    let post = position(&golden, "POST");
    assert!(
        golden.ordering.contains(&OrderingConstraint {
            before: get,
            after: post
        }),
        "{:?}",
        golden.ordering
    );

    let mut config_after_post = crash_with_gets(1, 0);
    let config = config_after_post
        .requests
        .iter()
        .position(|r| r.path.ends_with("/contents/.github%2Fmergeable.yml"))
        .unwrap();
    let moved = config_after_post.requests.remove(config);
    config_after_post.requests.push(moved);
    config_after_post.sut_exited = None;
    let port_side = Side::Port { undefined: false };
    assert_eq!(compare(&golden, &config_after_post, port_side), Ok(()));

    let mut survived = crash_with_gets(0, 1);
    survived.sut_exited = None;
    let found = compare(&golden, &survived, port_side).unwrap_err();
    assert_eq!(
        found,
        [Mismatch::Order(OrderingConstraint {
            before: get,
            after: post
        })]
    );
}

#[test]
fn declared_floor_holds_when_every_recorded_run_has_the_extra() {
    let runs = [
        crash_with_gets(2, 0),
        crash_with_gets(1, 1),
        crash_with_gets(2, 0),
    ];
    let golden = golden_from_runs(&runs, &[comment_read(0, 1)]).unwrap();
    let copies = golden
        .requests
        .iter()
        .filter(|r| r.method == "GET" && r.path == COMMENTS)
        .count();
    assert_eq!(copies, 1);
    let mut later = crash_with_gets(1, 0);
    later.sut_exited = None;
    assert_eq!(
        compare(&golden, &later, Side::Port { undefined: false }),
        Ok(())
    );
    assert_eq!(
        compare(&golden, &crash_with_gets(1, 0), Side::Reference),
        Ok(())
    );
}

/// A crash run with `before` comment GETs and the check-run update moved
/// after them, between the GETs and the failing comment POST.
fn crash_with_update_after_gets(before: usize) -> Expected {
    let mut run = observed();
    let update = run.requests.remove(PATCH_INDEX);
    let post = run
        .requests
        .iter()
        .position(|r| r.method == "POST" && r.path == COMMENTS)
        .unwrap();
    run.requests.insert(post, update);
    for _ in 0..before {
        run.requests.insert(post, request("GET", COMMENTS, TOKEN));
    }
    Expected {
        sut_exited: Some(1),
        ..normalize(run, &ctx())
    }
}

#[test]
fn earlier_write_gets_no_derived_constraint() {
    let runs = [
        crash_with_update_after_gets(1),
        crash_with_update_after_gets(2),
    ];
    let golden = golden_from_runs(&runs, &[comment_read(0, 1)]).unwrap();
    let get = position(&golden, "GET");
    let post = position(&golden, "POST");
    let patch = golden
        .requests
        .iter()
        .position(|r| r.method == "PATCH")
        .unwrap();
    assert!(get < patch && patch < post, "{golden:?}");
    assert!(golden.ordering.contains(&OrderingConstraint {
        before: get,
        after: post
    }));
    assert!(
        !golden
            .ordering
            .iter()
            .any(|c| c.before == get && c.after == patch),
        "{:?}",
        golden.ordering
    );
}

const METRICS_BODY: &str = concat!(
    "# HELP github_ratelimit_remaining_total The total amount of Rate Limit requests remaining\n",
    "# TYPE github_ratelimit_remaining_total gauge\n",
    "github_ratelimit_remaining_total{installationId=\"1\"} 4999\n",
    "\n",
    "# HELP http_request_duration_seconds Duration of HTTP requests in seconds\n",
    "# TYPE http_request_duration_seconds histogram\n",
    "http_request_duration_seconds_bucket{le=\"0.05\",route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\n",
    "http_request_duration_seconds_bucket{le=\"+Inf\",route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\n",
    "http_request_duration_seconds_sum{route=\"/nope\",method=\"GET\",status=\"4XX\"} 0.001028805\n",
    "http_request_duration_seconds_count{route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\n",
    "\n",
    "# HELP http_requests_total Counter for total requests received\n",
    "# TYPE http_requests_total counter\n",
    "http_requests_total{route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\n",
    "\n",
    "# HELP http_response_length_bytes Content-Length of HTTP response\n",
    "# TYPE http_response_length_bytes histogram\n",
    "http_response_length_bytes_bucket{le=\"5\",route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\n",
    "\n",
    "# HELP nodejsx_custom A family that only resembles the runtime prefix\n",
    "# TYPE nodejsx_custom gauge\n",
    "nodejsx_custom 1\n",
    "\n",
    "# HELP process_cpu_user_seconds_total Total user CPU time spent in seconds.\n",
    "# TYPE process_cpu_user_seconds_total counter\n",
    "process_cpu_user_seconds_total 0.123803\n",
    "\n",
    "# HELP nodejs_heap_size_used_bytes Process heap size used from Node.js in bytes.\n",
    "# TYPE nodejs_heap_size_used_bytes gauge\n",
    "nodejs_heap_size_used_bytes 24862376\n",
);

/// The realistic run with `body` as the response to its `GET /metrics`.
fn metrics_run(body: &str) -> Expected {
    let mut run = observed();
    assert_eq!(run.http[0].path, "/metrics");
    body.clone_into(&mut run.http[0].body);
    normalize(run, &ctx())
}

/// Whether a run whose metrics differ from [`METRICS_BODY`] by `from` -> `to` is detected.
fn metrics_change_detected(from: &str, to: &str) -> bool {
    assert!(METRICS_BODY.contains(from), "{from}");
    compare(
        &metrics_run(METRICS_BODY),
        &metrics_run(&METRICS_BODY.replacen(from, to, 1)),
        Side::Reference,
    )
    .is_err()
}

#[test]
fn rule_metrics_runtime_near_miss_kept() {
    for (from, to) in [
        ("installationId=\"1\"} 4999", "installationId=\"2\"} 4999"),
        ("4999", "4998"),
        (
            "http_requests_total{route=\"/nope\",method=\"GET\",status=\"4XX\"} 1",
            "http_requests_total{route=\"/nope\",method=\"GET\",status=\"4XX\"} 2",
        ),
        ("nodejsx_custom 1", "nodejsx_custom 2"),
    ] {
        assert!(metrics_change_detected(from, to), "{from} -> {to}");
    }
    for (from, to) in [
        (
            "process_cpu_user_seconds_total 0.123803",
            "process_cpu_user_seconds_total 0.2",
        ),
        (
            "nodejs_heap_size_used_bytes 24862376",
            "nodejs_heap_size_used_bytes 1",
        ),
    ] {
        assert!(!metrics_change_detected(from, to), "{from} -> {to}");
    }
}

#[test]
fn rule_metrics_timing_near_miss_kept() {
    for (from, to) in [
        (
            "_count{route=\"/nope\",method=\"GET\",status=\"4XX\"} 1",
            "_count{route=\"/nope\",method=\"GET\",status=\"4XX\"} 2",
        ),
        ("_count{route=\"/nope\"", "_count{route=\"/other\""),
        ("_sum{route=\"/nope\"", "_sum{route=\"/other\""),
        ("bucket{le=\"0.05\"", "bucket{le=\"0.1\""),
        (
            "bucket{le=\"0.05\",route=\"/nope\"",
            "bucket{le=\"0.05\",route=\"/x\"",
        ),
        (
            "length_bytes_bucket{le=\"5\",route=\"/nope\",method=\"GET\",status=\"4XX\"} 1",
            "length_bytes_bucket{le=\"5\",route=\"/nope\",method=\"GET\",status=\"4XX\"} 0",
        ),
    ] {
        assert!(metrics_change_detected(from, to), "{from} -> {to}");
    }
    for (from, to) in [
        (
            "seconds_bucket{le=\"0.05\",route=\"/nope\",method=\"GET\",status=\"4XX\"} 1",
            "seconds_bucket{le=\"0.05\",route=\"/nope\",method=\"GET\",status=\"4XX\"} 0",
        ),
        ("0.001028805", "0.5"),
    ] {
        assert!(!metrics_change_detected(from, to), "{from} -> {to}");
    }
}

/// A body in prom-client's layout: blank lines, declaration order, `le` first,
/// `Nan`, JavaScript number spelling, families without samples.
const PROM_CLIENT_BODY: &str = concat!(
    "# HELP github_ratelimit_remaining_total The total amount of Rate Limit requests remaining\n",
    "# TYPE github_ratelimit_remaining_total gauge\n",
    "github_ratelimit_remaining_total{installationId=\"176535\"} Nan\n",
    "\n",
    "# HELP github_ratelimit_limit_total The total amount of Rate Limit requests limit\n",
    "# TYPE github_ratelimit_limit_total gauge\n",
    "github_ratelimit_limit_total{installationId=\"176535\"} 1e+21\n",
    "\n",
    "# HELP http_request_duration_seconds Duration of HTTP requests in seconds\n",
    "# TYPE http_request_duration_seconds histogram\n",
    "http_request_duration_seconds_bucket{le=\"0.05\",route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\n",
    "http_request_duration_seconds_bucket{le=\"+Inf\",route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\n",
    "http_request_duration_seconds_sum{route=\"/nope\",method=\"GET\",status=\"4XX\"} 0.001\n",
    "http_request_duration_seconds_count{route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\n",
    "\n",
    "# HELP http_requests_total Counter for total requests received\n",
    "# TYPE http_requests_total counter\n",
    "http_requests_total{route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\n",
    "\n",
    "# HELP http_request_length_bytes Content-Length of HTTP request\n",
    "# TYPE http_request_length_bytes histogram\n",
);

/// The samples of [`PROM_CLIENT_BODY`] in the tikv `prometheus` crate's layout.
const TIKV_BODY: &str = concat!(
    "# HELP github_ratelimit_limit_total The total amount of Rate Limit requests limit\n",
    "# TYPE github_ratelimit_limit_total gauge\n",
    "github_ratelimit_limit_total{installationId=\"176535\"} 1000000000000000000000\n",
    "# HELP github_ratelimit_remaining_total The total amount of Rate Limit requests remaining\n",
    "# TYPE github_ratelimit_remaining_total gauge\n",
    "github_ratelimit_remaining_total{installationId=\"176535\"} NaN\n",
    "# HELP http_request_duration_seconds Duration of HTTP requests in seconds\n",
    "# TYPE http_request_duration_seconds histogram\n",
    "http_request_duration_seconds_bucket{method=\"GET\",route=\"/nope\",status=\"4XX\",le=\"0.05\"} 1\n",
    "http_request_duration_seconds_bucket{method=\"GET\",route=\"/nope\",status=\"4XX\",le=\"+Inf\"} 1\n",
    "http_request_duration_seconds_sum{method=\"GET\",route=\"/nope\",status=\"4XX\"} 0.002\n",
    "http_request_duration_seconds_count{method=\"GET\",route=\"/nope\",status=\"4XX\"} 1\n",
    "# HELP http_requests_total Counter for total requests received\n",
    "# TYPE http_requests_total counter\n",
    "http_requests_total{method=\"GET\",route=\"/nope\",status=\"4XX\"} 1\n",
);

/// Whether two `/metrics` bodies compare equal after normalization.
fn metrics_bodies_equal(expected: &str, actual: &str) -> bool {
    compare(
        &metrics_run(expected),
        &metrics_run(actual),
        Side::Reference,
    )
    .is_ok()
}

/// Whether [`TIKV_BODY`] changed by `from` -> `to` still equals [`PROM_CLIENT_BODY`].
fn tikv_change_hidden(from: &str, to: &str) -> bool {
    assert!(TIKV_BODY.contains(from), "{from}");
    metrics_bodies_equal(PROM_CLIENT_BODY, &TIKV_BODY.replacen(from, to, 1))
}

#[test]
fn rule_metrics_exposition_near_miss_kept() {
    for (from, to) in [
        (
            "# TYPE http_requests_total counter",
            "# TYPE http_requests_total gauge",
        ),
        (
            "http_requests_total{method=\"GET\",route=\"/nope\",status=\"4XX\"} 1",
            "http_requests_total{method=\"GET\",route=\"/nope\",status=\"4XX\"} 1\nhttp_requests_total{method=\"GET\",route=\"/x\",status=\"4XX\"} 1",
        ),
        (
            "http_request_duration_seconds_count{method=\"GET\"",
            "http_request_duration_seconds_count{method=\"POST\"",
        ),
    ] {
        assert!(!tikv_change_hidden(from, to), "{from} -> {to}");
    }
}

#[test]
fn metrics_exposition_ignores_layout() {
    assert!(metrics_bodies_equal(PROM_CLIENT_BODY, TIKV_BODY));
    assert!(metrics_bodies_equal(TIKV_BODY, PROM_CLIENT_BODY));
}

#[test]
fn metrics_exposition_keeps_values() {
    for (from, to) in [
        (
            "4XX\"} 1\n# HELP http_requests",
            "4XX\"} 2\n# HELP http_requests",
        ),
        ("} NaN", "} 0"),
        ("} 1000000000000000000000", "} 1000000000000000000001000"),
        (
            "_count{method=\"GET\",route=\"/nope\",status=\"4XX\"} 1",
            "_count{method=\"GET\",route=\"/nope\",status=\"4XX\"} 0",
        ),
    ] {
        assert!(!tikv_change_hidden(from, to), "{from} -> {to}");
    }
}

#[test]
fn metrics_exposition_keeps_negative_zero() {
    let gauge = |value: &str| format!("# HELP g G\n# TYPE g gauge\ng {value}\n");
    assert!(!metrics_bodies_equal(&gauge("0"), &gauge("-0")));
    assert!(metrics_bodies_equal(&gauge("0"), &gauge("0.0")));
}

#[test]
fn metrics_exposition_keeps_labels() {
    for (from, to) in [
        (
            "http_requests_total{method=\"GET\",route=\"/nope\"",
            "http_requests_total{method=\"GET\",route=\"/other\"",
        ),
        (
            "http_requests_total{method=\"GET\",",
            "http_requests_total{",
        ),
        (
            "http_requests_total{method=\"GET\",",
            "http_requests_total{extra=\"1\",method=\"GET\",",
        ),
        (
            "{installationId=\"176535\"} NaN",
            "{installationid=\"176535\"} NaN",
        ),
    ] {
        assert!(!tikv_change_hidden(from, to), "{from} -> {to}");
    }
}

#[test]
fn metrics_exposition_keeps_missing_family() {
    let without_counter = TIKV_BODY.replacen(
        "# HELP http_requests_total Counter for total requests received\n# TYPE http_requests_total counter\nhttp_requests_total{method=\"GET\",route=\"/nope\",status=\"4XX\"} 1\n",
        "",
        1,
    );
    assert_ne!(without_counter, TIKV_BODY);
    assert!(!metrics_bodies_equal(PROM_CLIENT_BODY, &without_counter));
    let extra = format!(
        "{TIKV_BODY}# HELP extra_total An extra family\n# TYPE extra_total counter\nextra_total 1\n"
    );
    assert!(!metrics_bodies_equal(PROM_CLIENT_BODY, &extra));
}

#[test]
fn metrics_exposition_keeps_help_text() {
    for (from, to) in [
        (
            "Counter for total requests received",
            "Counter for total requests received.",
        ),
        (
            "# HELP http_requests_total Counter",
            "# HELP http_requests_total  Counter",
        ),
    ] {
        assert!(!tikv_change_hidden(from, to), "{from} -> {to}");
    }
    let escaped =
        |help: &str| format!("# HELP a_total {help}\n# TYPE a_total counter\na_total 1\n");
    assert!(metrics_bodies_equal(
        &escaped("a\\\\b\\nc"),
        &escaped("a\\\\b\\nc")
    ));
    assert!(!metrics_bodies_equal(
        &escaped("a\\\\b\\nc"),
        &escaped("a\\\\b nc")
    ));
}

#[test]
fn metrics_exposition_keeps_bucket_bounds() {
    for (from, to) in [
        ("le=\"0.05\"", "le=\"0.050\""),
        ("le=\"0.05\"", "le=\"5e-2\""),
        ("le=\"+Inf\"", "le=\"Inf\""),
    ] {
        assert!(!tikv_change_hidden(from, to), "{from} -> {to}");
    }
}

#[test]
fn metrics_exposition_keeps_nan_label_value() {
    let with_label = |value: &str| {
        format!("# HELP a_total A\n# TYPE a_total counter\na_total{{v=\"{value}\"}} 1\n")
    };
    assert!(!metrics_bodies_equal(
        &with_label("Nan"),
        &with_label("NaN")
    ));
    assert!(metrics_bodies_equal(&with_label("Nan"), &with_label("Nan")));
}

#[test]
fn metrics_exposition_keeps_escaped_label_value() {
    let with_route = |route: &str, order_le_first: bool| {
        let labels = if order_le_first {
            format!("le=\"+Inf\",route=\"{route}\"")
        } else {
            format!("route=\"{route}\",le=\"+Inf\"")
        };
        format!(
            "# HELP h H\n# TYPE h histogram\nh_bucket{{{labels}}} 1\nh_sum{{route=\"{route}\"}} 1\nh_count{{route=\"{route}\"}} 1\n"
        )
    };
    let route = r#"/a\"b\\c,d=\"}"#;
    assert!(metrics_bodies_equal(
        &with_route(route, true),
        &with_route(route, false)
    ));
    assert!(!metrics_bodies_equal(
        &with_route(route, true),
        &with_route(r#"/a\"b\\d,d=\"}"#, false)
    ));
    assert!(!metrics_bodies_equal(
        &with_route(route, true),
        &with_route(r#"/a\"b\\c,d=\""#, false)
    ));
}

#[test]
fn metrics_exposition_fails_closed_on_duplicates_and_unknown_escapes() {
    // Each body is out of canonical order, so a rendering would change it.
    for body in [
        // The same family in two blocks.
        "# HELP a_total A\n# TYPE a_total counter\na_total 1\n# HELP b_total B\n# TYPE b_total counter\nb_total 1\n# HELP a_total A\n# TYPE a_total counter\na_total{x=\"1\"} 1\n",
        "# HELP a_total A\na_total 1\n# HELP b_total B\n# TYPE b_total counter\nb_total 1\n# TYPE a_total counter\na_total{x=\"1\"} 1\n",
        // A second HELP or TYPE line in one block.
        "# HELP b_total B\n# TYPE b_total counter\nb_total 1\n# HELP a_total A\n# HELP a_total A\n# TYPE a_total counter\na_total 1\n",
        "# HELP b_total B\n# TYPE b_total counter\nb_total 1\n# HELP a_total A\n# TYPE a_total counter\n# TYPE a_total counter\na_total 1\n",
        // A label name twice in one sample.
        "# HELP b_total B\n# TYPE b_total counter\nb_total 1\n# HELP a_total A\n# TYPE a_total counter\na_total{x=\"2\",x=\"1\"} 1\n",
        // Escapes the text format does not define, in a label value and in a HELP text.
        "# HELP b_total B\n# TYPE b_total counter\nb_total 1\n# HELP a_total A\n# TYPE a_total counter\na_total{x=\"\\t\"} 1\n",
        "# HELP b_total B\n# TYPE b_total counter\nb_total 1\n# HELP a_total A\\t\n# TYPE a_total counter\na_total 1\n",
        // A label value whose closing quote is escaped.
        "# HELP b_total B\n# TYPE b_total counter\nb_total 1\n# HELP a_total A\n# TYPE a_total counter\na_total{x=\"a\\\"} 1\n",
    ] {
        assert_eq!(metrics_run(body).http[0].body, body);
    }
}

#[test]
fn metrics_exposition_runs_after_the_other_metrics_rules() {
    let position = |name: &str| {
        RULES
            .iter()
            .position(|rule| rule.name == name)
            .unwrap_or_else(|| panic!("no rule {name}"))
    };
    let exposition = position("metrics_exposition");
    assert!(position("metrics_runtime") < exposition);
    assert!(position("metrics_timing") < exposition);
}

#[test]
fn metrics_exposition_unparseable_body_stays_raw() {
    for body in [
        "# HELP a_total A\n# TYPE a_total counter\na_total 1\n# EOF\n",
        "# HELP a_total A\n# TYPE a_total counter\na_total 1\n# a comment\n",
        "# HELP a_total A\n# TYPE a_total counter\na_total{x=\"1} 1\n",
        "# HELP a_total A\n# TYPE a_total counter\na_total{x=1} 1\n",
        "# HELP a_total A\n# TYPE a_total counter\na_total one\n",
        "# HELP a_total A\n# TYPE a_total counter\na_total 1 1700000000\n",
        "# HELP a_total A\n# TYPE a_total counter\nb_total 1\n",
        "# HELP a_total A\n# TYPE a_total counter\na_total <timing>\n",
        "# HELP a_total A\n# TYPE a_total bogus\na_total 1\n",
        "a_total 1\n",
        "mergeable_events_total 1",
    ] {
        assert_eq!(metrics_run(body).http[0].body, body);
    }
}
