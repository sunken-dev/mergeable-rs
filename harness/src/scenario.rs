//! Scenario schema and loader.
//!
//! A scenario is one YAML file describing the stubbed world, the deliveries to
//! send and (once recorded) the expected outbound behaviour.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::expected::{Expected, RacyRead};

/// Error loading, validating or rewriting a scenario file.
#[derive(Debug, thiserror::Error)]
pub enum ScenarioError {
    /// The file or directory could not be read or written.
    #[error("{}: {source}", path.display())]
    Io {
        /// File or directory the operation failed on.
        path: PathBuf,
        /// Underlying I/O error.
        source: io::Error,
    },
    /// The file is not valid YAML for the scenario schema.
    #[error("{}: {source}", path.display())]
    Parse {
        /// File that failed to parse.
        path: PathBuf,
        /// Parser error, naming the offending field and position.
        source: Box<serde_saphyr::Error>,
    },
    /// The golden could not be serialized.
    #[error("{}: cannot serialize expected: {source}", path.display())]
    Serialize {
        /// File the golden was meant for.
        path: PathBuf,
        /// Serializer error.
        source: serde_saphyr::SerializeError,
    },
    /// A top-level key follows `expected:`.
    #[error("{}: top-level `expected:` must be the last key", path.display())]
    ExpectedNotLast {
        /// Offending file.
        path: PathBuf,
    },
    /// A stub has no responses to serve.
    #[error("{}: {list}[{index}] has no responses", path.display())]
    EmptyResponses {
        /// Offending file.
        path: PathBuf,
        /// Name of the stub list: `stubs`, `jira` or `web`.
        list: &'static str,
        /// Index of the stub within that list.
        index: usize,
    },
    /// A `racy_reads` entry is not a GET or HEAD read with `min <= max`.
    #[error("{}: racy_reads[{index}] {problem}", path.display())]
    InvalidRacyRead {
        /// Offending file.
        path: PathBuf,
        /// Index of the entry.
        index: usize,
        /// What is wrong with it.
        problem: &'static str,
    },
    /// A GitHub stub answers with a retryable or rate-limited response and then with a different one.
    #[error(
        "{}: stubs[{index}] has a retryable or rate-limited response followed by a different response",
        path.display()
    )]
    RetryableThenDifferent {
        /// Offending file.
        path: PathBuf,
        /// Index of the stub within `stubs`.
        index: usize,
    },
}

/// One scenario file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    /// Path relative to the scenario root without `.yml`, e.g. `validators/title/must_include`.
    #[serde(skip)]
    pub id: String,
    /// Origins: `js:<test file>::<test name>`, `doc:<page>#<section>` or `fuzz:<id>`.
    #[serde(default)]
    pub source: Vec<String>,
    /// Free-form remarks.
    #[serde(default)]
    pub notes: Option<String>,
    /// `BUGS.md` ids pinned by this scenario.
    #[serde(default)]
    pub bugs: Vec<String>,
    /// The behaviour is undefined (design section 5.4).
    #[serde(default)]
    pub undefined: bool,
    /// Environment variables for the SUT, overriding the harness base environment.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Injected clock; the harness default applies when absent.
    #[serde(default)]
    pub now: Option<jiff::Timestamp>,
    /// Files served from the fake GitHub's contents API.
    #[serde(default)]
    pub files: Vec<RepoFile>,
    /// Stubs for the fake GitHub.
    #[serde(default)]
    pub stubs: Vec<Stub>,
    /// Stubs for the fake Jira.
    #[serde(default)]
    pub jira: Vec<Stub>,
    /// Stubs for the fake web host serving `diff_url` and similar.
    #[serde(default)]
    pub web: Vec<Stub>,
    /// Webhook deliveries, in order.
    #[serde(default)]
    pub events: Vec<Delivery>,
    /// HTTP calls made to the SUT.
    #[serde(default)]
    pub http: Vec<HttpCall>,
    /// GitHub reads whose count races the SUT's exit; only for scenarios in
    /// which the SUT exits (see `RacyRead`).
    #[serde(default)]
    pub racy_reads: Vec<RacyRead>,
    /// Recorded golden; written by the recorder only.
    #[serde(default)]
    pub expected: Option<Expected>,
}

/// A file in a repository, as served by the fake GitHub.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoFile {
    /// `owner/name`.
    pub repo: String,
    /// Path within the repository.
    pub path: String,
    /// Git ref the file is served for; any ref when absent.
    #[serde(default)]
    pub git_ref: Option<String>,
    /// File content.
    pub content: String,
}

/// A request matcher with the responses it serves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stub {
    /// Which requests the stub answers.
    pub request: RequestMatcher,
    /// Responses served in sequence; the last one repeats.
    pub responses: Vec<StubResponse>,
}

/// Selects the requests a stub answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestMatcher {
    /// HTTP method.
    pub method: String,
    /// Request path.
    pub path: String,
    /// Query parameters that must be present.
    #[serde(default)]
    pub query: Option<BTreeMap<String, String>>,
    /// JSON body that must match.
    #[serde(default)]
    pub body: Option<serde_json::Value>,
}

/// A canned HTTP response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StubResponse {
    /// HTTP status.
    pub status: u16,
    /// Response headers.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// JSON response body.
    #[serde(default)]
    pub body: serde_json::Value,
}

/// A webhook delivery built from a fixture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    /// Event name sent in `x-github-event`.
    pub event: String,
    /// Name of the base payload fixture.
    pub fixture: String,
    /// JSON merge patch applied to the fixture.
    #[serde(default = "empty_patch")]
    pub patch: serde_json::Value,
}

fn empty_patch() -> serde_json::Value {
    serde_json::Value::Object(serde_json::Map::new())
}

/// An HTTP call the harness makes to the SUT.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpCall {
    /// HTTP method.
    pub method: String,
    /// Request path.
    pub path: String,
    /// Make the call after all deliveries instead of before.
    #[serde(default)]
    pub after_events: bool,
}

/// Statuses the Octokit retry plugin does not retry (@octokit/plugin-retry 6.0.1).
const NON_RETRIED_ERROR_STATUSES: [u16; 6] = [400, 401, 403, 404, 422, 451];

/// Whether the JS app would retry a request answered with this response.
///
/// True for a status of at least 400 other than 400, 401, 403, 404, 422 and
/// 451 (@octokit/plugin-retry 6.0.1), and for a primary rate limit (429, or 403
/// with `x-ratelimit-remaining: 0`; Probot's `onRateLimit`). A secondary rate
/// limit is not retried. See `harness/js-sut/README.md`.
#[must_use]
pub fn is_retryable_or_rate_limited(response: &StubResponse) -> bool {
    let status = response.status;
    let primary_rate_limit = status == 403
        && response.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("x-ratelimit-remaining") && value.trim() == "0"
        });
    primary_rate_limit || (status >= 400 && !NON_RETRIED_ERROR_STATUSES.contains(&status))
}

/// Whether the stub serves a retryable or rate-limited response and then a different one.
///
/// A response repeated identically stays valid: it gives the same outcome with
/// or without retries.
#[must_use]
pub fn has_retryable_then_different(stub: &Stub) -> bool {
    stub.responses
        .windows(2)
        .any(|pair| is_retryable_or_rate_limited(&pair[0]) && pair[0] != pair[1])
}

fn validate_stubs_have_responses(scenario: &Scenario, path: &Path) -> Result<(), ScenarioError> {
    let lists = [
        ("stubs", &scenario.stubs),
        ("jira", &scenario.jira),
        ("web", &scenario.web),
    ];
    for (list, stubs) in lists {
        if let Some(index) = stubs.iter().position(|stub| stub.responses.is_empty()) {
            return Err(ScenarioError::EmptyResponses {
                path: path.to_path_buf(),
                list,
                index,
            });
        }
    }
    Ok(())
}

/// Only GitHub stubs are checked: Octokit is the only client in the JS app with a
/// retry layer. Jira (jira-client) and web (node-fetch) requests are never retried.
fn validate_no_retryable_then_different(
    scenario: &Scenario,
    path: &Path,
) -> Result<(), ScenarioError> {
    match scenario.stubs.iter().position(has_retryable_then_different) {
        Some(index) => Err(ScenarioError::RetryableThenDifferent {
            path: path.to_path_buf(),
            index,
        }),
        None => Ok(()),
    }
}

fn validate_racy_reads(scenario: &Scenario, path: &Path) -> Result<(), ScenarioError> {
    for (index, read) in scenario.racy_reads.iter().enumerate() {
        let problem = if !matches!(read.method.as_str(), "GET" | "HEAD") {
            "must be a GET or HEAD request"
        } else if read.min > read.max {
            "has min greater than max"
        } else {
            continue;
        };
        return Err(ScenarioError::InvalidRacyRead {
            path: path.to_path_buf(),
            index,
            problem,
        });
    }
    Ok(())
}

/// Byte offset of the top-level `expected:` line, if any.
///
/// Fails when another top-level key follows it.
fn expected_offset(text: &str, path: &Path) -> Result<Option<usize>, ScenarioError> {
    let mut start = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if start.is_none() {
            if line.starts_with("expected:") {
                start = Some(offset);
            }
        } else if !line.starts_with([' ', '\t', '\r', '\n', '#', '-']) {
            return Err(ScenarioError::ExpectedNotLast {
                path: path.to_path_buf(),
            });
        }
        offset += line.len();
    }
    Ok(start)
}

fn read(path: &Path) -> Result<String, ScenarioError> {
    fs::read_to_string(path).map_err(|source| ScenarioError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn load_with_id(path: &Path, id: String) -> Result<Scenario, ScenarioError> {
    let text = read(path)?;
    let mut scenario: Scenario =
        serde_saphyr::from_str(&text).map_err(|source| ScenarioError::Parse {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;
    expected_offset(&text, path)?;
    validate_stubs_have_responses(&scenario, path)?;
    validate_no_retryable_then_different(&scenario, path)?;
    validate_racy_reads(&scenario, path)?;
    scenario.id = id;
    Ok(scenario)
}

/// Loads one scenario file; its id is the given path without the extension.
///
/// # Errors
/// Fails when the file cannot be read, does not match the schema, has a
/// top-level key after `expected:`, has a stub without responses, or stubs a retryable or rate-limited
/// response followed by a different one.
pub fn load(path: &Path) -> Result<Scenario, ScenarioError> {
    let id = path.with_extension("").to_string_lossy().into_owned();
    load_with_id(path, id)
}

fn collect_yml_files(dir: &Path, found: &mut Vec<PathBuf>) -> Result<(), ScenarioError> {
    let io_error = |source| ScenarioError::Io {
        path: dir.to_path_buf(),
        source,
    };
    for entry in fs::read_dir(dir).map_err(io_error)? {
        let path = entry.map_err(io_error)?.path();
        if path.is_dir() {
            collect_yml_files(&path, found)?;
        } else if path.extension().is_some_and(|ext| ext == "yml") {
            found.push(path);
        }
    }
    Ok(())
}

/// Loads every `.yml` file below `root`, sorted by id; ids are root-relative with `/` separators.
///
/// # Errors
/// Fails with the first error [`load`] reports, or when `root` cannot be read.
pub fn load_all(root: &Path) -> Result<Vec<Scenario>, ScenarioError> {
    let mut files = Vec::new();
    collect_yml_files(root, &mut files)?;
    let mut scenarios = files
        .iter()
        .map(|path| {
            let relative = path.strip_prefix(root).unwrap_or(path).with_extension("");
            let id = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            load_with_id(path, id)
        })
        .collect::<Result<Vec<_>, _>>()?;
    scenarios.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(scenarios)
}

/// Replaces the top-level `expected:` block (or appends one), leaving all other text untouched.
///
/// # Errors
/// Fails when the file cannot be read or written, the golden cannot be
/// serialized, or a top-level key follows `expected:`.
pub fn write_expected(path: &Path, expected: &Expected) -> Result<(), ScenarioError> {
    #[derive(Serialize)]
    struct Block<'a> {
        expected: &'a Expected,
    }

    let text = read(path)?;
    let mut updated = match expected_offset(&text, path)? {
        Some(offset) => text[..offset].to_owned(),
        None => text,
    };
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    let block = serde_saphyr::to_string(&Block { expected }).map_err(|source| {
        ScenarioError::Serialize {
            path: path.to_path_buf(),
            source,
        }
    })?;
    updated.push_str(&block);
    let io_error = |source| ScenarioError::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut temp_name = path.file_name().unwrap_or_default().to_os_string();
    temp_name.push(".tmp");
    let temp = path.with_file_name(temp_name);
    fs::write(&temp, updated).map_err(io_error)?;
    fs::rename(&temp, path).map_err(io_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expected::{DeliveryResult, ExpectedRequest, HttpRecord, OrderingConstraint};

    fn example_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("scenarios/_examples/minimal.yml")
    }

    fn scratch(name: &str, content: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/harness/scenario-tests");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    fn response(status: u16) -> StubResponse {
        StubResponse {
            status,
            headers: BTreeMap::new(),
            body: serde_json::Value::Null,
        }
    }

    fn stub(responses: Vec<StubResponse>) -> Stub {
        Stub {
            request: RequestMatcher {
                method: "GET".into(),
                path: "/x".into(),
                query: None,
                body: None,
            },
            responses,
        }
    }

    fn sample_expected() -> Expected {
        Expected {
            requests: vec![ExpectedRequest {
                method: "POST".into(),
                path: "/repos/octo/repo/check-runs".into(),
                query: BTreeMap::new(),
                headers: BTreeMap::from([(
                    "authorization".into(),
                    "token <installation-token>".into(),
                )]),
                body: Some(serde_json::json!({"name": "Mergeable", "status": "in_progress"})),
            }],
            jira_requests: Vec::new(),
            web_requests: vec![ExpectedRequest {
                method: "GET".into(),
                path: "/a.diff".into(),
                query: BTreeMap::new(),
                headers: BTreeMap::new(),
                body: None,
            }],
            deliveries: vec![DeliveryResult {
                status: 200,
                body: "ok".into(),
            }],
            http: vec![HttpRecord {
                method: "GET".into(),
                path: "/ping".into(),
                status: 200,
                body: "PONG".into(),
            }],
            ordering: vec![OrderingConstraint {
                before: 0,
                after: 0,
            }],
            sut_exited: Some(1),
            racy_reads: Vec::new(),
        }
    }

    #[test]
    fn loads_minimal_example() {
        let scenario = load(&example_path()).unwrap();
        assert!(scenario.id.ends_with("scenarios/_examples/minimal"));
        assert_eq!(scenario.source, ["doc:examples#minimal"]);
        assert_eq!(
            scenario.notes.as_deref(),
            Some("Example used by the loader tests.")
        );
        assert_eq!(scenario.bugs, Vec::<String>::new());
        assert!(!scenario.undefined);
        assert_eq!(scenario.env["LOG_LEVEL"], "warn");
        assert_eq!(scenario.now, Some("2024-01-01T00:00:00Z".parse().unwrap()));
        assert_eq!(scenario.files.len(), 1);
        assert_eq!(scenario.files[0].repo, "octo/repo");
        assert_eq!(scenario.files[0].git_ref.as_deref(), Some("main"));
        assert!(scenario.files[0].content.starts_with("version: 2\n"));
        assert_eq!(scenario.stubs.len(), 1);
        assert_eq!(scenario.stubs[0].request.method, "GET");
        assert_eq!(scenario.stubs[0].responses[0].status, 200);
        assert_eq!(
            scenario.stubs[0].responses[0].body,
            serde_json::json!({"number": 1})
        );
        assert!(scenario.jira.is_empty() && scenario.web.is_empty() && scenario.http.is_empty());
        assert_eq!(scenario.events[0].event, "pull_request");
        assert_eq!(scenario.events[0].patch, serde_json::json!({"number": 1}));
        assert_eq!(scenario.expected, None);
    }

    #[test]
    fn load_all_uses_root_relative_ids() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("scenarios");
        let scenarios = load_all(&root).unwrap();
        assert!(scenarios.iter().any(|s| s.id == "_examples/minimal"));
    }

    #[test]
    fn rejects_unknown_field() {
        let path = scratch("unknown_field.yml", "bogus_key: 1\n");
        let message = load(&path).unwrap_err().to_string();
        assert!(message.contains("bogus_key"), "{message}");
        assert!(message.contains("unknown_field.yml"), "{message}");
    }

    #[test]
    fn rejects_key_after_expected() {
        let path = scratch(
            "expected_not_last.yml",
            "expected:\n  requests: []\nnotes: late\n",
        );
        assert!(matches!(
            load(&path),
            Err(ScenarioError::ExpectedNotLast { .. })
        ));
    }

    #[test]
    fn write_expected_preserves_other_content() {
        let original = "# leading comment\nnotes: keep me   # trailing\nenv:\n    B: \"2\"\n    A: '1'\nevents: []\n\n# about the golden\nexpected:\n  requests: []\n";
        let path = scratch("write_expected.yml", original);
        write_expected(&path, &sample_expected()).unwrap();
        let rewritten = fs::read_to_string(&path).unwrap();
        let prefix = &original[..original.find("expected:").unwrap()];
        assert!(rewritten.starts_with(prefix), "{rewritten}");
        assert_eq!(rewritten.matches("expected:").count(), 1);
        assert_eq!(load(&path).unwrap().expected, Some(sample_expected()));

        write_expected(&path, &sample_expected()).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), rewritten);
    }

    /// Strings YAML would otherwise read as another type, fold, trim or cut.
    const AWKWARD: [&str; 26] = [
        "1/1 Fail(s):  TITLE",
        "line one\nline two\n",
        "  leading and trailing  ",
        "\n\nleading newlines",
        "trailing newlines\n\n\n",
        "",
        " ",
        "true",
        "false",
        "null",
        "~",
        "yes",
        "no",
        "123",
        "0755",
        "1e3",
        "0x1F",
        ".inf",
        "key: value",
        "text # not a comment",
        "#hash first",
        "'single' and \"double\" quotes",
        "- dash first",
        "Jan 1, 2024, 3:04\u{202f}PM",
        "ünïcödé ✓ 日本 🚀",
        "tab\there\r\ncrlf",
    ];

    fn awkward_expected() -> Expected {
        let numbers = serde_json::json!({
            "zero": 0,
            "negative": -42,
            "u64_max": u64::MAX,
            "i64_min": i64::MIN,
            "float": 0.1,
            "half": 1.5,
            "tiny": 1e-300,
            "huge": 1.7e308,
            "nested": [1, 2.25, -3, [4, {"five": 5}]],
        });
        let body = serde_json::json!({
            "strings": AWKWARD,
            "numbers": numbers,
            "number_list": [0, 1, 255, 65_536, 4_294_967_296_u64],
        });
        let mut requests = Vec::new();
        for (index, text) in AWKWARD.iter().enumerate() {
            requests.push(ExpectedRequest {
                method: "PATCH".into(),
                path: format!("/repos/o/r/check-runs/{index}"),
                query: BTreeMap::from([((*text).to_owned(), vec![(*text).to_owned()])]),
                headers: BTreeMap::from([("x-text".into(), (*text).to_owned())]),
                body: Some(serde_json::json!({"output": {"title": text, "text": text}})),
            });
        }
        requests.push(ExpectedRequest {
            method: "POST".into(),
            path: "/numbers".into(),
            query: BTreeMap::new(),
            headers: BTreeMap::new(),
            body: Some(body),
        });
        Expected {
            requests,
            jira_requests: Vec::new(),
            web_requests: Vec::new(),
            deliveries: AWKWARD
                .iter()
                .map(|text| DeliveryResult {
                    status: 200,
                    body: (*text).to_owned(),
                })
                .collect(),
            http: vec![HttpRecord {
                method: "GET".into(),
                path: "/metrics".into(),
                status: 200,
                body: AWKWARD.join("\n"),
            }],
            ordering: Vec::new(),
            sut_exited: None,
            racy_reads: Vec::new(),
        }
    }

    #[test]
    fn write_expected_round_trips_awkward_strings_and_numbers() {
        let path = scratch("write_expected_awkward.yml", "notes: awkward\n");
        let expected = awkward_expected();
        write_expected(&path, &expected).unwrap();
        let loaded = load(&path).unwrap().expected.unwrap();
        for (index, (written, read)) in expected.requests.iter().zip(&loaded.requests).enumerate() {
            assert_eq!(written, read, "request {index}");
        }
        assert_eq!(loaded, expected);
        let first = fs::read_to_string(&path).unwrap();
        write_expected(&path, &loaded).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), first);
    }

    #[test]
    fn write_expected_appends_when_absent() {
        let path = scratch("write_expected_absent.yml", "notes: no golden yet");
        write_expected(&path, &sample_expected()).unwrap();
        let rewritten = fs::read_to_string(&path).unwrap();
        assert!(
            rewritten.starts_with("notes: no golden yet\nexpected:\n"),
            "{rewritten}"
        );
        assert_eq!(load(&path).unwrap().expected, Some(sample_expected()));
    }

    #[test]
    fn retryable_statuses_follow_octokit_retry_plugin() {
        for status in [429, 500, 502, 503, 408, 409, 410] {
            assert!(is_retryable_or_rate_limited(&response(status)), "{status}");
        }
        for status in [200, 201, 204, 301, 400, 401, 403, 404, 422, 451] {
            assert!(!is_retryable_or_rate_limited(&response(status)), "{status}");
        }
    }

    #[test]
    fn primary_rate_limit_is_403_with_no_remaining_requests() {
        let limited = |remaining: &str| StubResponse {
            headers: BTreeMap::from([("X-RateLimit-Remaining".into(), remaining.into())]),
            ..response(403)
        };
        assert!(is_retryable_or_rate_limited(&limited("0")));
        assert!(!is_retryable_or_rate_limited(&limited("12")));
        assert!(!is_retryable_or_rate_limited(&response(403)));
    }

    #[test]
    fn accepts_identical_repeat_of_retryable_response() {
        assert!(!has_retryable_then_different(&stub(vec![
            response(500),
            response(500)
        ])));
    }

    #[test]
    fn accepts_sequence_without_retryable_responses() {
        let not_found = StubResponse {
            body: serde_json::json!({"message": "Not Found"}),
            ..response(404)
        };
        assert!(!has_retryable_then_different(&stub(vec![
            not_found,
            response(200),
            response(422)
        ])));
    }

    #[test]
    fn rejects_retryable_followed_by_different_response() {
        assert!(has_retryable_then_different(&stub(vec![
            response(500),
            response(200)
        ])));
        assert!(has_retryable_then_different(&stub(vec![
            response(500),
            response(500),
            response(200)
        ])));
    }

    #[test]
    fn loader_names_file_and_stub_index() {
        let yaml = "stubs:\n  - request: {method: GET, path: /a}\n    responses: [{status: 200}]\n  - request: {method: GET, path: /b}\n    responses: [{status: 503}, {status: 200}]\n";
        let path = scratch("retry_then_different.yml", yaml);
        let error = load(&path).unwrap_err();
        assert!(matches!(
            error,
            ScenarioError::RetryableThenDifferent { index: 1, .. }
        ));
        let message = error.to_string();
        assert!(message.contains("retry_then_different.yml"), "{message}");
        assert!(message.contains("stubs[1]"), "{message}");
    }

    #[test]
    fn racy_reads_must_be_get_or_head_with_min_at_most_max() {
        let read = |method: &str, min: usize, max: usize| {
            format!(
                "racy_reads:\n  - {{method: {method}, path: /a, min: {min}, max: {max}, reason: 'x.js:1'}}\n"
            )
        };
        for (method, min, max) in [("GET", 0, 1), ("HEAD", 2, 2)] {
            let path = scratch("racy_ok.yml", &read(method, min, max));
            assert_eq!(load(&path).unwrap().racy_reads.len(), 1);
        }
        for (method, min, max, problem) in [
            ("POST", 0, 1, "GET or HEAD"),
            ("get", 0, 1, "GET or HEAD"),
            ("DELETE", 1, 1, "GET or HEAD"),
            ("GET", 2, 1, "min greater than max"),
        ] {
            let path = scratch("racy_bad.yml", &read(method, min, max));
            let error = load(&path).unwrap_err();
            assert!(
                matches!(error, ScenarioError::InvalidRacyRead { index: 0, .. }),
                "{error}"
            );
            let message = error.to_string();
            assert!(
                message.contains(problem) && message.contains("racy_reads[0]"),
                "{message}"
            );
        }
    }

    #[test]
    fn rejects_stub_without_responses() {
        for list in ["stubs", "jira", "web"] {
            let yaml = format!(
                "{list}:\n  - request: {{method: GET, path: /a}}\n    responses: [{{status: 200}}]\n  - request: {{method: GET, path: /b}}\n    responses: []\n"
            );
            let path = scratch(&format!("empty_responses_{list}.yml"), &yaml);
            let error = load(&path).unwrap_err();
            assert!(matches!(
                error,
                ScenarioError::EmptyResponses { index: 1, .. }
            ));
            let message = error.to_string();
            assert!(message.contains(&format!("{list}[1]")), "{message}");
            assert!(message.contains("empty_responses"), "{message}");
        }
    }

    #[test]
    fn jira_and_web_stubs_may_change_after_retryable_response() {
        let stub =
            "  - request: {method: GET, path: /a}\n    responses: [{status: 503}, {status: 200}]\n";
        let path = scratch("jira_web_retry.yml", &format!("jira:\n{stub}web:\n{stub}"));
        let scenario = load(&path).unwrap();
        assert_eq!((scenario.jira.len(), scenario.web.len()), (1, 1));
    }
}
