//! mergeable's `GET /github-ratelimit/:installationId` (`lib/utils/githubRateLimitEndpoint.js`),
//! routed only when `ENABLE_GITHUB_RATELIMIT_ENDPOINT` is `true` (`index.js:9-12`).
//!
//! The handler authenticates as the installation and answers `res.json` of `resources.core`
//! from `GET /rate_limit`. Any failure of that request, a failed token request included,
//! answers 200 with the JSON string `installation error: <message>` (BUG-032): Probot mints the
//! token lazily, on the installation's first request. An id that `Number()` reads as `NaN` or 0
//! makes `@octokit/auth-app` throw inside `probot.auth`, which the handler answers with the JSON
//! string ``invalid parameter `installationId` ``.
//!
//! Express 4.18.2's `res.json` and `res.send` shape the answer: `application/json`, a weak
//! `ETag` (etag 1.8.1) and a 304 for a fresh conditional request (fresh 0.5.2).

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, Method, Response, StatusCode, header};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use mergeable_core::js::string_to_number;
use mergeable_github::{GitHub, JsonValue};
use sha1::{Digest as _, Sha1};

use crate::connection::ImplicitLength;

/// The installation id of a path the route matches, still percent-encoded. path-to-regexp 0.1.7
/// compiles the route to `/^\/github-ratelimit\/(?:([^\/]+?))\/?$/i`.
pub fn installation_param(path: &str) -> Option<&str> {
    const PREFIX: &str = "/github-ratelimit/";
    let head = path.get(..PREFIX.len())?;
    if !head.eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let rest = &path[PREFIX.len()..];
    let param = rest.strip_suffix('/').unwrap_or(rest);
    (!param.is_empty() && !param.contains('/')).then_some(param)
}

/// `decodeURIComponent`, which Express applies to a route parameter (`decode_param` in
/// `router/layer.js`); `None` where it throws a `URIError`: a `%` without two hex digits, or
/// escapes that do not form UTF-8.
pub fn decode_uri_component(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

/// The handler's answer for the decoded `installation_id`.
pub async fn answer(
    github: &GitHub,
    installation_id: &str,
    method: &Method,
    headers: &HeaderMap,
) -> Response<Body> {
    let body = match handle(github, installation_id).await {
        Ok(core) => core,
        Err(message) => Some(JsonValue::String(message).stringify()),
    };
    send_json(method, headers, body)
}

/// `JSON.stringify` of the value the handler passes to `res.json` (`None` for `undefined`),
/// or the message of the JSON string it answers instead.
async fn handle(github: &GitHub, installation_id: &str) -> Result<Option<String>, String> {
    let id = string_to_number(installation_id);
    if id.is_nan() || id == 0.0 {
        return Err("invalid parameter `installationId`".to_owned());
    }
    let data = github
        .installation(id)
        .get::<JsonValue>("/rate_limit")
        .await
        .map_err(|error| format!("installation error: {error}"))?
        .body;
    let resources = property(Some(&data), "resources")
        .map_err(|type_error| format!("installation error: {type_error}"))?;
    let core = property(resources, "core")
        .map_err(|type_error| format!("installation error: {type_error}"))?;
    Ok(core.map(JsonValue::stringify))
}

/// JavaScript's `value[name]` for a parsed JSON value (`None` is `undefined`): an object's own
/// member, and `undefined` on other values, which have no such property; reading from `null`
/// or `undefined` throws V8's `TypeError`.
fn property<'a>(value: Option<&'a JsonValue>, name: &str) -> Result<Option<&'a JsonValue>, String> {
    match value {
        None => Err(format!(
            "Cannot read properties of undefined (reading '{name}')"
        )),
        Some(JsonValue::Null) => Err(format!("Cannot read properties of null (reading '{name}')")),
        Some(value) => Ok(value.get(name)),
    }
}

/// `res.json(value)` with `body` as `JSON.stringify(value)`; `None` is `undefined`, which
/// `res.send` answers without a body, length or `ETag`. Header order and the 304 were checked
/// against Express 4.18.2 in `mergeable-js-sut:6f55264`.
fn send_json(method: &Method, request: &HeaderMap, body: Option<String>) -> Response<Body> {
    let etag = body.as_deref().map(weak_etag);
    let fresh =
        (*method == Method::GET || *method == Method::HEAD) && is_fresh(request, etag.as_deref());
    let mut response = Response::new(Body::empty());
    if fresh {
        // res.send drops the type and length of a 304 and ends it without data; an empty body
        // without an exact size hint gets no content-length either.
        *response.body_mut() = no_length();
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        if let Some(etag) = etag {
            response
                .headers_mut()
                .insert(header::ETAG, header_value(&etag));
        }
        return response;
    }
    // res.json sets "application/json", to which res.set adds the charset.
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    if let Some(body) = body {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(body.len()));
        if let Some(etag) = etag {
            headers.insert(header::ETAG, header_value(&etag));
        }
        if *method != Method::HEAD {
            *response.body_mut() = Body::from(body);
        }
    } else if *method == Method::HEAD {
        // Node sends no length for a HEAD answer it ends without data.
        *response.body_mut() = no_length();
    } else {
        // `res.end()` without data: Node sends `Content-Length: 0`.
        response.extensions_mut().insert(ImplicitLength);
    }
    response
}

/// An empty body without an exact size hint, so that no `content-length` is written for it.
fn no_length() -> Body {
    Body::from_stream(futures_util::stream::empty::<
        Result<Bytes, std::convert::Infallible>,
    >())
}

fn header_value(etag: &str) -> HeaderValue {
    HeaderValue::from_str(etag).unwrap_or_else(|_| HeaderValue::from_static(""))
}

/// etag 1.8.1's weak tag: the UTF-8 length in hex and the first 27 characters of the
/// SHA-1's base64.
fn weak_etag(body: &str) -> String {
    let hash = STANDARD.encode(Sha1::digest(body.as_bytes()));
    format!("W/\"{:x}-{}\"", body.len(), &hash[..27])
}

/// fresh 0.5.2 for a response with `etag` and no `Last-Modified`, as Express's `req.fresh`
/// asks it for a 200. Node joins repeated `If-None-Match` and `Cache-Control` values with
/// `, ` and keeps the first `If-Modified-Since`.
fn is_fresh(request: &HeaderMap, etag: Option<&str>) -> bool {
    let modified_since = first(request, &header::IF_MODIFIED_SINCE);
    let none_match = joined(request, &header::IF_NONE_MATCH);
    if modified_since.is_empty() && none_match.is_empty() {
        return false;
    }
    let cache_control = joined(request, &header::CACHE_CONTROL);
    if has_no_cache(&cache_control) {
        return false;
    }
    if !none_match.is_empty() && none_match != "*" {
        let Some(etag) = etag else {
            return false;
        };
        let matched = token_list(&none_match).iter().any(|token| {
            *token == etag
                || token.strip_prefix("W/") == Some(etag)
                || etag.strip_prefix("W/") == Some(*token)
        });
        if !matched {
            return false;
        }
    }
    // Without a Last-Modified the If-Modified-Since check is always stale.
    modified_since.is_empty()
}

/// fresh's `/(?:^|,)\s*?no-cache\s*?(?:,|$)/`.
fn has_no_cache(cache_control: &str) -> bool {
    cache_control
        .split(',')
        .any(|directive| directive.trim_matches(is_js_space) == "no-cache")
}

/// The characters of JavaScript's `\s` that a Latin-1 header value can hold.
fn is_js_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}')
}

/// fresh's `parseTokenList`: split at commas, leading spaces skipped.
fn token_list(text: &str) -> Vec<&str> {
    let mut list = Vec::new();
    let (mut start, mut end) = (0, 0);
    for (i, byte) in text.bytes().enumerate() {
        match byte {
            b' ' => {
                if start == end {
                    start = i + 1;
                    end = i + 1;
                }
            }
            b',' => {
                list.push(&text[start..end]);
                start = i + 1;
                end = i + 1;
            }
            _ => end = i + 1,
        }
    }
    list.push(&text[start..end]);
    list
}

/// A header value as Node reads it: each byte one Latin-1 character.
fn latin1(value: &HeaderValue) -> String {
    value
        .as_bytes()
        .iter()
        .map(|&byte| char::from(byte))
        .collect()
}

fn first(headers: &HeaderMap, name: &header::HeaderName) -> String {
    headers.get(name).map_or_default(latin1)
}

fn joined(headers: &HeaderMap, name: &header::HeaderName) -> String {
    headers
        .get_all(name)
        .iter()
        .map(latin1)
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::body::{Body, to_bytes};
    use axum::http::{HeaderMap, Method, Request, Response, StatusCode, header};
    use mergeable_core::clock::SystemClock;
    use tower::ServiceExt as _;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::{decode_uri_component, installation_param, is_fresh, weak_etag};
    use crate::app::{AppState, router};
    use crate::config::Config;
    use crate::webhook::{NoHandlers, Webhooks};

    /// `resources.core` and `rate` of the `rate-limit.get` fixture, with its members in the
    /// order the harness's fake GitHub serves them.
    const RATE_LIMIT: &str = r#"{"rate":{"limit":5000,"remaining":4999,"reset":1700003600,"used":1},"resources":{"core":{"limit":5000,"remaining":4999,"reset":1700003600,"used":1},"search":{"limit":30,"remaining":30,"reset":1700000060,"used":0}}}"#;
    const CORE: &str = r#"{"limit":5000,"remaining":4999,"reset":1700003600,"used":1}"#;

    fn page(message: &str) -> String {
        format!(
            "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Error</title>\n</head>\n<body>\n<pre>{message}</pre>\n</body>\n</html>\n"
        )
    }

    /// The app with `ENABLE_GITHUB_RATELIMIT_ENDPOINT` set to `enable` (unset for `None`) and
    /// GitHub at `server`.
    fn app(server: &MockServer, enable: Option<&str>) -> axum::Router {
        let pem = harness::keys::test_private_key_pem().unwrap().to_owned();
        let host = server.uri().trim_start_matches("http://").to_owned();
        let enable = enable.map(str::to_owned);
        let config = Config::from_env(|name| match name {
            "APP_ID" => Some("1".to_owned()),
            "PRIVATE_KEY" => Some(pem.clone()),
            "GHE_HOST" => Some(host.clone()),
            "GHE_PROTOCOL" => Some("http".to_owned()),
            "ENABLE_GITHUB_RATELIMIT_ENDPOINT" => enable.clone(),
            _ => None,
        })
        .unwrap();
        let config = Arc::new(config);
        let webhooks = Arc::new(Webhooks::new(&config, Arc::new(NoHandlers)));
        router(AppState::new(config, Arc::new(SystemClock), webhooks).unwrap())
    }

    async fn mount_token(server: &MockServer, installation: &str) {
        Mock::given(method("POST"))
            .and(path(format!(
                "/api/v3/app/installations/{installation}/access_tokens"
            )))
            .respond_with(ResponseTemplate::new(201).set_body_raw(
                format!(r#"{{"token":"t{installation}","expires_at":"2099-01-01T00:00:00Z"}}"#),
                "application/json; charset=utf-8",
            ))
            .mount(server)
            .await;
    }

    async fn mount_rate_limit(server: &MockServer, status: u16, body: &str) {
        Mock::given(method("GET"))
            .and(path("/api/v3/rate_limit"))
            .respond_with(
                ResponseTemplate::new(status)
                    .set_body_raw(body.to_owned(), "application/json; charset=utf-8"),
            )
            .mount(server)
            .await;
    }

    async fn call(
        app: axum::Router,
        method: Method,
        uri: &str,
        headers: &[(&str, &str)],
    ) -> (Response<Body>, String) {
        let mut request = Request::builder().method(method).uri(uri);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut response = app
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let body = to_bytes(std::mem::take(response.body_mut()), usize::MAX)
            .await
            .unwrap();
        (response, String::from_utf8(body.to_vec()).unwrap())
    }

    async fn get(app: axum::Router, uri: &str) -> (StatusCode, String) {
        let (response, body) = call(app, Method::GET, uri, &[]).await;
        (response.status(), body)
    }

    /// The method and path of each request GitHub received.
    async fn requests(server: &MockServer) -> Vec<String> {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|request| format!("{} {}", request.method, request.url.path()))
            .collect()
    }

    #[tokio::test]
    async fn the_route_exists_only_when_enabled_with_true() {
        // disabled_by_default_not_found, enabled_1_not_enabled,
        // enabled_capital_true_not_enabled
        let server = MockServer::start().await;
        for enable in [None, Some("1"), Some("True"), Some("")] {
            let (status, body) = get(app(&server, enable), "/github-ratelimit/176535").await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{enable:?}");
            assert_eq!(body, page("Cannot GET /github-ratelimit/176535"));
        }
        assert_eq!(requests(&server).await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn answers_resources_core() {
        // enabled_true_returns_core_limit
        let server = MockServer::start().await;
        mount_token(&server, "176535").await;
        mount_rate_limit(&server, 200, RATE_LIMIT).await;

        let (response, body) = call(
            app(&server, Some("true")),
            Method::GET,
            "/github-ratelimit/176535",
            &[],
        )
        .await;

        assert_eq!((response.status(), body.as_str()), (StatusCode::OK, CORE));
        let headers = response.headers();
        assert_eq!(
            headers[header::CONTENT_TYPE],
            "application/json; charset=utf-8"
        );
        assert_eq!(headers[header::CONTENT_LENGTH], CORE.len().to_string());
        assert_eq!(headers[header::ETAG], weak_etag(CORE));
        assert_eq!(
            requests(&server).await,
            [
                "POST /api/v3/app/installations/176535/access_tokens",
                "GET /api/v3/rate_limit"
            ]
        );
        let rate_limit = &server.received_requests().await.unwrap()[1];
        assert_eq!(rate_limit.headers["authorization"], "token t176535");
        assert_eq!(
            rate_limit.headers["accept"],
            "application/vnd.github.v3+json"
        );
    }

    #[tokio::test]
    async fn core_keeps_githubs_member_order_like_json_stringify() {
        let server = MockServer::start().await;
        mount_token(&server, "1").await;
        mount_rate_limit(
            &server,
            200,
            r#"{"resources":{"core":{"limit":5000,"used":1,"remaining":4999,"reset":1700003600.0}}}"#,
        )
        .await;

        let (_, body) = get(app(&server, Some("true")), "/github-ratelimit/1").await;

        assert_eq!(
            body,
            r#"{"limit":5000,"used":1,"remaining":4999,"reset":1700003600}"#
        );
    }

    #[tokio::test]
    async fn failed_rate_limit_request_answers_installation_error() {
        // enabled_true_endpoint_error_returns_installation_error (BUG-032)
        let server = MockServer::start().await;
        mount_token(&server, "176535").await;
        mount_rate_limit(&server, 404, r#"{"message": "Not Found"}"#).await;

        let (response, body) = call(
            app(&server, Some("true")),
            Method::GET,
            "/github-ratelimit/176535",
            &[],
        )
        .await;

        assert_eq!(
            (response.status(), body.as_str()),
            (StatusCode::OK, r#""installation error: Not Found""#)
        );
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/json; charset=utf-8"
        );
    }

    #[tokio::test]
    async fn failed_token_request_answers_installation_error() {
        // enabled_true_token_error_returns_installation_error: the token is minted lazily, so
        // its failure is the rate-limit request's (BUG-032).
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v3/app/installations/9/access_tokens"))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_raw(r#"{"message": "Not Found"}"#, "application/json"),
            )
            .mount(&server)
            .await;

        let (status, body) = get(app(&server, Some("true")), "/github-ratelimit/9").await;

        assert_eq!(
            (status, body.as_str()),
            (StatusCode::OK, r#""installation error: Not Found""#)
        );
        assert_eq!(
            requests(&server).await,
            ["POST /api/v3/app/installations/9/access_tokens"]
        );
    }

    #[tokio::test]
    async fn unreachable_github_answers_undicis_message() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let pem = harness::keys::test_private_key_pem().unwrap().to_owned();
        let config = Config::from_env(|name| match name {
            "APP_ID" => Some("1".to_owned()),
            "PRIVATE_KEY" => Some(pem.clone()),
            "GHE_HOST" => Some(format!("127.0.0.1:{port}")),
            "GHE_PROTOCOL" => Some("http".to_owned()),
            "ENABLE_GITHUB_RATELIMIT_ENDPOINT" => Some("true".to_owned()),
            _ => None,
        })
        .unwrap();
        let config = Arc::new(config);
        let webhooks = Arc::new(Webhooks::new(&config, Arc::new(NoHandlers)));
        let mut state = AppState::new(config, Arc::new(SystemClock), webhooks).unwrap();
        // One attempt: production retries a transport failure after 1, 4 and 9 s.
        state.github = mergeable_github::GitHub::new(
            format!("http://127.0.0.1:{port}/api/v3"),
            1.0,
            pem,
            Arc::new(SystemClock),
            mergeable_github::RetryPolicy { enabled: false },
        )
        .unwrap();

        let (status, body) = get(router(state), "/github-ratelimit/1").await;

        assert_eq!(
            (status, body),
            (
                StatusCode::OK,
                format!(r#""installation error: connect ECONNREFUSED 127.0.0.1:{port}""#)
            )
        );
    }

    #[tokio::test]
    async fn odd_installation_ids_follow_number() {
        // non_numeric_installation_id and negative_installation_id: auth-app reads the id with
        // Number() and rejects NaN and 0 before any request.
        let server = MockServer::start().await;
        mount_token(&server, "-1").await;
        mount_token(&server, "1").await;
        mount_token(&server, "1000").await;
        mount_rate_limit(&server, 200, RATE_LIMIT).await;
        let invalid = r#""invalid parameter `installationId`""#;
        for (uri, expected) in [
            ("/github-ratelimit/abc", invalid),
            ("/github-ratelimit/0", invalid),
            ("/github-ratelimit/%20", invalid),
            ("/github-ratelimit/-1", CORE),
            ("/github-ratelimit/%31", CORE),
            ("/github-ratelimit/1e3", CORE),
        ] {
            let (status, body) = get(app(&server, Some("true")), uri).await;
            assert_eq!((status, body.as_str()), (StatusCode::OK, expected), "{uri}");
        }
        let tokens: Vec<String> = requests(&server)
            .await
            .into_iter()
            .filter(|request| request.starts_with("POST"))
            .collect();
        assert_eq!(
            tokens,
            [
                "POST /api/v3/app/installations/-1/access_tokens",
                "POST /api/v3/app/installations/1/access_tokens",
                "POST /api/v3/app/installations/1000/access_tokens",
            ]
        );
    }

    #[tokio::test]
    async fn only_get_and_head_reach_the_handler() {
        // enabled_true_post_not_routed, enabled_true_missing_installation_id_not_found
        let server = MockServer::start().await;
        let (status, body) = get(app(&server, Some("true")), "/github-ratelimit/").await;
        assert_eq!(
            (status, body),
            (StatusCode::NOT_FOUND, page("Cannot GET /github-ratelimit/"))
        );
        let (response, body) = call(
            app(&server, Some("true")),
            Method::POST,
            "/github-ratelimit/176535",
            &[],
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(body, page("Cannot POST /github-ratelimit/176535"));
        let (response, body) = call(
            app(&server, Some("true")),
            Method::OPTIONS,
            "/github-ratelimit/176535",
            &[],
        )
        .await;
        assert_eq!(
            (response.status(), body.as_str()),
            (StatusCode::OK, "GET,HEAD")
        );
        assert_eq!(response.headers()[header::ALLOW], "GET,HEAD");
        assert_eq!(requests(&server).await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn head_answers_the_headers_without_the_body() {
        let server = MockServer::start().await;
        mount_token(&server, "1").await;
        mount_rate_limit(&server, 200, RATE_LIMIT).await;

        let (response, body) = call(
            app(&server, Some("true")),
            Method::HEAD,
            "/github-ratelimit/1",
            &[],
        )
        .await;

        assert_eq!((response.status(), body.as_str()), (StatusCode::OK, ""));
        assert_eq!(
            response.headers()[header::CONTENT_LENGTH],
            CORE.len().to_string()
        );
        assert_eq!(response.headers()[header::ETAG], weak_etag(CORE));
    }

    #[tokio::test]
    async fn matching_etag_answers_304_like_express() {
        let server = MockServer::start().await;
        mount_token(&server, "1").await;
        mount_rate_limit(&server, 200, RATE_LIMIT).await;
        let etag = weak_etag(CORE);

        let (response, body) = call(
            app(&server, Some("true")),
            Method::GET,
            "/github-ratelimit/1",
            &[("if-none-match", &etag)],
        )
        .await;

        assert_eq!(
            (response.status(), body.as_str()),
            (StatusCode::NOT_MODIFIED, "")
        );
        assert_eq!(response.headers()[header::ETAG], etag);
        assert!(response.headers().get(header::CONTENT_TYPE).is_none());
        assert!(response.headers().get(header::CONTENT_LENGTH).is_none());
    }

    #[tokio::test]
    async fn path_matches_like_path_to_regexp_and_decodes_like_express() {
        let server = MockServer::start().await;
        mount_token(&server, "1").await;
        mount_rate_limit(&server, 200, RATE_LIMIT).await;
        for uri in [
            "/GITHUB-RATELIMIT/1",
            "/github-ratelimit/1/",
            "/github-ratelimit/1?x=y",
        ] {
            let (status, body) = get(app(&server, Some("true")), uri).await;
            assert_eq!((status, body.as_str()), (StatusCode::OK, CORE), "{uri}");
        }
        let (status, body) = get(app(&server, Some("true")), "/github-ratelimit/1/2").await;
        assert_eq!(
            (status, body),
            (
                StatusCode::NOT_FOUND,
                page("Cannot GET /github-ratelimit/1/2")
            )
        );
        // decode_param's URIError reaches finalhandler as a 400, for any method.
        for method in [Method::GET, Method::POST] {
            let (response, body) = call(
                app(&server, Some("true")),
                method.clone(),
                "/github-ratelimit/%zz",
                &[],
            )
            .await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{method}");
            assert_eq!(body, page("Bad Request"));
        }
    }

    #[tokio::test]
    async fn missing_core_answers_like_javascript_property_access() {
        let server = MockServer::start().await;
        mount_token(&server, "1").await;
        mount_token(&server, "2").await;
        mount_token(&server, "3").await;
        for (installation, body) in [
            ("1", r#"{"resources":null}"#),
            ("2", r#"{"rate":{}}"#),
            ("3", "null"),
        ] {
            Mock::given(method("GET"))
                .and(path("/api/v3/rate_limit"))
                .and(wiremock::matchers::header(
                    "authorization",
                    format!("token t{installation}").as_str(),
                ))
                .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
                .mount(&server)
                .await;
        }
        for (installation, expected) in [
            (
                "1",
                r#""installation error: Cannot read properties of null (reading 'core')""#,
            ),
            (
                "2",
                r#""installation error: Cannot read properties of undefined (reading 'core')""#,
            ),
            (
                "3",
                r#""installation error: Cannot read properties of null (reading 'resources')""#,
            ),
        ] {
            let (status, body) = get(
                app(&server, Some("true")),
                &format!("/github-ratelimit/{installation}"),
            )
            .await;
            assert_eq!((status, body.as_str()), (StatusCode::OK, expected));
        }
    }

    #[tokio::test]
    async fn undefined_core_answers_an_empty_json_response() {
        // res.json(undefined): JSON.stringify gives undefined, which res.send ends without data,
        // length or ETag (checked against Express 4.18.2 in mergeable-js-sut:6f55264).
        let server = MockServer::start().await;
        mount_token(&server, "1").await;
        mount_rate_limit(&server, 200, r#"{"resources":{}}"#).await;

        let (response, body) = call(
            app(&server, Some("true")),
            Method::GET,
            "/github-ratelimit/1",
            &[],
        )
        .await;

        assert_eq!((response.status(), body.as_str()), (StatusCode::OK, ""));
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/json; charset=utf-8"
        );
        assert!(response.headers().get(header::ETAG).is_none());
    }

    /// The raw answer of the app to `request` on a socket, as `connection::serve` writes it.
    async fn wire(app: axum::Router, request: &str) -> String {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { crate::connection::serve(listener, app).await });
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            stream.read_to_end(&mut response),
        )
        .await;
        String::from_utf8(response).unwrap()
    }

    /// The header names of a raw answer, in order.
    fn header_names(response: &str) -> Vec<&str> {
        let head = response.split("\r\n\r\n").next().unwrap();
        head.lines()
            .skip(1)
            .map(|line| line.split(':').next().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn answers_are_written_like_node() {
        let server = MockServer::start().await;
        mount_token(&server, "1").await;
        mount_token(&server, "2").await;
        mount_rate_limit(&server, 200, RATE_LIMIT).await;
        Mock::given(method("GET"))
            .and(path("/api/v3/rate_limit"))
            .and(wiremock::matchers::header("authorization", "token t2"))
            .respond_with(
                ResponseTemplate::new(200).set_body_raw(r#"{"resources":{}}"#, "application/json"),
            )
            .with_priority(1)
            .mount(&server)
            .await;
        let etag = weak_etag(CORE);
        for (request, names) in [
            (
                "GET /github-ratelimit/1 HTTP/1.1\r\nHost: a\r\n\r\n".to_owned(),
                &[
                    "X-Powered-By",
                    "Content-Type",
                    "Content-Length",
                    "ETag",
                    "Date",
                    "Connection",
                    "Keep-Alive",
                ][..],
            ),
            (
                format!(
                    "GET /github-ratelimit/1 HTTP/1.1\r\nHost: a\r\nIf-None-Match: {etag}\r\n\r\n"
                ),
                &["X-Powered-By", "ETag", "Date", "Connection", "Keep-Alive"][..],
            ),
            (
                "GET /github-ratelimit/2 HTTP/1.1\r\nHost: a\r\n\r\n".to_owned(),
                &[
                    "X-Powered-By",
                    "Content-Type",
                    "Date",
                    "Connection",
                    "Keep-Alive",
                    "Content-Length",
                ][..],
            ),
            (
                "HEAD /github-ratelimit/2 HTTP/1.1\r\nHost: a\r\n\r\n".to_owned(),
                &[
                    "X-Powered-By",
                    "Content-Type",
                    "Date",
                    "Connection",
                    "Keep-Alive",
                ][..],
            ),
        ] {
            let response = wire(app(&server, Some("true")), &request).await;
            assert_eq!(header_names(&response), names, "{request}: {response}");
            if names.last() == Some(&"Content-Length") {
                assert!(
                    response.ends_with("Content-Length: 0\r\n\r\n"),
                    "{response}"
                );
            }
        }
    }

    #[test]
    fn installation_param_follows_the_route_regexp() {
        for (path, expected) in [
            ("/github-ratelimit/1", Some("1")),
            ("/github-ratelimit/1/", Some("1")),
            ("/Github-RateLimit/%2F", Some("%2F")),
            ("/github-ratelimit/", None),
            ("/github-ratelimit//", None),
            ("/github-ratelimit/1//", None),
            ("/github-ratelimit/1/2", None),
            ("/github-ratelimit", None),
            ("/github-ratelimitx/1", None),
        ] {
            assert_eq!(installation_param(path), expected, "{path}");
        }
    }

    #[test]
    fn decode_uri_component_throws_where_javascript_does() {
        for (text, expected) in [
            ("abc", Some("abc")),
            ("%31", Some("1")),
            ("%2f%2F", Some("//")),
            ("%C3%A9", Some("\u{e9}")),
            ("%", None),
            ("%2", None),
            ("%zz", None),
            ("%C3", None),
            ("%ED%A0%80", None),
            ("%C0%AF", None),
        ] {
            assert_eq!(decode_uri_component(text).as_deref(), expected, "{text}");
        }
    }

    #[test]
    fn etag_is_etag_1_8_1s_weak_tag() {
        // Express's tags for its OPTIONS body "GET,HEAD", for res.json({x: 1}) (read in
        // mergeable-js-sut:6f55264) and for the empty body.
        assert_eq!(
            weak_etag(r#"{"x":1}"#),
            "W/\"7-hyT8IWXwQvrL2RlGJ+R0i7dXGyc\""
        );
        assert_eq!(weak_etag("GET,HEAD"), "W/\"8-ZRAf8oNBS3Bjb/SU2GYZCmbtmXg\"");
        assert_eq!(weak_etag(""), "W/\"0-2jmj7l5rSw0yVb/vlWAYkK/YBwk\"");
    }

    #[test]
    fn freshness_follows_fresh_0_5_2() {
        let etag = "W/\"8-x\"";
        let headers = |pairs: &[(&'static str, &'static str)]| {
            let mut map = HeaderMap::new();
            for (name, value) in pairs {
                map.append(*name, value.parse().unwrap());
            }
            map
        };
        for (pairs, expected) in [
            (&[][..], false),
            (&[("if-none-match", "W/\"8-x\"")][..], true),
            (&[("if-none-match", "\"8-x\"")][..], true),
            (&[("if-none-match", "\"a\", W/\"8-x\"")][..], true),
            (
                &[("if-none-match", "\"a\""), ("if-none-match", "W/\"8-x\"")][..],
                true,
            ),
            (&[("if-none-match", "*")][..], true),
            (&[("if-none-match", "\"a\"")][..], false),
            (
                &[
                    ("if-none-match", "W/\"8-x\""),
                    ("cache-control", "max-age=0, no-cache"),
                ][..],
                false,
            ),
            (
                &[
                    ("if-none-match", "W/\"8-x\""),
                    ("cache-control", "no-cache-x"),
                ][..],
                true,
            ),
            (
                &[
                    ("if-none-match", "W/\"8-x\""),
                    ("if-modified-since", "Mon, 01 Jan 2024 00:00:00 GMT"),
                ][..],
                false,
            ),
            (
                &[("if-modified-since", "Mon, 01 Jan 2024 00:00:00 GMT")][..],
                false,
            ),
        ] {
            assert_eq!(is_fresh(&headers(pairs), Some(etag)), expected, "{pairs:?}");
        }
        assert!(is_fresh(&headers(&[("if-none-match", "*")]), None));
        assert!(!is_fresh(&headers(&[("if-none-match", "\"a\"")]), None));
    }
}
