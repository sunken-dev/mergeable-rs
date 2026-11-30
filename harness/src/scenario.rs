//! Scenario schema and loader.
//!
//! A scenario is one YAML file describing the stubbed world, the deliveries to
//! send and (once recorded) the expected outbound behaviour.
//!
//! # Response fixtures
//!
//! A stub response gives its body either inline (`body`) or as a GitHub
//! response fixture (`body_fixture: <name>`, the file
//! `harness/fixtures/github/<name>.json`). A fixture body may be adjusted with
//! `body_patch` (an RFC 7396 JSON merge patch) or, for a list fixture, built
//! with `body_items` (see [`StubResponse`]). The loader resolves fixtures into
//! `body`, so a loaded scenario carries plain bodies only.
//!
//! # Triggers
//!
//! A scenario either lists `events` (webhook deliveries) and `http` (calls
//! to the SUT, before the events or, with `after_events`, after them), or
//! `steps`: one ordered list of `delivery`, `tick` and `http` items. A
//! `tick: <ms>` advances the SUT's fake clock and fires its due scheduler
//! intervals (`POST /__harness/tick` on the preload's control port). The
//! harness runs the JS SUT in the preload's scheduler mode whenever the
//! scenario has a tick or sets `MERGEABLE_SCHEDULER=true`. An `http` call
//! may carry `headers`, a `body`, `pad_body_to: <bytes>` (spaces after the
//! body up to that size) and `sign: true` (adds `x-hub-signature-256` for the
//! body under the run's webhook secret).
//!
//! # Redis
//!
//! `redis: {}` (or `redis: {requirepass: <password>}`) starts a throwaway
//! Redis reachable from the SUT as `redis:6379` on the run's internal network
//! only. The scenario's `env` points the app at it (`CACHE_STORAGE=redis`,
//! `CACHE_REDIS_HOST=redis`, ...).
//!
//! # Webhook proxy
//!
//! Every run has a fourth fake, the webhook proxy, reachable from the SUT
//! through the relay and identity-guarded like the others. A scenario points
//! the app at it with `env: {WEBHOOK_PROXY_URL: "{{fake_proxy}}/<channel>"}`;
//! `{{fake_github}}`, `{{fake_jira}}`, `{{fake_web}}` and `{{fake_proxy}}`
//! in `env` values are replaced by the fakes' base URLs as the SUT sees them.
//! The proxy has no stubs: every request to it is recorded
//! (`expected.proxy_requests`, omitted when empty) and, being unanswered, fails
//! the run. The JS app never contacts it: Probot needs `smee-client` for a
//! webhook proxy, a devDependency of the reference that the production
//! install in the JS SUT image leaves out (see `harness/js-sut/README.md`).
//!
//! # Presets
//!
//! `presets: [<name>, ...]` adds the GitHub stubs of each stub preset
//! `harness/fixtures/stubsets/<name>.yml` (a YAML list of stubs, same schema).
//! The loader appends them to the scenario's `stubs` in listed order. As the
//! first matching stub answers a request, the scenario's own stubs take
//! precedence over every preset, and an earlier preset over a later one. Like
//! every stub, a preset stub also takes precedence over the fake GitHub's
//! built-in endpoints (repository contents and installation tokens).

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::expected::{Expected, RacyRead};
use crate::fixtures::{github_fixture_dir, stubset_dir};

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
    /// `steps` is combined with `events`/`http`, or a step is invalid.
    #[error("{}: {problem}", path.display())]
    InvalidSteps {
        /// Offending file.
        path: PathBuf,
        /// What is wrong.
        problem: String,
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
    /// A stub response's body fields conflict or name a fixture that cannot be used.
    #[error("{}: {stub}: {problem}", path.display())]
    StubBody {
        /// Offending file.
        path: PathBuf,
        /// Location of the response, e.g. `stubs[2].responses[0]`.
        stub: String,
        /// What is wrong with it.
        problem: String,
    },
    /// A listed preset is missing or invalid.
    #[error("{}: preset `{preset}`: {problem}", path.display())]
    Preset {
        /// Scenario file listing the preset.
        path: PathBuf,
        /// Name of the preset.
        preset: String,
        /// What is wrong with it.
        problem: String,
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
    /// Stubs for the fake GitHub; after loading, followed by the stubs of `presets`.
    #[serde(default)]
    pub stubs: Vec<Stub>,
    /// Stub presets whose stubs answer what `stubs` leaves unanswered; see the module docs.
    #[serde(default)]
    pub presets: Vec<String>,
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
    /// Ordered triggers: deliveries, scheduler ticks and HTTP calls. A scenario
    /// uses either `steps` or `events`/`http`, not both.
    #[serde(default)]
    pub steps: Vec<Step>,
    /// A throwaway Redis on the run's internal network (alias `redis`, port 6379).
    #[serde(default)]
    pub redis: Option<Redis>,
    /// GitHub reads whose count races the SUT's exit; only for scenarios in
    /// which the SUT exits (see `RacyRead`).
    #[serde(default)]
    pub racy_reads: Vec<RacyRead>,
    /// Recorded golden; written by the recorder only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
#[serde(from = "RawStubResponse")]
pub struct StubResponse {
    /// HTTP status.
    pub status: u16,
    /// Response headers.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// JSON response body; excludes `body_fixture`.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub body: serde_json::Value,
    /// GitHub response fixture serving as the body; see the module docs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_fixture: Option<String>,
    /// JSON merge patch (RFC 7396) applied to `body_fixture`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_patch: Option<serde_json::Value>,
    /// Builds the body from a list fixture (an array holding one element): one
    /// element per entry, each the fixture's element with the entry applied as a
    /// JSON merge patch. Excludes `body_patch`.
    ///
    /// The elements differ the way GitHub's do. Unless the entry sets them,
    /// element `i` gets the fixture's `id` plus `i`; from the second element
    /// on, `node_id` and a 40-digit `sha` get `i` as suffix. Users get the
    /// `id` and `node_id` of their `login` in the scenario (see
    /// `assign_user_ids`): one per login across the delivery payloads and all
    /// fixture-based stub bodies.
    /// URLs within the element (and within its `user`) follow a changed `id`,
    /// `name`, `filename` or `login`.
    ///
    /// A list GitHub would paginate (default page size 30; the JS app sends no
    /// `per_page`) is served like GitHub does, as one stub per page, the page
    /// with `query: {page: '<n>'}` listed before the stub without a query:
    /// the first page holds 30 items and has the header
    /// `link: '<{{fake_server}}/api/v3/<path>?page=2>; rel="next"'`, the last page
    /// has none. `{{fake_server}}` in a response header value becomes the base
    /// URL the client reached the fake at. The golden then records every page
    /// request.
    ///
    /// The fixture's element is neutral, not a meaningful value: every key the
    /// SUT reads must be set by the entry, e.g. a label's `name`, a review's
    /// `state`, `user.login` and `submitted_at`, a file's `filename`,
    /// `status`, `additions`, `deletions` and `changes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_items: Option<Vec<serde_json::Value>>,
    /// The fixture the loader resolved `body` from.
    #[serde(skip)]
    pub resolved_from: Option<String>,
    /// Whether the file gave `body`, even as `null`.
    #[serde(skip)]
    body_given: bool,
}

impl StubResponse {
    /// Whether both serve the same status, headers and body.
    #[must_use]
    pub fn serves_same_as(&self, other: &Self) -> bool {
        (self.status, &self.headers, &self.body) == (other.status, &other.headers, &other.body)
    }
}

/// [`StubResponse`] as written in a file; tells an explicit `body: null` from an absent body.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStubResponse {
    status: u16,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "present")]
    body: Option<serde_json::Value>,
    #[serde(default)]
    body_fixture: Option<String>,
    #[serde(default)]
    body_patch: Option<serde_json::Value>,
    #[serde(default)]
    body_items: Option<Vec<serde_json::Value>>,
}

fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<serde_json::Value>, D::Error> {
    serde_json::Value::deserialize(deserializer).map(Some)
}

impl From<RawStubResponse> for StubResponse {
    fn from(raw: RawStubResponse) -> Self {
        Self {
            status: raw.status,
            headers: raw.headers,
            body_given: raw.body.is_some(),
            body: raw.body.unwrap_or_default(),
            body_fixture: raw.body_fixture,
            body_patch: raw.body_patch,
            body_items: raw.body_items,
            resolved_from: None,
        }
    }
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
    /// Make the call after all deliveries instead of before (`http` only, not in `steps`).
    #[serde(default)]
    pub after_events: bool,
    /// Request headers.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Request body, sent as is.
    #[serde(default)]
    pub body: Option<String>,
    /// Adds `x-hub-signature-256` for the body (empty when absent), signed
    /// with the run's webhook secret.
    #[serde(default)]
    pub sign: bool,
    /// Pads the body with spaces, which JSON allows after a value, to this
    /// many bytes; the signature covers the padded body. It keeps the
    /// scenario file small where a test needs a large body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad_body_to: Option<usize>,
}

/// One trigger of `steps`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    /// A webhook delivery.
    Delivery(Delivery),
    /// Advances the SUT's fake clock (and its scheduler intervals) by this
    /// many milliseconds; see `harness/js-sut/preload.cjs`.
    Tick(u64),
    /// An HTTP call to the SUT.
    Http(HttpCall),
}

/// A Redis server for the SUT's cache.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Redis {
    /// Password the server requires (`--requirepass`); none when absent.
    #[serde(default)]
    pub requirepass: Option<String>,
}

impl Scenario {
    /// Every webhook delivery of the scenario, from `events` or `steps`, in order.
    pub fn deliveries(&self) -> impl Iterator<Item = &Delivery> {
        self.events
            .iter()
            .chain(self.steps.iter().filter_map(|step| match step {
                Step::Delivery(delivery) => Some(delivery),
                Step::Tick(_) | Step::Http(_) => None,
            }))
    }

    /// Whether `steps` holds a scheduler tick.
    #[must_use]
    pub fn has_ticks(&self) -> bool {
        self.steps.iter().any(|step| matches!(step, Step::Tick(_)))
    }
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
        .any(|pair| is_retryable_or_rate_limited(&pair[0]) && !pair[0].serves_same_as(&pair[1]))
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

fn validate_steps(scenario: &Scenario, path: &Path) -> Result<(), ScenarioError> {
    let problem = if !scenario.steps.is_empty()
        && (!scenario.events.is_empty() || !scenario.http.is_empty())
    {
        Some("`steps` cannot be combined with `events` or `http`".to_owned())
    } else {
        scenario
            .steps
            .iter()
            .position(|step| matches!(step, Step::Http(call) if call.after_events))
            .map(|index| format!("steps[{index}]: `after_events` has no meaning in `steps`"))
    };
    problem.map_or(Ok(()), |problem| {
        Err(ScenarioError::InvalidSteps {
            path: path.to_path_buf(),
            problem,
        })
    })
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

/// Whether `request` matches check-run creates (`POST /repos/{o}/{r}/check-runs`)
/// or updates (`PATCH /repos/{o}/{r}/check-runs/{id}`). Their successful
/// responses must come from the recorded GitHub fixtures, so the ids and
/// shape the SUT reads back stay realistic.
fn is_check_run_write(request: &RequestMatcher) -> bool {
    let Some(repo_path) = request.path.strip_prefix("/repos/") else {
        return false;
    };
    let segments: Vec<&str> = repo_path.split('/').collect();
    match (
        request.method.to_ascii_uppercase().as_str(),
        segments.as_slice(),
    ) {
        ("POST", [_, _, "check-runs"]) => true,
        ("PATCH", [_, _, "check-runs", id]) => !id.is_empty(),
        _ => false,
    }
}

/// Replaces every fixture-based body of `stubs` by the body it describes.
/// A successful check-run create or update response must use `body_fixture`.
///
/// Fails with the location (`<list>[i].responses[j]`) and the problem.
fn resolve_bodies(stubs: &mut [Stub], list: &str) -> Result<(), (String, String)> {
    for (index, stub) in stubs.iter_mut().enumerate() {
        let check_run_write = is_check_run_write(&stub.request);
        for (position, response) in stub.responses.iter_mut().enumerate() {
            let at = || format!("{list}[{index}].responses[{position}]");
            if check_run_write
                && (200..300).contains(&response.status)
                && response.body_fixture.is_none()
            {
                return Err((
                    at(),
                    "a successful check-run create or update needs `body_fixture` (checks.create, checks.update)"
                        .into(),
                ));
            }
            resolve_body(response)
                .map_err(|problem| (format!("{list}[{index}].responses[{position}]"), problem))?;
        }
    }
    Ok(())
}

fn resolve_body(response: &mut StubResponse) -> Result<(), String> {
    let Some(name) = response.body_fixture.take() else {
        if response.body_patch.is_some() {
            return Err("`body_patch` needs `body_fixture`".into());
        }
        if response.body_items.is_some() {
            return Err("`body_items` needs `body_fixture`".into());
        }
        return Ok(());
    };
    if response.body_given || !response.body.is_null() {
        return Err("`body` and `body_fixture` are mutually exclusive".into());
    }
    let file = github_fixture_dir().join(format!("{name}.json"));
    let text = fs::read_to_string(&file).map_err(|error| {
        format!(
            "unknown body_fixture `{name}` ({}: {error})",
            file.display()
        )
    })?;
    let mut body: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("body_fixture `{name}` is not JSON: {error}"))?;
    match (response.body_patch.take(), response.body_items.take()) {
        (Some(_), Some(_)) => {
            return Err("`body_patch` and `body_items` are mutually exclusive".into());
        }
        (Some(patch), None) => json_patch::merge(&mut body, &patch),
        (None, Some(items)) => {
            let Some([element]) = body.as_array().map(Vec::as_slice) else {
                return Err(format!(
                    "`body_items` needs a list fixture (a one-element array); `{name}` is not one"
                ));
            };
            body = build_items(element, &items).into();
        }
        (None, None) => {}
    }
    response.body = body;
    response.resolved_from = Some(name);
    Ok(())
}

/// The elements of a `body_items` list; see [`StubResponse::body_items`].
fn build_items(element: &serde_json::Value, items: &[serde_json::Value]) -> Vec<serde_json::Value> {
    items
        .iter()
        .enumerate()
        .map(|(ordinal, entry)| {
            let mut built = element.clone();
            json_patch::merge(&mut built, entry);
            distinguish(&mut built, element, entry, ordinal);
            if let Some(user_template) = element.get("user").filter(|user| user.is_object()) {
                let user_entry = entry.get("user").cloned().unwrap_or_default();
                distinguish(&mut built["user"], user_template, &user_entry, 0);
                if built["user"]["login"] != user_template["login"]
                    && user_entry.get("id").is_none()
                {
                    built["user"]["id"] = serde_json::Value::Null;
                    built["user"]["node_id"] = serde_json::Value::Null;
                }
            }
            built
        })
        .collect()
}

/// First id handed to a login that has none yet in the scenario.
const FIRST_NEW_USER_ID: u64 = 1_000_001;

/// The scenario's users: one id and node id per login, one login per id.
#[derive(Default)]
struct UserIds {
    by_login: BTreeMap<String, (u64, String)>,
}

impl UserIds {
    fn id_taken(&self, id: u64) -> bool {
        self.by_login.values().any(|(taken, _)| *taken == id)
    }

    /// Registers a user as found; ignored when the login or the id is already known.
    fn register(&mut self, login: &str, id: u64, node_id: String) {
        if !self.by_login.contains_key(login) && !self.id_taken(id) {
            self.by_login.insert(login.to_owned(), (id, node_id));
        }
    }

    /// The id and node id of `login`, keeping `id` (and `node_id`) for a new
    /// login unless taken, else handing out the next free id.
    fn assign(
        &mut self,
        login: &str,
        id: Option<u64>,
        node_id: Option<&str>,
        kind: &str,
    ) -> (u64, String) {
        if let Some(known) = self.by_login.get(login) {
            return known.clone();
        }
        let assigned = match id {
            Some(id) if !self.id_taken(id) => (
                id,
                node_id.map_or_else(|| user_node_id(kind, id), str::to_owned),
            ),
            _ => {
                let mut id = FIRST_NEW_USER_ID;
                while self.id_taken(id) {
                    id += 1;
                }
                (id, user_node_id(kind, id))
            }
        };
        self.by_login.insert(login.to_owned(), assigned.clone());
        assigned
    }
}

/// A user's global node id as GitHub encodes it, e.g. `04:User5243508` in base64.
fn user_node_id(kind: &str, id: u64) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(format!("04:{kind}{id}"))
}

/// Gives every user (an object with `login` and `id`) in the fixture-based
/// GitHub stub bodies the id of its login in the scenario: the id the delivery
/// payloads give it, else the id it carries unless another login has it, else
/// a new one. A login thus has one id (and node id) everywhere, and two logins
/// never share one.
fn assign_user_ids(scenario: &mut Scenario) {
    let mut users = UserIds::default();
    for delivery in scenario.deliveries() {
        let path = crate::fixtures::fixture_dir().join(format!("{}.json", delivery.fixture));
        let Some(mut payload) = fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        else {
            continue;
        };
        json_patch::merge(&mut payload, &delivery.patch);
        visit_users(&mut payload, &mut |user| {
            if let (Some(login), Some(id)) = (user["login"].as_str(), user["id"].as_u64()) {
                let node_id = user["node_id"].as_str().map_or_else(
                    || user_node_id(user["type"].as_str().unwrap_or("User"), id),
                    str::to_owned,
                );
                users.register(login, id, node_id);
            }
        });
    }
    for stub in &mut scenario.stubs {
        for response in stub
            .responses
            .iter_mut()
            .filter(|response| response.resolved_from.is_some())
        {
            visit_users(&mut response.body, &mut |user| {
                let Some(login) = user["login"].as_str().map(str::to_owned) else {
                    return;
                };
                let kind = user["type"].as_str().unwrap_or("User").to_owned();
                let (id, node_id) =
                    users.assign(&login, user["id"].as_u64(), user["node_id"].as_str(), &kind);
                user["id"] = id.into();
                if user.get("node_id").is_some() {
                    user["node_id"] = node_id.into();
                }
            });
        }
    }
}

/// Calls `visit` on every object in `value` that has a `login` and an `id` key.
fn visit_users(value: &mut serde_json::Value, visit: &mut impl FnMut(&mut serde_json::Value)) {
    match value {
        serde_json::Value::Object(map) => {
            if map.contains_key("login") && map.contains_key("id") {
                visit(value);
            }
            if let serde_json::Value::Object(map) = value {
                for child in map.values_mut() {
                    visit_users(child, visit);
                }
            }
        }
        serde_json::Value::Array(values) => {
            for child in values {
                visit_users(child, visit);
            }
        }
        _ => {}
    }
}

/// Characters kept as they are when a name goes into a URL path segment (RFC 3986 unreserved).
const URL_SEGMENT: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

fn url_segments(text: &str) -> String {
    text.split('/')
        .map(|segment| percent_encoding::utf8_percent_encode(segment, URL_SEGMENT).to_string())
        .collect::<Vec<_>>()
        .join("/")
}

/// Makes `target` (built from `template` and `entry`) the `ordinal`-th distinct
/// object of its kind; the nested `user` is left to its own call.
fn distinguish(
    target: &mut serde_json::Value,
    template: &serde_json::Value,
    entry: &serde_json::Value,
    ordinal: usize,
) {
    let set = |key: &str| entry.get(key).is_some();
    if !set("id")
        && let Some(id) = template.get("id").and_then(serde_json::Value::as_u64)
    {
        target["id"] = (id + ordinal as u64).into();
    }
    if ordinal > 0 {
        if !set("node_id")
            && let Some(node_id) = template.get("node_id").and_then(serde_json::Value::as_str)
        {
            target["node_id"] = format!("{node_id}{ordinal}").into();
        }
        if !set("sha")
            && let Some(sha) = template.get("sha").and_then(serde_json::Value::as_str)
            && sha.len() == 40
        {
            target["sha"] = format!("{}{ordinal:08x}", &sha[..32]).into();
        }
    }
    let mut renames = Vec::new();
    if let (Some(old), Some(new)) = (
        template.get("id").and_then(serde_json::Value::as_u64),
        target.get("id").and_then(serde_json::Value::as_u64),
    ) && old != new
    {
        renames.push((old.to_string(), new.to_string()));
    }
    for key in ["name", "filename", "login"] {
        if let (Some(old), Some(new)) = (
            template.get(key).and_then(serde_json::Value::as_str),
            target.get(key).and_then(serde_json::Value::as_str),
        ) && old != new
        {
            renames.push((
                format!("/{}", url_segments(old)),
                format!("/{}", url_segments(new)),
            ));
        }
    }
    if renames.is_empty() {
        return;
    }
    let Some(object) = target.as_object_mut() else {
        return;
    };
    for (key, value) in object.iter_mut() {
        if key != "user" && !set(key) {
            rename_in_urls(value, &renames);
        }
    }
}

fn rename_in_urls(value: &mut serde_json::Value, renames: &[(String, String)]) {
    match value {
        serde_json::Value::String(text) if text.starts_with("http") => {
            for (old, new) in renames {
                *text = text.replace(old.as_str(), new);
            }
        }
        serde_json::Value::Array(values) => {
            for value in values {
                rename_in_urls(value, renames);
            }
        }
        serde_json::Value::Object(map) => {
            for value in map.values_mut() {
                rename_in_urls(value, renames);
            }
        }
        _ => {}
    }
}

/// The stubs of preset `name` in `dir`, validated and with fixture bodies resolved.
fn load_preset(dir: &Path, name: &str) -> Result<Vec<Stub>, String> {
    let file = dir.join(format!("{name}.yml"));
    let text = fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
    let mut stubs: Vec<Stub> =
        serde_saphyr::from_str(&text).map_err(|error| format!("{}: {error}", file.display()))?;
    if let Some(index) = stubs.iter().position(|stub| stub.responses.is_empty()) {
        return Err(format!("{}: [{index}] has no responses", file.display()));
    }
    if let Some(index) = stubs.iter().position(has_retryable_then_different) {
        return Err(format!(
            "{}: [{index}] has a retryable or rate-limited response followed by a different response",
            file.display()
        ));
    }
    resolve_bodies(&mut stubs, "")
        .map_err(|(stub, problem)| format!("{}: {stub}: {problem}", file.display()))?;
    Ok(stubs)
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

fn load_with_id(path: &Path, id: String, stubsets: &Path) -> Result<Scenario, ScenarioError> {
    parse_with_presets(&read(path)?, path, id, stubsets)
}

/// Parses and validates scenario text exactly as [`load`] does a file's;
/// `path` only names the text in errors.
///
/// # Errors
/// As [`load`], except for reading the file.
pub fn parse(text: &str, path: &Path, id: String) -> Result<Scenario, ScenarioError> {
    parse_with_presets(text, path, id, &stubset_dir())
}

fn parse_with_presets(
    text: &str,
    path: &Path,
    id: String,
    stubsets: &Path,
) -> Result<Scenario, ScenarioError> {
    let mut scenario: Scenario =
        serde_saphyr::from_str(text).map_err(|source| ScenarioError::Parse {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;
    expected_offset(text, path)?;
    validate_stubs_have_responses(&scenario, path)?;
    validate_racy_reads(&scenario, path)?;
    validate_steps(&scenario, path)?;
    for (list, stubs) in [
        ("stubs", &mut scenario.stubs),
        ("jira", &mut scenario.jira),
        ("web", &mut scenario.web),
    ] {
        resolve_bodies(stubs, list).map_err(|(stub, problem)| ScenarioError::StubBody {
            path: path.to_path_buf(),
            stub,
            problem,
        })?;
    }
    validate_no_retryable_then_different(&scenario, path)?;
    for preset in &scenario.presets {
        let stubs = load_preset(stubsets, preset).map_err(|problem| ScenarioError::Preset {
            path: path.to_path_buf(),
            preset: preset.clone(),
            problem,
        })?;
        scenario.stubs.extend(stubs);
    }
    assign_user_ids(&mut scenario);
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
    load_with_id(path, id, &stubset_dir())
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
            load_with_id(path, id, &stubset_dir())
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
            body_fixture: None,
            body_patch: None,
            body_items: None,
            resolved_from: None,
            body_given: false,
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
            proxy_requests: Vec::new(),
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
    fn steps_parse_in_order_with_ticks_http_and_deliveries() {
        let path = scratch(
            "steps.yml",
            "steps:\n  - tick: 2000\n  - delivery: {event: pull_request, fixture: pr.payload, patch: {number: 3}}\n  - http: {method: POST, path: /api/github/webhooks, headers: {x-github-event: ping}, body: '{}', sign: true}\nredis: {requirepass: secret}\n",
        );
        let scenario = load(&path).unwrap();
        assert!(matches!(scenario.steps[0], Step::Tick(2000)));
        assert!(matches!(&scenario.steps[1], Step::Delivery(d) if d.event == "pull_request"));
        let Step::Http(call) = &scenario.steps[2] else {
            panic!("{:?}", scenario.steps[2]);
        };
        assert!(call.sign && call.body.as_deref() == Some("{}"));
        assert_eq!(call.headers["x-github-event"], "ping");
        assert_eq!(scenario.deliveries().count(), 1);
        assert!(scenario.has_ticks());
        assert_eq!(
            scenario.redis.unwrap().requirepass.as_deref(),
            Some("secret")
        );
        let path = scratch("redis_default.yml", "redis: {}\n");
        assert_eq!(load(&path).unwrap().redis, Some(Redis::default()));
    }

    #[test]
    fn steps_exclude_events_http_and_after_events() {
        for (name, yaml, needle) in [
            (
                "steps_events",
                "events: [{event: ping, fixture: pr.payload}]\nsteps: [{tick: 1}]\n",
                "cannot be combined",
            ),
            (
                "steps_http",
                "http: [{method: GET, path: /ping}]\nsteps: [{tick: 1}]\n",
                "cannot be combined",
            ),
            (
                "steps_after",
                "steps: [{tick: 1}, {http: {method: GET, path: /ping, after_events: true}}]\n",
                "steps[1]",
            ),
        ] {
            let error = load(&scratch(&format!("{name}.yml"), yaml)).unwrap_err();
            assert!(
                matches!(error, ScenarioError::InvalidSteps { .. }),
                "{name}: {error}"
            );
            assert!(error.to_string().contains(needle), "{name}: {error}");
        }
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
            proxy_requests: Vec::new(),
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
                "racy_reads:\n  - {{method: {method}, path: /a, query: {{}}, headers: {{}}, floor: 0, min: {min}, max: {max}, reason: 'x.js:1'}}\n"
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
    fn racy_read_is_a_complete_request_without_body() {
        for (name, entry, needle) in [
            (
                "no_query",
                "{method: GET, path: /a, headers: {}, floor: 0, min: 0, max: 1, reason: x}",
                "query",
            ),
            (
                "no_headers",
                "{method: GET, path: /a, query: {}, floor: 0, min: 0, max: 1, reason: x}",
                "headers",
            ),
            (
                "body",
                "{method: GET, path: /a, query: {}, headers: {}, body: {}, floor: 0, min: 0, max: 1, reason: x}",
                "body",
            ),
        ] {
            let path = scratch(
                &format!("racy_{name}.yml"),
                &format!("racy_reads:\n  - {entry}\n"),
            );
            let message = load(&path).unwrap_err().to_string();
            assert!(message.contains(needle), "{name}: {message}");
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

    fn fixture(name: &str) -> serde_json::Value {
        let path = crate::fixtures::github_fixture_dir().join(format!("{name}.json"));
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    fn one_stub(response: &str) -> String {
        format!(
            "stubs:\n  - request: {{method: GET, path: /a}}\n    responses:\n      - {response}\n"
        )
    }

    fn check_run_stub(method: &str, path: &str, response: &str) -> String {
        format!(
            "stubs:\n  - request: {{method: {method}, path: {path}}}\n    responses:\n      - {response}\n"
        )
    }

    #[test]
    fn inline_successful_check_run_stub_is_rejected() {
        for (name, method, path) in [
            ("inline_create.yml", "POST", "/repos/o/r/check-runs"),
            ("inline_update.yml", "PATCH", "/repos/o/r/check-runs/4"),
        ] {
            let path = scratch(
                name,
                &check_run_stub(method, path, "{status: 200, body: {id: 4}}"),
            );
            let message = load(&path).unwrap_err().to_string();
            assert!(
                message.contains("stubs[0].responses[0]") && message.contains("body_fixture"),
                "{message}"
            );
        }
    }

    #[test]
    fn check_run_stub_with_fixture_or_error_status_is_accepted() {
        for (name, method, path, response) in [
            (
                "fixture_create.yml",
                "POST",
                "/repos/o/r/check-runs",
                "{status: 201, body_fixture: checks.create}",
            ),
            (
                "fixture_update.yml",
                "PATCH",
                "/repos/o/r/check-runs/4",
                "{status: 200, body_fixture: checks.update}",
            ),
            (
                "error_create.yml",
                "POST",
                "/repos/o/r/check-runs",
                "{status: 500, body: {message: boom}}",
            ),
            (
                "other_path.yml",
                "POST",
                "/repos/o/r/check-runs/4/rerequest",
                "{status: 201, body: {}}",
            ),
        ] {
            let path = scratch(name, &check_run_stub(method, path, response));
            load(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
        }
    }

    #[test]
    fn body_fixture_becomes_the_body() {
        let path = scratch(
            "body_fixture.yml",
            &one_stub("{status: 201, body_fixture: checks.create}"),
        );
        let response = &load(&path).unwrap().stubs[0].responses[0];
        assert_eq!(response.body, fixture("checks.create"));
        assert_eq!(response.status, 201);
        assert_eq!(response.body_fixture, None);
    }

    #[test]
    fn body_patch_is_merged_into_the_fixture() {
        let path = scratch(
            "body_patch.yml",
            &one_stub(
                "{status: 200, body_fixture: checks.update, body_patch: {id: 9, output: {title: T, text: null}}}",
            ),
        );
        let body = &load(&path).unwrap().stubs[0].responses[0].body;
        let mut expected = fixture("checks.update");
        expected["id"] = serde_json::json!(9);
        expected["output"]["title"] = serde_json::json!("T");
        expected["output"].as_object_mut().unwrap().remove("text");
        assert_eq!(body, &expected);
    }

    #[test]
    fn body_items_build_a_list_from_the_fixture_element() {
        let path = scratch(
            "body_items.yml",
            &one_stub(
                "{status: 200, body_fixture: issues.list-labels-on-issue, body_items: [{name: A}, {name: the test, default: false}]}",
            ),
        );
        let body = &load(&path).unwrap().stubs[0].responses[0].body;
        let element = &fixture("issues.list-labels-on-issue")[0];
        assert_eq!(body.as_array().unwrap().len(), 2);
        assert_eq!(body[0]["name"], "A");
        assert_eq!(body[1]["name"], "the test");
        assert_eq!(body[1]["default"], false);
        assert_eq!(body[0]["color"], element["color"]);
        let path = scratch(
            "body_items_empty.yml",
            &one_stub("{status: 200, body_fixture: pulls.list-files, body_items: []}"),
        );
        assert_eq!(
            load(&path).unwrap().stubs[0].responses[0].body,
            serde_json::json!([])
        );
    }

    fn items_body(fixture_name: &str, items: &str) -> serde_json::Value {
        let path = scratch(
            &format!("body_items_{fixture_name}.yml"),
            &one_stub(&format!(
                "{{status: 200, body_fixture: {fixture_name}, body_items: {items}}}"
            )),
        );
        let response = load(&path).unwrap().stubs.remove(0).responses.remove(0);
        assert_eq!(response.resolved_from.as_deref(), Some(fixture_name));
        response.body
    }

    #[test]
    fn body_items_get_distinct_ids_and_matching_urls() {
        let template = &fixture("issues.list-labels-on-issue")[0];
        let body = items_body(
            "issues.list-labels-on-issue",
            "[{name: A}, {name: the test}, {name: C, id: 77}]",
        );
        let id = template["id"].as_u64().unwrap();
        assert_eq!(body[0]["id"], id);
        assert_eq!(body[1]["id"], id + 1);
        assert_eq!(body[2]["id"], 77);
        assert_ne!(body[0]["node_id"], body[1]["node_id"]);
        assert_ne!(body[1]["node_id"], body[2]["node_id"]);
        let url = body[1]["url"].as_str().unwrap();
        assert!(url.ends_with("/labels/the%20test"), "{url}");
    }

    #[test]
    fn body_items_users_get_one_id_per_login() {
        let body = items_body(
            "pulls.list-reviews",
            "[{user: {login: alice}}, {user: {login: bob}}, {user: {login: alice}}]",
        );
        let review_ids: std::collections::BTreeSet<_> = body
            .as_array()
            .unwrap()
            .iter()
            .map(|review| review["id"].as_u64().unwrap())
            .collect();
        assert_eq!(review_ids.len(), 3);
        assert_eq!(body[0]["user"]["id"], body[2]["user"]["id"]);
        assert_ne!(body[0]["user"]["id"], body[1]["user"]["id"]);
        assert_ne!(body[0]["user"]["node_id"], body[1]["user"]["node_id"]);
        assert_eq!(body[1]["user"]["html_url"], "https://github.com/bob");
        let html = body[1]["html_url"].as_str().unwrap();
        assert!(html.ends_with(&format!("-{}", body[1]["id"])), "{html}");
        assert_eq!(body[1]["_links"]["html"]["href"], body[1]["html_url"]);
    }

    #[test]
    fn body_items_files_get_distinct_shas_and_urls() {
        let body = items_body(
            "pulls.list-files",
            "[{filename: A test, status: added}, {filename: B, status: added}]",
        );
        assert_ne!(body[0]["sha"], body[1]["sha"]);
        let blob = body[0]["blob_url"].as_str().unwrap();
        assert!(blob.ends_with("/A%20test"), "{blob}");
        let contents = body[1]["contents_url"].as_str().unwrap();
        assert!(contents.contains("/contents/B?ref="), "{contents}");
    }

    #[test]
    fn body_items_user_with_another_login_gets_a_new_id() {
        let template = &fixture("issues.list-comments")[0]["user"];
        let body = items_body(
            "issues.list-comments",
            "[{user: {login: 'Mergeable[bot]', type: Bot}}, {body: by the template user}]",
        );
        assert_ne!(body[0]["user"]["id"], template["id"]);
        assert_ne!(body[0]["user"]["node_id"], template["node_id"]);
        assert!(body[0]["user"]["id"].is_u64());
        assert_eq!(body[1]["user"]["id"], template["id"]);
    }

    #[test]
    fn user_ids_are_one_per_login_across_payload_and_stubs() {
        let yaml = "events: [{event: pull_request, fixture: pr.payload}]\nstubs:\n  - request: {method: GET, path: /a}\n    responses: [{status: 200, body_fixture: pulls.list-reviews, body_items: [{user: {login: shine2lay}}, {user: {login: alice}}]}]\n  - request: {method: GET, path: /b}\n    responses: [{status: 200, body_fixture: issues.list-comments, body_items: [{user: {login: alice}}]}]\n";
        let scenario = load(&scratch("user_ids.yml", yaml)).unwrap();
        let payload_text =
            fs::read_to_string(crate::fixtures::fixture_dir().join("pr.payload.json")).unwrap();
        let payload: serde_json::Value = serde_json::from_str(&payload_text).unwrap();
        let author = &payload["pull_request"]["user"];
        let reviews = &scenario.stubs[0].responses[0].body;
        let comments = &scenario.stubs[1].responses[0].body;
        assert_eq!(reviews[0]["user"]["id"], author["id"]);
        assert_eq!(reviews[0]["user"]["node_id"], author["node_id"]);
        assert_ne!(reviews[1]["user"]["id"], author["id"]);
        assert_eq!(comments[0]["user"]["id"], reviews[1]["user"]["id"]);
        assert_eq!(
            comments[0]["user"]["node_id"],
            reviews[1]["user"]["node_id"]
        );
    }

    #[test]
    fn served_responses_compare_without_provenance() {
        let served = StubResponse {
            body: serde_json::json!({"id": 1}),
            ..response(500)
        };
        let from_fixture = StubResponse {
            resolved_from: Some("checks.create".into()),
            body_given: false,
            ..served.clone()
        };
        let inline = StubResponse {
            body_given: true,
            ..served
        };
        assert!(from_fixture.serves_same_as(&inline));
        assert!(!has_retryable_then_different(&stub(vec![
            from_fixture,
            inline
        ])));
    }

    #[test]
    fn explicit_null_body_conflicts_with_body_fixture() {
        let path = scratch(
            "null_body.yml",
            &one_stub("{status: 200, body: null, body_fixture: checks.create}"),
        );
        let message = load(&path).unwrap_err().to_string();
        assert!(message.contains("mutually exclusive"), "{message}");
    }

    #[test]
    fn rejects_inconsistent_body_fields() {
        for (response, problem) in [
            (
                "{status: 200, body: {id: 1}, body_fixture: checks.create}",
                "mutually exclusive",
            ),
            ("{status: 200, body_patch: {id: 1}}", "needs `body_fixture`"),
            (
                "{status: 200, body_items: [{id: 1}]}",
                "needs `body_fixture`",
            ),
            (
                "{status: 200, body_fixture: pulls.list-files, body_patch: {}, body_items: []}",
                "mutually exclusive",
            ),
            (
                "{status: 200, body_fixture: checks.create, body_items: []}",
                "one-element array",
            ),
        ] {
            let path = scratch(
                "body_conflict.yml",
                &format!("{}{}", one_stub("{status: 200}"), &one_stub(response)[7..]),
            );
            let error = load(&path).unwrap_err();
            let message = error.to_string();
            assert!(matches!(error, ScenarioError::StubBody { .. }), "{message}");
            assert!(message.contains("body_conflict.yml"), "{message}");
            assert!(message.contains("stubs[1].responses[0]"), "{message}");
            assert!(message.contains(problem), "{response}: {message}");
        }
    }

    #[test]
    fn unknown_fixture_names_file_stub_and_fixture() {
        let path = scratch(
            "unknown_fixture.yml",
            &one_stub("{status: 200, body_fixture: no.such-fixture}"),
        );
        let message = load(&path).unwrap_err().to_string();
        for part in [
            "unknown_fixture.yml",
            "stubs[0].responses[0]",
            "no.such-fixture",
        ] {
            assert!(message.contains(part), "{message}");
        }
    }

    fn test_stubsets() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/harness/scenario-tests/stubsets")
    }

    fn preset(name: &str, content: &str) {
        let dir = test_stubsets();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!("{name}.yml")), content).unwrap();
    }

    fn load_with_test_presets(path: &Path) -> Result<Scenario, ScenarioError> {
        load_with_id(path, String::new(), &test_stubsets())
    }

    #[test]
    fn preset_stubs_follow_scenario_stubs_in_listed_order() {
        preset(
            "_test_first",
            "- request: {method: GET, path: /a}\n  responses: [{status: 200, body: first}]\n- request: {method: GET, path: /b}\n  responses: [{status: 200, body_fixture: pulls.list-files}]\n",
        );
        preset(
            "_test_second",
            "- request: {method: GET, path: /a}\n  responses: [{status: 200, body: second}]\n",
        );
        let yaml = format!(
            "presets: [_test_second, _test_first]\n{}",
            one_stub("{status: 200, body: own}")
        );
        let scenario = load_with_test_presets(&scratch("presets.yml", &yaml)).unwrap();
        let bodies: Vec<_> = scenario
            .stubs
            .iter()
            .map(|stub| stub.responses[0].body.clone())
            .collect();
        assert_eq!(
            bodies,
            [
                serde_json::json!("own"),
                serde_json::json!("second"),
                serde_json::json!("first"),
                fixture("pulls.list-files"),
            ]
        );
        assert_eq!(scenario.presets, ["_test_second", "_test_first"]);
    }

    #[test]
    fn unknown_or_invalid_preset_is_a_loader_error() {
        let message =
            load_with_test_presets(&scratch("no_preset.yml", "presets: [_test_missing]\n"))
                .unwrap_err()
                .to_string();
        assert!(
            message.contains("no_preset.yml") && message.contains("_test_missing"),
            "{message}"
        );
        preset(
            "_test_bad",
            "- request: {method: GET, path: /a}\n  responses: [{status: 200, body_fixture: nope}]\n",
        );
        let message = load_with_test_presets(&scratch("bad_preset.yml", "presets: [_test_bad]\n"))
            .unwrap_err()
            .to_string();
        for part in ["bad_preset.yml", "_test_bad", "[0].responses[0]", "nope"] {
            assert!(message.contains(part), "{message}");
        }
    }
}
