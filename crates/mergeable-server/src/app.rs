//! The HTTP routes of Probot's Express app.
//!
//! Probot 13 serves `GET /ping` itself (server.js: `expressApp.get("/ping", ...)`); the routes
//! of its default app (`GET /`, `GET /probot` and `/probot/static/`) are added by plan Task 4b;
//! every other request reaches Express's final handler (finalhandler 1.2),
//! which answers 404. Express routes without strict or case-sensitive options, so `/PING/`
//! reaches the route, `HEAD` is answered by the `GET` handler and `OPTIONS` by the route's
//! method list.

use std::convert::Infallible;
use std::fmt::Write as _;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{HeaderValue, Method, Request, Response, StatusCode, header};
use axum::middleware::Next;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use mergeable_core::clock::Clock;
use thiserror::Error;
use tokio::net::TcpListener;
use tower::ServiceExt as _;

use crate::config::Config;

/// What the handlers share.
#[derive(Clone)]
#[allow(
    dead_code,
    reason = "the webhook and metrics routes read the settings and the clock"
)]
pub struct AppState {
    pub config: Arc<Config>,
    pub clock: Arc<dyn Clock>,
}

/// Serves `router` on `listener` over HTTP/1.1 and never returns.
///
/// A `CONNECT` request ends its connection without an answer: Node's HTTP server destroys the
/// socket of a `CONNECT` when nothing listens for the `connect` event, and Probot does not.
/// A failed accept is handled as axum's `serve` handles it: connection errors are ignored,
/// others are logged before accepting again after a second.
pub async fn serve(listener: TcpListener, router: Router) -> Infallible {
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(error) => {
                handle_accept_error(&error).await;
                continue;
            }
        };
        let router = router.clone();
        let service = service_fn(move |request: Request<Incoming>| {
            let router = router.clone();
            async move {
                if request.method() == Method::CONNECT {
                    return Err(ConnectClosed);
                }
                let Ok(response) = router.oneshot(request.map(Body::new)).await;
                Ok(response)
            }
        });
        tokio::spawn(http1::Builder::new().serve_connection(TokioIo::new(stream), service));
    }
}

async fn handle_accept_error(error: &io::Error) {
    if is_connection_error(error) {
        return;
    }
    tracing::error!("accept error: {error}");
    tokio::time::sleep(Duration::from_secs(1)).await;
}

fn is_connection_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    )
}

/// The service error that makes hyper drop the connection.
#[derive(Debug, Error)]
#[error("CONNECT requests are not answered")]
struct ConnectClosed;

/// Builds the router for the app.
pub fn router(state: AppState) -> Router {
    Router::new()
        .fallback(express)
        .layer(axum::middleware::from_fn(reject_like_node_parser))
        .with_state(state)
}

/// The methods of Node 20's HTTP parser (llhttp 9.3.1, `llhttp_method` in `llhttp.h`; the
/// list `http.METHODS` returns). The parser answers any other method with a bare 400 before
/// the request reaches Express. The same parser answers any raw byte above 0x7F in the request
/// target, valid UTF-8 included, the same way (hyper accepts valid UTF-8, so the check is here).
const NODE_METHODS: [&str; 35] = [
    "ACL",
    "BIND",
    "CHECKOUT",
    "CONNECT",
    "COPY",
    "DELETE",
    "GET",
    "HEAD",
    "LINK",
    "LOCK",
    "M-SEARCH",
    "MERGE",
    "MKACTIVITY",
    "MKCALENDAR",
    "MKCOL",
    "MOVE",
    "NOTIFY",
    "OPTIONS",
    "PATCH",
    "POST",
    "PROPFIND",
    "PROPPATCH",
    "PURGE",
    "PUT",
    "QUERY",
    "REBIND",
    "REPORT",
    "SEARCH",
    "SOURCE",
    "SUBSCRIBE",
    "TRACE",
    "UNBIND",
    "UNLINK",
    "UNLOCK",
    "UNSUBSCRIBE",
];

async fn reject_like_node_parser(request: Request<Body>, next: Next) -> Response<Body> {
    let ascii_target = request
        .uri()
        .path_and_query()
        .is_none_or(|target| target.as_str().is_ascii());
    if ascii_target && NODE_METHODS.contains(&request.method().as_str()) {
        return next.run(request).await;
    }
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::BAD_REQUEST;
    response
        .headers_mut()
        .insert(header::CONNECTION, HeaderValue::from_static("close"));
    response
}

/// Express's `ETag` for the body `GET,HEAD`: weak, body length and SHA-1.
const OPTIONS_ETAG: &str = "W/\"8-ZRAf8oNBS3Bjb/SU2GYZCmbtmXg\"";

async fn express(request: Request<Body>) -> Response<Body> {
    let path = pathname(request.uri().path());
    let method = request.method();
    let mut response = if is_ping_path(path) && *method == Method::OPTIONS {
        let mut response = Response::new(Body::from("GET,HEAD"));
        let headers = response.headers_mut();
        headers.insert(header::ALLOW, HeaderValue::from_static("GET,HEAD"));
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        );
        headers.insert(header::ETAG, HeaderValue::from_static(OPTIONS_ETAG));
        response
    } else if is_ping_path(path) && (*method == Method::GET || *method == Method::HEAD) {
        if *method == Method::HEAD {
            // An empty body without an exact size hint: Node sends no content-length for it.
            Response::new(Body::from_stream(futures_util::stream::empty::<
                Result<Bytes, Infallible>,
            >()))
        } else {
            Response::new(Body::from("PONG"))
        }
    } else {
        not_found(method, path)
    };
    response
        .headers_mut()
        .insert("x-powered-by", HeaderValue::from_static("Express"));
    response
}

/// The request path as `parseurl` reads it: without fragment and query.
fn pathname(path: &str) -> &str {
    path.split('#').next().unwrap_or(path)
}

/// Express's route `/ping` (path-to-regexp 0.1.7: `/^\/ping\/?$/i`).
fn is_ping_path(path: &str) -> bool {
    let path = path.strip_suffix('/').unwrap_or(path);
    path.eq_ignore_ascii_case("/ping")
}

/// finalhandler's page for a request no route answered.
fn not_found(method: &Method, path: &str) -> Response<Body> {
    let message = format!("Cannot {method} {}", encode_url(path));
    let body = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Error</title>\n</head>\n<body>\n<pre>{}</pre>\n</body>\n</html>\n",
        escape_html(&message)
            .replace('\n', "<br>")
            .replace("  ", " &nbsp;")
    );
    let length = body.len();
    let mut response = Response::new(if *method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(body)
    });
    *response.status_mut() = StatusCode::NOT_FOUND;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    response
}

/// escape-html 1.0.3.
fn escape_html(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => escaped.push_str("&quot;"),
            '&' => escaped.push_str("&amp;"),
            '\'' => escaped.push_str("&#39;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(c),
        }
    }
    escaped
}

/// encodeurl 1.0.2: percent-encodes what a URL cannot hold and keeps valid `%XX` escapes.
///
/// The test rows with raw `<`, `>` and backtick cover a path hyper never passes through (it
/// answers 400 first, see `docs/migration/proposals/raw-request-target.md`); the other raw
/// characters do reach this function.
fn encode_url(url: &str) -> String {
    let chars: Vec<char> = url.chars().collect();
    let hex_at = |at: usize| chars.get(at).is_some_and(char::is_ascii_hexdigit);
    let mut encoded = String::with_capacity(url.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '%' && hex_at(i + 1) && hex_at(i + 2) {
            encoded.extend(&chars[i..i + 3]);
            i += 3;
        } else if c == '%' && !(hex_at(i + 1) && i + 2 >= chars.len()) {
            // An invalid escape is encoded together with the one or two characters after it.
            let end = (i + if hex_at(i + 1) { 3 } else { 2 }).min(chars.len());
            for &c in &chars[i..end] {
                encode_uri_char(c, &mut encoded);
            }
            i = end;
        } else if is_url_char(c) {
            encoded.push(c);
            i += 1;
        } else {
            encode_uri_char(c, &mut encoded);
            i += 1;
        }
    }
    encoded
}

/// The characters encodeurl leaves alone, apart from valid escapes.
fn is_url_char(c: char) -> bool {
    matches!(
        c,
        '\x21' | '\x25'..='\x3B' | '\x3D' | '\x3F'..='\x5B' | '\x5D' | '\x5F' | '\x61'..='\x7A' | '\x7E'
    )
}

/// `encodeURI` for one character.
fn encode_uri_char(c: char, out: &mut String) {
    if c.is_ascii_alphanumeric() || ";/?:@&=+$,#-_.!~*'()".contains(c) {
        out.push(c);
        return;
    }
    let mut buffer = [0; 4];
    for byte in c.encode_utf8(&mut buffer).bytes() {
        let _ = write!(out, "%{byte:02X}");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::body::{Body, to_bytes};
    use axum::http::{Method, Request, Response, StatusCode, header};
    use mergeable_core::clock::SystemClock;
    use tower::ServiceExt as _;

    use super::{AppState, router};
    use crate::config::Config;

    fn state() -> AppState {
        let env = |name: &str| match name {
            "APP_ID" => Some("1".to_owned()),
            "PRIVATE_KEY" => Some(
                "-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----".to_owned(),
            ),
            _ => None,
        };
        AppState {
            config: Arc::new(Config::from_env(env).unwrap()),
            clock: Arc::new(SystemClock),
        }
    }

    async fn send(method: Method, uri: &str) -> (Response<Body>, String) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        let mut response = router(state()).oneshot(request).await.unwrap();
        let body = to_bytes(std::mem::take(response.body_mut()), usize::MAX)
            .await
            .unwrap();
        (response, String::from_utf8(body.to_vec()).unwrap())
    }

    fn page(message: &str) -> String {
        format!(
            "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Error</title>\n</head>\n<body>\n<pre>{message}</pre>\n</body>\n</html>\n"
        )
    }

    #[tokio::test]
    async fn ping_returns_pong() {
        let (response, body) = send(Method::GET, "/ping").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body, "PONG");
        assert_eq!(response.headers()["x-powered-by"], "Express");
        assert!(response.headers().get(header::CONTENT_TYPE).is_none());
    }

    #[tokio::test]
    async fn ping_route_is_loose_like_express() {
        for uri in ["/PING/", "/Ping", "/ping?x=1", "/ping/?a"] {
            let (response, body) = send(Method::GET, uri).await;
            assert_eq!(
                (response.status(), body.as_str()),
                (StatusCode::OK, "PONG"),
                "{uri}"
            );
        }
        for uri in ["/ping//", "//ping", "/p%69ng"] {
            let (response, _) = send(Method::GET, uri).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{uri}");
        }
    }

    #[tokio::test]
    async fn head_ping_has_no_body_and_options_lists_the_methods() {
        let (response, body) = send(Method::HEAD, "/ping").await;
        assert_eq!((response.status(), body.as_str()), (StatusCode::OK, ""));
        let (response, body) = send(Method::OPTIONS, "/ping").await;
        assert_eq!(
            (response.status(), body.as_str()),
            (StatusCode::OK, "GET,HEAD")
        );
        assert_eq!(response.headers()[header::ALLOW], "GET,HEAD");
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/html; charset=utf-8"
        );
        assert_eq!(
            response.headers()[header::ETAG],
            "W/\"8-ZRAf8oNBS3Bjb/SU2GYZCmbtmXg\""
        );
    }

    #[tokio::test]
    async fn unrouted_request_gets_express_404() {
        let (response, body) = send(Method::POST, "/ping").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(body, page("Cannot POST /ping"));
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "144");
        assert_eq!(
            response.headers()[header::CONTENT_SECURITY_POLICY],
            "default-src 'none'"
        );
        assert_eq!(
            response.headers()[header::X_CONTENT_TYPE_OPTIONS],
            "nosniff"
        );
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/html; charset=utf-8"
        );
        let (response, body) = send(Method::GET, "/nope").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(body, page("Cannot GET /nope"));
        let (_, body) = send(Method::OPTIONS, "/nope").await;
        assert_eq!(body, page("Cannot OPTIONS /nope"));
    }

    #[tokio::test]
    async fn head_not_found_has_the_length_but_no_body() {
        let (response, body) = send(Method::HEAD, "/nope").await;
        assert_eq!(
            (response.status(), body.as_str()),
            (StatusCode::NOT_FOUND, "")
        );
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "144");
    }

    #[tokio::test]
    async fn not_found_escapes_the_path() {
        // Expected values come from finalhandler 1.2 (encodeurl, escape-html) in the JS image.
        let cases = [
            ("/a&b'c", "Cannot GET /a&amp;b&#39;c"),
            ("/%3Cx%3E", "Cannot GET /%3Cx%3E"),
            ("/%zz%4", "Cannot GET /%25zz%4"),
            ("/%%41", "Cannot GET /%25%2541"),
            ("/a%20%20b", "Cannot GET /a%20%20b"),
        ];
        for (uri, message) in cases {
            let (_, body) = send(Method::GET, uri).await;
            assert_eq!(body, page(message), "{uri}");
        }
    }

    #[test]
    fn encode_url_matches_encodeurl() {
        for (input, expected) in [
            (
                "/a<b>\"c^d|e{f}\\g\x60 h",
                "/a%3Cb%3E%22c%5Ed%7Ce%7Bf%7D%5Cg%60%20h",
            ),
            ("/caf\u{e9}", "/caf%C3%A9"),
            ("/%", "/%25"),
            ("/a%4", "/a%4"),
            ("/a%4/", "/a%254/"),
            ("/[x]", "/[x]"),
        ] {
            assert_eq!(super::encode_url(input), expected);
        }
    }

    async fn wire(request: impl AsRef<[u8]>) -> String {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { super::serve(listener, router(state())).await });
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        stream.write_all(request.as_ref()).await.unwrap();
        let mut response = Vec::new();
        // A server that keeps the connection open ends the read at the timeout.
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            stream.read_to_end(&mut response),
        )
        .await;
        String::from_utf8(response).unwrap().to_ascii_lowercase()
    }

    #[tokio::test]
    async fn methods_outside_the_http_parsers_list_are_rejected_like_node() {
        for method in ["FOO", "get", "PRI", "DESCRIBE", "FLUSH"] {
            let response = wire(&format!("{method} /ping HTTP/1.1\r\nHost: a\r\n\r\n")).await;
            assert!(
                response.starts_with("http/1.1 400 bad request\r\n"),
                "{method}: {response}"
            );
            assert!(
                response.contains("connection: close\r\n"),
                "{method}: {response}"
            );
            assert!(response.ends_with("\r\n\r\n"), "{method}: {response}");
            assert!(!response.contains("express"), "{method}: {response}");
        }
        for method in ["PURGE", "QUERY", "M-SEARCH", "PROPFIND"] {
            let response = wire(&format!(
                "{method} /x HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n"
            ))
            .await;
            assert!(
                response.starts_with("http/1.1 404 not found\r\n"),
                "{method}: {response}"
            );
            assert!(
                response.contains(&format!("cannot {method} /x").to_ascii_lowercase()),
                "{response}"
            );
        }
    }

    #[tokio::test]
    async fn head_ping_sends_the_headers_node_sends() {
        let response = wire(
            "HEAD /ping HTTP/1.1\r\nHost: a\r\n\r\nGET /ping HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n",
        )
        .await;
        let (head, get) = response.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("http/1.1 200 ok\r\n"), "{response}");
        assert!(head.contains("x-powered-by: express"), "{response}");
        assert!(!head.contains("content-length"), "{response}");
        assert!(!head.contains("content-type"), "{response}");
        assert!(!head.contains("transfer-encoding"), "{response}");
        assert!(
            get.starts_with("http/1.1 200 ok\r\n"),
            "the keep-alive connection serves the next request: {response}"
        );
        assert!(get.ends_with("\r\n\r\npong"), "{response}");
    }

    #[tokio::test]
    async fn raw_bytes_hyper_rejects_get_the_bare_400() {
        let targets = [
            "/a<b",
            "/a>b",
            "/a`b",
            "/ping?q=\"",
            "/ping?q=<",
            "/ping?q=>",
        ];
        for target in targets {
            let response = wire(format!(
                "GET {target} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n"
            ))
            .await;
            assert!(
                response.starts_with("http/1.1 400 bad request\r\n"),
                "{target}: {response}"
            );
            assert!(
                response.contains("connection: close\r\n"),
                "{target}: {response}"
            );
        }
    }

    #[tokio::test]
    async fn raw_bytes_above_ascii_in_the_target_are_rejected_like_node() {
        for target in [
            &b"/caf\xc3\xa9"[..],
            b"/caf\xe9",
            b"/?q=\xc3\xa9",
            b"/\xe2\x82\xac",
            b"/a\xc3\xa9",
            b"/ping?q=\xc3\xa9",
        ] {
            let mut request = b"GET ".to_vec();
            request.extend_from_slice(target);
            request.extend_from_slice(b" HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
            let response = wire(request).await;
            assert!(
                response.starts_with("http/1.1 400 bad request\r\n"),
                "{target:?}: {response}"
            );
            assert!(
                response.contains("connection: close\r\n"),
                "{target:?}: {response}"
            );
            assert!(!response.contains("cannot get"), "{target:?}: {response}");
        }
        let response =
            wire("GET /caf%C3%A9 HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").await;
        assert!(
            response.starts_with("http/1.1 404 not found\r\n"),
            "{response}"
        );
    }

    #[tokio::test]
    async fn connect_closes_the_connection_without_an_answer_like_node() {
        for target in ["example.com:443", "/x"] {
            let started = std::time::Instant::now();
            let response = wire(format!(
                "CONNECT {target} HTTP/1.1\r\nHost: example.com:443\r\n\r\n"
            ))
            .await;
            assert_eq!(response, "", "{target}");
            assert!(
                started.elapsed() < std::time::Duration::from_millis(500),
                "{target}: the connection stayed open"
            );
        }
    }

    #[test]
    fn only_accept_errors_that_are_not_connection_errors_are_logged() {
        use std::io::{Error, ErrorKind};

        for kind in [
            ErrorKind::ConnectionRefused,
            ErrorKind::ConnectionAborted,
            ErrorKind::ConnectionReset,
        ] {
            assert!(super::is_connection_error(&Error::from(kind)), "{kind:?}");
        }
        for kind in [
            ErrorKind::Other,
            ErrorKind::PermissionDenied,
            ErrorKind::OutOfMemory,
        ] {
            assert!(!super::is_connection_error(&Error::from(kind)), "{kind:?}");
        }
    }
}
