//! Requests to the GitHub API, shaped as Octokit shapes them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use mergeable_core::clock::Clock;
use mergeable_core::js::number_to_string;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::Method;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue, USER_AGENT};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde::de::value::{BytesDeserializer, StrDeserializer, UnitDeserializer};
use tokio::time::Instant;

use crate::error::{Body, Error, http_error};
use crate::jwt;
use crate::retry::{self, Failure, LimitsByInstallation, RetryPolicy};
use crate::undici::{Resolver, Stage, error_chain};

/// `@octokit/endpoint`'s default `accept`.
const ACCEPT_V3: &str = "application/vnd.github.v3+json";
/// The `content-type` `@octokit/endpoint` adds to a request with a body.
const JSON_BODY: &str = "application/json; charset=utf-8";
const USER_AGENT_VALUE: &str = concat!("mergeable-github/", env!("CARGO_PKG_VERSION"));
/// Node's `fetch` (undici) follows at most 20 redirects.
const MAX_REDIRECTS: usize = 20;
/// undici's `headersTimeout` and `bodyTimeout` (300 s each), which Node 20's `fetch` keeps:
/// a request ends when no headers, or no further body bytes, arrive for this long.
const READ_TIMEOUT: Duration = Duration::from_mins(5);
/// undici's `connectTimeout` (10 s), which Node 20's `fetch` keeps.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const TOKEN_TTL: Duration = Duration::from_mins(59);
/// How long after minting a token `@octokit/auth-app` retries a 401, in milliseconds.
const TOKEN_REPLICATION_MS: i64 = 5_000;

/// What `encodeURIComponent` encodes, plus `!'()*`: everything except `A-Za-z0-9-._~`.
const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// What `encodeURI` encodes, minus `[` and `]`.
const RESERVED: &AsciiSet = &UNRESERVED
    .remove(b';')
    .remove(b',')
    .remove(b'/')
    .remove(b'?')
    .remove(b':')
    .remove(b'@')
    .remove(b'&')
    .remove(b'=')
    .remove(b'+')
    .remove(b'$')
    .remove(b'!')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')')
    .remove(b'#')
    .remove(b'[')
    .remove(b']');

/// Expands a route template as `@octokit/endpoint` 9.0.4 does (`dist-node/index.js`
/// `expand`, `getValues`, `encodeUnreserved` and `encodeReserved`).
///
/// Each `{name}` or `{name,name}` expression becomes its values, joined by `,`. A value is
/// percent-encoded except for `A-Za-z0-9-._~`, so `/` becomes `%2F`; a missing or empty value
/// expands to nothing. Text outside the expressions is encoded as `encodeURI` does, keeping
/// existing `%XX` escapes; a brace that opens or closes no expression stays as it is. One
/// trailing `/` of the result is removed unless the result is `/`. RFC 6570 operators and
/// modifiers are not supported; Octokit's REST routes do not use them.
#[must_use]
pub fn expand(template: &str, params: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while !rest.is_empty() {
        if let Some(expression) = rest
            .strip_prefix('{')
            .and_then(|tail| tail.split_once('}'))
            .map(|(inside, _)| inside)
            .filter(|inside| !inside.is_empty() && !inside.contains('{'))
        {
            debug_assert!(
                !expression.starts_with(['+', '#', '.', '/', ';', '?', '&'])
                    && !expression.contains([':', '*']),
                "unsupported RFC 6570 expression {{{expression}}}"
            );
            let values: Vec<String> = expression
                .split(',')
                .map(|name| {
                    params
                        .iter()
                        .find(|(key, _)| *key == name)
                        .map_or_default(|(_, value)| {
                            utf8_percent_encode(value, UNRESERVED).to_string()
                        })
                })
                .collect();
            out.push_str(&values.join(","));
            rest = &rest[expression.len() + 2..];
        } else if let Some(tail) = rest.strip_prefix(['{', '}']) {
            out.push_str(&rest[..1]);
            rest = tail;
        } else {
            let (literal, tail) = rest.split_at(rest.find(['{', '}']).unwrap_or(rest.len()));
            push_reserved(&mut out, literal);
            rest = tail;
        }
    }
    if out != "/" && out.ends_with('/') {
        out.pop();
    }
    out
}

/// `encodeReserved`: splits off `%XX` escapes and `encodeURI`-encodes the rest, except a part
/// that holds `%` followed by a hex digit, which Octokit leaves as it is.
fn push_reserved(out: &mut String, literal: &str) {
    let mut rest = literal;
    while !rest.is_empty() {
        let escape = rest.char_indices().find(|&(i, c)| {
            c == '%'
                && rest
                    .as_bytes()
                    .get(i + 1..i + 3)
                    .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
        });
        let (part, escape_len) = match escape {
            Some((i, _)) => (&rest[..i], 3),
            None => (rest, 0),
        };
        let keep_raw = part
            .as_bytes()
            .windows(2)
            .any(|pair| pair[0] == b'%' && pair[1].is_ascii_hexdigit());
        if keep_raw || part.is_empty() {
            out.push_str(part);
        } else {
            out.extend(utf8_percent_encode(part, RESERVED));
        }
        out.push_str(&rest[part.len()..part.len() + escape_len]);
        rest = &rest[part.len() + escape_len..];
    }
}

/// A GitHub response.
#[derive(Debug)]
pub struct Response<T> {
    /// The status code.
    pub status: u16,
    /// The response headers.
    pub headers: HeaderMap,
    /// The decoded body.
    pub body: T,
}

/// The GitHub App: its identity, its HTTP client and the installation tokens it has minted.
///
/// Requests follow Probot 13.0.2's Octokit (`@octokit/core` 5.1.0, `@octokit/endpoint` 9.0.4,
/// `@octokit/request` 8.2.0, `@octokit/auth-app` 6.0.4) as installed in
/// `mergeable-js-sut:6f55264`, retried and throttled as [`RetryPolicy`] describes when it is
/// enabled.
#[derive(Clone)]
pub struct GitHub {
    inner: Arc<Inner>,
}

struct Inner {
    http: reqwest::Client,
    base: String,
    app_id: f64,
    private_key: String,
    clock: Arc<dyn Clock>,
    policy: RetryPolicy,
    resolver: Resolver,
    trusts_no_root: bool,
    /// Minted tokens by the bits of the installation id.
    tokens: Mutex<HashMap<u64, Token>>,
    limits: LimitsByInstallation,
}

struct Token {
    value: String,
    minted_at: Instant,
    /// `Date.now()` when the token arrived, in milliseconds, as auth-app's `createdAt` keeps it.
    created_ms: i64,
}

impl Token {
    fn is_fresh(&self) -> bool {
        self.minted_at.elapsed() <= TOKEN_TTL
    }
}

#[derive(Deserialize)]
struct AccessToken {
    token: String,
}

impl std::fmt::Debug for GitHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHub")
            .field("base", &self.inner.base)
            .field("app_id", &self.inner.app_id)
            .field("policy", &self.inner.policy)
            .finish_non_exhaustive()
    }
}

impl GitHub {
    /// The app with id `app_id` and the PEM `private_key`, calling the API at `base`, with
    /// retries and throttling as `policy` says.
    ///
    /// Request paths are appended to `base` as they are, as Octokit does, so a `base` ending
    /// in `/` gives `//` in the URL. The key is read when the first app JWT is signed. Proxy
    /// variables such as `HTTPS_PROXY` are ignored, as Node 20's `fetch` ignores them. As
    /// undici's timeouts do, a connection not made within 10 s, or a response that sends no
    /// headers or stops sending its body for 300 s, ends the request with
    /// [`Error::Transport`]; a JSON body that breaks off reads as empty instead, as Octokit
    /// reads it. A request that gets no response fails with undici's message where it is known.
    ///
    /// HTTPS servers are verified against the operating system's CA store. Where that store
    /// holds no certificate the client is still built, as Node starts without one, and every
    /// HTTPS server fails to verify ([`GitHub::trusts_no_root`]); plain HTTP is unaffected.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Transport`] when the HTTP client cannot be built for another reason than
    /// an empty OS trust store.
    pub fn new(
        base: String,
        app_id: f64,
        private_key: String,
        clock: Arc<dyn Clock>,
        policy: RetryPolicy,
    ) -> Result<Self, Error> {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static(ACCEPT_V3));
        headers.insert(USER_AGENT, HeaderValue::from_static(USER_AGENT_VALUE));
        let resolver = Resolver::default();
        let builder = || {
            reqwest::Client::builder()
                .dns_resolver(Arc::new(resolver.clone()))
                .default_headers(headers.clone())
                .redirect(reqwest::redirect::Policy::limited(MAX_REDIRECTS))
                .connect_timeout(CONNECT_TIMEOUT)
                .read_timeout(READ_TIMEOUT)
                .no_proxy()
        };
        // rustls-platform-verifier refuses an empty OS trust store, as on a slim Linux image
        // without ca-certificates; the client is then built with no trusted root. Any other
        // build failure is returned.
        let mut trusts_no_root = false;
        let http = match builder().build() {
            Ok(http) => http,
            Err(error) if is_empty_trust_store(&error_chain(&error)) => {
                trusts_no_root = true;
                builder()
                    .tls_certs_only(std::iter::empty::<reqwest::Certificate>())
                    .build()
                    .map_err(|error| Error::Transport(error_chain(&error)))?
            }
            Err(error) => return Err(Error::Transport(error_chain(&error))),
        };
        Ok(Self {
            inner: Arc::new(Inner {
                http,
                base,
                app_id,
                private_key,
                clock,
                policy,
                resolver,
                trusts_no_root,
                tokens: Mutex::new(HashMap::new()),
                limits: LimitsByInstallation::default(),
            }),
        })
    }

    /// Whether the OS CA store held no certificate when the client was built, so that every
    /// HTTPS server fails to verify.
    #[must_use]
    pub fn trusts_no_root(&self) -> bool {
        self.inner.trusts_no_root
    }

    /// The installation `id`. Its token is minted on its first request.
    ///
    /// The id is a JavaScript number, as `@octokit/auth-app` 6.0.4 keeps it
    /// (`Number(installationId)`), so `-1` or `1.5` name an installation as well; it appears in
    /// the token request's path as `String` writes it. auth-app rejects `NaN` and 0 before any
    /// request, so callers do too.
    #[must_use]
    pub fn installation(&self, id: f64) -> Installation {
        debug_assert!(
            !id.is_nan() && id != 0.0,
            "auth-app rejects installation id {id}"
        );
        Installation {
            github: self.clone(),
            id,
            throttle_group: number_to_string(id),
        }
    }

    /// The installation's cached token, or a new one from
    /// `POST /app/installations/{installation_id}/access_tokens`.
    ///
    /// Probot caches tokens per installation in an LRU cache with a TTL of 59 minutes
    /// (`probot/lib/probot.js:31-36`), and `lru-cache` 10.2.0 serves an entry while it is at
    /// most that old by `performance.now`, a monotonic clock; the token's `expires_at` is not
    /// read. Concurrent first requests of one installation each mint a token, as auth-app's
    /// `getInstallationAuthentication` (`dist-node/index.js`) has no in-flight deduplication.
    /// The token request has the body `{}` because auth-app passes its unset options as
    /// `undefined` parameters.
    async fn installation_token(&self, id: f64) -> Result<(String, i64), Failure> {
        if let Some(token) = self.tokens().get(&id.to_bits())
            && token.is_fresh()
        {
            return Ok((token.value.clone(), token.created_ms));
        }
        let jwt = jwt::app_jwt(
            self.inner.app_id,
            &self.inner.private_key,
            self.inner.clock.now(),
        )
        .map_err(|error| Error::AppKey(error.to_string()))?;
        let path = expand(
            "/app/installations/{installation_id}/access_tokens",
            &[("installation_id", &number_to_string(id))],
        );
        let request = self
            .inner
            .http
            .post(self.url(&path))
            .header(AUTHORIZATION, format!("bearer {jwt}"))
            .header(CONTENT_TYPE, JSON_BODY)
            .body("{}");
        let token = send::<AccessToken>(&self.inner.resolver, request)
            .await?
            .body
            .token;
        let created_ms = self.now_ms();
        self.tokens().insert(
            id.to_bits(),
            Token {
                value: token.clone(),
                minted_at: Instant::now(),
                created_ms,
            },
        );
        Ok((token, created_ms))
    }

    fn now_ms(&self) -> i64 {
        self.inner.clock.now().as_millisecond()
    }

    fn tokens(&self) -> MutexGuard<'_, HashMap<u64, Token>> {
        self.inner
            .tokens
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.inner.base)
    }
}

/// Requests as one installation, authorized with `token <installation token>`.
#[derive(Clone, Debug)]
pub struct Installation {
    github: GitHub,
    id: f64,
    throttle_group: String,
}

impl Installation {
    /// The installation with its requests throttled in the group named `group`.
    ///
    /// Probot names an installation's throttle group `String(installationId)` of the value
    /// passed to `auth()` (`octokit/get-authenticated-octokit.js:26`): the raw text where a
    /// route passes its parameter, so `1e3` and `1000` throttle apart while sharing a token.
    /// The default is `String` of the number, as for a webhook payload's id.
    #[must_use]
    pub fn with_throttle_group(mut self, group: impl Into<String>) -> Self {
        self.throttle_group = group.into();
        self
    }

    fn limits(&self) -> Arc<retry::Limits> {
        self.github.inner.limits.get(&self.throttle_group)
    }

    /// `GET` of `path`, an expanded route such as [`expand`] returns.
    ///
    /// The body is decoded from JSON under a JSON content type and from the text otherwise;
    /// 204 and 205 decode from nothing, so they suit `Option<T>` or `()`.
    ///
    /// A 401 is retried after 1 s, 2 s, 3 s and so on while the token is under 5 s old by the
    /// injected clock when the request is sent, as `@octokit/auth-app` 6.0.4's
    /// `sendRequestWithRetries` (`dist-node/index.js:407-430`) waits out token replication; it
    /// measures the age with `Date`, so a frozen clock retries without end. The 401 that ends
    /// retrying says how many retries were made and how old the token was.
    ///
    /// # Errors
    ///
    /// The token request's or this request's [`Error::Http`] for a status of 304 or 400 and
    /// more, [`Error::Transport`] without a response, [`Error::Decode`] for a body of another
    /// shape, and [`Error::AppKey`] when the private key cannot sign the token request.
    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<Response<T>, Error> {
        self.request(&Method::GET, path).await
    }

    async fn request<T: DeserializeOwned>(
        &self,
        method: &Method,
        path: &str,
    ) -> Result<Response<T>, Error> {
        let inner = &self.github.inner;
        let limits = self.limits();
        retry::run(
            inner.policy,
            &limits,
            inner.clock.as_ref(),
            method,
            path,
            || self.authorized(method, path),
        )
        .await
    }

    /// Mints or reuses the token and sends the request with it, retrying a 401 as auth-app does.
    async fn authorized<T: DeserializeOwned>(
        &self,
        method: &Method,
        path: &str,
    ) -> Result<Response<T>, Failure> {
        let (token, created_ms) = self.github.installation_token(self.id).await?;
        let mut retries: u32 = 0;
        loop {
            let token_age_ms = self.github.now_ms() - created_ms;
            let request = self
                .github
                .inner
                .http
                .request(method.clone(), self.github.url(path))
                .header(AUTHORIZATION, format!("token {token}"));
            let failure = match send(&self.github.inner.resolver, request).await {
                Err(failure) if failure.error.status() == Some(401) => failure,
                result => return result,
            };
            if token_age_ms >= TOKEN_REPLICATION_MS {
                return Err(if retries == 0 {
                    failure
                } else {
                    replication_401(failure, retries, token_age_ms)
                });
            }
            retries += 1;
            tokio::time::sleep(Duration::from_secs(retries.into())).await;
        }
    }
}

/// Whether a client-build error is rustls-platform-verifier's refusal of an empty OS trust
/// store (`verification/others.rs:106` in 0.7.1).
fn is_empty_trust_store(error_chain: &str) -> bool {
    error_chain.contains("No CA certificates were loaded from the system")
}

/// The 401 that ends auth-app's retries, with its message.
fn replication_401(failure: Failure, retries: u32, token_age_ms: i64) -> Failure {
    let Error::Http { status, url, .. } = failure.error else {
        return failure;
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "a Date difference is a JavaScript number, exact below 2^53 ms"
    )]
    let seconds = token_age_ms as f64 / 1000.0;
    Failure {
        error: Error::Http {
            status,
            message: format!(
                "After {retries} retries within {}s of creating the installation access token, the response remains 401. At this point, the cause may be an authentication problem or a system outage. Please check https://www.githubstatus.com for status information",
                number_to_string(seconds)
            ),
            url,
        },
        rate_limit_reset: failure.rate_limit_reset,
    }
}

/// Sends `request` and reads the response as `fetchWrapper` does.
async fn send<T: DeserializeOwned>(
    resolver: &Resolver,
    request: reqwest::RequestBuilder,
) -> Result<Response<T>, Failure> {
    let response = request
        .send()
        .await
        .map_err(|error| Error::Transport(resolver.message(&error, Stage::Head)))?;
    let status = response.status().as_u16();
    let url = response.url().to_string();
    let headers = response.headers().clone();
    if status == 204 || status == 205 {
        let body = T::deserialize(UnitDeserializer::<serde::de::value::Error>::new())
            .map_err(|error| Error::Decode(error.to_string()))?;
        return Ok(Response {
            status,
            headers,
            body,
        });
    }
    let content_type = headers
        .get(CONTENT_TYPE)
        .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
    // getResponseData reads a JSON body with json().catch(() => text()).catch(() => ""), so a
    // JSON body that fails to arrive reads as ""; any other body fails the request.
    let bytes = match response.bytes().await {
        Ok(bytes) => Some(bytes),
        Err(_)
            if content_type
                .as_deref()
                .is_some_and(|value| value.contains("application/json")) =>
        {
            None
        }
        Err(error) => return Err(Error::Transport(resolver.message(&error, Stage::Body)).into()),
    };
    let body = Body::read(
        content_type.as_deref(),
        bytes.as_deref().unwrap_or_default(),
    );
    if status == 304 {
        return Err(Error::Http {
            status,
            message: "Not modified".to_owned(),
            url,
        }
        .into());
    }
    if status >= 400 {
        return Err(Failure {
            rate_limit_reset: retry::rate_limit_reset(&headers, &body),
            error: http_error(status, &body, url),
        });
    }
    let body = match &body {
        Body::Json(text) => {
            serde_json::from_str(text).map_err(|error| Error::Decode(error.to_string()))?
        }
        Body::Text(text) => T::deserialize(StrDeserializer::<serde::de::value::Error>::new(text))
            .map_err(|error| Error::Decode(error.to_string()))?,
        Body::Binary(bytes) => {
            T::deserialize(BytesDeserializer::<serde::de::value::Error>::new(bytes))
                .map_err(|error| Error::Decode(error.to_string()))?
        }
    };
    Ok(Response {
        status,
        headers,
        body,
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::Instant;

    use super::{Token, expand, is_empty_trust_store};

    #[test]
    fn throttle_groups_follow_probots_string_and_tokens_the_number() {
        // Probot keys throttling by String(installationId) of the value passed to auth()
        // (octokit/get-authenticated-octokit.js:26); auth-app keys tokens by Number() (gatekeeper
        // decision 9 item 3).
        let github = super::GitHub::new(
            "http://127.0.0.1:9".to_owned(),
            1.0,
            String::new(),
            std::sync::Arc::new(mergeable_core::clock::SystemClock),
            crate::RetryPolicy { enabled: false },
        )
        .unwrap();
        let raw_1e3 = github.installation(1e3).with_throttle_group("1e3");
        let raw_1000 = github.installation(1000.0).with_throttle_group("1000");
        let number = github.installation(1e3);
        assert!(!std::sync::Arc::ptr_eq(
            &raw_1e3.limits(),
            &raw_1000.limits()
        ));
        assert!(std::sync::Arc::ptr_eq(&raw_1000.limits(), &number.limits()));
        assert_eq!(raw_1e3.id.to_bits(), raw_1000.id.to_bits());
    }

    #[test]
    fn only_the_empty_store_error_is_an_empty_trust_store() {
        // reqwest's text for rustls-platform-verifier 0.7.1's error (verification/others.rs:106),
        // as the Rust SUT image without ca-certificates reported it.
        assert!(is_empty_trust_store(
            "builder error: unexpected error: No CA certificates were loaded from the system"
        ));
        for other in [
            "builder error: unexpected error: Failed to load certificates",
            "builder error: invalid TLS configuration",
            "",
        ] {
            assert!(!is_empty_trust_store(other), "{other}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn token_is_fresh_for_59_minutes() {
        let token = Token {
            value: "t".to_owned(),
            minted_at: Instant::now(),
            created_ms: 0,
        };
        tokio::time::advance(Duration::from_mins(59)).await;
        assert!(token.is_fresh());
        tokio::time::advance(Duration::from_millis(1)).await;
        assert!(!token.is_fresh());
    }

    /// (template, params, expected path)
    type Row = (
        &'static str,
        &'static [(&'static str, &'static str)],
        &'static str,
    );

    #[test]
    fn expand_encodes_like_octokit() {
        // The first rows are the paths of the decision-1
        // goldens (actions/assign/check_user_special_characters_encoded,
        // validators/contents/file_path_special_characters_encoded); the rest were
        // produced by @octokit/endpoint 9.0.4 in mergeable-js-sut:6f55264.
        let table: &[Row] = &[
            (
                "/repos/{owner}/{repo}/assignees/{assignee}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", "MergeableTest"),
                    ("assignee", "a b"),
                ],
                "/repos/shine2lay/MergeableTest/assignees/a%20b",
            ),
            (
                "/repos/{owner}/{repo}/assignees/{assignee}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", "MergeableTest"),
                    ("assignee", "c#d"),
                ],
                "/repos/shine2lay/MergeableTest/assignees/c%23d",
            ),
            (
                "/repos/{owner}/{repo}/assignees/{assignee}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", "MergeableTest"),
                    ("assignee", "e/f"),
                ],
                "/repos/shine2lay/MergeableTest/assignees/e%2Ff",
            ),
            (
                "/repos/{owner}/{repo}/assignees/{assignee}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", "MergeableTest"),
                    ("assignee", "g?h"),
                ],
                "/repos/shine2lay/MergeableTest/assignees/g%3Fh",
            ),
            (
                "/repos/{owner}/{repo}/assignees/{assignee}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", "MergeableTest"),
                    ("assignee", "ünï"),
                ],
                "/repos/shine2lay/MergeableTest/assignees/%C3%BCn%C3%AF",
            ),
            (
                "/repos/{owner}/{repo}/contents/{path}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", ".github"),
                    ("path", ".github/mergeable.settings.yml"),
                ],
                "/repos/shine2lay/.github/contents/.github%2Fmergeable.settings.yml",
            ),
            (
                "/repos/{owner}/{repo}/contents/{path}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", "MergeableTest"),
                    ("path", "docs/a b#c?d ü.md"),
                ],
                "/repos/shine2lay/MergeableTest/contents/docs%2Fa%20b%23c%3Fd%20%C3%BC.md",
            ),
            ("/r/{p}", &[("p", "-._~")], "/r/-._~"),
            ("/r/{p}", &[("p", "!'()*")], "/r/%21%27%28%29%2A"),
            ("/r/{p}", &[("p", "%41")], "/r/%2541"),
            ("/r/{p}", &[("p", "a+b")], "/r/a%2Bb"),
            ("/r/{p}", &[("p", "\u{1F600}")], "/r/%F0%9F%98%80"),
            ("/r/{p}", &[("p", "AZaz09")], "/r/AZaz09"),
            ("/r/{p}", &[("p", "{x}")], "/r/%7Bx%7D"),
            ("/r/{p}", &[("p", "\u{0}\u{7f}")], "/r/%00%7F"),
            ("/r/{p}", &[("p", "")], "/r"),
            ("/r/{p}", &[], "/r"),
            ("/r/{p}/x", &[("p", "")], "/r//x"),
            ("/r/{p}/x", &[], "/r//x"),
            (
                "/repos/{owner}/{repo}",
                &[("owner", "o"), ("repo", "r/s")],
                "/repos/o/r%2Fs",
            ),
            ("/", &[], "/"),
            ("/ü/{p}", &[("p", "y")], "/%C3%BC/y"),
            ("/x{/{p}", &[("p", "y")], "/x{/y"),
            ("/x}/{p}", &[("p", "y")], "/x}/y"),
            ("/{{p}", &[("p", "y")], "/{y"),
            ("/%4/{p}", &[("p", "y")], "/%4/y"),
            ("/%41/{p}", &[("p", "y")], "/%41/y"),
            ("/%zz%41/{p}", &[("p", "y")], "/%25zz%41/y"),
            ("/[a]/{p}", &[("p", "y")], "/[a]/y"),
            ("/r/{a,p}", &[("p", "y")], "/r/,y"),
            ("/r/{p,a}", &[("p", "y")], "/r/y,"),
        ];
        for &(template, params, expected) in table {
            assert_eq!(expand(template, params), expected, "{template} {params:?}");
        }
    }
}
