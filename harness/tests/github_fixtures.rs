//! Realism check of the GitHub response fixtures and of the stub bodies built
//! from them: each validates against the response schema of its operation in
//! GitHub's REST API descriptions (GHES and api.github.com), vendored under
//! `harness/fixtures/github/schemas` (see the README there).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use harness::fixtures::{fixture_dir, github_fixture_dir};
use harness::run::is_example;
use harness::scenario::{Scenario, load_all};

/// Subdirectories of `schemas` for the descriptions every fixture except [`CLASSIC_PROJECTS`] validates against.
const DESCRIPTIONS: [&str; 2] = ["ghes-3.23", "api.github.com"];

/// Fixture name and the schema (`schemas/<description>/<schema>.schema.json`)
/// of the response it stands for. Every fixture has one.
const SCHEMAS: [(&str, &str); 27] = [
    (
        "apps.create-installation-access-token",
        "apps.create-installation-access-token",
    ),
    ("apps.list-installations", "apps.list-installations"),
    (
        "apps.list-repos-accessible-to-installation",
        "apps.list-repos-accessible-to-installation",
    ),
    ("checks.create", "checks.create"),
    ("checks.update", "checks.update"),
    ("issues.create-comment", "issues.create-comment"),
    ("issues.get", "issues.get"),
    ("issues.list-comments", "issues.list-comments"),
    ("issues.list-labels-on-issue", "issues.list-labels-on-issue"),
    ("projects.list-cards", "projects.list-cards"),
    ("projects.list-columns", "projects.list-columns"),
    ("projects.list-for-repo", "projects.list-for-repo"),
    ("pulls.get", "pulls.get"),
    ("pulls.list-commits", "pulls.list-commits"),
    ("pulls.list-files", "pulls.list-files"),
    ("pulls.list-reviews", "pulls.list-reviews"),
    ("pulls.merge", "pulls.merge"),
    ("pulls.request-reviewers", "pulls.request-reviewers"),
    ("rate-limit.get", "rate-limit.get"),
    ("repos.compare-commits", "repos.compare-commits"),
    ("repos.get-all-topics", "repos.get-all-topics"),
    ("repos.get-content.file", "repos.get-content"),
    ("repos.list-collaborators", "repos.list-collaborators"),
    (
        "repos.list-pull-requests-associated-with-commit",
        "repos.list-pull-requests-associated-with-commit",
    ),
    (
        "search.issues-and-pull-requests",
        "search.issues-and-pull-requests",
    ),
    (
        "teams.get-membership-for-user-in-org",
        "teams.get-membership-for-user-in-org",
    ),
    ("teams.list-members-in-org", "teams.list-members-in-org"),
];

/// Fixtures of the classic Projects API. The pinned descriptions of GHES 3.23
/// and api.github.com no longer have it; GHES 3.16 does (design 6.3), so they
/// validate against that description only.
const CLASSIC_PROJECTS: [&str; 3] = [
    "projects.list-cards",
    "projects.list-columns",
    "projects.list-for-repo",
];

/// Subdirectory of `schemas` holding the schemas of [`CLASSIC_PROJECTS`].
const CLASSIC_DESCRIPTION: &str = "ghes-3.16";

/// Scenarios whose fixture-based bodies deliberately break the schema, with the reason.
const UNREALISTIC: [(&str, &str); 1] = [(
    "validators/options/no_empty_label_number_element",
    "a label name that is a number, from the JS unit test of the no_empty option",
)];

fn read_json(path: &Path) -> serde_json::Value {
    let text =
        fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn fixture_names() -> BTreeSet<String> {
    fs::read_dir(github_fixture_dir())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn schema_of(fixture: &str) -> &'static str {
    SCHEMAS
        .iter()
        .find(|(name, _)| *name == fixture)
        .map_or_else(
            || panic!("fixture {fixture} has no schema"),
            |(_, schema)| *schema,
        )
}

/// Every message of `instance` failing `schema_name` in each description that has it (GHES 3.16 for the classic Projects fixtures, else GHES 3.23 and api.github.com), empty when it validates.
fn schema_errors(schema_name: &str, instance: &serde_json::Value) -> Vec<String> {
    let mut errors = Vec::new();
    let descriptions: &[&str] = if CLASSIC_PROJECTS.contains(&schema_name) {
        &[CLASSIC_DESCRIPTION]
    } else {
        &DESCRIPTIONS
    };
    for description in descriptions {
        let schema = read_json(
            &github_fixture_dir().join(format!("schemas/{description}/{schema_name}.schema.json")),
        );
        let validator = jsonschema::draft4::options()
            .should_validate_formats(true)
            .build(&schema)
            .unwrap_or_else(|error| panic!("schema {description}/{schema_name}: {error}"));
        errors.extend(
            validator
                .iter_errors(instance)
                .map(|error| format!("{description}: {}: {error}", error.instance_path())),
        );
    }
    errors
}

fn scenarios() -> Vec<Scenario> {
    load_all(&Path::new(env!("CARGO_MANIFEST_DIR")).join("scenarios")).unwrap()
}

/// Payload fixture name and the schema of the webhook it stands for.
const PAYLOAD_SCHEMAS: [(&str, &str); 5] = [
    ("check_run.payload", "webhooks.check-run-rerequested"),
    ("check_suite.payload", "webhooks.check-suite-completed"),
    ("issues.payload", "webhooks.issues-opened"),
    ("push.payload", "webhooks.push"),
    ("status.payload", "webhooks.status"),
];

#[test]
fn payload_fixtures_validate_against_their_webhook_schemas() {
    let mut failures = Vec::new();
    for (name, schema) in PAYLOAD_SCHEMAS {
        let payload = read_json(&fixture_dir().join(format!("{name}.json")));
        for error in schema_errors(schema, &payload) {
            failures.push(format!("{name}: {error}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Schema errors of the reference's `pr.payload` fixture, kept unchanged: fields its 2019 payload lacks.
/// Array indexes are shown as `*`.
const PR_PAYLOAD_KNOWN_ERRORS: [&str; 4] = [
    "/pull_request: \"auto_merge\" is a required property",
    "/pull_request/labels/*: \"archived_at\" is a required property",
    "/pull_request/labels/*: \"archived_by\" is a required property",
    "/pull_request/requested_teams/*: \"type\" is a required property",
];

/// The schema errors of `payload` against `schema_name` as `path: message`, array indexes shown as `*`.
fn error_set(schema_name: &str, payload: &serde_json::Value) -> BTreeSet<String> {
    schema_errors(schema_name, payload)
        .into_iter()
        .map(|error| {
            let (_, rest) = error.split_once(": ").unwrap();
            let (path, message) = rest.split_once(": ").unwrap();
            let path: Vec<&str> = path
                .split('/')
                .map(|part| {
                    if !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()) {
                        "*"
                    } else {
                        part
                    }
                })
                .collect();
            format!("{}: {message}", path.join("/"))
        })
        .collect()
}

fn known(errors: &[&str]) -> BTreeSet<String> {
    errors.iter().map(|e| (*e).to_owned()).collect()
}

#[test]
fn pr_payload_fails_its_webhook_schema_only_in_the_known_fields() {
    let payload = read_json(&fixture_dir().join("pr.payload.json"));
    assert_eq!(
        error_set("webhooks.pull-request-edited", &payload),
        known(&PR_PAYLOAD_KNOWN_ERRORS)
    );
}

/// Schema errors of the reference's `installation-created.json` (scheduler tests), kept unchanged: its 2018 payload lacks fields and has Unix timestamps.
const INSTALLATION_PAYLOAD_KNOWN_ERRORS: [&str; 6] = [
    "/installation: \"app_slug\" is a required property",
    "/installation: \"suspended_at\" is a required property",
    "/installation: \"suspended_by\" is a required property",
    "/installation/created_at: 1525109898 is not of type \"string\"",
    "/installation/updated_at: 1525109899 is not of type \"string\"",
    "/repositories/*: \"node_id\" is a required property",
];

#[test]
fn installation_payload_fails_its_webhook_schema_only_in_the_known_fields() {
    let payload = read_json(&fixture_dir().join("installation.payload.json"));
    assert_eq!(
        error_set("webhooks.installation-created", &payload),
        known(&INSTALLATION_PAYLOAD_KNOWN_ERRORS)
    );
}

#[test]
fn webhook_schemas_reject_an_incomplete_payload() {
    let mut payload = read_json(&fixture_dir().join("check_suite.payload.json"));
    payload["check_suite"]
        .as_object_mut()
        .unwrap()
        .remove("head_sha");
    assert_ne!(
        schema_errors("webhooks.check-suite-completed", &payload),
        Vec::<String>::new()
    );
}

#[test]
fn check_suite_and_status_payloads_describe_the_pull_request_of_pr_payload() {
    let pr = read_json(&fixture_dir().join("pr.payload.json"));
    let suite = read_json(&fixture_dir().join("check_suite.payload.json"));
    let status = read_json(&fixture_dir().join("status.payload.json"));
    let head_sha = &pr["pull_request"]["head"]["sha"];
    let suite_pull = &suite["check_suite"]["pull_requests"][0];
    assert_eq!(&suite["check_suite"]["head_sha"], head_sha);
    assert_eq!(&status["sha"], head_sha);
    assert_eq!(&suite_pull["number"], &pr["pull_request"]["number"]);
    assert_eq!(
        &suite_pull["base"]["ref"],
        &pr["pull_request"]["base"]["ref"]
    );
    for payload in [&pr, &suite, &status] {
        assert_eq!(payload["repository"], pr["repository"]);
        assert_eq!(payload["installation"], pr["installation"]);
    }
}

#[test]
fn issues_and_check_run_payloads_describe_the_pull_request_of_pr_payload() {
    let pr = read_json(&fixture_dir().join("pr.payload.json"));
    let issues = read_json(&fixture_dir().join("issues.payload.json"));
    let check_run = read_json(&fixture_dir().join("check_run.payload.json"));
    let head_sha = &pr["pull_request"]["head"]["sha"];
    assert_eq!(issues["issue"]["number"], pr["pull_request"]["number"]);
    assert_eq!(&check_run["check_run"]["head_sha"], head_sha);
    assert_eq!(
        check_run["check_run"]["pull_requests"][0]["number"],
        pr["pull_request"]["number"]
    );
    for payload in [&issues, &check_run] {
        assert_eq!(payload["repository"], pr["repository"]);
        assert_eq!(payload["installation"], pr["installation"]);
    }
    let push = read_json(&fixture_dir().join("push.payload.json"));
    assert_eq!(push["installation"], pr["installation"]);
    assert_eq!(push["after"], *head_sha);
    assert_eq!(
        push["repository"]["full_name"],
        pr["repository"]["full_name"]
    );
}

#[test]
fn every_fixture_has_a_schema() {
    let listed: BTreeSet<String> = SCHEMAS.iter().map(|(name, _)| (*name).to_owned()).collect();
    assert_eq!(fixture_names(), listed);
}

#[test]
fn every_fixture_validates_against_its_schemas() {
    let mut failures = Vec::new();
    for (name, schema) in SCHEMAS {
        let fixture = read_json(&github_fixture_dir().join(format!("{name}.json")));
        for error in schema_errors(schema, &fixture) {
            failures.push(format!("{name}: {error}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn schemas_reject_the_unrealistic_bodies_they_replace() {
    assert_ne!(
        schema_errors("checks.create", &serde_json::json!({"id": 4})),
        Vec::<String>::new()
    );
    let label_without_color = serde_json::json!([{"name": "A"}]);
    assert_ne!(
        schema_errors("issues.list-labels-on-issue", &label_without_color),
        Vec::<String>::new()
    );
}

#[test]
fn list_fixtures_hold_exactly_one_element() {
    for name in fixture_names()
        .iter()
        .filter(|name| name.contains(".list-"))
    {
        let value = read_json(&github_fixture_dir().join(format!("{name}.json")));
        let elements = if name == "apps.list-repos-accessible-to-installation" {
            &value["repositories"]
        } else {
            &value
        };
        assert_eq!(elements.as_array().map(Vec::len), Some(1), "{name}");
    }
}

/// Every fixture-based stub body of every scenario with its location.
fn fixture_bodies(scenario: &Scenario) -> Vec<(String, &str, &serde_json::Value)> {
    let mut bodies = Vec::new();
    for (index, stub) in scenario.stubs.iter().enumerate() {
        for (position, response) in stub.responses.iter().enumerate() {
            if let Some(fixture) = &response.resolved_from {
                bodies.push((
                    format!("{} stubs[{index}].responses[{position}]", scenario.id),
                    fixture.as_str(),
                    &response.body,
                ));
            }
        }
    }
    bodies
}

#[test]
fn fixture_based_stub_bodies_validate_except_named_scenarios() {
    let mut failures = Vec::new();
    let mut unrealistic = BTreeSet::new();
    for scenario in scenarios() {
        for (location, fixture, body) in fixture_bodies(&scenario) {
            let errors = schema_errors(schema_of(fixture), body);
            if errors.is_empty() {
                continue;
            }
            if UNREALISTIC.iter().any(|(id, _)| *id == scenario.id) {
                unrealistic.insert(scenario.id.clone());
            } else {
                failures.push(format!("{location}: {}", errors.join("; ")));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let listed: BTreeSet<String> = UNREALISTIC.iter().map(|(id, _)| (*id).to_owned()).collect();
    assert_eq!(
        unrealistic, listed,
        "every listed scenario must still be unrealistic"
    );
}

#[test]
fn list_bodies_have_distinct_ids_and_one_user_id_per_login() {
    let mut failures = Vec::new();
    for scenario in scenarios() {
        for (location, _, body) in fixture_bodies(&scenario) {
            let Some(elements) = body.as_array() else {
                continue;
            };
            for key in ["id", "node_id", "sha"] {
                let values: Vec<_> = elements
                    .iter()
                    .filter_map(|element| element.get(key))
                    .collect();
                let distinct: BTreeSet<String> = values.iter().map(ToString::to_string).collect();
                if distinct.len() != values.len() {
                    failures.push(format!("{location}: repeated {key}"));
                }
            }
            let mut user_ids: BTreeMap<String, String> = BTreeMap::new();
            for user in elements.iter().filter_map(|element| element.get("user")) {
                let (login, id) = (user["login"].to_string(), user["id"].to_string());
                if user_ids.values().any(|seen| *seen == id) && user_ids.get(&login) != Some(&id) {
                    failures.push(format!("{location}: user id {id} shared by two logins"));
                }
                if user_ids
                    .insert(login.clone(), id.clone())
                    .is_some_and(|seen| seen != id)
                {
                    failures.push(format!("{location}: login {login} with two ids"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Every `(login, id)` of an object carrying both, anywhere in `value`.
fn logins_with_ids(value: &serde_json::Value, found: &mut Vec<(String, String)>) {
    match value {
        serde_json::Value::Object(map) => {
            if let (Some(login), Some(id)) =
                (map.get("login").and_then(|l| l.as_str()), map.get("id"))
            {
                found.push((login.to_owned(), id.to_string()));
            }
            for value in map.values() {
                logins_with_ids(value, found);
            }
        }
        serde_json::Value::Array(values) => {
            for value in values {
                logins_with_ids(value, found);
            }
        }
        _ => {}
    }
}

#[test]
fn every_scenario_has_one_id_per_login_and_one_login_per_id() {
    let mut failures = Vec::new();
    for scenario in scenarios()
        .iter()
        .filter(|scenario| !is_example(&scenario.id))
    {
        let mut found = Vec::new();
        for delivery in scenario.deliveries() {
            let mut payload = read_json(&fixture_dir().join(format!("{}.json", delivery.fixture)));
            json_patch::merge(&mut payload, &delivery.patch);
            logins_with_ids(&payload, &mut found);
        }
        for stub in &scenario.stubs {
            for response in &stub.responses {
                logins_with_ids(&response.body, &mut found);
            }
        }
        let mut ids: BTreeMap<&str, &str> = BTreeMap::new();
        let mut logins: BTreeMap<&str, &str> = BTreeMap::new();
        for (login, id) in &found {
            if ids.insert(login, id).is_some_and(|seen| seen != id) {
                failures.push(format!("{}: login {login} has two ids", scenario.id));
            }
            if logins.insert(id, login).is_some_and(|seen| seen != login) {
                failures.push(format!("{}: id {id} has two logins", scenario.id));
            }
        }
    }
    failures.dedup();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
