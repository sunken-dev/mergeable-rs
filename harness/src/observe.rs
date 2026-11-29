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
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use crate::docker::{RELAY_GITHUB_PORT, RELAY_JIRA_PORT, RELAY_PROXY_PORT, RELAY_WEB_PORT};
use crate::expected::{DeliveryResult, HttpRecord};
use crate::fake_github::FakeGithub;
use crate::fake_jira::{FakeJira, FakeProxy, FakeWeb};
use crate::scenario::{RepoFile, Scenario, Stub, StubResponse};

/// Prefix of the token the fake GitHub hands out; the installation id follows.
pub const INSTALLATION_TOKEN_PREFIX: &str = "harness-installation-token-";

/// Prefix of every GitHub Enterprise REST route.
const API_PREFIX: &str = "/api/v3";

/// Placeholder in stub response header values for the fake's own base URL.
const SERVER_PLACEHOLDER: &str = "{{fake_server}}";

/// Path every fake answers with its own identity token; the harness checks it
/// through the relay (see `RunningSut::verify_fakes`). Never recorded.
pub const IDENTITY_PATH: &str = "/__harness/identity";

/// Ports the fakes listen on (on the host), chosen at random.
///
/// Disjoint from the range Docker publishes ephemeral container ports in
/// (Linux `ip_local_port_range` 32768-60999 inside the Docker VM). On
/// macOS with colima/lima every such published port is also bound on the
/// host's `127.0.0.1`, and the VM reaches the host through `host-gateway`
/// as `127.0.0.1` there: a fake that listens on `0.0.0.0:P` loses to a
/// published `127.0.0.1:P` (the more specific binding), so the relay would
/// talk to some other container. Ports above 60999 are never handed out by
/// Docker. Other published ports can still collide, which the identity check
/// catches.
pub const FAKE_PORT_RANGE: std::ops::RangeInclusive<u16> = 61000..=65535;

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
    /// Requests received by the fake webhook proxy, in arrival order.
    pub proxy_requests: Vec<RecordedRequest>,
    /// Responses to the webhook deliveries, in delivery order.
    pub deliveries: Vec<DeliveryResult>,
    /// Responses to the harness HTTP calls, in call order.
    pub http: Vec<HttpRecord>,
    /// Exit code of the SUT process if it had exited when the run ended.
    pub sut_exited: Option<i64>,
}

/// What a fake answers at [`IDENTITY_PATH`], and the relay port that must lead to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeIdentity {
    /// Port of the relay that forwards to this fake.
    pub relay_port: u16,
    /// Token unique to this fake in this run.
    pub token: String,
}

/// Binds `0.0.0.0:port` without `SO_REUSEADDR`: std and tokio set it, and with
/// it macOS accepts a wildcard bind while another process listens on
/// `127.0.0.1:port` (an IDE's local server, lima's forward of a published
/// container port), a listener that then wins every connection to
/// `127.0.0.1`. Without it such a port is refused.
fn try_bind_fake(port: u16) -> std::io::Result<TcpListener> {
    let socket = tokio::net::TcpSocket::new_v4()?;
    socket.bind(([0, 0, 0, 0], port).into())?;
    let listener = socket.listen(1024)?.into_std()?;
    Ok(listener)
}

/// Binds a listener on all interfaces on a random port of [`FAKE_PORT_RANGE`]
/// that no other listener on the host shadows (see `try_bind_fake`).
///
/// Must be called inside a tokio runtime.
///
/// # Panics
/// Panics when no port of the range can be bound after many attempts.
#[must_use]
pub fn bind_fake_listener() -> TcpListener {
    for _ in 0..500 {
        let port = rand::random_range(FAKE_PORT_RANGE);
        if let Ok(listener) = try_bind_fake(port) {
            return listener;
        }
    }
    panic!("no free port in {FAKE_PORT_RANGE:?} for a fake server");
}

/// The four fakes of one scenario run.
pub struct Fakes {
    /// Fake GitHub (GHE API under `/api/v3`).
    pub github: FakeGithub,
    /// Fake Jira.
    pub jira: FakeJira,
    /// Fake web host for `diff_url` and similar.
    pub web: FakeWeb,
    /// Fake webhook proxy for `WEBHOOK_PROXY_URL`.
    pub proxy: FakeProxy,
}

impl Fakes {
    /// Attributes every request from now on to trigger `trigger` (startup is 0).
    pub fn begin_trigger(&self, trigger: usize) {
        for server in self.servers() {
            server.begin_trigger(trigger);
        }
    }

    /// Stubs with differing responses that served two different responses
    /// within one trigger: requests of one trigger may run concurrently, so
    /// which request got which response is a race. One line per stub.
    #[must_use]
    pub fn sequence_conflicts(&self) -> Vec<String> {
        self.servers()
            .iter()
            .flat_map(|server| server.sequence_conflicts())
            .collect()
    }

    /// The identity each fake answers and the relay port that must reach it.
    #[must_use]
    pub fn identities(&self) -> Vec<FakeIdentity> {
        self.servers()
            .iter()
            .map(|server| FakeIdentity {
                relay_port: server.kind.relay_port(),
                token: server.identity.clone(),
            })
            .collect()
    }

    fn servers(&self) -> [&FakeServer; 4] {
        [
            self.github.server(),
            self.jira.server(),
            self.web.server(),
            self.proxy.server(),
        ]
    }

    /// Starts all four fakes with the scenario's stubs and files.
    ///
    /// # Panics
    /// Panics when a stub is invalid; see [`FakeGithub::start`].
    pub async fn start(scenario: &Scenario) -> Self {
        Self {
            github: FakeGithub::start(scenario).await,
            jira: FakeJira::start(scenario).await,
            web: FakeWeb::start(scenario).await,
            proxy: FakeProxy::start().await,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Kind {
    Github,
    Jira,
    Web,
    Proxy,
}

impl Kind {
    /// Name of the scenario's stub list for this fake.
    fn stub_list(self) -> &'static str {
        match self {
            Self::Github => "stubs",
            Self::Jira => "jira",
            Self::Web => "web",
            Self::Proxy => "proxy",
        }
    }

    fn relay_port(self) -> u16 {
        match self {
            Self::Github => RELAY_GITHUB_PORT,
            Self::Jira => RELAY_JIRA_PORT,
            Self::Web => RELAY_WEB_PORT,
            Self::Proxy => RELAY_PROXY_PORT,
        }
    }
}

struct Entry {
    request: RecordedRequest,
    unmatched: bool,
    /// Trigger the request arrived during.
    trigger: usize,
    /// Stub index and index of the response it served.
    served: Option<(usize, usize)>,
}

#[derive(Default)]
struct State {
    entries: Vec<Entry>,
    /// Number of times each stub has matched, by stub index.
    hits: Vec<usize>,
    /// Trigger requests are attributed to; startup is 0.
    trigger: usize,
}

struct Handler {
    kind: Kind,
    identity: String,
    stubs: Vec<Stub>,
    files: Vec<RepoFile>,
    state: Arc<Mutex<State>>,
}

/// A wiremock server that records everything and serves stubs.
pub(crate) struct FakeServer {
    kind: Kind,
    identity: String,
    server: MockServer,
    stubs: Vec<Stub>,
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
            assert!(
                stub.responses
                    .iter()
                    .all(|response| response.body_fixture.is_none()),
                "stub for {} {} has an unresolved body_fixture; load scenarios with `scenario::load`",
                stub.request.method,
                stub.request.path
            );
        }
        let identity = format!(
            "mergeable-harness-fake-{kind:?}-{}",
            crate::docker::run_id()
        );
        let listener = bind_fake_listener();
        let server = MockServer::builder()
            .listener(listener)
            .disable_request_recording()
            .start()
            .await;
        let state = Arc::new(Mutex::new(State {
            hits: vec![0; stubs.len()],
            ..State::default()
        }));
        let handler = Handler {
            kind,
            identity: identity.clone(),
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
            identity,
            server,
            stubs: stubs.to_vec(),
            state,
        }
    }

    pub(crate) fn begin_trigger(&self, trigger: usize) {
        self.lock().trigger = trigger;
    }

    /// See [`Fakes::sequence_conflicts`].
    pub(crate) fn sequence_conflicts(&self) -> Vec<String> {
        let state = self.lock();
        let mut conflicts = Vec::new();
        for (index, stub) in self.stubs.iter().enumerate() {
            let mut first_served: BTreeMap<usize, usize> = BTreeMap::new();
            let mut reported = std::collections::BTreeSet::new();
            for entry in &state.entries {
                let Some((stub_index, response)) = entry.served else {
                    continue;
                };
                if stub_index != index {
                    continue;
                }
                let first = *first_served.entry(entry.trigger).or_insert(response);
                if !stub.responses[first].serves_same_as(&stub.responses[response])
                    && reported.insert(entry.trigger)
                {
                    conflicts.push(format!(
                        "{}[{index}] ({} {}) served different responses within trigger {}",
                        self.kind.stub_list(),
                        stub.request.method,
                        stub.request.path,
                        entry.trigger
                    ));
                }
            }
        }
        conflicts
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn base(&self, view: HostView) -> String {
        match view {
            HostView::Container => match self.kind.relay_port() {
                80 => "http://relay".to_owned(),
                port => format!("http://relay:{port}"),
            },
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
        self.lock()
            .entries
            .iter()
            .filter(|entry| keep(entry))
            .map(|entry| entry.request.clone())
            .collect()
    }
}

impl Respond for Handler {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        if request.url.path() == IDENTITY_PATH {
            return ResponseTemplate::new(200).set_body_string(self.identity.clone());
        }
        let mut recorded = self.record(request);
        let (response, matched) = self.answer(&mut recorded, request);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let mut served = None;
        let mut unservable = false;
        let response = match response {
            Answer::Stub(index) => {
                let hits = &mut state.hits[index];
                let responses = &self.stubs[index].responses;
                let position = (*hits).min(responses.len() - 1);
                *hits += 1;
                served = Some((index, position));
                let response = &responses[position];
                if !response.body.is_null() {
                    recorded.response_body = Some(response.body.clone());
                }
                template(response, request_host(request)).unwrap_or_else(|message| {
                    unservable = true;
                    served = None;
                    ResponseTemplate::new(UNMATCHED_STATUS).set_body_string(message)
                })
            }
            Answer::Ready(response) => response,
        };
        let trigger = state.trigger;
        state.entries.push(Entry {
            request: recorded,
            unmatched: !matched || unservable,
            trigger,
            served,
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
            Kind::Jira | Kind::Web | Kind::Proxy => None,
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
            Kind::Jira | Kind::Web | Kind::Proxy => None,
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
            let requested_ref = last_value(&recorded.query, "ref");
            return (
                Answer::Ready(file_response(file, requested_ref, request)),
                true,
            );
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

/// Parses a GitHub response fixture embedded at compile time.
fn embedded_fixture(text: &str) -> serde_json::Value {
    serde_json::from_str(text).expect("embedded GitHub fixture is JSON")
}

fn token_response(installation: &str) -> ResponseTemplate {
    let mut body = embedded_fixture(include_str!(
        "../fixtures/github/apps.create-installation-access-token.json"
    ));
    body["token"] = format!("{INSTALLATION_TOKEN_PREFIX}{installation}").into();
    ResponseTemplate::new(201).set_body_json(body)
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

/// Characters percent-encoded in a path segment of the URLs of a contents response.
const URL_SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

/// Ref named in the URLs of a contents response when the request names none.
const DEFAULT_REF: &str = "master";

/// Serves a repository file: raw when the `accept` header asks for it, else the
/// `repos.get-content.file` fixture describing the file. The fixture's `sha`
/// is kept (it is not the file's blob sha).
fn file_response(
    file: &RepoFile,
    requested_ref: Option<&str>,
    request: &Request,
) -> ResponseTemplate {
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
    let git_ref = requested_ref.unwrap_or(DEFAULT_REF);
    let encoded_path = file
        .path
        .split('/')
        .map(|segment| utf8_percent_encode(segment, URL_SEGMENT).to_string())
        .collect::<Vec<_>>()
        .join("/");
    let repo = &file.repo;
    let url = format!("https://api.github.com/repos/{repo}/contents/{encoded_path}?ref={git_ref}");
    let html_url = format!("https://github.com/{repo}/blob/{git_ref}/{encoded_path}");
    let mut body = embedded_fixture(include_str!(
        "../fixtures/github/repos.get-content.file.json"
    ));
    let git_url = format!(
        "https://api.github.com/repos/{repo}/git/blobs/{}",
        body["sha"].as_str().unwrap_or_default()
    );
    json_patch::merge(
        &mut body,
        &serde_json::json!({
            "encoding": "base64",
            "name": name,
            "path": file.path,
            "size": file.content.len(),
            "content": base64::engine::general_purpose::STANDARD.encode(&file.content),
            "url": url,
            "html_url": html_url,
            "git_url": git_url,
            "download_url": format!("https://raw.githubusercontent.com/{repo}/{git_ref}/{encoded_path}"),
            "_links": {"self": url, "git": git_url, "html": html_url},
        }),
    );
    ResponseTemplate::new(200).set_body_json(body)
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

/// The `Host` header of the request, the address the client reached the fake at.
fn request_host(request: &Request) -> Option<&str> {
    request
        .headers
        .get("host")
        .and_then(|value| value.to_str().ok())
}

/// Builds the wiremock response of a stub.
///
/// `{{fake_server}}` in a header value becomes `http://<Host of the request>`;
/// without a `Host` header such a response cannot be served and the error
/// says why (the request is then listed as unmatched, which fails the run).
/// A JSON string body served with a non-JSON content type is sent as the raw
/// string; every other body is sent as JSON, with `application/json` unless the
/// stub sets a content type. A null body is empty.
fn template(response: &StubResponse, host: Option<&str>) -> Result<ResponseTemplate, String> {
    let mut template = ResponseTemplate::new(response.status);
    let mut content_type = None;
    for (name, value) in &response.headers {
        if name.eq_ignore_ascii_case("content-type") {
            content_type = Some(value.as_str());
        } else if value.contains(SERVER_PLACEHOLDER) {
            let host = host.ok_or_else(|| {
                format!(
                    "header {name} uses {SERVER_PLACEHOLDER}, but the request has no Host header"
                )
            })?;
            let value = value.replace(SERVER_PLACEHOLDER, &format!("http://{host}"));
            template = template.insert_header(name.as_str(), value.as_str());
        } else {
            template = template.insert_header(name.as_str(), value.as_str());
        }
    }
    Ok(match (&response.body, content_type) {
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
    })
}

/// Builds a scenario from YAML for the fakes' tests.
///
/// # Panics
/// Panics when the YAML is not a valid scenario.
#[cfg(test)]
pub(crate) fn scenario_from_yaml(yaml: &str) -> Scenario {
    serde_saphyr::from_str(yaml).expect("valid scenario YAML")
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn get(url: &str) {
        reqwest::get(url).await.unwrap();
    }

    const SEQUENCED: &str = "
stubs:
  - request: {method: GET, path: /seq}
    responses: [{status: 200, body: {n: 1}}, {status: 200, body: {n: 2}}]
  - request: {method: GET, path: /same}
    responses: [{status: 200, body: {n: 1}}, {status: 200, body: {n: 1}}]
web:
  - request: {method: GET, path: /seq}
    responses: [{status: 200, body: a}, {status: 200, body: b}]
";

    #[tokio::test]
    async fn fake_listener_refuses_a_port_with_a_loopback_listener() {
        // On macOS a listener on 127.0.0.1:P shadows one on 0.0.0.0:P for
        // connections to 127.0.0.1 (where host-gateway ends up with colima),
        // yet std's bind with SO_REUSEADDR happily accepts the wildcard bind.
        let loopback = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = loopback.local_addr().unwrap().port();
        if cfg!(target_os = "macos") {
            assert!(
                TcpListener::bind(("0.0.0.0", port)).is_ok(),
                "premise: std allows the shadowed wildcard bind on macOS"
            );
        }
        assert!(try_bind_fake(port).is_err());
    }

    #[tokio::test]
    async fn fake_listener_binds_a_free_port_on_all_interfaces() {
        let listener = bind_fake_listener();
        let address = listener.local_addr().unwrap();
        assert!(address.ip().is_unspecified());
        assert!(FAKE_PORT_RANGE.contains(&address.port()));
    }

    /// The canonical forms listed in `normalize.rs`, and what they keep.
    #[tokio::test]
    async fn requests_are_recorded_in_the_listed_canonical_forms() {
        let fakes = Fakes::start(&scenario_from_yaml("{}")).await;
        let base = fakes.web.base(HostView::Local);
        let client = reqwest::Client::new();
        let send = |query: &str, body: &str, accept: &[&str]| {
            let mut request = client.post(format!("{base}/p?{query}"));
            for value in accept {
                request = request.header("Accept", *value);
            }
            request.body(body.to_owned()).send()
        };
        for (query, body, accept) in [
            (
                "q=a+b&q=%2F&z=1&flag",
                r#"{ "b": 1, "a": 0, "a": "\u0041" }"#,
                &["x", "y"][..],
            ),
            ("z=1&q=a%20b&q=/&flag=", r#"{"a":"A","b":1}"#, &["x, y"]),
            ("q=/&q=a+b", r#""x""#, &[]),
            ("", "x", &[]),
            ("", "1", &[]),
            ("", "1.0", &[]),
        ] {
            send(query, body, accept).await.unwrap();
        }
        let recorded = fakes.web.recorded().await;
        assert_eq!(recorded[0].query, recorded[1].query, "query-decoding");
        assert_eq!(recorded[0].query["q"], ["a b", "/"]);
        assert_ne!(
            recorded[0].query, recorded[2].query,
            "value order of one name"
        );
        assert_eq!(recorded[0].headers["accept"], "x, y", "header-joining");
        assert_eq!(recorded[0].headers["accept"], recorded[1].headers["accept"]);
        assert_eq!(recorded[0].body, recorded[1].body, "body-json-parsing");
        assert_eq!(
            recorded[2].body, recorded[3].body,
            "a JSON string and its text"
        );
        assert_ne!(recorded[4].body, recorded[5].body, "1 and 1.0");
    }

    #[tokio::test]
    async fn fakes_listen_in_the_harness_port_range() {
        let fakes = Fakes::start(&scenario_from_yaml("{}")).await;
        for base in [
            fakes.github.base(HostView::Local),
            fakes.jira.base(HostView::Local),
            fakes.web.base(HostView::Local),
        ] {
            let port: u16 = base.rsplit(':').next().unwrap().parse().unwrap();
            assert!(FAKE_PORT_RANGE.contains(&port), "{port}");
        }
    }

    #[tokio::test]
    async fn identity_endpoint_answers_this_fakes_token_and_is_not_recorded() {
        let fakes = Fakes::start(&scenario_from_yaml("{}")).await;
        let identities = fakes.identities();
        assert_eq!(identities.len(), 4);
        let tokens: std::collections::BTreeSet<_> = identities.iter().map(|i| &i.token).collect();
        assert_eq!(tokens.len(), 4, "tokens must differ per fake and per run");
        let url = format!("{}{IDENTITY_PATH}", fakes.github.base(HostView::Local));
        let body = reqwest::get(&url).await.unwrap().text().await.unwrap();
        assert_eq!(body, identities[0].token);
        assert_eq!(identities[0].relay_port, RELAY_GITHUB_PORT);
        assert_eq!(fakes.github.recorded().await, []);
        assert_eq!(fakes.github.unmatched().await, []);
    }

    #[tokio::test]
    async fn proxy_fake_is_identity_guarded_and_records_every_request_as_unmatched() {
        let fakes = Fakes::start(&scenario_from_yaml("{}")).await;
        let ports: Vec<u16> = fakes
            .identities()
            .iter()
            .map(|identity| identity.relay_port)
            .collect();
        assert!(
            ports.contains(&crate::docker::RELAY_PROXY_PORT),
            "{ports:?}"
        );
        get(&format!("{}/mergeable", fakes.proxy.base(HostView::Local))).await;
        let unmatched = fakes.proxy.unmatched().await;
        assert_eq!(unmatched.len(), 1);
        assert_eq!(unmatched[0].path, "/mergeable");
    }

    #[tokio::test]
    async fn sequenced_stub_hit_once_per_trigger_is_fine() {
        let fakes = Fakes::start(&scenario_from_yaml(SEQUENCED)).await;
        let url = format!("{}/api/v3/seq", fakes.github.base(HostView::Local));
        for trigger in 1..=3 {
            fakes.begin_trigger(trigger);
            get(&url).await;
        }
        fakes.begin_trigger(4);
        get(&url).await;
        get(&url).await;
        assert_eq!(fakes.sequence_conflicts(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn sequenced_stub_serving_two_responses_in_one_trigger_conflicts() {
        let fakes = Fakes::start(&scenario_from_yaml(SEQUENCED)).await;
        fakes.begin_trigger(1);
        let github = format!("{}/api/v3/seq", fakes.github.base(HostView::Local));
        get(&github).await;
        get(&github).await;
        let web = format!("{}/seq", fakes.web.base(HostView::Local));
        get(&web).await;
        get(&web).await;
        let conflicts = fakes.sequence_conflicts();
        assert_eq!(conflicts.len(), 2, "{conflicts:?}");
        assert!(
            conflicts[0].contains("stubs[0]") && conflicts[0].contains("GET /seq"),
            "{conflicts:?}"
        );
        assert!(conflicts[0].contains("trigger 1"), "{conflicts:?}");
        assert!(conflicts[1].contains("web[0]"), "{conflicts:?}");
    }

    #[tokio::test]
    async fn identical_responses_never_conflict() {
        let fakes = Fakes::start(&scenario_from_yaml(SEQUENCED)).await;
        let url = format!("{}/api/v3/same", fakes.github.base(HostView::Local));
        get(&url).await;
        get(&url).await;
        get(&url).await;
        assert_eq!(fakes.sequence_conflicts(), Vec::<String>::new());
    }
}
