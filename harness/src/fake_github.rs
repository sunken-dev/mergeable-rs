//! Recording fake of the GitHub Enterprise REST API.
//!
//! Serves the scenario's `stubs` and `files` under `/api/v3`, answers installation
//! token requests with a fixed token and records all traffic.

use crate::observe::{FakeServer, HostView, Kind, RecordedRequest};
use crate::scenario::{Scenario, has_retryable_then_different};

/// The fake GitHub server.
pub struct FakeGithub {
    server: FakeServer,
}

impl FakeGithub {
    /// Starts the server; recording begins immediately.
    ///
    /// # Panics
    /// Panics when a stub has no responses or an unresolved `body_fixture`
    /// (scenarios from [`crate::scenario::load`] have none), serves a retryable or
    /// rate-limited response followed by a different one (the JS SUT's Octokit
    /// retries are disabled; see `harness/js-sut/README.md`), or when no
    /// listener can be bound.
    pub async fn start(scenario: &Scenario) -> Self {
        if let Some(index) = scenario.stubs.iter().position(has_retryable_then_different) {
            panic!(
                "stubs[{index}] ({} {}) has a retryable or rate-limited response followed by a different response",
                scenario.stubs[index].request.method, scenario.stubs[index].request.path
            );
        }
        Self {
            server: FakeServer::start(Kind::Github, &scenario.stubs, &scenario.files).await,
        }
    }

    pub(crate) fn server(&self) -> &FakeServer {
        &self.server
    }

    /// Base URL of the server, without the `/api/v3` prefix.
    #[must_use]
    pub fn base(&self, view: HostView) -> String {
        self.server.base(view)
    }

    /// Every request received so far, in arrival order.
    #[allow(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "async interface shared by all fakes"
    )]
    pub async fn recorded(&self) -> Vec<RecordedRequest> {
        self.server.recorded()
    }

    /// The requests that no stub or built-in endpoint answered.
    #[allow(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "async interface shared by all fakes"
    )]
    pub async fn unmatched(&self) -> Vec<RecordedRequest> {
        self.server.unmatched()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observe::{TrafficClass, scenario_from_yaml};

    const SEQUENCED: &str = "
stubs:
  - request: {method: GET, path: /repos/octo/repo/pulls/1}
    responses:
      - {status: 404, body: {message: Not Found}}
      - {status: 200, headers: {x-custom: one}, body: {number: 1}}
      - {status: 200, body: {number: 2}}
";

    async fn get(url: &str, accept: Option<&str>) -> (u16, String, Option<String>) {
        let mut request = reqwest::Client::new().get(url);
        if let Some(accept) = accept {
            request = request.header("accept", accept);
        }
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get("content-type")
            .map(|value| value.to_str().unwrap().to_owned());
        (status, response.text().await.unwrap(), content_type)
    }

    #[tokio::test]
    async fn serves_sequenced_stub_responses() {
        let fake = FakeGithub::start(&scenario_from_yaml(SEQUENCED)).await;
        let url = format!(
            "{}/api/v3/repos/octo/repo/pulls/1",
            fake.base(HostView::Local)
        );
        let (status, body, content_type) = get(&url, None).await;
        assert_eq!((status, body.as_str()), (404, r#"{"message":"Not Found"}"#));
        assert_eq!(content_type.as_deref(), Some("application/json"));
        let response = reqwest::get(&url).await.unwrap();
        assert_eq!(response.headers()["x-custom"], "one");
        assert_eq!(response.text().await.unwrap(), r#"{"number":1}"#);
        for _ in 0..2 {
            let (status, body, _) = get(&url, None).await;
            assert_eq!((status, body.as_str()), (200, r#"{"number":2}"#));
        }
        assert_eq!(fake.recorded().await.len(), 4);
        assert_eq!(fake.unmatched().await.len(), 0);
    }

    #[tokio::test]
    async fn serves_repo_file_raw_and_json() {
        let scenario = scenario_from_yaml(
            "
files:
  - {repo: octo/repo, path: .github/my dir/a.yml, git_ref: feature, content: 'on feature'}
  - {repo: octo/repo, path: .github/my dir/a.yml, content: 'on any ref'}
",
        );
        let fake = FakeGithub::start(&scenario).await;
        let base = format!(
            "{}/api/v3/repos/octo/repo/contents/.github/my%20dir/a.yml",
            fake.base(HostView::Local)
        );
        let (status, body, content_type) =
            get(&base, Some("application/vnd.github.raw+json")).await;
        assert_eq!((status, body.as_str()), (200, "on any ref"));
        assert!(
            content_type
                .unwrap()
                .starts_with("application/vnd.github.raw")
        );
        let (_, body, _) = get(
            &format!("{base}?ref=feature"),
            Some("application/vnd.github.v3.raw"),
        )
        .await;
        assert_eq!(body, "on feature");
        let (_, body, content_type) = get(&format!("{base}?ref=other"), None).await;
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(content_type.as_deref(), Some("application/json"));
        assert_eq!(json["encoding"], "base64");
        assert_eq!(json["content"], "b24gYW55IHJlZg==");
        assert_eq!(json["path"], ".github/my dir/a.yml");
        assert_eq!(json["name"], "a.yml");
        assert_eq!(json["size"], 10);
        assert_eq!(
            json["url"],
            "https://api.github.com/repos/octo/repo/contents/.github/my%20dir/a.yml?ref=other"
        );
        assert_eq!(json["_links"]["self"], json["url"]);
        assert_eq!(
            crate::fixtures::schema_errors("repos.get-content", &json),
            Vec::<String>::new()
        );
    }

    #[tokio::test]
    async fn absent_repo_file_is_unmatched() {
        let scenario = scenario_from_yaml("files: [{repo: octo/repo, path: a.yml, content: x}]");
        let fake = FakeGithub::start(&scenario).await;
        let url = format!(
            "{}/repos/octo/repo/contents/b.yml",
            fake.base(HostView::Local)
        );
        assert_eq!(get(&url, None).await.0, 599);
        assert_eq!(fake.unmatched().await.len(), 1);
    }

    #[tokio::test]
    async fn token_request_is_auth_class() {
        let fake = FakeGithub::start(&scenario_from_yaml("{}")).await;
        let url = format!(
            "{}/api/v3/app/installations/7/access_tokens",
            fake.base(HostView::Local)
        );
        let response = reqwest::Client::new()
            .post(&url)
            .header("authorization", "Bearer jwt")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 201);
        let body: serde_json::Value =
            serde_json::from_str(&response.text().await.unwrap()).unwrap();
        assert_eq!(body["token"], "harness-installation-token-7");
        assert_eq!(
            crate::fixtures::schema_errors("apps.create-installation-access-token", &body),
            Vec::<String>::new()
        );
        let recorded = fake.recorded().await;
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].class, TrafficClass::Auth);
        assert_eq!(recorded[0].path, "/app/installations/7/access_tokens");
        assert_eq!(recorded[0].headers["authorization"], "Bearer jwt");
        assert_eq!(fake.unmatched().await.len(), 0);
    }

    async fn token_for(base: &str, installation: u32) -> String {
        let response = reqwest::Client::new()
            .post(format!(
                "{base}/app/installations/{installation}/access_tokens"
            ))
            .send()
            .await
            .unwrap();
        let body: serde_json::Value =
            serde_json::from_str(&response.text().await.unwrap()).unwrap();
        body["token"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn installations_get_distinct_tokens_that_show_in_recorded_headers() {
        let scenario = scenario_from_yaml(
            "stubs: [{request: {method: GET, path: /x}, responses: [{status: 200}]}]",
        );
        let fake = FakeGithub::start(&scenario).await;
        let base = fake.base(HostView::Local);
        let (first, second) = (token_for(&base, 1).await, token_for(&base, 2).await);
        assert_eq!(first, "harness-installation-token-1");
        assert_eq!(second, "harness-installation-token-2");
        for token in [&first, &second] {
            reqwest::Client::new()
                .get(format!("{base}/x"))
                .header("authorization", format!("token {token}"))
                .send()
                .await
                .unwrap();
        }
        let recorded = fake.recorded().await;
        assert_eq!(
            recorded[2].headers["authorization"],
            "token harness-installation-token-1"
        );
        assert_eq!(
            recorded[3].headers["authorization"],
            "token harness-installation-token-2"
        );
    }

    #[tokio::test]
    async fn stub_overrides_token_endpoint_and_stays_auth_class() {
        let scenario = scenario_from_yaml(
            "stubs: [{request: {method: POST, path: /app/installations/9/access_tokens}, responses: [{status: 403, body: {message: denied}}]}]",
        );
        let fake = FakeGithub::start(&scenario).await;
        let base = fake.base(HostView::Local);
        let denied = reqwest::Client::new()
            .post(format!("{base}/app/installations/9/access_tokens"))
            .send()
            .await
            .unwrap();
        assert_eq!(denied.status(), 403);
        assert_eq!(token_for(&base, 8).await, "harness-installation-token-8");
        let recorded = fake.recorded().await;
        assert_eq!(recorded[0].class, TrafficClass::Auth);
        assert_eq!(recorded[1].class, TrafficClass::Auth);
        assert_eq!(fake.unmatched().await.len(), 0);
    }

    #[tokio::test]
    async fn api_v3_prefix_is_stripped_and_flagged() {
        let scenario = scenario_from_yaml(
            "stubs: [{request: {method: POST, path: /x, query: {a: '1'}, body: {k: [1]}}, responses: [{status: 200}]}]",
        );
        let fake = FakeGithub::start(&scenario).await;
        let base = fake.base(HostView::Local);
        let client = reqwest::Client::new();
        for url in [format!("{base}/api/v3/x?a=1&b=2"), format!("{base}/x?a=1")] {
            let status = client
                .post(url)
                .body(r#"{"k":[1],"extra":true}"#)
                .send()
                .await
                .unwrap()
                .status();
            assert_eq!(status, 200);
        }
        let recorded = fake.recorded().await;
        assert_eq!(recorded[0].path, "/x");
        assert!(recorded[0].api_prefix);
        assert!(!recorded[1].api_prefix);
        assert_eq!(recorded[0].method, "POST");
        assert_eq!(recorded[0].query["b"], ["2"]);
        assert_eq!(
            recorded[0].body,
            Some(serde_json::json!({"k": [1], "extra": true}))
        );
        assert_eq!(recorded[0].class, TrafficClass::Behaviour);
    }

    #[tokio::test]
    async fn unstubbed_request_fails_scenario() {
        let fake = FakeGithub::start(&scenario_from_yaml("{}")).await;
        let url = format!(
            "{}/api/v3/repos/octo/repo/issues/1",
            fake.base(HostView::Local)
        );
        assert_eq!(get(&url, None).await.0, 599);
        let unmatched = fake.unmatched().await;
        assert_eq!(unmatched.len(), 1);
        assert_eq!(
            (unmatched[0].method.as_str(), unmatched[0].path.as_str()),
            ("GET", "/repos/octo/repo/issues/1")
        );
    }

    #[tokio::test]
    async fn stub_body_must_match_when_given() {
        let scenario = scenario_from_yaml(
            "stubs: [{request: {method: POST, path: /x, body: {k: 1}}, responses: [{status: 200}]}]",
        );
        let fake = FakeGithub::start(&scenario).await;
        let status = reqwest::Client::new()
            .post(format!("{}/x", fake.base(HostView::Local)))
            .body(r#"{"k":2}"#)
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(status, 599);
    }

    #[tokio::test]
    async fn serves_string_body_raw_for_non_json_content_type() {
        let scenario = scenario_from_yaml(
            "
stubs:
  - request: {method: GET, path: /a.diff}
    responses: [{status: 200, headers: {Content-Type: application/vnd.github.diff}, body: 'diff --git a b'}]
  - request: {method: GET, path: /quoted}
    responses: [{status: 200, body: 'text'}]
  - request: {method: GET, path: /json-type}
    responses: [{status: 200, headers: {content-type: application/json}, body: 'text'}]
  - request: {method: GET, path: /empty}
    responses: [{status: 204}]
",
        );
        let fake = FakeGithub::start(&scenario).await;
        let base = fake.base(HostView::Local);
        let (_, body, content_type) = get(&format!("{base}/a.diff"), None).await;
        assert_eq!(body, "diff --git a b");
        assert_eq!(content_type.as_deref(), Some("application/vnd.github.diff"));
        assert_eq!(get(&format!("{base}/quoted"), None).await.1, "\"text\"");
        assert_eq!(get(&format!("{base}/json-type"), None).await.1, "\"text\"");
        let (status, body, content_type) = get(&format!("{base}/empty"), None).await;
        assert_eq!((status, body.as_str(), content_type), (204, "", None));
    }

    #[tokio::test]
    async fn pages_stubs_with_a_link_header_to_the_fake_itself() {
        let scenario = scenario_from_yaml(
            "
stubs:
  - request: {method: GET, path: /items, query: {page: '2'}}
    responses: [{status: 200, body: [3]}]
  - request: {method: GET, path: /items}
    responses:
      - status: 200
        headers: {link: '<{{fake_server}}/api/v3/items?page=2>; rel=\"next\"'}
        body: [1, 2]
",
        );
        let fake = FakeGithub::start(&scenario).await;
        let base = fake.base(HostView::Local);
        let first = reqwest::get(format!("{base}/api/v3/items")).await.unwrap();
        let link = first.headers()["link"].to_str().unwrap().to_owned();
        assert_eq!(link, format!("<{base}/api/v3/items?page=2>; rel=\"next\""));
        assert_eq!(first.text().await.unwrap(), "[1,2]");
        let next = link.trim_start_matches('<').split('>').next().unwrap();
        assert_eq!(get(next, None).await.1, "[3]");
    }

    #[tokio::test]
    async fn fake_server_placeholder_without_host_header_is_unmatched() {
        use std::io::{Read as _, Write as _};
        let scenario = scenario_from_yaml(
            "
stubs:
  - request: {method: GET, path: /items}
    responses:
      - status: 200
        headers: {link: '<{{fake_server}}/api/v3/items?page=2>; rel=\"next\"'}
        body: [1]
",
        );
        let fake = FakeGithub::start(&scenario).await;
        let address = fake
            .base(HostView::Local)
            .trim_start_matches("http://")
            .to_owned();
        let response = tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(address).unwrap();
            stream
                .write_all(b"GET /api/v3/items HTTP/1.0\r\n\r\n")
                .unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            response
        })
        .await
        .unwrap();
        let status_line = response.lines().next().unwrap_or_default();
        assert!(status_line.contains(" 599"), "{response}");
        assert!(response.contains("{{fake_server}}"), "{response}");
        let unmatched = fake.unmatched().await;
        assert_eq!(unmatched.len(), 1);
        assert_eq!(unmatched[0].path, "/items");
    }

    #[tokio::test]
    #[should_panic(expected = "retryable or rate-limited")]
    async fn refuses_retryable_then_different_stub() {
        let scenario = scenario_from_yaml(
            "stubs: [{request: {method: GET, path: /x}, responses: [{status: 503}, {status: 200}]}]",
        );
        FakeGithub::start(&scenario).await;
    }

    #[tokio::test]
    #[should_panic(expected = "unresolved body_fixture")]
    async fn refuses_unresolved_body_fixture() {
        let scenario = scenario_from_yaml(
            "stubs: [{request: {method: GET, path: /x}, responses: [{status: 200, body_fixture: checks.create}]}]",
        );
        FakeGithub::start(&scenario).await;
    }

    #[tokio::test]
    #[should_panic(expected = "no responses")]
    async fn refuses_stub_without_responses() {
        let scenario =
            scenario_from_yaml("stubs: [{request: {method: GET, path: /x}, responses: []}]");
        FakeGithub::start(&scenario).await;
    }

    #[tokio::test]
    async fn records_every_value_of_a_repeated_query_name() {
        let scenario = scenario_from_yaml(
            "stubs: [{request: {method: GET, path: /x, query: {a: '2'}}, responses: [{status: 200}]}]",
        );
        let fake = FakeGithub::start(&scenario).await;
        let url = format!("{}/api/v3/x?a=1&a=2", fake.base(HostView::Local));
        assert_eq!(get(&url, None).await.0, 200);
        assert_eq!(fake.recorded().await[0].query["a"], ["1", "2"]);
    }

    #[tokio::test]
    async fn records_the_served_stub_body() {
        let scenario = scenario_from_yaml(
            "
stubs:
  - request: {method: POST, path: /repos/octo/repo/check-runs}
    responses: [{status: 201, body: {id: 7}}]
  - request: {method: GET, path: /empty}
    responses: [{status: 204}]
",
        );
        let fake = FakeGithub::start(&scenario).await;
        let base = fake.base(HostView::Local);
        let client = reqwest::Client::new();
        client
            .post(format!("{base}/api/v3/repos/octo/repo/check-runs"))
            .send()
            .await
            .unwrap();
        get(&format!("{base}/api/v3/empty"), None).await;
        get(&format!("{base}/api/v3/unstubbed"), None).await;
        let recorded = fake.recorded().await;
        assert_eq!(
            recorded[0].response_body,
            Some(serde_json::json!({"id": 7}))
        );
        assert_eq!(recorded[1].response_body, None);
        assert_eq!(recorded[2].response_body, None);
    }

    #[tokio::test]
    async fn container_view_points_at_the_relay() {
        let fake = FakeGithub::start(&scenario_from_yaml("{}")).await;
        assert_eq!(fake.base(HostView::Container), "http://relay:8080");
        assert!(fake.base(HostView::Local).starts_with("http://127.0.0.1:"));
    }
}
