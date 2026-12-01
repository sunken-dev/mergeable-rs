//! Probot's webhook endpoint.
//!
//! Probot 13 mounts `@octokit/webhooks` 12.1.2's `createNodeMiddleware` with the configured
//! path ahead of every route of its Express app (`probot/lib/server/server.js`). Read in
//! mergeable-js-sut:6f55264 (`middleware/node/middleware.js`, `get-missing-headers.js`,
//! `get-payload.js`, `verify-and-receive.js`, `event-handler/receive.js` and
//! `@octokit/webhooks-methods` 4.1.0 `verify`), it answers in this order:
//!
//! 1. a request URL that `new URL(url, "http://localhost")` rejects: 422;
//! 2. a pathname other than the webhook path: the next route;
//! 3. a method other than `POST`: 404 `Unknown route`;
//! 4. a `content-type` that does not start with `application/json`: 415;
//! 5. a missing `x-github-event`, `x-hub-signature-256` or `x-github-delivery` (present but
//!    empty counts as given): 400 naming the missing ones;
//! 6. after reading the whole body, without a size limit: a signature that does not match, an
//!    empty body or an empty signature: 400; a body that is not JSON: 400 (nesting is not
//!    limited, as in `JSON.parse`; see [`Json`]);
//! 7. an empty event name or a payload JavaScript reads as false (`null`, `false`, `0`,
//!    `""`): 500;
//! 8. the dispatch: `ok\n` or the handler error.
//!
//! When the steps from 6 on take more than 9 s, the answer is 202 `still processing\n` and the
//! delivery is still verified and dispatched.
//!
//! Header values read as Node reads them: as Latin-1 text, a repeated header joined with `, `,
//! except `content-type`, of which Node keeps the first. The body is read as UTF-8 with U+FFFD
//! for invalid bytes (`Buffer.toString("utf8")`), and the signature is checked over that text:
//! for valid UTF-8 these are the raw bytes.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, HeaderValue, Method, Request, Response, StatusCode, Uri};
use futures_util::future::BoxFuture;
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use sha2::Sha256;

use mergeable_core::json::Json;

use crate::config::Config;
use crate::connection::{ImplicitLength, WriteHead};

/// A verified webhook delivery.
#[derive(Debug)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "event handlers read the delivery; NoHandlers reads none of it"
    )
)]
pub struct Delivery {
    /// `x-github-delivery`.
    pub id: String,
    /// `x-github-event`.
    pub event: String,
    /// The parsed body, of any depth.
    pub payload: Json,
}

/// A failed dispatch; the endpoint answers `{"error": "<name>: <message>"}` with `status`, or
/// with 500 when there is none, as the middleware renders a handler error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{name}: {message}")]
pub struct HandlerError {
    /// The JavaScript error name, such as `Error` or `HttpError`.
    pub name: String,
    /// The error message.
    pub message: String,
    /// The error's `status`.
    pub status: Option<u16>,
}

/// Hands verified deliveries to the event handlers.
pub trait Dispatch: Send + Sync {
    /// Runs the handlers of `delivery` to their end.
    fn dispatch(&self, delivery: Delivery) -> BoxFuture<'_, Result<(), HandlerError>>;
}

/// Accepts every delivery and runs nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoHandlers;

impl Dispatch for NoHandlers {
    fn dispatch(&self, _: Delivery) -> BoxFuture<'_, Result<(), HandlerError>> {
        Box::pin(async { Ok(()) })
    }
}

/// What the endpoint needs.
#[derive(Clone)]
pub struct Webhooks {
    /// The configured webhook path.
    pub path: String,
    /// The webhook secret.
    pub secret: String,
    /// The handlers.
    pub dispatch: Arc<dyn Dispatch>,
    /// When the answer turns into 202 `still processing`.
    pub still_processing_after: Duration,
}

impl Webhooks {
    /// The endpoint for the configured path and secret, with the middleware's 9 s timer.
    pub fn new(config: &Config, dispatch: Arc<dyn Dispatch>) -> Self {
        Self {
            path: config.webhook_path.clone(),
            secret: config.webhook_secret.clone(),
            dispatch,
            still_processing_after: STILL_PROCESSING_AFTER,
        }
    }
}

/// The middleware's timer (`setTimeout(..., 9e3)`).
pub const STILL_PROCESSING_AFTER: Duration = Duration::from_secs(9);

const EVENT: &str = "x-github-event";
const SIGNATURE: &str = "x-hub-signature-256";
const DELIVERY: &str = "x-github-delivery";

/// The middleware's answer to `request`, or that of `next`, the routes after it.
pub async fn handle(
    webhooks: &Webhooks,
    request: Request<Body>,
    next: impl AsyncFnOnce(Request<Body>) -> Response<Body>,
) -> Response<Body> {
    let url = request_url(request.uri());
    let Some(pathname) = pathname(&url) else {
        return write_head(
            StatusCode::UNPROCESSABLE_ENTITY,
            &[],
            &format!("Request URL could not be parsed: {url}"),
        );
    };
    if pathname != webhooks.path {
        return next(request).await;
    }
    if request.method() != Method::POST {
        return write_head(
            StatusCode::NOT_FOUND,
            &[],
            &format!("Unknown route: {} {url}", request.method()),
        );
    }
    let headers = request.headers();
    let json = headers
        .get(CONTENT_TYPE)
        .is_some_and(|value| value.as_bytes().starts_with(b"application/json"));
    if !json {
        return write_head(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            &[("accept", "application/json")],
            "Unsupported \"Content-Type\" header value. Must be \"application/json\"",
        );
    }
    let missing: Vec<&str> = [EVENT, SIGNATURE, DELIVERY]
        .into_iter()
        .filter(|name| !headers.contains_key(*name))
        .collect();
    if !missing.is_empty() {
        return write_head(
            StatusCode::BAD_REQUEST,
            &[],
            &format!("Required headers missing: {}", missing.join(", ")),
        );
    }
    let event = header_text(headers, EVENT);
    let signature = header_text(headers, SIGNATURE);
    let id = header_text(headers, DELIVERY);
    let secret = webhooks.secret.clone();
    let dispatch = Arc::clone(&webhooks.dispatch);
    let body = request.into_body();
    // A task of its own, so that the delivery is still handled after a 202.
    let mut receiving = tokio::spawn(async move {
        receive(&secret, dispatch.as_ref(), body, event, signature, id).await
    });
    tokio::select! {
        received = &mut receiving => match received {
            Ok(Ok(())) => end(StatusCode::OK, "ok\n"),
            Ok(Err(error)) => error_answer(&error),
            Err(error) => match error.try_into_panic() {
                Ok(panic) => std::panic::resume_unwind(panic),
                Err(_) => error_answer(&Failure::Aborted),
            },
        },
        () = tokio::time::sleep(webhooks.still_processing_after) => {
            end(StatusCode::ACCEPTED, "still processing\n")
        }
    }
}

/// Node's `request.url`: the request target as sent.
fn request_url(uri: &Uri) -> String {
    if uri.scheme().is_some() {
        uri.to_string()
    } else {
        uri.path_and_query().map_or_else(
            || uri.path().to_owned(),
            |target| target.as_str().to_owned(),
        )
    }
}

/// `new URL(url, "http://localhost").pathname`.
fn pathname(url: &str) -> Option<String> {
    let base = url::Url::parse("http://localhost").ok()?;
    base.join(url).ok().map(|url| url.path().to_owned())
}

/// The value of a header as Node's `request.headers` holds it.
fn header_text(headers: &HeaderMap, name: &str) -> String {
    let values: Vec<String> = headers.get_all(name).iter().map(latin1).collect();
    values.join(", ")
}

fn latin1(value: &HeaderValue) -> String {
    value.as_bytes().iter().copied().map(char::from).collect()
}

/// What can go wrong between reading the body and the dispatch.
#[derive(Debug)]
enum Failure {
    Aborted,
    SignatureMismatch,
    InvalidJson,
    NoEventName,
    NoPayload,
    PayloadNotAnObject,
    Handler(HandlerError),
}

async fn receive(
    secret: &str,
    dispatch: &dyn Dispatch,
    body: Body,
    event: String,
    signature: String,
    id: String,
) -> Result<(), Failure> {
    let bytes = axum::body::to_bytes(body, usize::MAX)
        .await
        .map_err(|_| Failure::Aborted)?;
    let payload = String::from_utf8_lossy(&bytes);
    if !verify(secret, &payload, &signature) {
        return Err(Failure::SignatureMismatch);
    }
    let payload = Json::parse(&payload).map_err(|_| Failure::InvalidJson)?;
    if event.is_empty() {
        return Err(Failure::NoEventName);
    }
    if is_falsy(&payload) {
        return Err(Failure::NoPayload);
    }
    if !(payload.is_object() || payload.is_array()) {
        return Err(Failure::PayloadNotAnObject);
    }
    dispatch
        .dispatch(Delivery { id, event, payload })
        .await
        .map_err(Failure::Handler)
}

/// JavaScript's `!value` for a parsed JSON value.
fn is_falsy(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => true,
        serde_json::Value::Bool(value) => !value,
        serde_json::Value::Number(number) => number.as_f64() == Some(0.0),
        serde_json::Value::String(text) => text.is_empty(),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => false,
    }
}

/// `@octokit/webhooks-methods` 4.1.0 `verify`: an empty payload or signature never matches;
/// a signature without the `sha256=` prefix is compared as HMAC-SHA1 (`getAlgorithm`); the
/// match is on the whole `<algorithm>=<lower-case hex>` text, here as the decoded MAC compared
/// in constant time.
fn verify(secret: &str, payload: &str, signature: &str) -> bool {
    if payload.is_empty() || signature.is_empty() {
        return false;
    }
    if let Some(hex) = signature.strip_prefix("sha256=") {
        matches::<Hmac<Sha256>>(secret, payload, hex)
    } else if let Some(hex) = signature.strip_prefix("sha1=") {
        matches::<Hmac<Sha1>>(secret, payload, hex)
    } else {
        false
    }
}

fn matches<M: Mac + KeyInit>(secret: &str, payload: &str, hex: &str) -> bool {
    let Some(tag) = lower_hex(hex) else {
        return false;
    };
    let Ok(mut mac) = <M as KeyInit>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(payload.as_bytes());
    mac.verify_slice(&tag).is_ok()
}

/// The bytes of a lower-case hex text, as `digest("hex")` writes them.
fn lower_hex(hex: &str) -> Option<Vec<u8>> {
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let bytes = hex.as_bytes();
    let (pairs, []) = bytes.as_chunks::<2>() else {
        return None;
    };
    pairs
        .iter()
        .map(|&[high, low]| Some(digit(high)? << 4 | digit(low)?))
        .collect()
}

/// The middleware's error answer: `statusCode` from the error, `end(JSON.stringify(...))`.
fn error_answer(failure: &Failure) -> Response<Body> {
    let (status, name, message) = match failure {
        Failure::Aborted => (None, "Error", "aborted"),
        Failure::SignatureMismatch => (
            Some(400),
            "Error",
            "[@octokit/webhooks] signature does not match event payload and secret",
        ),
        Failure::InvalidJson => (Some(400), "SyntaxError", "Invalid JSON"),
        Failure::NoEventName => (None, "Error", "Event name not passed"),
        Failure::NoPayload => (None, "Error", "Event payload not passed"),
        // JavaScript's `"action" in payload` throws for these and the middleware's own catch
        // block fails on the thrown error, which ends the Node process (decision 2). The port
        // answers what the middleware writes for an error it cannot describe
        // (docs/migration/proposals/webhook-http-edges.md, item 7).
        Failure::PayloadNotAnObject => (None, "Error", ""),
        Failure::Handler(error) => (error.status, error.name.as_str(), error.message.as_str()),
    };
    let status = status
        .and_then(|status| StatusCode::from_u16(status).ok())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let error = if message.is_empty() {
        "Error: An Unspecified error occurred".to_owned()
    } else {
        format!("{name}: {message}")
    };
    end(status, &serde_json::json!({ "error": error }).to_string())
}

/// `response.statusCode = status; response.end(body)`.
fn end(status: StatusCode, body: &str) -> Response<Body> {
    let mut response = Response::new(Body::from(body.to_owned()));
    *response.status_mut() = status;
    response.extensions_mut().insert(ImplicitLength);
    response
}

/// `response.writeHead(status, {"content-type": "application/json", ...})` and
/// `response.end(JSON.stringify({error}))`.
fn write_head(
    status: StatusCode,
    more: &[(&'static str, &'static str)],
    error: &str,
) -> Response<Body> {
    let body = serde_json::json!({ "error": error }).to_string();
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    for &(name, value) in more {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response.extensions_mut().insert(WriteHead);
    response
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::Duration;

    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use futures_util::future::BoxFuture;
    use mergeable_core::clock::SystemClock;
    use tower::ServiceExt as _;

    use super::{Delivery, Dispatch, HandlerError, NoHandlers, Webhooks};
    use crate::app::{AppState, router};
    use crate::config::Config;

    const SECRET: &str = "s3cret";
    const PING: &str = r#"{"zen":"Keep it logically awesome.","hook_id":1}"#;

    /// What a test reads of a dispatched delivery.
    #[derive(Debug, Clone, PartialEq)]
    struct Recorded {
        id: String,
        event: String,
        payload: serde_json::Value,
    }

    /// Records the deliveries it gets and answers with `result`.
    struct Recorder {
        deliveries: Mutex<Vec<Recorded>>,
        result: Result<(), HandlerError>,
        delay: Duration,
    }

    impl Recorder {
        fn new(result: Result<(), HandlerError>) -> Arc<Self> {
            Arc::new(Self {
                deliveries: Mutex::new(Vec::new()),
                result,
                delay: Duration::ZERO,
            })
        }

        fn deliveries(&self) -> Vec<Recorded> {
            self.deliveries
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    impl Dispatch for Recorder {
        fn dispatch(&self, delivery: Delivery) -> BoxFuture<'_, Result<(), HandlerError>> {
            Box::pin(async move {
                tokio::time::sleep(self.delay).await;
                self.deliveries
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(Recorded {
                        id: delivery.id.clone(),
                        event: delivery.event.clone(),
                        payload: (*delivery.payload).clone(),
                    });
                self.result.clone()
            })
        }
    }

    fn config(extra: &[(&str, &str)]) -> Config {
        let pem = harness::keys::test_private_key_pem().unwrap().to_owned();
        let extra: Vec<(String, String)> = extra
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        Config::from_env(|name| match name {
            "APP_ID" => Some("1".to_owned()),
            "PRIVATE_KEY" => Some(pem.clone()),
            "WEBHOOK_SECRET" => Some(SECRET.to_owned()),
            _ => extra
                .iter()
                .find(|(set, _)| set == name)
                .map(|(_, value)| value.clone()),
        })
        .unwrap()
    }

    fn state_with(
        config: Config,
        dispatch: Arc<dyn Dispatch>,
        still_processing: Duration,
    ) -> AppState {
        let config = Arc::new(config);
        let webhooks = Arc::new(Webhooks {
            still_processing_after: still_processing,
            ..Webhooks::new(&config, dispatch)
        });
        AppState::new(config, Arc::new(SystemClock), webhooks).unwrap()
    }

    fn sign(body: &[u8]) -> String {
        harness::webhook::sign(body, SECRET)
    }

    /// A signed ping with the given extra headers (name, value), in order.
    fn ping(extra: &[(&str, &str)]) -> Request<Body> {
        delivery("ping", PING.as_bytes(), extra)
    }

    fn delivery(event: &str, body: &[u8], extra: &[(&str, &str)]) -> Request<Body> {
        let mut request = Request::post("/api/github/webhooks")
            .header("content-type", "application/json")
            .header("x-github-event", event)
            .header("x-github-delivery", "72d3162e-cc78-11e3-81ab-4c9367dc0958");
        for (name, value) in extra {
            request = request.header(*name, *value);
        }
        if !extra
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("x-hub-signature-256"))
        {
            request = request.header("x-hub-signature-256", sign(body));
        }
        request.body(Body::from(body.to_vec())).unwrap()
    }

    async fn answer_with(state: AppState, request: Request<Body>) -> (StatusCode, String) {
        let response = router(state).oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    async fn answer(request: Request<Body>) -> (StatusCode, String) {
        answer_with(
            state_with(
                config(&[]),
                Arc::new(NoHandlers),
                super::STILL_PROCESSING_AFTER,
            ),
            request,
        )
        .await
    }

    /// The scenario's HTTP call as the harness makes it, and the golden's status and body.
    fn golden(name: &str) -> (Request<Body>, (StatusCode, String)) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../harness/scenarios/runtime/webhook")
            .join(format!("{name}.yml"));
        let scenario = harness::scenario::load(&path).unwrap();
        let call = &scenario.http[0];
        let expected = &scenario.expected.as_ref().unwrap().http[0];
        let (headers, body) = harness::run::http_call_parts(call, SECRET);
        let mut request = Request::builder()
            .method(call.method.as_str())
            .uri(&call.path);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let status = StatusCode::from_u16(expected.status).unwrap();
        (
            request.body(Body::from(body)).unwrap(),
            (status, expected.body.clone()),
        )
    }

    async fn answers_like_its_golden(name: &str) {
        let (request, expected) = golden(name);
        assert_eq!(answer(request).await, expected, "{name}");
    }

    #[tokio::test]
    async fn empty_body_signed() {
        answers_like_its_golden("empty_body_signed").await;
    }

    #[tokio::test]
    async fn get_not_routed() {
        answers_like_its_golden("get_not_routed").await;
    }

    #[tokio::test]
    async fn malformed_json_signed() {
        answers_like_its_golden("malformed_json_signed").await;
    }

    #[tokio::test]
    async fn missing_delivery_header_rejected() {
        answers_like_its_golden("missing_delivery_header_rejected").await;
    }

    #[tokio::test]
    async fn missing_event_header_rejected() {
        answers_like_its_golden("missing_event_header_rejected").await;
    }

    #[tokio::test]
    async fn non_json_content_type() {
        answers_like_its_golden("non_json_content_type").await;
    }

    #[tokio::test]
    async fn put_not_routed() {
        answers_like_its_golden("put_not_routed").await;
    }

    #[tokio::test]
    async fn signature_without_scheme_rejected() {
        answers_like_its_golden("signature_without_scheme_rejected").await;
    }

    #[tokio::test]
    async fn signed_ping_accepted() {
        answers_like_its_golden("signed_ping_accepted").await;
    }

    #[tokio::test]
    async fn unknown_event_accepted() {
        answers_like_its_golden("unknown_event_accepted").await;
    }

    #[tokio::test]
    async fn unsigned_delivery_rejected() {
        answers_like_its_golden("unsigned_delivery_rejected").await;
    }

    #[tokio::test]
    async fn wrong_path_not_found() {
        answers_like_its_golden("wrong_path_not_found").await;
    }

    #[tokio::test]
    async fn wrong_signature_rejected() {
        answers_like_its_golden("wrong_signature_rejected").await;
    }

    #[tokio::test]
    async fn duplicate_signature_header_answers_like_probot() {
        answers_like_its_golden("duplicate_signature_header").await;
    }

    #[tokio::test]
    async fn oversized_body_answers_like_probot() {
        answers_like_its_golden("oversized_body").await;
    }

    #[tokio::test]
    async fn webhook_proxy_url_inert_pass() {
        // The variable is read by nothing: a delivery is handled as without it.
        let recorder = Recorder::new(Ok(()));
        let state = state_with(
            config(&[("WEBHOOK_PROXY_URL", "http://proxy.invalid/mergeable")]),
            recorder.clone(),
            super::STILL_PROCESSING_AFTER,
        );
        let answer = answer_with(state, ping(&[])).await;
        assert_eq!(answer, (StatusCode::OK, "ok\n".to_owned()));
        assert_eq!(recorder.deliveries().len(), 1);
    }

    #[tokio::test]
    async fn mixed_case_headers_are_accepted() {
        let body = PING.as_bytes();
        let request = Request::post("/api/github/webhooks")
            .header("Content-Type", "application/json")
            .header("X-GitHub-Event", "ping")
            .header("X-GitHub-Delivery", "d1")
            .header("X-Hub-Signature-256", sign(body))
            .body(Body::from(body))
            .unwrap();
        assert_eq!(answer(request).await, (StatusCode::OK, "ok\n".to_owned()));
    }

    #[tokio::test]
    async fn signature_is_checked_on_raw_bytes() {
        // Non-ASCII text and keys in an order serde_json would not write: a check on
        // re-serialized JSON would fail.
        let body = r#"{"zen":"Grüße, 😀","b":1,"a":{"z":true,"y":null}}"#.as_bytes();
        let recorder = Recorder::new(Ok(()));
        let state = state_with(config(&[]), recorder.clone(), super::STILL_PROCESSING_AFTER);
        let answer = answer_with(state, delivery("ping", body, &[])).await;
        assert_eq!(answer, (StatusCode::OK, "ok\n".to_owned()));
        let deliveries = recorder.deliveries();
        assert_eq!(deliveries[0].payload["zen"], "Grüße, 😀");
    }

    #[tokio::test]
    async fn invalid_utf8_is_signed_as_nodes_replacement_text() {
        // Measured in mergeable-js-sut:6f55264: Node reads the body as UTF-8 text with U+FFFD
        // for invalid bytes and verifies the signature over that text.
        let body = b"{\"a\":\"\xff\"}";
        let over_text = "{\"a\":\"\u{fffd}\"}";
        let request = delivery(
            "ping",
            body,
            &[("x-hub-signature-256", &sign(over_text.as_bytes()))],
        );
        assert_eq!(answer(request).await, (StatusCode::OK, "ok\n".to_owned()));
        let request = delivery("ping", body, &[("x-hub-signature-256", &sign(body))]);
        assert_eq!(answer(request).await.0, StatusCode::BAD_REQUEST);
    }

    #[test]
    fn invalid_utf8_reads_like_nodes_buffer_to_string() {
        // Buffer.from(hex, "hex").toString("utf8") in mergeable-js-sut:6f55264.
        for (bytes, text) in [
            (&b"\xf0\x9f\x98"[..], "\u{fffd}"),
            (b"\xed\xa0\x80", "\u{fffd}\u{fffd}\u{fffd}"),
            (b"\xc0\x80", "\u{fffd}\u{fffd}"),
            (b"\xff", "\u{fffd}"),
            (b"\xe2\x82", "\u{fffd}"),
            (b"\xf4\x90\x80\x80", "\u{fffd}\u{fffd}\u{fffd}\u{fffd}"),
            (b"a\xe2\x82\xacb", "a\u{20ac}b"),
            (b"\xf8\x88\x80\x80", "\u{fffd}\u{fffd}\u{fffd}\u{fffd}"),
        ] {
            assert_eq!(String::from_utf8_lossy(bytes), text, "{bytes:?}");
        }
    }

    #[tokio::test]
    async fn signatures_are_compared_like_webhooks_methods() {
        let body = PING.as_bytes();
        let sha256 = sign(body);
        let sha1 = {
            use std::fmt::Write as _;

            use hmac::{KeyInit, Mac};

            let mut mac = hmac::Hmac::<sha1::Sha1>::new_from_slice(SECRET.as_bytes()).unwrap();
            mac.update(body);
            mac.finalize()
                .into_bytes()
                .iter()
                .fold("sha1=".to_owned(), |mut text, byte| {
                    let _ = write!(text, "{byte:02x}");
                    text
                })
        };
        let upper = format!("sha256={}", sha256["sha256=".len()..].to_ascii_uppercase());
        let mismatch = "{\"error\":\"Error: [@octokit/webhooks] signature does not match event payload and secret\"}";
        for (signature, accepted) in [
            (sha256.as_str(), true),
            (sha1.as_str(), true),
            (upper.as_str(), false),
            ("", false),
            (&sha256[..sha256.len() - 1], false),
            ("sha512=00", false),
        ] {
            let expected = if accepted {
                (StatusCode::OK, "ok\n".to_owned())
            } else {
                (StatusCode::BAD_REQUEST, mismatch.to_owned())
            };
            let request = delivery("ping", body, &[("x-hub-signature-256", signature)]);
            assert_eq!(answer(request).await, expected, "{signature:?}");
        }
    }

    #[tokio::test]
    async fn repeated_headers_are_joined_like_node() {
        let recorder = Recorder::new(Ok(()));
        let state = state_with(config(&[]), recorder.clone(), super::STILL_PROCESSING_AFTER);
        let request = delivery(
            "ping",
            PING.as_bytes(),
            &[("x-github-event", "star"), ("x-github-delivery", "d2")],
        );
        assert_eq!(answer_with(state, request).await.0, StatusCode::OK);
        let delivery = &recorder.deliveries()[0];
        assert_eq!(delivery.event, "ping, star");
        assert_eq!(delivery.id, "72d3162e-cc78-11e3-81ab-4c9367dc0958, d2");
        // Node keeps the first content-type.
        let request = Request::post("/api/github/webhooks")
            .header("content-type", "text/plain")
            .header("content-type", "application/json")
            .body(Body::from(PING))
            .unwrap();
        assert_eq!(answer(request).await.0, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    #[tokio::test]
    async fn the_delivery_is_dispatched_as_received() {
        let recorder = Recorder::new(Ok(()));
        let state = state_with(config(&[]), recorder.clone(), super::STILL_PROCESSING_AFTER);
        assert_eq!(answer_with(state, ping(&[])).await.0, StatusCode::OK);
        assert_eq!(
            recorder.deliveries(),
            [Recorded {
                id: "72d3162e-cc78-11e3-81ab-4c9367dc0958".to_owned(),
                event: "ping".to_owned(),
                payload: serde_json::from_str(PING).unwrap(),
            }]
        );
    }

    #[tokio::test]
    async fn handler_errors_answer_like_the_middleware() {
        for (error, status, body) in [
            (
                HandlerError {
                    name: "HttpError".to_owned(),
                    message: "Not Found".to_owned(),
                    status: Some(404),
                },
                StatusCode::NOT_FOUND,
                "{\"error\":\"HttpError: Not Found\"}",
            ),
            (
                HandlerError {
                    name: "TypeError".to_owned(),
                    message: "x is undefined".to_owned(),
                    status: None,
                },
                StatusCode::INTERNAL_SERVER_ERROR,
                "{\"error\":\"TypeError: x is undefined\"}",
            ),
            (
                HandlerError {
                    name: "Error".to_owned(),
                    message: String::new(),
                    status: None,
                },
                StatusCode::INTERNAL_SERVER_ERROR,
                "{\"error\":\"Error: An Unspecified error occurred\"}",
            ),
        ] {
            let state = state_with(
                config(&[]),
                Recorder::new(Err(error)),
                super::STILL_PROCESSING_AFTER,
            );
            assert_eq!(
                answer_with(state, ping(&[])).await,
                (status, body.to_owned())
            );
        }
    }

    #[tokio::test]
    async fn payloads_and_event_names_are_checked_like_receive() {
        // Measured in mergeable-js-sut:6f55264.
        let no_payload = "{\"error\":\"Error: Event payload not passed\"}";
        for (event, payload, status, body) in [
            ("ping", "null", 500, no_payload),
            ("ping", "false", 500, no_payload),
            ("ping", "0", 500, no_payload),
            ("ping", "-0.0", 500, no_payload),
            ("ping", "\"\"", 500, no_payload),
            ("ping", "[]", 200, "ok\n"),
            ("ping", "{}", 200, "ok\n"),
            (
                "",
                "{}",
                500,
                "{\"error\":\"Error: Event name not passed\"}",
            ),
            (
                "",
                "null",
                500,
                "{\"error\":\"Error: Event name not passed\"}",
            ),
            ("ping", "{\"a\":1,\"a\":2}", 200, "ok\n"),
            (
                "ping",
                "\u{feff}{}",
                400,
                "{\"error\":\"SyntaxError: Invalid JSON\"}",
            ),
            // Node exits on these (decision 2); the port gives the middleware's answer for an
            // error it cannot describe and dispatches nothing.
            (
                "ping",
                "1",
                500,
                "{\"error\":\"Error: An Unspecified error occurred\"}",
            ),
            (
                "ping",
                "\"x\"",
                500,
                "{\"error\":\"Error: An Unspecified error occurred\"}",
            ),
            (
                "ping",
                "true",
                500,
                "{\"error\":\"Error: An Unspecified error occurred\"}",
            ),
        ] {
            let recorder = Recorder::new(Ok(()));
            let state = state_with(config(&[]), recorder.clone(), super::STILL_PROCESSING_AFTER);
            let answer = answer_with(state, delivery(event, payload.as_bytes(), &[])).await;
            assert_eq!(
                answer,
                (StatusCode::from_u16(status).unwrap(), body.to_owned()),
                "{event:?} {payload:?}"
            );
            assert_eq!(
                recorder.deliveries().len(),
                usize::from(status == 200),
                "{payload}"
            );
        }
    }

    #[tokio::test]
    async fn deep_payloads_are_accepted_like_json_parse() {
        // Measured in mergeable-js-sut:6f55264: Node accepts a signed ping nested 129, 100,000
        // and 5,000,000 arrays deep.
        for depth in [129, 100_000] {
            let payload = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
            let answer = answer(delivery("ping", payload.as_bytes(), &[])).await;
            assert_eq!(answer, (StatusCode::OK, "ok\n".to_owned()), "{depth}");
        }
    }

    #[test]
    fn deep_values_after_a_syntax_error_or_under_a_repeated_name_answer_like_node() {
        // Measured in mergeable-js-sut:6f55264 at depth 100,000: a syntax error after a deep
        // element answers 400, a deep value replaced by a repeated name 200. Run on the 2 MiB
        // stack of tokio's worker threads.
        let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        let cases = [
            (
                format!("[{deep}, x]"),
                (
                    StatusCode::BAD_REQUEST,
                    "{\"error\":\"SyntaxError: Invalid JSON\"}".to_owned(),
                ),
            ),
            (
                format!("{{\"a\":{deep},\"a\":1}}"),
                (StatusCode::OK, "ok\n".to_owned()),
            ),
        ];
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .unwrap();
                for (payload, expected) in cases {
                    let answer =
                        runtime.block_on(answer(delivery("ping", payload.as_bytes(), &[])));
                    assert_eq!(answer, expected, "{}", &payload[payload.len() - 10..]);
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[tokio::test]
    async fn json_that_only_json_parse_accepts_is_invalid() {
        // Decision 8 item 6: JSON.parse accepts these, the port answers 400 without panicking.
        let lone = format!("{{\"a\":\"{}ud800\"}}", '\\');
        for payload in [lone.as_str(), "{\"a\":1e400}"] {
            assert_eq!(
                answer(delivery("ping", payload.as_bytes(), &[])).await,
                (
                    StatusCode::BAD_REQUEST,
                    "{\"error\":\"SyntaxError: Invalid JSON\"}".to_owned()
                ),
                "{payload}"
            );
        }
    }

    #[tokio::test]
    async fn headers_are_checked_in_probots_order() {
        let request = |headers: &[(&str, &str)]| {
            let mut request = Request::post("/api/github/webhooks");
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            request.body(Body::from(PING)).unwrap()
        };
        let all_missing = "{\"error\":\"Required headers missing: x-github-event, x-hub-signature-256, x-github-delivery\"}";
        assert_eq!(
            answer(request(&[("content-type", "application/json")])).await,
            (StatusCode::BAD_REQUEST, all_missing.to_owned())
        );
        // The content type comes first; it must start with application/json, in that case.
        for content_type in [None, Some("Application/json"), Some("text/plain")] {
            let headers: Vec<(&str, &str)> = content_type
                .map(|value| ("content-type", value))
                .into_iter()
                .collect();
            assert_eq!(
                answer(request(&headers)).await.0,
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "{content_type:?}"
            );
        }
        assert_eq!(
            answer(request(&[("content-type", "application/jsonx; charset=x")])).await,
            (StatusCode::BAD_REQUEST, all_missing.to_owned())
        );
        // Present but empty counts as given.
        let request = delivery("ping", PING.as_bytes(), &[]);
        let (mut parts, body) = request.into_parts();
        parts.headers.insert(
            "x-github-delivery",
            axum::http::HeaderValue::from_static(""),
        );
        assert_eq!(
            answer(Request::from_parts(parts, body)).await.0,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn the_path_is_compared_as_new_url_reads_it() {
        // Measured in mergeable-js-sut:6f55264.
        let express_404 = |path: &str| {
            (
                StatusCode::NOT_FOUND,
                format!(
                    "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Error</title>\n</head>\n<body>\n<pre>Cannot POST {path}</pre>\n</body>\n</html>\n"
                ),
            )
        };
        for (path, accepted) in [
            ("/api/github/webhooks?x=1", true),
            ("/api/x/../github/webhooks", true),
            ("/api/x/%2e%2e/github/webhooks", true),
            ("/api\\github\\webhooks", true),
            ("http://other/api/github/webhooks", true),
            ("/api/github/webhooks/", false),
            ("/API/github/webhooks", false),
            ("/api/github/%77ebhooks", false),
            ("/api/github/webhooks;x", false),
        ] {
            let body = PING.as_bytes();
            let request = Request::post(path)
                .header("content-type", "application/json")
                .header("x-github-event", "ping")
                .header("x-github-delivery", "d1")
                .header("x-hub-signature-256", sign(body))
                .body(Body::from(body))
                .unwrap();
            let expected = if accepted {
                (StatusCode::OK, "ok\n".to_owned())
            } else {
                express_404(path)
            };
            assert_eq!(answer(request).await, expected, "{path}");
        }
        let state = state_with(
            config(&[("WEBHOOK_PATH", "/hook")]),
            Arc::new(NoHandlers),
            super::STILL_PROCESSING_AFTER,
        );
        let request = delivery("ping", PING.as_bytes(), &[]);
        let (mut parts, body) = request.into_parts();
        parts.uri = "/hook".parse().unwrap();
        assert_eq!(
            answer_with(state, Request::from_parts(parts, body)).await.0,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn unparsable_urls_get_422_on_every_route() {
        for (method, url) in [
            ("GET", "//"),
            ("POST", "//"),
            ("GET", "///"),
            ("GET", "//x:99999/"),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(url)
                .body(Body::empty())
                .unwrap();
            assert_eq!(
                answer(request).await,
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("{{\"error\":\"Request URL could not be parsed: {url}\"}}")
                ),
                "{method} {url}"
            );
        }
    }

    #[tokio::test]
    async fn absolute_form_urls_are_echoed_with_a_lower_case_scheme() {
        // Node echoes the target as sent (`HTTP://a/...`); `http::Uri` keeps the scheme in
        // lower case only (decision 8 item 5's entry).
        let request = Request::put("HTTP://a/api/github/webhooks")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            answer(request).await,
            (
                StatusCode::NOT_FOUND,
                "{\"error\":\"Unknown route: PUT http://a/api/github/webhooks\"}".to_owned()
            )
        );
    }

    #[tokio::test]
    async fn other_methods_name_the_url_as_sent() {
        let request = Request::get("/api/github/webhooks?a=%zz")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            answer(request).await,
            (
                StatusCode::NOT_FOUND,
                "{\"error\":\"Unknown route: GET /api/github/webhooks?a=%zz\"}".to_owned()
            )
        );
    }

    #[tokio::test(start_paused = true)]
    async fn slow_deliveries_get_still_processing_and_are_still_dispatched() {
        let recorder = Arc::new(Recorder {
            deliveries: Mutex::new(Vec::new()),
            result: Ok(()),
            delay: Duration::from_secs(10),
        });
        let state = state_with(config(&[]), recorder.clone(), super::STILL_PROCESSING_AFTER);
        let started = tokio::time::Instant::now();
        let answer = answer_with(state, ping(&[])).await;
        assert_eq!(
            answer,
            (StatusCode::ACCEPTED, "still processing\n".to_owned())
        );
        assert_eq!(started.elapsed(), Duration::from_secs(9));
        assert_eq!(recorder.deliveries().len(), 0);
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(recorder.deliveries().len(), 1);
    }
}
