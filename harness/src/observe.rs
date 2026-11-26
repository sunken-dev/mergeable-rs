//! Shared machinery of the recording fakes: the request record, the run
//! result [`Observed`], the host views and the stub-serving server behind
//! `FakeGithub`, `FakeJira` and `FakeWeb`.
//!
//! Every request is recorded from the moment the server starts. A request is
//! answered by the first matching stub (declaration order), then by the
//! built-in endpoints; anything else gets HTTP 599 and is listed as unmatched.

use std::collections::BTreeMap;
use std::net::TcpListener;
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine;
use percent_encoding::percent_decode_str;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use crate::docker::{RELAY_GITHUB_PORT, RELAY_JIRA_PORT, RELAY_WEB_PORT};
use crate::expected::{DeliveryResult, HttpRecord};
use crate::fake_github::FakeGithub;
use crate::fake_jira::{FakeJira, FakeWeb};
use crate::scenario::{RepoFile, Scenario, Stub, StubResponse};

/// Prefix of the token the fake GitHub hands out; the installation id follows.
pub const INSTALLATION_TOKEN_PREFIX: &str = "harness-installation-token-";

/// Prefix of every GitHub Enterprise REST route.
const API_PREFIX: &str = "/api/v3";

/// Status of a request that no stub or built-in endpoint answers.
const UNMATCHED_STATUS: u16 = 599;

/// From where a fake is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostView {
    /// From the SUT container, through the relay.
    Container,
    /// From the harness process on the host.
    Local,
}

/// Whether a request is compared with the golden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrafficClass {
    /// Behaviour of the app; compared.
    Behaviour,
    /// Authentication plumbing; not compared (design section 2).
    Auth,
}

/// A request a fake received, before normalization.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedRequest {
    /// HTTP method.
    pub method: String,
    /// Request path without the GHE prefix, as sent (not percent-decoded).
    pub path: String,
    /// Whether the GHE prefix `/api/v3` was present and stripped.
    pub api_prefix: bool,
    /// Query parameters; every value of a repeated name, in arrival order.
    pub query: BTreeMap<String, Vec<String>>,
    /// Headers with lower-case names; repeated headers are joined with `, `.
    pub headers: BTreeMap<String, String>,
    /// Request body: parsed JSON, or the text for a body that is not JSON.
    pub body: Option<serde_json::Value>,
    /// Traffic class.
    pub class: TrafficClass,
    /// Body of the stub response that answered the request; `None` when a
    /// built-in endpoint answered, nothing matched or the stub body is empty.
    pub response_body: Option<serde_json::Value>,
}

/// Everything a scenario run produced, before normalization.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Observed {
    /// Requests received by the fake GitHub, in arrival order.
    pub requests: Vec<RecordedRequest>,
    /// Requests received by the fake Jira, in arrival order.
    pub jira_requests: Vec<RecordedRequest>,
    /// Requests received by the fake web host, in arrival order.
    pub web_requests: Vec<RecordedRequest>,
    /// Responses to the webhook deliveries, in delivery order.
    pub deliveries: Vec<DeliveryResult>,
    /// Responses to the harness HTTP calls, in call order.
    pub http: Vec<HttpRecord>,
    /// Exit code of the SUT process if it had exited when the run ended.
    pub sut_exited: Option<i64>,
}

/// The three fakes of one scenario run.
pub struct Fakes {
    /// Fake GitHub (GHE API under `/api/v3`).
    pub github: FakeGithub,
    /// Fake Jira.
    pub jira: FakeJira,
    /// Fake web host for `diff_url` and similar.
    pub web: FakeWeb,
}

impl Fakes {
    /// Starts all three fakes with the scenario's stubs and files.
    ///
    /// # Panics
    /// Panics when a stub is invalid; see [`FakeGithub::start`].
    pub async fn start(scenario: &Scenario) -> Self {
        Self {
            github: FakeGithub::start(scenario).await,
            jira: FakeJira::start(scenario).await,
            web: FakeWeb::start(scenario).await,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Kind {
    Github,
    Jira,
    Web,
}

impl Kind {
    fn relay_port(self) -> u16 {
        match self {
            Self::Github => RELAY_GITHUB_PORT,
            Self::Jira => RELAY_JIRA_PORT,
            Self::Web => RELAY_WEB_PORT,
        }
    }
}

struct Entry {
    request: RecordedRequest,
    unmatched: bool,
}

#[derive(Default)]
struct State {
    entries: Vec<Entry>,
    /// Number of times each stub has matched, by stub index.
    hits: Vec<usize>,
}

struct Handler {
    kind: Kind,
    stubs: Vec<Stub>,
    files: Vec<RepoFile>,
    state: Arc<Mutex<State>>,
}

/// A wiremock server that records everything and serves stubs.
pub(crate) struct FakeServer {
    kind: Kind,
    server: MockServer,
    state: Arc<Mutex<State>>,
}

impl FakeServer {
    /// Starts the server on all interfaces, so the relay can reach it from Docker.
    ///
    /// # Panics
    /// Panics when no listener can be bound or a stub has no responses.
    pub(crate) async fn start(kind: Kind, stubs: &[Stub], files: &[RepoFile]) -> Self {
        for stub in stubs {
            assert!(
                !stub.responses.is_empty(),
                "stub for {} {} has no responses",
                stub.request.method,
                stub.request.path
            );
        }
        let listener = TcpListener::bind("0.0.0.0:0").expect("bind fake server on 0.0.0.0");
        let server = MockServer::builder()
            .listener(listener)
            .disable_request_recording()
            .start()
            .await;
        let state = Arc::new(Mutex::new(State {
            entries: Vec::new(),
            hits: vec![0; stubs.len()],
        }));
        let handler = Handler {
            kind,
            stubs: stubs.to_vec(),
            files: files.to_vec(),
            state: Arc::clone(&state),
        };
        Mock::given(any())
            .respond_with(handler)
            .mount(&server)
            .await;
        Self {
            kind,
            server,
            state,
        }
    }

    pub(crate) fn base(&self, view: HostView) -> String {
        match view {
            HostView::Container => format!("http://relay:{}", self.kind.relay_port()),
            HostView::Local => format!("http://127.0.0.1:{}", self.server.address().port()),
        }
    }

    pub(crate) fn recorded(&self) -> Vec<RecordedRequest> {
        self.collect(|_| true)
    }

    pub(crate) fn unmatched(&self) -> Vec<RecordedRequest> {
        self.collect(|entry| entry.unmatched)
    }

    fn collect(&self, keep: impl Fn(&Entry) -> bool) -> Vec<RecordedRequest> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state
            .entries
            .iter()
            .filter(|entry| keep(entry))
            .map(|entry| entry.request.clone())
            .collect()
    }
}

impl Respond for Handler {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut recorded = self.record(request);
        let (response, matched) = self.answer(&mut recorded, request);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let response = match response {
            Answer::Stub(index) => {
                let hits = &mut state.hits[index];
                let served = &self.stubs[index].responses;
                let served = &served[(*hits).min(served.len() - 1)];
                *hits += 1;
                if !served.body.is_null() {
                    recorded.response_body = Some(served.body.clone());
                }
                template(served)
            }
            Answer::Ready(response) => response,
        };
        state.entries.push(Entry {
            request: recorded,
            unmatched: !matched,
        });
        response
    }
}

enum Answer {
    Stub(usize),
    Ready(ResponseTemplate),
}

impl Handler {
    fn record(&self, request: &Request) -> RecordedRequest {
        let full_path = request.url.path();
        let stripped = match self.kind {
            Kind::Github => strip_api_prefix(full_path),
            Kind::Jira | Kind::Web => None,
        };
        let mut headers: BTreeMap<String, String> = BTreeMap::new();
        for (name, value) in &request.headers {
            let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
            headers
                .entry(name.as_str().to_owned())
                .and_modify(|joined| {
                    joined.push_str(", ");
                    joined.push_str(&value);
                })
                .or_insert(value);
        }
        RecordedRequest {
            method: request.method.as_str().to_owned(),
            path: stripped.unwrap_or(full_path).to_owned(),
            api_prefix: stripped.is_some(),
            query: query_values(request),
            headers,
            body: parse_body(&request.body),
            class: TrafficClass::Behaviour,
            response_body: None,
        }
    }

    /// Picks the answer; the bool is false when the request is unmatched.
    fn answer(&self, recorded: &mut RecordedRequest, request: &Request) -> (Answer, bool) {
        let installation = match self.kind {
            Kind::Github => token_request_installation(recorded).map(str::to_owned),
            Kind::Jira | Kind::Web => None,
        };
        if installation.is_some() {
            recorded.class = TrafficClass::Auth;
        }
        if let Some(index) = self
            .stubs
            .iter()
            .position(|stub| stub_matches(stub, recorded))
        {
            return (Answer::Stub(index), true);
        }
        if let Some(id) = installation {
            return (Answer::Ready(token_response(&id)), true);
        }
        if matches!(self.kind, Kind::Github)
            && let Some(file) = self.find_file(recorded)
        {
            return (Answer::Ready(file_response(file, request)), true);
        }
        let message = format!("no stub for {} {}", recorded.method, recorded.path);
        let response = ResponseTemplate::new(UNMATCHED_STATUS).set_body_string(message);
        (Answer::Ready(response), false)
    }

    /// The file served for a contents request; a file pinned to the requested
    /// ref wins over a file served for any ref.
    fn find_file(&self, recorded: &RecordedRequest) -> Option<&RepoFile> {
        if recorded.method != "GET" {
            return None;
        }
        let (repo, path) = split_contents_path(&recorded.path)?;
        let requested_ref = last_value(&recorded.query, "ref");
        let candidates = || {
            self.files
                .iter()
                .filter(|file| file.repo == repo && file.path == path)
        };
        candidates()
            .find(|file| requested_ref.is_some() && file.git_ref.as_deref() == requested_ref)
            .or_else(|| candidates().find(|file| file.git_ref.is_none()))
    }
}

fn strip_api_prefix(path: &str) -> Option<&str> {
    let rest = path.strip_prefix(API_PREFIX)?;
    (rest.is_empty() || rest.starts_with('/')).then_some(if rest.is_empty() { "/" } else { rest })
}

fn query_values(request: &Request) -> BTreeMap<String, Vec<String>> {
    let mut query: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, value) in request.url.query_pairs() {
        query
            .entry(name.into_owned())
            .or_default()
            .push(value.into_owned());
    }
    query
}

/// The value stubs and repo files match a query name against: the last one.
fn last_value<'a>(query: &'a BTreeMap<String, Vec<String>>, name: &str) -> Option<&'a str> {
    query.get(name)?.last().map(String::as_str)
}

fn parse_body(body: &[u8]) -> Option<serde_json::Value> {
    if body.is_empty() {
        return None;
    }
    Some(
        serde_json::from_slice(body).unwrap_or_else(|_| {
            serde_json::Value::String(String::from_utf8_lossy(body).into_owned())
        }),
    )
}

/// The installation id of a `POST /app/installations/{id}/access_tokens` request.
fn token_request_installation(recorded: &RecordedRequest) -> Option<&str> {
    if recorded.method != "POST" {
        return None;
    }
    recorded
        .path
        .strip_prefix("/app/installations/")?
        .strip_suffix("/access_tokens")
        .filter(|id| !id.is_empty() && !id.contains('/'))
}

fn token_response(installation: &str) -> ResponseTemplate {
    ResponseTemplate::new(201).set_body_json(serde_json::json!({
        "token": format!("{INSTALLATION_TOKEN_PREFIX}{installation}"),
        "expires_at": "2099-01-01T00:00:00Z",
        "permissions": {},
        "repository_selection": "all",
    }))
}

/// Splits `/repos/{owner}/{repo}/contents/{path}` into `owner/repo` and the decoded path.
fn split_contents_path(path: &str) -> Option<(String, String)> {
    let rest = path.strip_prefix("/repos/")?;
    let mut parts = rest.splitn(4, '/');
    let (owner, repo, contents, file_path) =
        (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (contents == "contents").then(|| {
        (
            format!("{owner}/{repo}"),
            percent_decode_str(file_path)
                .decode_utf8_lossy()
                .into_owned(),
        )
    })
}

fn file_response(file: &RepoFile, request: &Request) -> ResponseTemplate {
    let wants_raw = request
        .headers
        .get_all("accept")
        .iter()
        .any(|value| String::from_utf8_lossy(value.as_bytes()).contains("raw"));
    if wants_raw {
        return ResponseTemplate::new(200).set_body_raw(
            file.content.clone().into_bytes(),
            "application/vnd.github.raw; charset=utf-8",
        );
    }
    let name = file.path.rsplit('/').next().unwrap_or(&file.path);
    ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "type": "file",
        "encoding": "base64",
        "name": name,
        "path": file.path,
        "size": file.content.len(),
        "content": base64::engine::general_purpose::STANDARD.encode(&file.content),
    }))
}

fn stub_matches(stub: &Stub, recorded: &RecordedRequest) -> bool {
    let matcher = &stub.request;
    let decoded_path = percent_decode_str(&recorded.path).decode_utf8_lossy();
    matcher.method.eq_ignore_ascii_case(&recorded.method)
        && (matcher.path == recorded.path || matcher.path == decoded_path)
        && matcher
            .query
            .iter()
            .flatten()
            .all(|(name, value)| last_value(&recorded.query, name) == Some(value.as_str()))
        && matcher.body.as_ref().is_none_or(|expected| {
            recorded
                .body
                .as_ref()
                .is_some_and(|actual| json_contains(actual, expected))
        })
}

/// Whether `actual` has at least the structure of `expected`: objects may carry
/// extra keys, everything else (arrays, scalars) must be equal.
fn json_contains(actual: &serde_json::Value, expected: &serde_json::Value) -> bool {
    match (actual, expected) {
        (serde_json::Value::Object(actual), serde_json::Value::Object(expected)) => {
            expected.iter().all(|(key, value)| {
                actual
                    .get(key)
                    .is_some_and(|found| json_contains(found, value))
            })
        }
        _ => actual == expected,
    }
}

/// Builds the wiremock response of a stub.
///
/// A JSON string body served with a non-JSON content type is sent as the raw
/// string; every other body is sent as JSON, with `application/json` unless the
/// stub sets a content type. A null body is empty.
fn template(response: &StubResponse) -> ResponseTemplate {
    let mut template = ResponseTemplate::new(response.status);
    let mut content_type = None;
    for (name, value) in &response.headers {
        if name.eq_ignore_ascii_case("content-type") {
            content_type = Some(value.as_str());
        } else {
            template = template.insert_header(name.as_str(), value.as_str());
        }
    }
    match (&response.body, content_type) {
        (serde_json::Value::Null, None) => template,
        (serde_json::Value::Null, Some(content_type)) => {
            template.set_body_raw(Vec::new(), content_type)
        }
        (serde_json::Value::String(text), Some(content_type))
            if !content_type.to_ascii_lowercase().contains("json") =>
        {
            template.set_body_raw(text.clone().into_bytes(), content_type)
        }
        (body, content_type) => template.set_body_raw(
            serde_json::to_vec(body).expect("a JSON value serializes"),
            content_type.unwrap_or("application/json"),
        ),
    }
}

/// Builds a scenario from YAML for the fakes' tests.
///
/// # Panics
/// Panics when the YAML is not a valid scenario.
#[cfg(test)]
pub(crate) fn scenario_from_yaml(yaml: &str) -> Scenario {
    serde_saphyr::from_str(yaml).expect("valid scenario YAML")
}
