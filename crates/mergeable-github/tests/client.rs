//! The GitHub client against a wiremock GitHub.

mod support;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::{SignedDuration, Timestamp};
use mergeable_core::clock::Clock;
use mergeable_github::{Data, Error, GitHub, JsonValue, RetryPolicy};
use rsa::pkcs1::DecodeRsaPrivateKey as _;
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::sha2::Sha256;
use rsa::signature::Verifier as _;
use serde::Deserialize;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use support::{ClockHold, VirtualClock, drive};

const TOKEN_PATH: &str = "/app/installations/9/access_tokens";
const NOW: i64 = 1_700_000_000;
/// One attempt per request: these tests check single responses, not retries.
const ONCE: RetryPolicy = RetryPolicy { enabled: false };

/// A clock tests move by hand.
#[derive(Debug)]
struct ManualClock(Mutex<Timestamp>);

impl ManualClock {
    fn at_second(second: i64) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Timestamp::from_second(second).unwrap())))
    }

    fn advance(&self, by: SignedDuration) {
        let mut now = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *now = now.checked_add(by).unwrap();
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Timestamp {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, Deserialize, PartialEq)]
struct Thing {
    ok: bool,
}

fn private_key() -> String {
    harness::keys::test_private_key_pem().unwrap().to_owned()
}

fn github(server: &MockServer, clock: Arc<ManualClock>) -> GitHub {
    GitHub::new(server.uri(), 42.0, private_key(), clock, ONCE).unwrap()
}

fn token_response(token: &str) -> ResponseTemplate {
    ResponseTemplate::new(201).set_body_raw(
        format!(r#"{{"token":"{token}","expires_at":"2099-01-01T00:00:00Z"}}"#),
        "application/json; charset=utf-8",
    )
}

fn ok_response() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(r#"{"ok":true}"#, "application/json; charset=utf-8")
}

async fn mount_token(server: &MockServer, token: &str) {
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .respond_with(token_response(token))
        .mount(server)
        .await;
}

/// A URL on a local port nothing listens on.
fn dead_uri() -> String {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    format!("http://127.0.0.1:{port}")
}

async fn received(server: &MockServer) -> Vec<Request> {
    server.received_requests().await.unwrap()
}

fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request
        .headers
        .get(name)
        .map(|value| value.to_str().unwrap())
}

fn summary(requests: &[Request]) -> Vec<(String, String, Option<&str>)> {
    requests
        .iter()
        .map(|request| {
            (
                request.method.to_string(),
                request.url.path().to_owned(),
                header(request, "authorization").filter(|value| value.starts_with("token ")),
            )
        })
        .collect()
}

#[tokio::test]
async fn installation_request_mints_token_once_and_reuses_it() {
    let server = MockServer::start().await;
    mount_token(&server, "t-9").await;
    Mock::given(method("POST"))
        .and(path("/app/installations/10/access_tokens"))
        .respond_with(token_response("t-10"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/x"))
        .respond_with(ok_response())
        .mount(&server)
        .await;
    let github = github(&server, ManualClock::at_second(NOW));

    let first = github.installation(9.0).get::<Thing>("/x").await.unwrap();
    let second = github.installation(9.0).get::<Thing>("/x").await.unwrap();
    github.installation(10.0).get::<Thing>("/x").await.unwrap();

    assert_eq!((first.status, first.body), (200, Thing { ok: true }));
    assert_eq!(second.body, Thing { ok: true });
    assert_eq!(
        summary(&received(&server).await),
        [
            ("POST".to_owned(), TOKEN_PATH.to_owned(), None),
            ("GET".to_owned(), "/x".to_owned(), Some("token t-9")),
            ("GET".to_owned(), "/x".to_owned(), Some("token t-9")),
            (
                "POST".to_owned(),
                "/app/installations/10/access_tokens".to_owned(),
                None
            ),
            ("GET".to_owned(), "/x".to_owned(), Some("token t-10")),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn expired_token_is_minted_again() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .respond_with(token_response("first"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    mount_token(&server, "second").await;
    Mock::given(method("GET"))
        .and(path("/x"))
        .respond_with(ok_response())
        .mount(&server)
        .await;
    let clock = ManualClock::at_second(NOW);
    let installation = github(&server, Arc::clone(&clock)).installation(9.0);
    let _hold = ClockHold::start();

    installation.get::<Thing>("/x").await.unwrap();
    // A token's age is monotonic time, as lru-cache measures it with performance.now; the
    // injected clock, which only dates the JWT, does not age it.
    clock.advance(SignedDuration::from_hours(2));
    installation.get::<Thing>("/x").await.unwrap();
    // Probot's token cache keeps an entry while at most 59 minutes old; the unit test
    // token_is_fresh_for_59_minutes pins the boundary.
    tokio::time::advance(Duration::from_mins(30)).await;
    installation.get::<Thing>("/x").await.unwrap();
    tokio::time::advance(Duration::from_mins(30)).await;
    installation.get::<Thing>("/x").await.unwrap();

    let tokens: Vec<_> = summary(&received(&server).await)
        .into_iter()
        .map(|(method, _, token)| token.map_or(method, str::to_owned))
        .collect();
    assert_eq!(
        tokens,
        [
            "POST",
            "token first",
            "token first",
            "token first",
            "POST",
            "token second"
        ]
    );
}

#[tokio::test]
async fn app_jwt_has_probot_claims() {
    let server = MockServer::start().await;
    mount_token(&server, "t-9").await;
    Mock::given(method("GET"))
        .respond_with(ok_response())
        .mount(&server)
        .await;
    github(&server, ManualClock::at_second(NOW))
        .installation(9.0)
        .get::<Thing>("/x")
        .await
        .unwrap();

    let requests = received(&server).await;
    let jwt = header(&requests[0], "authorization")
        .unwrap()
        .strip_prefix("bearer ")
        .unwrap();
    let (signed, signature) = jwt.rsplit_once('.').unwrap();
    let key = rsa::PrivateKey::from_pkcs1_pem(&private_key()).unwrap();
    VerifyingKey::<Sha256>::new(key.to_public_key())
        .verify(
            signed.as_bytes(),
            &Signature::try_from(URL_SAFE_NO_PAD.decode(signature).unwrap().as_slice()).unwrap(),
        )
        .unwrap();
    let payload = URL_SAFE_NO_PAD
        .decode(signed.split_once('.').unwrap().1)
        .unwrap();
    // universal-github-app-jwt 1.1.2: iat = now - 30, exp = iat + 600.
    assert_eq!(
        String::from_utf8(payload).unwrap(),
        format!(r#"{{"iat":{},"exp":{},"iss":42}}"#, NOW - 30, NOW + 570)
    );
}

#[tokio::test]
async fn octokit_default_headers_are_sent() {
    let server = MockServer::start().await;
    mount_token(&server, "t-9").await;
    Mock::given(method("GET"))
        .respond_with(ok_response())
        .mount(&server)
        .await;
    github(&server, ManualClock::at_second(NOW))
        .installation(9.0)
        .get::<Thing>("/x")
        .await
        .unwrap();

    let requests = received(&server).await;
    let (token, get) = (&requests[0], &requests[1]);
    assert_eq!(
        header(token, "accept"),
        Some("application/vnd.github.v3+json")
    );
    assert_eq!(
        header(token, "content-type"),
        Some("application/json; charset=utf-8")
    );
    assert_eq!(token.body, b"{}");
    assert!(
        header(token, "authorization")
            .unwrap()
            .starts_with("bearer ")
    );
    assert!(header(token, "user-agent").is_some());
    assert_eq!(
        header(get, "accept"),
        Some("application/vnd.github.v3+json")
    );
    assert_eq!(header(get, "authorization"), Some("token t-9"));
    assert_eq!(header(get, "content-type"), None);
    assert!(header(get, "user-agent").is_some());
}

#[tokio::test]
async fn http_error_display_matches_octokit() {
    let server = MockServer::start().await;
    mount_token(&server, "t-9").await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404).set_body_raw(
            r#"{"message":"Not Found"}"#,
            "application/json; charset=utf-8",
        ))
        .mount(&server)
        .await;

    let error = github(&server, ManualClock::at_second(NOW))
        .installation(9.0)
        .get::<Thing>("/x")
        .await
        .unwrap_err();

    assert_eq!(error.to_string(), "Not Found");
    let Error::Http { status, url, .. } = error else {
        panic!("{error:?}");
    };
    assert_eq!((status, url), (404, format!("{}/x", server.uri())));
}

#[tokio::test]
async fn token_request_failure_is_the_token_response_error() {
    // runtime/ratelimit/enabled_true_token_error_returns_installation_error
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_raw(r#"{"message": "Not Found"}"#, "application/json"),
        )
        .mount(&server)
        .await;

    let error = github(&server, ManualClock::at_second(NOW))
        .installation(9.0)
        .get::<Thing>("/x")
        .await
        .unwrap_err();

    assert_eq!(error.to_string(), "Not Found");
    assert!(
        matches!(error, Error::Http { status: 404, .. }),
        "{error:?}"
    );
    assert_eq!(received(&server).await.len(), 1);
}

/// (status, content-type, body, error status, message)
type ErrorCase = (u16, Option<&'static str>, &'static str, u16, &'static str);

// @octokit/request 8.2.0's
// fetchWrapper and toErrorMessage, run in mergeable-js-sut:6f55264.
const ERROR_CASES: [ErrorCase; 15] = [
    (
        404,
        Some("application/json; charset=utf-8"),
        r#"{"message":"Not Found","documentation_url":"https://docs"}"#,
        404,
        "Not Found - https://docs",
    ),
    (
        422,
        Some("application/json"),
        r#"{"message":"Validation Failed","errors":[{"resource":"Issue","field":"title","code":"missing_field","2":1,"1":0.5}],"documentation_url":"https://d"}"#,
        422,
        r#"Validation Failed: {"1":0.5,"2":1,"resource":"Issue","field":"title","code":"missing_field"} - https://d"#,
    ),
    (400, Some("application/json"), "not json", 400, ""),
    (
        400,
        Some("application/json"),
        "5",
        500,
        "Cannot use 'in' operator to search for 'documentation_url' in 5",
    ),
    (
        400,
        Some("application/json"),
        "null",
        500,
        "Cannot use 'in' operator to search for 'documentation_url' in null",
    ),
    (
        400,
        Some("application/json"),
        r#""just a string""#,
        400,
        "just a string",
    ),
    (
        400,
        Some("application/json"),
        "[1,2]",
        400,
        "Unknown error: [1,2]",
    ),
    (
        400,
        Some("application/json"),
        r#"{"message":[1,null,[2,3]],"documentation_url":{"a":1}}"#,
        400,
        "1,,2,3 - [object Object]",
    ),
    (
        400,
        Some("application/json"),
        r#"{"message":1e21,"errors":"x"}"#,
        400,
        "1e+21",
    ),
    (
        400,
        Some("application/json"),
        r#"{"a":1,"a":2,"b":1.0}"#,
        400,
        r#"Unknown error: {"a":2,"b":1}"#,
    ),
    (
        400,
        Some("application/octet-stream"),
        "abc",
        400,
        "Unknown error: {}",
    ),
    (400, None, "plain body", 400, "plain body"),
    (400, Some("text/html"), "<b>x</b>", 400, "<b>x</b>"),
    (304, Some("application/json"), "", 304, "Not modified"),
    (500, Some("application/json"), "", 500, ""),
];

#[tokio::test]
async fn error_messages_follow_octokit_request() {
    let server = MockServer::start().await;
    mount_token(&server, "t-9").await;
    for (index, &(status, content_type, body, _, _)) in ERROR_CASES.iter().enumerate() {
        let mut response = ResponseTemplate::new(status);
        response = match content_type {
            Some(content_type) => response.set_body_raw(body, content_type),
            None => response.set_body_bytes(body),
        };
        Mock::given(method("GET"))
            .and(path(format!("/{index}")))
            .respond_with(response)
            .mount(&server)
            .await;
    }
    let installation = github(&server, ManualClock::at_second(NOW)).installation(9.0);

    for (index, &(_, _, body, expected_status, expected_message)) in ERROR_CASES.iter().enumerate()
    {
        let error = installation
            .get::<Thing>(&format!("/{index}"))
            .await
            .unwrap_err();
        let Error::Http {
            status, message, ..
        } = error
        else {
            panic!("{body}: {error:?}");
        };
        assert_eq!(
            (status, message.as_str()),
            (expected_status, expected_message),
            "{body}"
        );
    }
}

#[tokio::test]
async fn success_bodies_are_read_by_content_type() {
    let server = MockServer::start().await;
    mount_token(&server, "t-9").await;
    for (route, response) in [
        ("/json", ok_response()),
        (
            "/text",
            ResponseTemplate::new(200).set_body_raw("raw text", "text/plain"),
        ),
        (
            "/bad-json",
            ResponseTemplate::new(200).set_body_raw("not json", "application/json"),
        ),
        ("/empty", ResponseTemplate::new(204)),
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(response)
            .mount(&server)
            .await;
    }
    let installation = github(&server, ManualClock::at_second(NOW)).installation(9.0);

    assert_eq!(
        installation.get::<Thing>("/json").await.unwrap().body,
        Thing { ok: true }
    );
    assert_eq!(
        installation.get::<String>("/text").await.unwrap().body,
        "raw text"
    );
    // Octokit reads a body that is not JSON under a JSON content type as "".
    assert_eq!(
        installation.get::<String>("/bad-json").await.unwrap().body,
        ""
    );
    let empty = installation.get::<Option<Thing>>("/empty").await.unwrap();
    assert_eq!((empty.status, empty.body), (204, None));
    let error = installation.get::<Thing>("/text").await.unwrap_err();
    assert!(matches!(error, Error::Decode(_)), "{error:?}");
}

#[test]
fn deep_json_bodies_are_decode_errors_without_overflow() {
    // Decision 8 check, item 6: until the client parses API JSON at any depth, a body nested
    // deeper than serde_json's limit is a decode error, never a panic or stack overflow. Run on
    // the 2 MiB stack of tokio's worker threads.
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let server = MockServer::start().await;
                mount_token(&server, "t-9").await;
                let deep = format!("{{\"ok\":{}{}}}", "[".repeat(100_000), "]".repeat(100_000));
                for (route, status) in [("/deep", 200), ("/deep-error", 422)] {
                    Mock::given(method("GET"))
                        .and(path(route))
                        .respond_with(
                            ResponseTemplate::new(status)
                                .set_body_raw(deep.clone(), "application/json; charset=utf-8"),
                        )
                        .mount(&server)
                        .await;
                }
                let installation = github(&server, ManualClock::at_second(NOW)).installation(9.0);
                let error = installation.get::<Thing>("/deep").await.unwrap_err();
                assert!(matches!(error, Error::Decode(_)), "{error:?}");
                let error = installation.get::<Thing>("/deep-error").await.unwrap_err();
                assert!(
                    matches!(error, Error::Http { status: 422, .. }),
                    "{error:?}"
                );
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

#[tokio::test]
async fn paths_are_appended_to_the_base_verbatim() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(token_response("t-9"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ok_response())
        .mount(&server)
        .await;
    let base = format!("{}/api/v3/", server.uri());
    GitHub::new(base, 42.0, private_key(), ManualClock::at_second(NOW), ONCE)
        .unwrap()
        .installation(9.0)
        .get::<Thing>("/x")
        .await
        .unwrap();

    let paths: Vec<_> = received(&server)
        .await
        .iter()
        .map(|request| request.url.path().to_owned())
        .collect();
    assert_eq!(
        paths,
        ["/api/v3//app/installations/9/access_tokens", "/api/v3//x"]
    );
}

#[tokio::test]
async fn installation_ids_are_javascript_numbers() {
    // auth-app keeps Number(installationId) and expands it into the token path with String:
    // runtime/ratelimit/negative_installation_id mints for "-1".
    let server = MockServer::start().await;
    for (id, token_path) in [
        (-1.0, "/app/installations/-1/access_tokens"),
        (1.5, "/app/installations/1.5/access_tokens"),
        (1e21, "/app/installations/1e%2B21/access_tokens"),
    ] {
        Mock::given(method("POST"))
            .and(path(token_path))
            .respond_with(token_response(&format!("t{id}")))
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/x"))
        .respond_with(ok_response())
        .mount(&server)
        .await;
    let github = github(&server, ManualClock::at_second(NOW));

    for id in [-1.0, 1.5, 1e21, -1.0] {
        github.installation(id).get::<Thing>("/x").await.unwrap();
    }

    let tokens: Vec<_> = summary(&received(&server).await)
        .into_iter()
        .map(|(method, path, token)| format!("{method} {path} {}", token.unwrap_or("-")))
        .collect();
    assert_eq!(
        tokens,
        [
            "POST /app/installations/-1/access_tokens -",
            "GET /x token t-1",
            "POST /app/installations/1.5/access_tokens -",
            "GET /x token t1.5",
            "POST /app/installations/1e%2B21/access_tokens -",
            "GET /x token t1000000000000000000000",
            "GET /x token t-1",
        ]
    );
}

#[tokio::test]
async fn bodies_decode_into_json_values_as_json_parse_reads_them() {
    let server = MockServer::start().await;
    mount_token(&server, "t-9").await;
    Mock::given(method("GET"))
        .and(path("/json"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"limit":5000, "used":1,"2":true,"1":null,"a":1.50,"a":"x\/y"}"#,
            "application/json; charset=utf-8",
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/text"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("plain", "text/plain"))
        .mount(&server)
        .await;
    let installation = github(&server, ManualClock::at_second(NOW)).installation(9.0);

    let json = installation.get::<JsonValue>("/json").await.unwrap().body;
    let text = installation.get::<JsonValue>("/text").await.unwrap().body;

    assert_eq!(json.get("used"), Some(&JsonValue::Number(1.0)));
    assert_eq!(
        json.stringify(),
        r#"{"1":null,"2":true,"limit":5000,"used":1,"a":"x/y"}"#
    );
    assert_eq!(text, JsonValue::String("plain".to_owned()));
}

#[tokio::test]
async fn bodies_decode_into_octokits_data_kinds() {
    // getResponseData: JSON parsed, text as a string, anything else as an ArrayBuffer.
    let server = MockServer::start().await;
    mount_token(&server, "t-9").await;
    for (route, body, content_type) in [
        ("/json", "[1]", "application/json"),
        ("/text", "plain", "text/plain"),
        ("/binary", "\u{0}\u{1}", "application/octet-stream"),
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body, content_type))
            .mount(&server)
            .await;
    }
    let installation = github(&server, ManualClock::at_second(NOW)).installation(9.0);

    let mut bodies = Vec::new();
    for route in ["/json", "/text", "/binary"] {
        bodies.push(installation.get::<Data>(route).await.unwrap().body);
    }

    assert_eq!(
        bodies,
        [
            Data::Value(JsonValue::Array(vec![JsonValue::Number(1.0)])),
            Data::Value(JsonValue::String("plain".to_owned())),
            Data::Binary(vec![0, 1]),
        ]
    );
    let error = installation.get::<JsonValue>("/binary").await.unwrap_err();
    assert!(matches!(error, Error::Decode(_)), "{error:?}");
}

#[tokio::test]
async fn throttle_groups_share_the_installations_token() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/app/installations/1000/access_tokens"))
        .respond_with(token_response("t-1000"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/x"))
        .respond_with(ok_response())
        .mount(&server)
        .await;
    let github = github(&server, ManualClock::at_second(NOW));

    for group in ["1e3", "1000"] {
        github
            .installation(1e3)
            .with_throttle_group(group)
            .get::<Thing>("/x")
            .await
            .unwrap();
    }

    let posts = received(&server)
        .await
        .iter()
        .filter(|request| request.method.as_str() == "POST")
        .count();
    assert_eq!(posts, 1);
}

#[tokio::test]
async fn key_that_cannot_sign_fails_at_the_first_request() {
    let server = MockServer::start().await;
    let garbage = "-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----\n";
    let github = GitHub::new(
        server.uri(),
        42.0,
        garbage.to_owned(),
        ManualClock::at_second(NOW),
        ONCE,
    )
    .unwrap();

    let error = github
        .installation(9.0)
        .get::<Thing>("/x")
        .await
        .unwrap_err();

    assert!(matches!(error, Error::AppKey(_)), "{error:?}");
    assert_eq!(
        error.to_string(),
        "secretOrPrivateKey must be an asymmetric key when using RS256"
    );
    assert!(received(&server).await.is_empty());
}

/// The error of an installation request to `base`.
async fn transport_error(base: String) -> Error {
    let github = GitHub::new(base, 42.0, private_key(), ManualClock::at_second(NOW), ONCE).unwrap();
    let error = github
        .installation(9.0)
        .get::<Thing>("/x")
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Transport(_)), "{error:?}");
    error
}

#[tokio::test]
async fn refused_connection_is_reported_like_undici() {
    // Measured in mergeable-js-sut:6f55264: "connect ECONNREFUSED 127.0.0.1:59999" for an IP
    // literal or a name with one address, "" (Node's AggregateError) for a name with several.
    let uri = dead_uri();
    let port = uri.rsplit(':').next().unwrap().to_owned();
    assert_eq!(
        transport_error(uri).await.to_string(),
        format!("connect ECONNREFUSED 127.0.0.1:{port}")
    );

    let mut localhost: Vec<std::net::IpAddr> = tokio::net::lookup_host(("localhost", 0))
        .await
        .unwrap()
        .map(|address| address.ip())
        .collect();
    localhost.dedup();
    let expected = match localhost.as_slice() {
        [only] => format!("connect ECONNREFUSED {only}:{port}"),
        _ => String::new(),
    };
    let error = transport_error(format!("http://localhost:{port}")).await;
    assert_eq!(error.to_string(), expected, "localhost is {localhost:?}");
}

#[tokio::test]
async fn connection_closed_before_the_response_is_reported_like_undici() {
    let uri = answering_server(b"", true).await;
    assert_eq!(transport_error(uri).await.to_string(), "other side closed");
}

#[tokio::test]
async fn reset_connection_is_reported_like_undici() {
    // Measured in mergeable-js-sut:6f55264: a server that resets the connection after reading
    // the request gives "read ECONNRESET".
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let uri = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buffer = [0; 4096];
            let _ = stream.read(&mut buffer).await;
            socket2::SockRef::from(&stream)
                .set_linger(Some(Duration::ZERO))
                .unwrap();
            drop(stream);
        }
    });
    assert_eq!(transport_error(uri).await.to_string(), "read ECONNRESET");
}

#[tokio::test]
async fn proxy_variables_are_ignored_like_node_fetch() {
    const CHILD: &str = "MERGEABLE_GITHUB_PROXY_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let server = MockServer::start().await;
        mount_token(&server, "t-9").await;
        Mock::given(method("GET"))
            .respond_with(ok_response())
            .mount(&server)
            .await;
        let response = github(&server, ManualClock::at_second(NOW))
            .installation(9.0)
            .get::<Thing>("/x")
            .await
            .unwrap();
        assert_eq!(response.body, Thing { ok: true });
        return;
    }
    // Node 20's fetch (undici) reads no proxy variables; the child runs with every proxy
    // variable pointing at a dead port, so a client that honours them fails.
    let dead = dead_uri();
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "proxy_variables_are_ignored_like_node_fetch"])
        .env(CHILD, "1")
        .env_remove("NO_PROXY")
        .env_remove("no_proxy");
    for name in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ] {
        command.env(name, &dead);
    }
    let output = command.output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "child failed: {stdout}");
    assert!(stdout.contains("1 passed"), "child ran no test: {stdout}");
}

/// Accepts connections on a local port, answers the token request and then the next request with
/// `answer`, and keeps the connection open without writing more, or closes it when `close` is
/// set.
async fn answering_server(answer: &'static [u8], close: bool) -> String {
    const TOKEN_BODY: &str = r#"{"token":"t-9","expires_at":"2099-01-01T00:00:00Z"}"#;
    let token = format!(
        "HTTP/1.1 201 Created\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{TOKEN_BODY}",
        TOKEN_BODY.len()
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let uri = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut open = Vec::new();
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            loop {
                let mut buffer = [0; 4096];
                let read = stream.read(&mut buffer).await.unwrap();
                if read == 0 {
                    break;
                }
                if buffer[..read]
                    .windows(13)
                    .any(|part| part == b"access_tokens")
                {
                    stream.write_all(token.as_bytes()).await.unwrap();
                    continue;
                }
                stream.write_all(answer).await.unwrap();
                if !close {
                    open.push(stream);
                }
                break;
            }
        }
    });
    uri
}

/// A response with `status` and `content_type` that promises 40 body bytes and sends one.
fn cut_body(status: u16, content_type: &str) -> &'static [u8] {
    format!("HTTP/1.1 {status} X\r\ncontent-type: {content_type}\r\ncontent-length: 40\r\n\r\n{{")
        .into_bytes()
        .leak()
}

/// Runs `request` under a [`ClockHold`] and checks that it ends exactly `after` paused time:
/// not before, and once the clock gets there.
async fn ends_after<T: Send + 'static>(
    after: Duration,
    request: impl Future<Output = T> + Send + 'static,
) -> T {
    async fn settle() {
        tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(100)))
            .await
            .unwrap();
    }
    let _hold = ClockHold::start();
    let task = tokio::spawn(request);
    settle().await;
    tokio::time::advance(after.saturating_sub(Duration::from_millis(1))).await;
    settle().await;
    assert!(!task.is_finished(), "ended before {after:?}");
    tokio::time::advance(Duration::from_millis(1)).await;
    settle().await;
    assert!(task.is_finished(), "still running after {after:?}");
    task.await.unwrap()
}

#[tokio::test(start_paused = true)]
async fn stalled_responses_time_out_after_300_seconds_like_undici() {
    // undici's headersTimeout and bodyTimeout are 300 s; Node 20's fetch reports the first as
    // "Headers Timeout Error" (measured in mergeable-js-sut:6f55264) and the second as undici's
    // BodyTimeoutError, "Body Timeout Error". A body that is not JSON fails the request; a JSON
    // body reads as "" (json_body_that_breaks_off_reads_as_empty).
    for (answer, expected) in [
        (&b""[..], Err("Headers Timeout Error")),
        (cut_body(200, "text/plain"), Err("Body Timeout Error")),
        (cut_body(200, "application/json"), Ok("")),
    ] {
        let uri = answering_server(answer, false).await;
        let github =
            GitHub::new(uri, 42.0, private_key(), ManualClock::at_second(NOW), ONCE).unwrap();
        let installation = github.installation(9.0);

        let result = ends_after(Duration::from_secs(300), async move {
            installation.get::<String>("/x").await
        })
        .await;

        match (result, expected) {
            (Ok(response), Ok(body)) => assert_eq!(response.body, body),
            (Err(error), Err(message)) => {
                assert!(matches!(error, Error::Transport(_)), "{error:?}");
                assert_eq!(error.to_string(), message);
            }
            (result, expected) => panic!("{result:?}, expected {expected:?}"),
        }
    }
}

#[tokio::test]
async fn json_body_that_breaks_off_reads_as_empty() {
    // @octokit/request 8.2.0 getResponseData reads a JSON body with
    // json().catch(() => text()).catch(() => ""), so a body that fails reads as "". Measured
    // in mergeable-js-sut:6f55264 with a connection closed mid-body: 200 JSON resolves with
    // data "", 404 JSON is a 404 with message "", and text or binary bodies are a status-500
    // error "other side closed".
    for (status, content_type, expected) in [
        (200, "application/json", Ok("")),
        (404, "application/json; charset=utf-8", Err(Some(404))),
        (200, "text/plain", Err(Some(500))),
        (404, "application/octet-stream", Err(Some(500))),
    ] {
        let uri = answering_server(cut_body(status, content_type), true).await;
        let github =
            GitHub::new(uri, 42.0, private_key(), ManualClock::at_second(NOW), ONCE).unwrap();

        let result = github.installation(9.0).get::<String>("/x").await;

        match (result, expected) {
            (Ok(response), Ok(body)) => assert_eq!(response.body, body),
            (Err(error), Err(status)) => {
                assert_eq!(error.status(), status, "{content_type}: {error:?}");
                let message = if status == Some(404) {
                    ""
                } else {
                    "other side closed"
                };
                assert_eq!(error.to_string(), message, "{content_type}");
            }
            (result, expected) => panic!("{content_type}: {result:?}, expected {expected:?}"),
        }
    }
}

/// A local port whose listen queue is full, so a further connection attempt gets no answer.
fn unanswering_port() -> (std::net::TcpListener, Vec<std::net::TcpStream>, String) {
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    socket
        .bind(&std::net::SocketAddr::from(([127, 0, 0, 1], 0)).into())
        .unwrap();
    socket.listen(1).unwrap();
    let listener: std::net::TcpListener = socket.into();
    let address = listener.local_addr().unwrap();
    let fillers = (0..8)
        .filter_map(|_| {
            std::net::TcpStream::connect_timeout(&address, Duration::from_millis(100)).ok()
        })
        .collect();
    (listener, fillers, format!("http://{address}"))
}

#[tokio::test(start_paused = true)]
async fn unanswered_connect_times_out_after_10_seconds_like_undici() {
    // undici's connect timeout is 10 s; Node 20's fetch reports "Connect Timeout Error
    // (attempted address: <host>:<port>, timeout: 10000ms)" (measured in mergeable-js-sut:6f55264).
    let (_listener, _fillers, uri) = unanswering_port();
    let address = uri.trim_start_matches("http://").to_owned();
    let github = GitHub::new(uri, 42.0, private_key(), ManualClock::at_second(NOW), ONCE).unwrap();
    let installation = github.installation(9.0);

    let error = ends_after(Duration::from_secs(10), async move {
        installation.get::<Thing>("/x").await
    })
    .await
    .unwrap_err();

    assert!(matches!(error, Error::Transport(_)), "{error:?}");
    assert_eq!(
        error.to_string(),
        format!("Connect Timeout Error (attempted address: {address}, timeout: 10000ms)")
    );
}

fn secs(seconds: &[u64]) -> Vec<Duration> {
    seconds.iter().copied().map(Duration::from_secs).collect()
}

#[tokio::test(start_paused = true)]
async fn installation_401_is_retried_while_the_token_is_under_5_seconds_old() {
    // @octokit/auth-app 6.0.4 sendRequestWithRetries: a 401 within 5 s of minting the token is
    // retried after 1 s, 2 s, 3 s, ...; the age is taken before each request. Measured in
    // mergeable-js-sut:6f55264: requests at 0, 1, 3 and 6 s, then the error below.
    let server = MockServer::start().await;
    mount_token(&server, "t-9").await;
    Mock::given(method("GET"))
        .and(path("/x"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_raw(r#"{"message":"Bad credentials"}"#, "application/json"),
        )
        .mount(&server)
        .await;
    let github = GitHub::new(
        server.uri(),
        42.0,
        private_key(),
        VirtualClock::at_second(NOW),
        ONCE,
    )
    .unwrap();
    let installation = github.installation(9.0);

    let (result, arrivals) = drive(
        &server,
        async move { installation.get::<Thing>("/x").await },
    )
    .await;

    assert_eq!(arrivals, secs(&[0, 0, 1, 3, 6]));
    let error = result.unwrap_err();
    assert!(
        matches!(error, Error::Http { status: 401, .. }),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "After 3 retries within 6s of creating the installation access token, the response remains 401. At this point, the cause may be an authentication problem or a system outage. Please check https://www.githubstatus.com for status information"
    );
}

#[tokio::test(start_paused = true)]
async fn installation_401_with_a_token_over_5_seconds_old_is_not_retried() {
    let server = MockServer::start().await;
    mount_token(&server, "t-9").await;
    Mock::given(method("GET"))
        .and(path("/x"))
        .respond_with(ok_response())
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/x"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_raw(r#"{"message":"Bad credentials"}"#, "application/json"),
        )
        .mount(&server)
        .await;
    let github = GitHub::new(
        server.uri(),
        42.0,
        private_key(),
        VirtualClock::at_second(NOW),
        ONCE,
    )
    .unwrap();
    let installation = github.installation(9.0);

    let (first, _) = drive(&server, {
        let installation = installation.clone();
        async move { installation.get::<Thing>("/x").await }
    })
    .await;
    first.unwrap();
    tokio::time::advance(Duration::from_secs(5)).await;
    let (result, arrivals) = drive(
        &server,
        async move { installation.get::<Thing>("/x").await },
    )
    .await;

    assert_eq!(arrivals.len(), 3, "{arrivals:?}");
    assert_eq!(result.unwrap_err().to_string(), "Bad credentials");
}
