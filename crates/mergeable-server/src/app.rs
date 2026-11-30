//! The HTTP routes of Probot's Express app.
//!
//! Probot 13 mounts the webhook middleware ([`webhook`]) ahead of its routes and serves
//! `GET /ping` itself (server.js: `expressApp.get("/ping", ...)`). Every other request reaches
//! Express's final handler (finalhandler 1.2), which answers 404 once the request body has been
//! read; so do the routes of Probot's default app (`GET /`, `GET /probot` and
//! `/probot/static/`), which are not ported (user decision 2026-11-30, phase-2a plan ruling
//! 2a-R5). mergeable's router adds `GET /github-ratelimit/:installationId` ([`ratelimit`]) when
//! the endpoint is enabled. Express routes without strict or case-sensitive options, so `/PING/`
//! reaches the route, `HEAD` is answered by the `GET` handler and `OPTIONS` by the route's
//! method list.

use std::convert::Infallible;
use std::fmt::Write as _;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderValue, Method, Request, Response, StatusCode, Version, header};
use axum::middleware::Next;
use hyper::body::Body as _;
use mergeable_core::clock::Clock;
use mergeable_github::GitHub;

use crate::config::Config;
use crate::connection::{Continue, ImplicitLength, RawAnswer, names_word, start_reading};
use crate::express;
use crate::metrics::{self, Metrics};
use crate::ratelimit;
use crate::webhook::{self, Webhooks};

/// What the handlers share.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    #[allow(
        dead_code,
        reason = "no route reads the clock yet; the GitHub client holds its own handle"
    )]
    pub clock: Arc<dyn Clock>,
    pub webhooks: Arc<Webhooks>,
    /// The GitHub App of `APP_ID` and the private key, at `config.github_base`.
    pub github: GitHub,
    /// The Prometheus registry; served and fed by requests when `ENABLE_METRICS_ENDPOINT` is
    /// `true`.
    pub metrics: Arc<Metrics>,
}

impl AppState {
    /// The state for `config`, with a GitHub client on `clock` that retries as
    /// `config.retry` says.
    ///
    /// # Errors
    /// Fails when the GitHub client's HTTP client cannot be built.
    pub fn new(
        config: Arc<Config>,
        clock: Arc<dyn Clock>,
        webhooks: Arc<Webhooks>,
    ) -> Result<Self, mergeable_github::Error> {
        let github = GitHub::new(
            config.github_base.clone(),
            config.app_id,
            config.private_key.pem().to_owned(),
            Arc::clone(&clock),
            config.retry,
        )?;
        Ok(Self {
            config,
            clock,
            webhooks,
            github,
            metrics: Arc::new(Metrics::new()),
        })
    }
}

/// Builds the router for the app.
pub fn router(state: AppState) -> Router {
    Router::new()
        .fallback(express)
        .layer(axum::middleware::from_fn(answer_expect_like_node))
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

/// Node 20's `http.maxHeaderSize` (16 KiB, read in mergeable-js-sut:6f55264).
const NODE_MAX_HEADER_SIZE: usize = 16 * 1024;

/// Node's parser answer to a head that reaches `maxHeaderSize` (`_http_server.js`
/// `requestHeaderFieldsTooLargeResponse`).
const HEADER_OVERFLOW_ANSWER: &[u8] =
    b"HTTP/1.1 431 Request Header Fields Too Large\r\nConnection: close\r\n\r\n";

/// The head size Node's parser checks against `maxHeaderSize` (`TrackHeader` in
/// `node_http_parser.cc`): the request target as sent, each header name and each value.
/// Measured in mergeable-js-sut:6f55264: a value's leading white space does not count, its
/// trailing white space does. `http::Uri` keeps an absolute-form target's scheme (in lower case)
/// and authority, so the target counts as sent but for a fragment, which `http` drops, and for
/// a missing path, which `http` reads as `/`.
fn node_header_size(request: &Request<Body>) -> usize {
    let uri = request.uri();
    let origin = uri
        .scheme_str()
        .zip(uri.authority())
        .map_or(0, |(scheme, authority)| {
            scheme.len() + "://".len() + authority.as_str().len()
        });
    let target = origin
        + uri
            .path_and_query()
            .map_or(0, |target| target.as_str().len());
    request
        .headers()
        .iter()
        .fold(target, |size, (name, value)| {
            size + name.as_str().len() + value.len()
        })
}

async fn reject_like_node_parser(request: Request<Body>, next: Next) -> Response<Body> {
    let ascii_target = request
        .uri()
        .path_and_query()
        .is_none_or(|target| target.as_str().is_ascii());
    if ascii_target && NODE_METHODS.contains(&request.method().as_str()) {
        if node_header_size(&request) >= NODE_MAX_HEADER_SIZE {
            let mut response = Response::new(Body::empty());
            response
                .extensions_mut()
                .insert(RawAnswer(HEADER_OVERFLOW_ANSWER));
            return response;
        }
        return next.run(request).await;
    }
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::BAD_REQUEST;
    response
        .headers_mut()
        .insert(header::CONNECTION, HeaderValue::from_static("close"));
    response
}

/// Node's server before Express (`parserOnIncoming` in `_http_server.js`): an HTTP/1.1 request
/// with an `Expect` header matching `continueExpression`, `/(?:^|\W)100-continue(?:$|\W)/i`,
/// gets `100 Continue` at once (`writeContinue`); any other `Expect` gets
/// `writeHead(417); end()`, an empty chunked body, and the request never reaches Express.
async fn answer_expect_like_node(request: Request<Body>, next: Next) -> Response<Body> {
    if request.version() != Version::HTTP_11 || !request.headers().contains_key(header::EXPECT) {
        return next.run(request).await;
    }
    if names_word(request.headers(), &header::EXPECT, b"100-continue") {
        let (parts, body) = request.into_parts();
        let body = match parts.extensions.get::<Continue>() {
            Some(answer) => answer.send(body).await,
            None => start_reading(body).await,
        };
        return next.run(Request::from_parts(parts, body)).await;
    }
    let mut response = Response::new(Body::from_stream(futures_util::stream::empty::<
        Result<Bytes, Infallible>,
    >()));
    *response.status_mut() = StatusCode::EXPECTATION_FAILED;
    response
}

async fn express(State(state): State<AppState>, request: Request<Body>) -> Response<Body> {
    let mut response = webhook::handle(&state.webhooks, request, async |request| {
        routes(&state, request).await
    })
    .await;
    // Express sets X-Powered-By before any handler runs, so it comes first.
    let headers = std::mem::take(response.headers_mut());
    response
        .headers_mut()
        .insert("x-powered-by", HeaderValue::from_static("Express"));
    response.headers_mut().extend(headers);
    response
}

/// The routes after the webhook middleware. With the metrics endpoint enabled, a request that
/// reaches mergeable's metrics middleware is counted, unless its route label is `/metrics`.
async fn routes(state: &AppState, request: Request<Body>) -> Response<Body> {
    let method = request.method().clone();
    let path = pathname(request.uri().path()).to_owned();
    let route_label = metrics::route_label(request.uri());
    let counted = state.config.enable_metrics_endpoint
        && !answered_before_metrics(&state.config, &method, &path)
        && route_label
            .as_deref()
            .is_some_and(|route| route != metrics::METRICS_PATH);
    let started = std::time::Instant::now();
    let response = route(state, request).await;
    if let (true, Some(route_label)) = (counted, route_label) {
        state.metrics.observe_request(
            &route_label,
            method.as_str(),
            response.status().as_u16(),
            started.elapsed().as_secs_f64(),
        );
    }
    response
}

/// The files of Probot 13.0.2's `static/` directory, served at `/probot/static/`.
const PROBOT_STATIC_FILES: [&str; 3] = ["primer.css", "probot-head.png", "robot.svg"];

/// Whether JavaScript answers the request before mergeable's router reaches the metrics
/// middleware (measured in mergeable-js-sut:6f55264, decision 10 item 1): Probot's
/// `/probot/static/` files and the redirect of the bare directory (`GET`, `HEAD`), `GET`
/// and `HEAD /ping`, the default app's `/` and `/probot` (`GET`, `HEAD`, and the `OPTIONS`
/// answer of its router), and the rate-limit route's `GET` and `HEAD` and its undecodable
/// parameter, whose error skips the middleware. Those default-app and static routes are not
/// ported (ruling 2a-R5), so the port answers them with the 404 page, uncounted. A static
/// file's percent-encoded, dot-segment or doubled-slash spelling is counted (decision 10
/// residual).
fn answered_before_metrics(config: &Config, method: &Method, path: &str) -> bool {
    let get_or_head = *method == Method::GET || *method == Method::HEAD;
    let lower = path.to_ascii_lowercase();
    let default_app = matches!(lower.as_str(), "/" | "/probot" | "/probot/");
    let static_file = lower == "/probot/static"
        || lower
            .strip_prefix("/probot/static/")
            .is_some_and(|_| PROBOT_STATIC_FILES.contains(&&path["/probot/static/".len()..]));
    let ratelimit = config
        .enable_ratelimit_endpoint
        .then(|| ratelimit::installation_param(path))
        .flatten()
        .map(|param| ratelimit::decode_uri_component(param).is_none() || get_or_head);
    (get_or_head && (static_file || is_ping_path(path)))
        || (default_app && (get_or_head || *method == Method::OPTIONS))
        || ratelimit == Some(true)
}

/// Probot's routes and mergeable's: `/ping`, the rate-limit endpoint and `/metrics` when they
/// are enabled, then finalhandler's 404.
async fn route(state: &AppState, request: Request<Body>) -> Response<Body> {
    let path = pathname(request.uri().path()).to_owned();
    let path = path.as_str();
    let method = &request.method().clone();
    if is_ping_path(path) && *method == Method::OPTIONS {
        options_answer()
    } else if is_ping_path(path) && (*method == Method::GET || *method == Method::HEAD) {
        if *method == Method::HEAD {
            // An empty body without an exact size hint: Node sends no content-length for it.
            Response::new(Body::from_stream(futures_util::stream::empty::<
                Result<Bytes, Infallible>,
            >()))
        } else {
            let mut response = Response::new(Body::from("PONG"));
            response.extensions_mut().insert(ImplicitLength);
            response
        }
    } else if let Some(param) = state
        .config
        .enable_ratelimit_endpoint
        .then(|| ratelimit::installation_param(path))
        .flatten()
    {
        // Express decodes the parameter when the path matches, before it looks at the method;
        // a URIError goes to finalhandler as a 400.
        match ratelimit::decode_uri_component(param) {
            None => {
                let message = if state.config.node_env.as_deref() == Some("production") {
                    "Bad Request".to_owned()
                } else {
                    format!("URIError: Failed to decode param '{param}'")
                };
                let response = error_page(StatusCode::BAD_REQUEST, method, &message);
                after_body(request, response).await
            }
            Some(id) if *method == Method::GET || *method == Method::HEAD => {
                ratelimit::answer(&state.github, &id, method, request.headers()).await
            }
            Some(_) if *method == Method::OPTIONS => options_answer(),
            Some(_) => {
                let response = not_found(method, path);
                after_body(request, response).await
            }
        }
    } else if state.config.enable_metrics_endpoint && is_metrics_path(path) {
        if *method == Method::GET || *method == Method::HEAD {
            metrics_answer(&state.metrics, method)
        } else if *method == Method::OPTIONS {
            options_answer()
        } else {
            let response = not_found(method, path);
            after_body(request, response).await
        }
    } else {
        let response = not_found(method, path);
        after_body(request, response).await
    }
}

/// Express's answer to `OPTIONS` on a path whose routes take `GET`: the method list.
fn options_answer() -> Response<Body> {
    const OPTIONS_BODY: &str = "GET,HEAD";
    let mut response = Response::new(Body::from(OPTIONS_BODY));
    let headers = response.headers_mut();
    headers.insert(header::ALLOW, HeaderValue::from_static(OPTIONS_BODY));
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(8));
    let etag = express::weak_etag(OPTIONS_BODY);
    headers.insert(
        header::ETAG,
        HeaderValue::from_str(&etag).expect("an etag is a header value"),
    );
    response
}

/// finalhandler answers once the request has ended (`onFinished(req, write)` after
/// `req.resume()`): the body is read to its end first.
async fn after_body(request: Request<Body>, response: Response<Body>) -> Response<Body> {
    let mut body = request.into_body();
    while let Some(Ok(_)) =
        std::future::poll_fn(|cx| std::pin::Pin::new(&mut body).poll_frame(cx)).await
    {}
    response
}

/// The request path as `parseurl` reads it: without fragment and query.
fn pathname(path: &str) -> &str {
    path.split('#').next().unwrap_or(path)
}

/// The middleware's route `GET /metrics` (path-to-regexp 0.1.7: `/^\/metrics\/?$/i`).
fn is_metrics_path(path: &str) -> bool {
    let path = path.strip_suffix('/').unwrap_or(path);
    path.eq_ignore_ascii_case(metrics::METRICS_PATH)
}

/// The scrape: prom-client's content type and `res.end(body)`, which Node frames like `/ping`.
fn metrics_answer(metrics: &Metrics, method: &Method) -> Response<Body> {
    let mut response = if *method == Method::HEAD {
        Response::new(Body::from_stream(futures_util::stream::empty::<
            Result<Bytes, Infallible>,
        >()))
    } else {
        let mut response = Response::new(Body::from(metrics.render()));
        response.extensions_mut().insert(ImplicitLength);
        response
    };
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(metrics::CONTENT_TYPE),
    );
    response
}

/// Express's route `/ping` (path-to-regexp 0.1.7: `/^\/ping\/?$/i`).
fn is_ping_path(path: &str) -> bool {
    let path = path.strip_suffix('/').unwrap_or(path);
    path.eq_ignore_ascii_case("/ping")
}

/// finalhandler's page for a request no route answered.
fn not_found(method: &Method, path: &str) -> Response<Body> {
    let message = format!("Cannot {method} {}", encode_url(path));
    error_page(StatusCode::NOT_FOUND, method, &message)
}

/// finalhandler's error page with `message`.
///
/// For an error with a status, such as the 400 of a route parameter that does not decode,
/// finalhandler shows the status message when `NODE_ENV` is `production` and the error's stack
/// otherwise; callers pass the stack's first line, the message express writes, and leave out
/// the frames, which name JavaScript files (gatekeeper decision 9 item 1).
fn error_page(status: StatusCode, method: &Method, message: &str) -> Response<Body> {
    let body = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Error</title>\n</head>\n<body>\n<pre>{}</pre>\n</body>\n</html>\n",
        escape_html(message)
            .replace('\n', "<br>")
            .replace("  ", " &nbsp;")
    );
    let length = body.len();
    let mut response = Response::new(if *method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(body)
    });
    *response.status_mut() = status;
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
    use crate::webhook::{NoHandlers, Webhooks};

    fn state() -> AppState {
        let env = |name: &str| match name {
            "APP_ID" => Some("1".to_owned()),
            "PRIVATE_KEY" => Some(
                "-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----".to_owned(),
            ),
            _ => None,
        };
        let config = Arc::new(Config::from_env(env).unwrap());
        let webhooks = Arc::new(Webhooks::new(&config, Arc::new(NoHandlers)));
        AppState::new(config, Arc::new(SystemClock), webhooks).unwrap()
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

    #[test]
    fn requests_js_answers_before_the_metrics_middleware_are_not_counted() {
        // Measured in mergeable-js-sut:6f55264 with both endpoints enabled (decision 10 item 1).
        let env = |name: &str| match name {
            "APP_ID" => Some("1".to_owned()),
            "PRIVATE_KEY" => Some(
                "-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----".to_owned(),
            ),
            "ENABLE_GITHUB_RATELIMIT_ENDPOINT" | "ENABLE_METRICS_ENDPOINT" => {
                Some("true".to_owned())
            }
            _ => None,
        };
        let config = Config::from_env(env).unwrap();
        let uncounted = [
            ("GET", "/"),
            ("HEAD", "/"),
            ("OPTIONS", "/"),
            ("GET", "/probot"),
            ("HEAD", "/PROBOT"),
            ("OPTIONS", "/Probot/"),
            ("GET", "/probot/"),
            ("GET", "/probot/static"),
            ("HEAD", "/PROBOT/STATIC"),
            ("GET", "/probot/static/primer.css"),
            ("HEAD", "/probot/static/probot-head.png"),
            ("GET", "/probot/static/robot.svg"),
            ("GET", "/PROBOT/STATIC/robot.svg"),
            ("GET", "/Probot/Static/primer.css"),
            ("GET", "/ping"),
            ("HEAD", "/PING/"),
            ("GET", "/github-ratelimit/1"),
            ("HEAD", "/GITHUB-RATELIMIT/1/"),
            ("GET", "/github-ratelimit/%zz"),
            ("POST", "/github-ratelimit/%zz"),
            ("OPTIONS", "/github-ratelimit/%zz"),
        ];
        let counted = [
            ("POST", "/"),
            ("PUT", "/probot"),
            ("DELETE", "/probot/"),
            ("PATCH", "/"),
            ("GET", "/probot//"),
            ("GET", "/probot/x"),
            ("OPTIONS", "/probot/static"),
            ("POST", "/probot/static"),
            ("GET", "/probot/static/"),
            ("GET", "/PROBOT/STATIC/"),
            ("OPTIONS", "/probot/static/primer.css"),
            ("POST", "/probot/static/robot.svg"),
            ("GET", "/probot/static/robot.svg/"),
            ("GET", "/probot/static/ROBOT.SVG"),
            ("GET", "/probot/static/nope.css"),
            ("GET", "/probot/static.x"),
            ("GET", "/probot/staticx"),
            ("GET", "/x/../probot"),
            ("OPTIONS", "/ping"),
            ("POST", "/ping"),
            ("OPTIONS", "/github-ratelimit/1"),
            ("POST", "/github-ratelimit/1"),
            ("GET", "/github-ratelimit/"),
            // Spellings serve-static resolves to a file; counted by the port (decision 10
            // item 1 residual).
            ("GET", "/probot/static/%72obot.svg"),
            ("GET", "/probot/static/./robot.svg"),
            ("GET", "/probot/static/x/../robot.svg"),
            ("GET", "/probot/static//robot.svg"),
        ];
        for (method, path) in uncounted {
            let method = Method::from_bytes(method.as_bytes()).unwrap();
            assert!(
                super::answered_before_metrics(&config, &method, path),
                "{method} {path}"
            );
        }
        for (method, path) in counted {
            let method = Method::from_bytes(method.as_bytes()).unwrap();
            assert!(
                !super::answered_before_metrics(&config, &method, path),
                "{method} {path}"
            );
        }
        let without_ratelimit = Config::from_env(|name: &str| match name {
            "ENABLE_GITHUB_RATELIMIT_ENDPOINT" => None,
            _ => env(name),
        })
        .unwrap();
        assert!(!super::answered_before_metrics(
            &without_ratelimit,
            &Method::GET,
            "/github-ratelimit/%zz"
        ));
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
        wire_as_written(request).await.to_ascii_lowercase()
    }

    async fn wire_as_written(request: impl AsRef<[u8]>) -> String {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { crate::connection::serve(listener, router(state())).await });
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        stream.write_all(request.as_ref()).await.unwrap();
        let mut response = Vec::new();
        // A server that keeps the connection open ends the read at the timeout.
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            stream.read_to_end(&mut response),
        )
        .await;
        String::from_utf8(response).unwrap()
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
    async fn responses_carry_the_connection_headers_node_sends() {
        let keep_alive = [
            "GET /ping HTTP/1.1\r\nHost: a\r\n\r\n",
            "HEAD /ping HTTP/1.1\r\nHost: a\r\n\r\n",
            "GET /nope HTTP/1.1\r\nHost: a\r\n\r\n",
            "GET /nope HTTP/1.0\r\nConnection: keep-alive\r\n\r\n",
            "HEAD /nope HTTP/1.0\r\nConnection: keep-alive\r\n\r\n",
            "OPTIONS /ping HTTP/1.0\r\nConnection: keep-alive\r\n\r\n",
        ];
        for request in keep_alive {
            // The second request ends the connection once the first one was answered.
            let response = wire(format!(
                "{request}GET /ping HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n"
            ))
            .await;
            let (head, _) = response.split_once("\r\n\r\n").unwrap();
            assert!(
                head.contains("\r\nconnection: keep-alive\r\nkeep-alive: timeout=5"),
                "{request}: {response}"
            );
            assert!(response.ends_with("\r\n\r\npong"), "{request}: {response}");
        }
        // res.end() sets no Content-Length on HTTP/1.0, so Node closes the connection.
        for request in [
            "GET /ping HTTP/1.0\r\nConnection: keep-alive\r\n\r\n",
            "HEAD /ping HTTP/1.0\r\nConnection: keep-alive\r\n\r\n",
            "GET /ping HTTP/1.0\r\n\r\n",
            "GET /ping HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n",
        ] {
            let started = std::time::Instant::now();
            let response = wire(request).await;
            assert!(
                response.contains("\r\nconnection: close\r\n"),
                "{request}: {response}"
            );
            assert!(!response.contains("keep-alive"), "{request}: {response}");
            assert!(
                started.elapsed() < std::time::Duration::from_millis(500),
                "{request}: the connection stayed open"
            );
            if request.contains("HTTP/1.0") {
                assert!(
                    !response.contains("content-length"),
                    "{request}: {response}"
                );
            }
        }
        let response = wire("GET /ping HTTP/1.0\r\n\r\n").await;
        assert!(response.ends_with("\r\n\r\npong"), "{response}");
        let response = wire("GET /ping HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").await;
        assert!(response.contains("\r\ncontent-length: 4\r\n"), "{response}");
    }

    #[tokio::test]
    async fn http_1_0_keep_alive_follows_nodes_te_rule() {
        // On HTTP/1.0, Node keeps the connection of a res.end() response open only when TE
        // matches /(?:^|\W)chunked(?:$|\W)/i, and then sends res.end()'s Content-Length.
        let cases = [
            (None, false),
            (Some("chunked"), true),
            (Some("gzip, chunked"), true),
            (Some("x-chunked"), true),
            (Some("notchunked"), false),
            (Some("chunkedx"), false),
        ];
        for (te, keeps) in cases {
            for method in ["GET", "HEAD"] {
                let te_line = te.map_or_else(String::new, |te| format!("TE: {te}\r\n"));
                let request = format!(
                    "{method} /ping HTTP/1.0\r\nConnection: keep-alive\r\n{te_line}\r\n\
                     GET /ping HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n"
                );
                let response = wire(&request).await;
                let (head, _) = response.split_once("\r\n\r\n").unwrap();
                let answered = response.matches("http/1.").count();
                if keeps {
                    assert!(
                        head.contains("\r\nconnection: keep-alive\r\nkeep-alive: timeout=5"),
                        "{request}: {response}"
                    );
                    assert_eq!(answered, 2, "{request}: {response}");
                    assert_eq!(
                        head.contains("\r\ncontent-length: 4"),
                        method == "GET",
                        "{request}: {response}"
                    );
                } else {
                    assert!(
                        head.contains("\r\nconnection: close"),
                        "{request}: {response}"
                    );
                    assert!(!head.contains("content-length"), "{request}: {response}");
                    assert_eq!(answered, 1, "{request}: {response}");
                }
            }
        }
    }

    #[tokio::test]
    async fn an_http_1_0_request_gets_hypers_http_1_0_status_line() {
        // Node writes HTTP/1.1 here; hyper answers an HTTP/1.0 peer in HTTP/1.0 (decision 6
        // item 1). The test notices a change in hyper.
        let response = wire("GET /ping HTTP/1.0\r\n\r\n").await;
        assert!(response.starts_with("http/1.0 200 ok\r\n"), "{response}");
    }

    /// The header names of the first response, as written and in order.
    fn header_names(response: &str) -> Vec<&str> {
        let (head, _) = response.split_once("\r\n\r\n").unwrap();
        head.lines()
            .skip(1)
            .map(|line| line.split_once(':').unwrap().0)
            .collect()
    }

    #[tokio::test]
    async fn headers_are_written_in_nodes_case_and_order() {
        // Measured in mergeable-js-sut:6f55264 (Express 4.18.2). "ETag" rests on hyper's
        // header-case forwarding (connection::etag_case, decision 7 item 1).
        let close = "GET /ping HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";
        let cases: [(&str, &[&str]); 6] = [
            (
                "GET /ping HTTP/1.1\r\nHost: a\r\n\r\n",
                &[
                    "X-Powered-By",
                    "Date",
                    "Connection",
                    "Keep-Alive",
                    "Content-Length",
                ],
            ),
            (
                "GET /nope HTTP/1.1\r\nHost: a\r\n\r\n",
                &[
                    "X-Powered-By",
                    "Content-Security-Policy",
                    "X-Content-Type-Options",
                    "Content-Type",
                    "Content-Length",
                    "Date",
                    "Connection",
                    "Keep-Alive",
                ],
            ),
            (
                "HEAD /ping HTTP/1.1\r\nHost: a\r\n\r\n",
                &["X-Powered-By", "Date", "Connection", "Keep-Alive"],
            ),
            (
                "HEAD /nope HTTP/1.1\r\nHost: a\r\n\r\n",
                &[
                    "X-Powered-By",
                    "Content-Security-Policy",
                    "X-Content-Type-Options",
                    "Content-Type",
                    "Content-Length",
                    "Date",
                    "Connection",
                    "Keep-Alive",
                ],
            ),
            (
                "OPTIONS /ping HTTP/1.1\r\nHost: a\r\n\r\n",
                &[
                    "X-Powered-By",
                    "Allow",
                    "Content-Type",
                    "Content-Length",
                    "ETag",
                    "Date",
                    "Connection",
                    "Keep-Alive",
                ],
            ),
            (
                close,
                &["X-Powered-By", "Date", "Connection", "Content-Length"],
            ),
        ];
        let mut mismatches = Vec::new();
        for (request, names) in cases {
            let response = wire_as_written(format!("{request}{close}")).await;
            if header_names(&response) != names {
                mismatches.push(format!("{request:?}: {:?}", header_names(&response)));
            }
        }
        assert!(mismatches.is_empty(), "{mismatches:#?}");
        // Node's parser answers with "Connection: close" alone; the date and the length are
        // hyper's (decision 4 item 3).
        let response = wire_as_written("FOO /ping HTTP/1.1\r\nHost: a\r\n\r\n").await;
        assert_eq!(
            header_names(&response),
            ["Connection", "Date", "Content-Length"],
            "{response}"
        );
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

    /// A `GET /ping` whose head Node counts as `26 + value` bytes: the target, each header
    /// name and each value without its leading white space.
    fn ping_with_header(
        leading: &str,
        value: usize,
        trailing: &str,
        empty_headers: usize,
    ) -> String {
        format!(
            "GET /ping HTTP/1.1\r\nHost: a\r\n{}X:{leading}{}{trailing}\r\nConnection: close\r\n\r\n",
            "Y:\r\n".repeat(empty_headers),
            "v".repeat(value)
        )
    }

    #[tokio::test]
    async fn heads_over_nodes_header_limit_get_its_431() {
        // Measured in mergeable-js-sut:6f55264: Node 20 answers 431 once the target, the
        // header names and the values (leading white space excluded) reach 16384 bytes.
        const ANSWER: &str =
            "HTTP/1.1 431 Request Header Fields Too Large\r\nConnection: close\r\n\r\n";
        let cases = [
            (ping_with_header("", 16_357, "", 0), false),
            (ping_with_header("", 16_358, "", 0), true),
            (ping_with_header("          ", 16_357, "", 0), false),
            // Node counts the trailing white space and answers 431; httparse drops it before the
            // count, so the port serves the request.
            (ping_with_header("", 16_348, "          ", 0), false),
            (ping_with_header("", 16_357 - 1_997, "", 1_997), false),
            (ping_with_header("", 16_358 - 1_997, "", 1_997), true),
            (ping_with_header("", 100_000, "", 0), true),
            (
                "GET /ping?aaaaaaaaa HTTP/1.1\r\nHost: a\r\nX:".to_owned()
                    + &"v".repeat(16_348)
                    + "\r\nConnection: close\r\n\r\n",
                true,
            ),
        ];
        for (case, (request, rejected)) in cases.into_iter().enumerate() {
            let started = std::time::Instant::now();
            let response = wire_as_written(&request).await;
            let summary = format!("case {case}");
            if rejected {
                assert_eq!(response, ANSWER, "{summary}");
                assert!(
                    started.elapsed() < std::time::Duration::from_millis(500),
                    "{summary}: the connection stayed open"
                );
            } else {
                assert!(
                    response.starts_with("HTTP/1.1 200 OK\r\n"),
                    "{summary}: {response}"
                );
            }
        }
    }

    #[tokio::test]
    async fn absolute_form_targets_count_as_sent() {
        // Measured in mergeable-js-sut:6f55264: Node counts the target as sent, scheme and host
        // included; at one byte under the limit it answers (302 for `http://a`, 200 otherwise).
        // `http` reads a target without a path as `/`, so the port counts `http://a` one byte
        // longer than Node and answers 431 one byte earlier.
        for target in ["http://a/ping", "http://a", "HTTP://a/ping"] {
            let counted = if target == "http://a" {
                9
            } else {
                target.len()
            };
            let value = 16_384 - 21 - counted;
            for (value, rejected) in [(value - 1, false), (value, true)] {
                let response = wire_as_written(format!(
                    "GET {target} HTTP/1.1\r\nHost: a\r\nX:{}\r\nConnection: close\r\n\r\n",
                    "v".repeat(value)
                ))
                .await;
                assert_eq!(
                    response.starts_with("HTTP/1.1 431 "),
                    rejected,
                    "{target} {value}: {}",
                    &response[..response.len().min(40)]
                );
            }
        }
    }

    #[tokio::test]
    async fn heads_with_more_than_2000_headers_get_hypers_431() {
        // Node keeps the first 2000 headers and ignores the rest; hyper answers 431 with its
        // own headers.
        let response = wire_as_written(ping_with_header("", 1, "", 1_998)).await;
        assert!(
            response.starts_with("HTTP/1.1 431 Request Header Fields Too Large\r\n"),
            "{response}"
        );
        let response = wire_as_written(ping_with_header("", 1, "", 1_997)).await;
        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
    }

    #[tokio::test]
    async fn the_parser_checks_come_before_the_header_limit_like_node() {
        let response = wire(format!(
            "FOO /ping HTTP/1.1\r\nHost: a\r\nX: {}\r\n\r\n",
            "v".repeat(20_000)
        ))
        .await;
        assert!(
            response.starts_with("http/1.1 400 bad request\r\n"),
            "{response}"
        );
    }

    async fn connect_app() -> tokio::net::TcpStream {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { crate::connection::serve(listener, router(state())).await });
        tokio::net::TcpStream::connect(address).await.unwrap()
    }

    /// What the server sends within `wait`, without closing the connection.
    async fn read_for(stream: &mut tokio::net::TcpStream, wait: std::time::Duration) -> String {
        use tokio::io::AsyncReadExt as _;

        let mut seen = Vec::new();
        let mut chunk = [0; 1024];
        let deadline = tokio::time::Instant::now() + wait;
        while let Ok(Ok(read)) = tokio::time::timeout_at(deadline, stream.read(&mut chunk)).await {
            if read == 0 {
                break;
            }
            seen.extend_from_slice(&chunk[..read]);
        }
        String::from_utf8(seen).unwrap()
    }

    #[tokio::test]
    async fn expect_100_continue_is_answered_before_the_response_like_node() {
        use tokio::io::AsyncWriteExt as _;

        // Measured in mergeable-js-sut:6f55264: 100 Continue at once, Express's 404 once the
        // body has arrived (finalhandler waits for the request to end).
        for expect in ["100-continue", "100-Continue"] {
            let mut stream = connect_app().await;
            stream
                .write_all(
                    format!(
                        "POST /ping HTTP/1.1\r\nHost: a\r\nExpect: {expect}\r\n\
                         Content-Length: 2\r\nConnection: close\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            let interim = read_for(&mut stream, std::time::Duration::from_millis(400)).await;
            assert_eq!(interim, "HTTP/1.1 100 Continue\r\n\r\n", "{expect}");
            stream.write_all(b"{}").await.unwrap();
            let response = read_for(&mut stream, std::time::Duration::from_secs(1)).await;
            assert!(
                response.starts_with("HTTP/1.1 404 Not Found\r\n"),
                "{expect}: {response}"
            );
        }
    }

    #[tokio::test]
    async fn express_404_waits_for_the_request_body_like_finalhandler() {
        use tokio::io::AsyncWriteExt as _;

        let mut stream = connect_app().await;
        stream
            .write_all(b"POST /nope HTTP/1.1\r\nHost: a\r\nContent-Length: 4\r\nConnection: close\r\n\r\n{}")
            .await
            .unwrap();
        let early = read_for(&mut stream, std::time::Duration::from_millis(300)).await;
        assert_eq!(early, "");
        stream.write_all(b"{}").await.unwrap();
        let response = read_for(&mut stream, std::time::Duration::from_secs(1)).await;
        assert!(
            response.starts_with("HTTP/1.1 404 Not Found\r\n"),
            "{response}"
        );
        assert!(response.contains("Cannot POST /nope"), "{response}");
        // Probot's Unknown route answers at once (measured).
        let mut stream = connect_app().await;
        stream
            .write_all(b"PUT /api/github/webhooks HTTP/1.1\r\nHost: a\r\nContent-Length: 4\r\nConnection: close\r\n\r\n{}")
            .await
            .unwrap();
        let early = read_for(&mut stream, std::time::Duration::from_millis(300)).await;
        assert!(early.starts_with("HTTP/1.1 404 Not Found\r\n"), "{early}");
    }

    #[tokio::test]
    async fn other_expectations_get_nodes_417() {
        // Measured in mergeable-js-sut:6f55264: Node's server answers an HTTP/1.1 request whose
        // Expect does not name 100-continue with writeHead(417) and end(), before Express.
        let ping = "GET /ping HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";
        for request in [
            "GET /ping HTTP/1.1\r\nHost: a\r\nExpect: foo\r\n\r\n",
            "GET /ping HTTP/1.1\r\nHost: a\r\nExpect: \r\n\r\n",
            "POST /api/github/webhooks HTTP/1.1\r\nHost: a\r\nExpect: foo\r\nContent-Length: 2\r\n\r\n{}",
        ] {
            let response = wire_as_written(format!("{request}{ping}")).await;
            assert_eq!(
                header_names(&response),
                ["Date", "Connection", "Keep-Alive", "Transfer-Encoding"],
                "{request}: {response}"
            );
            assert!(
                response.starts_with("HTTP/1.1 417 Expectation Failed\r\n"),
                "{request}: {response}"
            );
            let (_, rest) = response.split_once("\r\n\r\n").unwrap();
            assert!(
                rest.starts_with("0\r\n\r\nHTTP/1.1 200 OK\r\n"),
                "{request}: {response}"
            );
            assert!(rest.ends_with("\r\n\r\nPONG"), "{request}: {response}");
        }
        let response = wire_as_written(format!(
            "HEAD /ping HTTP/1.1\r\nHost: a\r\nExpect: foo\r\n\r\n{ping}"
        ))
        .await;
        assert_eq!(
            header_names(&response),
            ["Date", "Connection", "Keep-Alive"],
            "{response}"
        );
        assert!(
            response.contains("\r\n\r\nHTTP/1.1 200 OK\r\n"),
            "{response}"
        );
        // Node checks expectations on HTTP/1.1 only.
        let response = wire_as_written("GET /ping HTTP/1.0\r\nExpect: foo\r\n\r\n").await;
        assert!(response.ends_with("\r\n\r\nPONG"), "{response}");
    }

    /// A signed-looking delivery head for the webhook route, its 2-byte body not yet sent.
    fn webhook_head(expect: &str) -> String {
        format!(
            "POST /api/github/webhooks HTTP/1.1\r\nHost: a\r\ncontent-type: application/json\r\n\
             x-github-event: ping\r\nx-github-delivery: d\r\nx-hub-signature-256: sha256=00\r\n\
             {expect}Content-Length: 2\r\nConnection: close\r\n\r\n"
        )
    }

    #[tokio::test]
    async fn every_expectation_node_continues_gets_one_100_continue() {
        use tokio::io::AsyncWriteExt as _;

        // Node writes 100 Continue for any Expect matching /(?:^|\W)100-continue(?:$|\W)/i
        // (repeated headers joined), with or without a body. hyper continues only an Expect
        // whose last value is exactly 100-continue on a request with a body; the port writes
        // the others itself.
        for expect in [
            "Expect: 100-continue\r\n",
            "Expect: x, 100-continue\r\n",
            "Expect: 100-continue\r\nExpect: x\r\n",
        ] {
            let mut stream = connect_app().await;
            stream
                .write_all(webhook_head(expect).as_bytes())
                .await
                .unwrap();
            let interim = read_for(&mut stream, std::time::Duration::from_millis(300)).await;
            assert_eq!(interim, "HTTP/1.1 100 Continue\r\n\r\n", "{expect}");
            stream.write_all(b"{}").await.unwrap();
            let response = read_for(&mut stream, std::time::Duration::from_secs(1)).await;
            assert!(
                response.starts_with("HTTP/1.1 400 Bad Request\r\n"),
                "{expect}: {response}"
            );
        }
        let response = wire_as_written(
            "GET /ping HTTP/1.1\r\nHost: a\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(
            response.starts_with("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\n"),
            "{response}"
        );
        assert_eq!(response.matches("100 Continue").count(), 1, "{response}");
    }

    #[tokio::test]
    async fn webhook_answers_are_written_like_node() {
        // Measured in mergeable-js-sut:6f55264 with raw sockets.
        let ping = "GET /ping HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";
        let unsupported = "{\"error\":\"Unsupported \\\"Content-Type\\\" header value. Must be \\\"application/json\\\"\"}";
        let response = wire_as_written(format!(
            "POST /api/github/webhooks HTTP/1.1\r\nHost: a\r\ncontent-type: text/plain\r\nContent-Length: 2\r\n\r\n{{}}{ping}"
        ))
        .await;
        assert!(
            response.starts_with("HTTP/1.1 415 Unsupported Media Type\r\n"),
            "{response}"
        );
        assert_eq!(
            header_names(&response),
            [
                "X-Powered-By",
                "content-type",
                "accept",
                "Date",
                "Connection",
                "Keep-Alive",
                "Transfer-Encoding"
            ],
            "{response}"
        );
        // Node writes the chunk size in lower-case hex (53 has no letter); hyper in upper case.
        let (_, body) = response.split_once("\r\n\r\n").unwrap();
        assert!(
            body.starts_with(&format!(
                "53\r\n{unsupported}\r\n0\r\n\r\nHTTP/1.1 200 OK\r\n"
            )),
            "{response}"
        );
    }

    #[tokio::test]
    async fn webhook_answers_after_write_head_are_framed_like_node() {
        let ping = "GET /ping HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";
        let unsupported = "{\"error\":\"Unsupported \\\"Content-Type\\\" header value. Must be \\\"application/json\\\"\"}";
        let missing = "{\"error\":\"Required headers missing: x-github-event, x-hub-signature-256, x-github-delivery\"}";
        let response = wire_as_written(
            "POST /api/github/webhooks HTTP/1.1\r\nHost: a\r\ncontent-type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
        )
        .await;
        let (_, body) = response.split_once("\r\n\r\n").unwrap();
        assert_eq!(body, format!("5C\r\n{missing}\r\n0\r\n\r\n"), "Node: 5c");
        // HTTP/1.0 without TE: no length, delimited by the close.
        let response = wire_as_written(
            "POST /api/github/webhooks HTTP/1.0\r\ncontent-type: application/json\r\nContent-Length: 2\r\n\r\n{}",
        )
        .await;
        assert_eq!(
            header_names(&response),
            ["X-Powered-By", "content-type", "Date", "Connection"],
            "{response}"
        );
        assert!(
            response.ends_with(&format!("\r\nConnection: close\r\n\r\n{missing}")),
            "{response}"
        );
        // HTTP/1.0 with TE naming chunked: Node sends chunked and keeps the connection; hyper
        // sends no chunked encoding to HTTP/1.0, so the port sends the length.
        let response = wire_as_written(format!(
            "POST /api/github/webhooks HTTP/1.0\r\nConnection: keep-alive\r\nTE: chunked\r\ncontent-type: text/plain\r\nContent-Length: 2\r\n\r\n{{}}{ping}"
        ))
        .await;
        assert_eq!(
            header_names(&response),
            [
                "X-Powered-By",
                "content-type",
                "accept",
                "Date",
                "Connection",
                "Keep-Alive",
                "Content-Length"
            ],
            "{response}"
        );
        assert!(
            response.contains(&format!("\r\n\r\n{unsupported}HTTP/1.1 200 OK\r\n")),
            "{response}"
        );
    }

    #[tokio::test]
    async fn webhook_answers_to_head_bad_urls_and_deliveries_are_written_like_node() {
        let ping = "GET /ping HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";
        // HEAD: neither length nor chunked encoding, and the connection stays usable.
        let response = wire_as_written(format!(
            "HEAD /api/github/webhooks HTTP/1.1\r\nHost: a\r\n\r\n{ping}"
        ))
        .await;
        assert!(
            response.starts_with("HTTP/1.1 404 Not Found\r\n"),
            "{response}"
        );
        assert_eq!(
            header_names(&response),
            [
                "X-Powered-By",
                "content-type",
                "Date",
                "Connection",
                "Keep-Alive"
            ],
            "{response}"
        );
        assert!(
            response.contains("\r\n\r\nHTTP/1.1 200 OK\r\n"),
            "{response}"
        );
        // 422 for a URL new URL() rejects.
        let response =
            wire_as_written("GET // HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").await;
        assert!(
            response.starts_with("HTTP/1.1 422 Unprocessable Entity\r\n"),
            "{response}"
        );
        assert_eq!(
            header_names(&response),
            [
                "X-Powered-By",
                "content-type",
                "Date",
                "Connection",
                "Transfer-Encoding"
            ],
            "{response}"
        );
        // An accepted delivery: res.end("ok\n").
        let body = r#"{"zen":"z"}"#;
        let signature = harness::webhook::sign(body.as_bytes(), "development");
        let response = wire_as_written(format!(
            "POST /api/github/webhooks HTTP/1.1\r\nHost: a\r\ncontent-type: application/json\r\n\
             x-github-event: ping\r\nx-github-delivery: d\r\nx-hub-signature-256: {signature}\r\n\
             Content-Length: {}\r\n\r\n{body}{ping}",
            body.len()
        ))
        .await;
        assert_eq!(
            header_names(&response),
            [
                "X-Powered-By",
                "Date",
                "Connection",
                "Keep-Alive",
                "Content-Length"
            ],
            "{response}"
        );
        assert!(
            response.contains("\r\nContent-Length: 3\r\n\r\nok\nHTTP/1.1 200 OK\r\n"),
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
}
