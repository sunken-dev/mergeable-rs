//! `cargo xtask github-schemas`: vendors the GitHub REST response schemas the
//! fixture realism test checks `harness/fixtures/github/*.json` against.
//!
//! Downloads the dereferenced descriptions in [`DESCRIPTIONS`] (GHES 3.23,
//! api.github.com and GHES 3.16) of github/rest-api-description (MIT) at a
//! pinned commit, takes the `application/json` response schema of each
//! operation in [`SCHEMAS`] (GHES 3.23 and api.github.com) and in
//! [`CLASSIC_SCHEMAS`] (the classic Projects API, GHES 3.16 only), converts it from `OpenAPI` 3.0 to JSON Schema draft 4
//! (`nullable` becomes a `null` type) and writes it to
//! `harness/fixtures/github/schemas/<description>/<name>.schema.json`. A manual
//! step; tests read only the vendored files.
//!
//! The `application/json` request body schema of each webhook in
//! [`WEBHOOK_SCHEMAS`] (the `x-webhooks` section of GHES 3.23 and api.github.com)
//! is vendored the same way, for the payload fixtures.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{Map, Value};

/// Commit of github/rest-api-description the schemas are taken from.
pub const COMMIT: &str = "36dd877176930e2f62cba7f678b818a7af1dad65";

/// Schema name, operation id and response status.
pub const SCHEMAS: [(&str, &str, &str); 24] = [
    (
        "apps.create-installation-access-token",
        "apps/create-installation-access-token",
        "201",
    ),
    ("apps.list-installations", "apps/list-installations", "200"),
    (
        "apps.list-repos-accessible-to-installation",
        "apps/list-repos-accessible-to-installation",
        "200",
    ),
    ("checks.create", "checks/create", "201"),
    ("checks.update", "checks/update", "200"),
    ("issues.create-comment", "issues/create-comment", "201"),
    ("issues.get", "issues/get", "200"),
    ("issues.list-comments", "issues/list-comments", "200"),
    (
        "issues.list-labels-on-issue",
        "issues/list-labels-on-issue",
        "200",
    ),
    ("pulls.get", "pulls/get", "200"),
    ("pulls.list-commits", "pulls/list-commits", "200"),
    ("pulls.list-files", "pulls/list-files", "200"),
    ("pulls.list-reviews", "pulls/list-reviews", "200"),
    ("pulls.merge", "pulls/merge", "200"),
    ("pulls.request-reviewers", "pulls/request-reviewers", "201"),
    ("rate-limit.get", "rate-limit/get", "200"),
    ("repos.compare-commits", "repos/compare-commits", "200"),
    ("repos.get-all-topics", "repos/get-all-topics", "200"),
    ("repos.get-content", "repos/get-content", "200"),
    (
        "repos.list-collaborators",
        "repos/list-collaborators",
        "200",
    ),
    (
        "repos.list-pull-requests-associated-with-commit",
        "repos/list-pull-requests-associated-with-commit",
        "200",
    ),
    (
        "search.issues-and-pull-requests",
        "search/issues-and-pull-requests",
        "200",
    ),
    (
        "teams.get-membership-for-user-in-org",
        "teams/get-membership-for-user-in-org",
        "200",
    ),
    (
        "teams.list-members-in-org",
        "teams/list-members-in-org",
        "200",
    ),
];

/// Schema name and key in the `x-webhooks` section of each webhook the payload
/// fixtures stand for.
pub const WEBHOOK_SCHEMAS: [(&str, &str); 7] = [
    ("webhooks.check-run-rerequested", "check-run-rerequested"),
    ("webhooks.check-suite-completed", "check-suite-completed"),
    ("webhooks.installation-created", "installation-created"),
    ("webhooks.issues-opened", "issues-opened"),
    ("webhooks.pull-request-edited", "pull-request-edited"),
    ("webhooks.push", "push"),
    ("webhooks.status", "status"),
];

const DRAFT4: &str = "http://json-schema.org/draft-04/schema#";

/// Directory name (under `harness/fixtures/github/schemas`) and path in the
/// repository of each description the schemas are taken from.
pub const DESCRIPTIONS: [(&str, &str); 3] = [
    (
        "ghes-3.23",
        "descriptions/ghes-3.23/dereferenced/ghes-3.23.deref.json",
    ),
    (
        "api.github.com",
        "descriptions/api.github.com/dereferenced/api.github.com.deref.json",
    ),
    (
        CLASSIC_DESCRIPTION,
        "descriptions/ghes-3.16/dereferenced/ghes-3.16.deref.json",
    ),
];

/// The only description that still has the classic Projects API (GHES before
/// 3.17, design 6.3); it holds the operations of [`CLASSIC_SCHEMAS`] and none
/// of [`SCHEMAS`] is taken from it.
pub const CLASSIC_DESCRIPTION: &str = "ghes-3.16";

/// Schema name, operation id and response status of the classic Projects API
/// in [`CLASSIC_DESCRIPTION`].
pub const CLASSIC_SCHEMAS: [(&str, &str, &str); 3] = [
    ("projects.list-cards", "projects-classic/list-cards", "200"),
    (
        "projects.list-columns",
        "projects-classic/list-columns",
        "200",
    ),
    (
        "projects.list-for-repo",
        "projects-classic/list-for-repo",
        "200",
    ),
];

/// Downloads each description and writes the schemas of [`SCHEMAS`] for
/// `api.github.com` and GHES 3.23, and those of [`CLASSIC_SCHEMAS`] for [`CLASSIC_DESCRIPTION`].
///
/// # Errors
/// Fails when a download, parsing, extraction or writing fails.
pub fn run(root: &Path) -> Result<(), String> {
    for (name, path) in DESCRIPTIONS {
        let url = format!(
            "https://raw.githubusercontent.com/github/rest-api-description/{COMMIT}/{path}"
        );
        let download = root.join(format!("target/github-schemas/{name}.deref.json"));
        let parent = download.parent().expect("download path has a parent");
        fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
        eprintln!("downloading {url}");
        let status = Command::new("curl")
            .args(["--silent", "--show-error", "--fail", "--location"])
            .args(["--user-agent", "xtask-github-schemas"])
            .arg("--output")
            .arg(&download)
            .arg(&url)
            .status()
            .map_err(|error| format!("cannot run curl: {error}"))?;
        if !status.success() {
            return Err(format!("downloading {url} failed: {status}"));
        }
        let text = fs::read_to_string(&download)
            .map_err(|error| format!("{}: {error}", download.display()))?;
        let description: Value = serde_json::from_str(&text)
            .map_err(|error| format!("{}: {error}", download.display()))?;
        let out_dir = root.join("harness/fixtures/github/schemas").join(name);
        fs::create_dir_all(&out_dir).map_err(|error| format!("{}: {error}", out_dir.display()))?;
        let schemas: &[(&str, &str, &str)] = if name == CLASSIC_DESCRIPTION {
            &CLASSIC_SCHEMAS
        } else {
            &SCHEMAS
        };
        for &(schema_name, operation, status) in schemas {
            let schema = response_schema(&description, operation, status)
                .map_err(|error| format!("{name}: {error}"))?;
            write_schema(&out_dir, schema_name, &schema)?;
        }
        if name != CLASSIC_DESCRIPTION {
            for (schema_name, webhook) in WEBHOOK_SCHEMAS {
                let schema = webhook_schema(&description, webhook)
                    .map_err(|error| format!("{name}: {error}"))?;
                write_schema(&out_dir, schema_name, &schema)?;
            }
        }
    }
    Ok(())
}

fn write_schema(out_dir: &Path, schema_name: &str, schema: &Value) -> Result<(), String> {
    let file = out_dir.join(format!("{schema_name}.schema.json"));
    let mut json = serde_json::to_string_pretty(schema).expect("a JSON value serializes");
    json.push('\n');
    fs::write(&file, json).map_err(|error| format!("{}: {error}", file.display()))?;
    eprintln!("wrote {}", file.display());
    Ok(())
}

/// The `application/json` request body schema of webhook `key` in `x-webhooks`, as JSON Schema draft 4.
fn webhook_schema(description: &Value, key: &str) -> Result<Value, String> {
    let schema = &description["x-webhooks"][key]["post"]["requestBody"]["content"]["application/json"]
        ["schema"];
    if schema.is_null() {
        return Err(format!("no webhook {key} with an application/json schema"));
    }
    let mut converted = to_json_schema(schema);
    if let Value::Object(map) = &mut converted {
        map.insert("$schema".into(), DRAFT4.into());
    }
    Ok(converted)
}

/// The `application/json` schema of the `status` response of `operation`, as JSON Schema draft 4.
fn response_schema(description: &Value, operation: &str, status: &str) -> Result<Value, String> {
    let found = description["paths"]
        .as_object()
        .into_iter()
        .flat_map(Map::values)
        .filter_map(Value::as_object)
        .flat_map(Map::values)
        .find(|candidate| candidate["operationId"] == operation)
        .ok_or_else(|| format!("no operation {operation}"))?;
    let schema = &found["responses"][status]["content"]["application/json"]["schema"];
    if schema.is_null() {
        return Err(format!(
            "operation {operation} has no application/json schema for status {status}"
        ));
    }
    let mut converted = to_json_schema(schema);
    if let Value::Object(map) = &mut converted {
        map.insert("$schema".into(), DRAFT4.into());
    }
    Ok(converted)
}

/// Converts an `OpenAPI` 3.0 schema object to JSON Schema: `nullable: true`
/// admits `null`, recursively through every subschema keyword.
fn to_json_schema(schema: &Value) -> Value {
    let Value::Object(map) = schema else {
        return schema.clone();
    };
    let mut converted = Map::new();
    for (key, value) in map {
        let value = match key.as_str() {
            "properties" | "patternProperties" => match value {
                Value::Object(properties) => Value::Object(
                    properties
                        .iter()
                        .map(|(name, property)| (name.clone(), to_json_schema(property)))
                        .collect(),
                ),
                other => other.clone(),
            },
            "items" | "additionalProperties" | "not" => to_json_schema(value),
            "allOf" | "anyOf" | "oneOf" => match value {
                Value::Array(schemas) => schemas.iter().map(to_json_schema).collect(),
                other => other.clone(),
            },
            _ => value.clone(),
        };
        converted.insert(key.clone(), value);
    }
    if converted.remove("nullable") != Some(Value::Bool(true)) {
        return Value::Object(converted);
    }
    match converted.get("type").cloned() {
        Some(Value::String(kind)) => {
            converted.insert("type".into(), serde_json::json!([kind, "null"]));
            if let Some(Value::Array(values)) = converted.get_mut("enum")
                && !values.contains(&Value::Null)
            {
                values.push(Value::Null);
            }
            Value::Object(converted)
        }
        _ => serde_json::json!({"anyOf": [Value::Object(converted), {"type": "null"}]}),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn nullable_type_admits_null() {
        let schema = json!({"type": "string", "nullable": true, "format": "uri"});
        assert_eq!(
            to_json_schema(&schema),
            json!({"type": ["string", "null"], "format": "uri"})
        );
    }

    #[test]
    fn nullable_enum_lists_null() {
        let schema = json!({"type": "string", "nullable": true, "enum": ["a", "b"]});
        assert_eq!(
            to_json_schema(&schema),
            json!({"type": ["string", "null"], "enum": ["a", "b", null]})
        );
    }

    #[test]
    fn nullable_enum_already_listing_null_keeps_it_once() {
        let schema = json!({"type": "string", "nullable": true, "enum": ["a", null]});
        assert_eq!(
            to_json_schema(&schema),
            json!({"type": ["string", "null"], "enum": ["a", null]})
        );
    }

    #[test]
    fn nullable_without_type_becomes_any_of_null() {
        let schema = json!({"nullable": true, "allOf": [{"type": "object"}]});
        assert_eq!(
            to_json_schema(&schema),
            json!({"anyOf": [{"allOf": [{"type": "object"}]}, {"type": "null"}]})
        );
    }

    #[test]
    fn converts_nested_schemas_but_not_property_names() {
        let schema = json!({
            "type": "object",
            "properties": {
                "nullable": {"type": "boolean"},
                "list": {"type": "array", "items": {"type": "integer", "nullable": true}},
                "map": {"type": "object", "additionalProperties": {"type": "string", "nullable": true}},
                "choice": {"oneOf": [{"type": "string", "nullable": true}, {"type": "integer"}]}
            }
        });
        let converted = to_json_schema(&schema);
        assert_eq!(
            converted["properties"]["nullable"],
            json!({"type": "boolean"})
        );
        assert_eq!(
            converted["properties"]["list"]["items"]["type"],
            json!(["integer", "null"])
        );
        assert_eq!(
            converted["properties"]["map"]["additionalProperties"]["type"],
            json!(["string", "null"])
        );
        assert_eq!(
            converted["properties"]["choice"]["oneOf"][0]["type"],
            json!(["string", "null"])
        );
    }

    #[test]
    fn extracts_the_json_request_schema_of_a_webhook() {
        let description = json!({"x-webhooks": {"status": {"post": {"requestBody": {"content": {
            "application/json": {"schema": {"type": "object", "nullable": true}}
        }}}}}});
        let schema = webhook_schema(&description, "status").unwrap();
        assert_eq!(schema["$schema"], DRAFT4);
        assert_eq!(schema["type"], json!(["object", "null"]));
        assert!(
            webhook_schema(&description, "push")
                .unwrap_err()
                .contains("push")
        );
    }

    #[test]
    fn extracts_the_json_response_schema_of_an_operation() {
        let description = json!({"paths": {"/a": {
            "parameters": [],
            "post": {"operationId": "x/create", "responses": {
                "201": {"content": {
                    "application/vnd.github.object": {"schema": {"type": "string"}},
                    "application/json": {"schema": {"type": "object", "nullable": true}}
                }}
            }}
        }}});
        let schema = response_schema(&description, "x/create", "201").unwrap();
        assert_eq!(schema["$schema"], DRAFT4);
        assert_eq!(schema["type"], json!(["object", "null"]));
        let missing = response_schema(&description, "x/create", "200").unwrap_err();
        assert!(
            missing.contains("x/create") && missing.contains("200"),
            "{missing}"
        );
        assert!(response_schema(&description, "y/get", "200").is_err());
    }
}
