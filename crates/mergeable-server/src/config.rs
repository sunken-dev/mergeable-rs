//! Configuration read from the environment with Probot 13's semantics.
//!
//! Line references below point into Probot 13 as installed in the test image
//! (`/app/node_modules/probot/lib`) and `@probot/get-private-key` 1.1.2
//! (`dist-src/index.js`). The server is started there as `probot run`, so the
//! options come from `bin/read-env-options.js`.

use std::fs;
use std::io;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use mergeable_github::RetryPolicy;
use thiserror::Error;

const PEM_BEGIN: &str = "-----BEGIN RSA PRIVATE KEY-----";
const PEM_END: &str = "-----END RSA PRIVATE KEY-----";
const DEFAULT_PORT: u16 = 3000;
const DEFAULT_WEBHOOK_PATH: &str = "/api/github/webhooks";
const DEFAULT_WEBHOOK_SECRET: &str = "development";
const DEFAULT_GITHUB_BASE: &str = "https://api.github.com";

/// Why the environment does not describe a runnable app.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// `APP_ID` is unset or `Number(env.APP_ID)` is NaN or 0 (read-env-options.js:17).
    /// Probot would start its setup wizard, which is out of scope.
    #[error("APP_ID is missing or is not a number other than 0")]
    AppId,
    /// Neither `PRIVATE_KEY` nor `PRIVATE_KEY_PATH` is set.
    #[error("no private key: set the PRIVATE_KEY or PRIVATE_KEY_PATH environment variable")]
    PrivateKeyMissing,
    /// `PRIVATE_KEY` lacks the RSA PEM markers (get-private-key index.js:26-28).
    #[error(
        "The contents of \"env.PRIVATE_KEY\" could not be validated. Please check to ensure you have copied the contents of the .pem file correctly."
    )]
    PrivateKeyUnvalidated,
    /// `PRIVATE_KEY_PATH` names a file that does not exist (get-private-key index.js:35-37).
    #[error(
        "Private key does not exists at path: \"{0}\". Please check to ensure that \"env.PRIVATE_KEY_PATH\" is correct."
    )]
    PrivateKeyFileMissing(String),
    /// `PORT` is a number that `listen` rejects: not an integer in 0..=65535.
    #[error("PORT \"{0}\" is not a port the server can listen on")]
    Port(String),
    /// The key file exists but cannot be read.
    #[error("cannot read the private key at \"{path}\": {source}")]
    PrivateKeyFile {
        /// The value of `PRIVATE_KEY_PATH`.
        path: String,
        /// The underlying I/O failure.
        source: io::Error,
    },
}

/// The normalized private key PEM. The key body is parsed when the first app JWT is
/// signed, as in Probot, so an unusable body does not stop the server from starting.
#[allow(dead_code, reason = "the GitHub client signs the app JWT with the key")]
pub struct PrivateKey(String);

#[allow(dead_code, reason = "the GitHub client signs the app JWT with the key")]
impl PrivateKey {
    /// The PEM text.
    #[must_use]
    pub fn pem(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for PrivateKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PrivateKey(..)")
    }
}

/// The settings the server's routes use.
pub struct Config {
    /// `APP_ID`.
    pub app_id: f64,
    /// `PRIVATE_KEY` or the file at `PRIVATE_KEY_PATH`.
    #[allow(dead_code, reason = "the GitHub client signs the app JWT with the key")]
    pub private_key: PrivateKey,
    /// `WEBHOOK_SECRET`; Probot falls back to `"development"` when it is unset or empty
    /// (probot.js:24).
    #[allow(
        dead_code,
        reason = "the webhook route verifies signatures with the secret"
    )]
    pub webhook_secret: String,
    /// `WEBHOOK_PATH`, default `/api/github/webhooks` (server.js:35,50).
    pub webhook_path: String,
    /// GitHub API base: `<GHE_PROTOCOL or https>://<GHE_HOST>/api/v3`, else
    /// `https://api.github.com` (read-env-options.js:29-31). Interpolated verbatim, so
    /// callers join request paths by concatenation, as Octokit does.
    pub github_base: String,
    /// `HOST` (read-env-options.js:19); unset when empty, as every Probot option is falsy-checked.
    pub host: Option<String>,
    /// `PORT`, default 3000 (read-env-options.js:18).
    pub port: u16,
    /// `ENABLE_GITHUB_RATELIMIT_ENDPOINT` is exactly `true` (mergeable index.js:9).
    pub enable_ratelimit_endpoint: bool,
    /// `ENABLE_METRICS_ENDPOINT` is exactly `true` (mergeable index.js:14).
    pub enable_metrics_endpoint: bool,
    /// `NODE_ENV`.
    pub node_env: Option<String>,
    /// Whether GitHub requests are retried and throttled as Probot's Octokit does. With the
    /// `test-hooks` feature, `MERGEABLE_TEST_DISABLE_RETRY=true` turns that off, as the
    /// harness runs the JS app (`harness/js-sut/run.cjs`); without it the variable is ignored.
    pub retry: RetryPolicy,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("app_id", &self.app_id)
            .field("webhook_path", &self.webhook_path)
            .field("github_base", &self.github_base)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("enable_ratelimit_endpoint", &self.enable_ratelimit_endpoint)
            .field("enable_metrics_endpoint", &self.enable_metrics_endpoint)
            .field("node_env", &self.node_env)
            .field("retry", &self.retry)
            .finish_non_exhaustive()
    }
}

impl Config {
    /// Reads the configuration through `vars`, which looks up one environment variable.
    ///
    /// `PRIVATE_KEY_PATH` is read relative to the working directory. Probot's scan of the
    /// working directory for a lone `*.pem` file is not replicated.
    ///
    /// # Errors
    /// Fails when `APP_ID` or the private key is missing, or the private key lacks the RSA PEM
    /// markers.
    pub fn from_env(vars: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let set = |name: &str| vars(name).filter(|value| !value.is_empty());
        let app_id = js_number(&vars("APP_ID").unwrap_or_default());
        if app_id.is_nan() || app_id == 0.0 {
            return Err(ConfigError::AppId);
        }
        let private_key = PrivateKey(private_key_pem(&set)?);
        let github_base = match set("GHE_HOST") {
            Some(host) => {
                let protocol = set("GHE_PROTOCOL").unwrap_or_else(|| "https".to_owned());
                format!("{protocol}://{host}/api/v3")
            }
            None => DEFAULT_GITHUB_BASE.to_owned(),
        };
        let port_number = js_number(&vars("PORT").unwrap_or_default());
        let port = if port_number.is_nan() || port_number == 0.0 {
            DEFAULT_PORT
        } else {
            listen_port(port_number)
                .ok_or_else(|| ConfigError::Port(vars("PORT").unwrap_or_default()))?
        };
        Ok(Self {
            app_id,
            private_key,
            webhook_secret: set("WEBHOOK_SECRET")
                .unwrap_or_else(|| DEFAULT_WEBHOOK_SECRET.to_owned()),
            webhook_path: set("WEBHOOK_PATH").unwrap_or_else(|| DEFAULT_WEBHOOK_PATH.to_owned()),
            github_base,
            host: set("HOST"),
            port,
            enable_ratelimit_endpoint: vars("ENABLE_GITHUB_RATELIMIT_ENDPOINT").as_deref()
                == Some("true"),
            enable_metrics_endpoint: vars("ENABLE_METRICS_ENDPOINT").as_deref() == Some("true"),
            node_env: vars("NODE_ENV"),
            retry: RetryPolicy {
                enabled: !test_disables_retry(&vars),
            },
        })
    }
}

/// `MERGEABLE_TEST_DISABLE_RETRY` is exactly `true`.
#[cfg(feature = "test-hooks")]
fn test_disables_retry(vars: &impl Fn(&str) -> Option<String>) -> bool {
    vars("MERGEABLE_TEST_DISABLE_RETRY").as_deref() == Some("true")
}

#[cfg(not(feature = "test-hooks"))]
fn test_disables_retry(_vars: &impl Fn(&str) -> Option<String>) -> bool {
    false
}

/// `Number(text)` per ECMAScript `StringToNumber` (ECMA-262 §7.1.4.1.1); NaN when `text` is not
/// numeric.
fn js_number(text: &str) -> f64 {
    let text = text.trim_matches(is_js_whitespace);
    if text.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(digits) = text.strip_prefix(prefix) {
            return radix_value(digits, radix);
        }
    }
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    if unsigned == "Infinity" {
        return if text.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    if is_decimal_literal(unsigned) {
        text.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}

/// ECMAScript `WhiteSpace` and `LineTerminator` code points.
pub(crate) fn is_js_whitespace(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{FEFF}'
}

fn radix_value(digits: &str, radix: u32) -> f64 {
    if digits.is_empty() {
        return f64::NAN;
    }
    let mut value = 0.0;
    for c in digits.chars() {
        match c.to_digit(radix) {
            Some(digit) => value = value * f64::from(radix) + f64::from(digit),
            None => return f64::NAN,
        }
    }
    value
}

/// An unsigned `StrDecimalLiteral`: `digits[.digits?] | .digits`, then an optional exponent.
fn is_decimal_literal(text: &str) -> bool {
    let all_digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (text, None),
    };
    let (integer, fraction) = match mantissa.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (mantissa, None),
    };
    let has_digit = !integer.is_empty() || fraction.is_some_and(|f| !f.is_empty());
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['+', '-']).unwrap_or(e);
        !e.is_empty() && all_digits(e)
    });
    has_digit && all_digits(integer) && fraction.is_none_or(all_digits) && exponent_ok
}

/// The port for a number `listen` accepts: an integer in 0..=65535.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the range and integrality are checked first"
)]
fn listen_port(number: f64) -> Option<u16> {
    (number.fract() == 0.0 && (0.0..=65535.0).contains(&number)).then_some(number as u16)
}

/// The PEM text, found as `@probot/get-private-key` finds it (index.js:12-39).
fn private_key_pem(set: &impl Fn(&str) -> Option<String>) -> Result<String, ConfigError> {
    if let Some(mut pem) = set("PRIVATE_KEY") {
        if let Some(decoded) = decode_base64(&pem) {
            pem = decoded;
        }
        if !(pem.contains(PEM_BEGIN) && pem.contains(PEM_END)) {
            return Err(ConfigError::PrivateKeyUnvalidated);
        }
        pem = pem.replace("\\n", "\n");
        if !pem.contains('\n') {
            pem = add_newlines(&pem);
        }
        return Ok(pem);
    }
    if let Some(path) = set("PRIVATE_KEY_PATH") {
        return fs::read_to_string(&path).map_err(|source| {
            if Path::new(&path).exists() {
                ConfigError::PrivateKeyFile { path, source }
            } else {
                ConfigError::PrivateKeyFileMissing(path)
            }
        });
    }
    Err(ConfigError::PrivateKeyMissing)
}

/// The decoded text when `value` is canonical base64 (`isBase64`, index.js:51-53).
fn decode_base64(value: &str) -> Option<String> {
    let bytes = STANDARD.decode(value).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Puts the PEM body of a single-line key on separate lines (`addNewlines`, index.js:54-60).
fn add_newlines(pem: &str) -> String {
    let start = PEM_BEGIN.len() + 1;
    let length = pem
        .len()
        .saturating_sub(PEM_BEGIN.len() + PEM_END.len() + 2);
    let middle = pem
        .get(start..(start + length).min(pem.len()))
        .unwrap_or("");
    let body = middle.split_whitespace().collect::<Vec<_>>().join("\n");
    format!("{PEM_BEGIN}\n{body}\n{PEM_END}")
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    use super::{Config, ConfigError, js_number};

    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    use rsa::pkcs1::DecodeRsaPrivateKey as _;
    use rsa::pkcs8::{EncodePrivateKey as _, LineEnding};

    fn pkcs1() -> &'static str {
        harness::keys::test_private_key_pem().unwrap()
    }

    /// The harness test key re-encoded as PKCS#8 in a file under `target/harness/`.
    fn pkcs8_path() -> &'static Path {
        static PATH: OnceLock<PathBuf> = OnceLock::new();
        PATH.get_or_init(|| {
            let key = rsa::PrivateKey::from_pkcs1_pem(pkcs1()).unwrap();
            let pem = key.to_pkcs8_pem(LineEnding::LF).unwrap();
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/harness/test-private-key-pkcs8.pem");
            std::fs::write(&path, pem.as_bytes()).unwrap();
            path
        })
    }

    fn pkcs8() -> String {
        std::fs::read_to_string(pkcs8_path()).unwrap()
    }

    fn vars(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|&(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        move |name| map.get(name).cloned()
    }

    fn config_with(extra: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let mut pairs = vec![("APP_ID", "42"), ("PRIVATE_KEY", pkcs1())];
        pairs.extend_from_slice(extra);
        Config::from_env(vars(&pairs))
    }

    fn base_of(config: &Config) -> &str {
        config.github_base.as_str()
    }

    #[test]
    fn ghe_host_forms_match_probot() {
        // (GHE_HOST, GHE_PROTOCOL, base URL, Probot source line)
        let table = [
            (
                "ghe.example.com",
                None,
                "https://ghe.example.com/api/v3",
                "read-env-options.js:29-30",
            ),
            (
                "ghe.example.com",
                Some("http"),
                "http://ghe.example.com/api/v3",
                "read-env-options.js:30",
            ),
            (
                "ghe.example.com",
                Some(""),
                "https://ghe.example.com/api/v3",
                "read-env-options.js:30, the empty protocol is falsy",
            ),
            (
                "ghe.example.com:8443",
                None,
                "https://ghe.example.com:8443/api/v3",
                "read-env-options.js:30, host interpolated verbatim",
            ),
            (
                "10.0.0.5",
                Some("http"),
                "http://10.0.0.5/api/v3",
                "read-env-options.js:30",
            ),
            (
                "https://ghe.example/",
                None,
                "https://https://ghe.example//api/v3",
                "read-env-options.js:30, a scheme in the host is not recognised and the trailing slash is kept",
            ),
            (
                "https://ghe.example",
                Some("http"),
                "http://https://ghe.example/api/v3",
                "read-env-options.js:30, the protocol is prepended to a host that has a scheme",
            ),
            (
                "",
                None,
                "https://api.github.com",
                "read-env-options.js:29,31, the empty host is falsy",
            ),
            (
                "",
                Some("http"),
                "https://api.github.com",
                "read-env-options.js:29,31, the protocol is ignored without a host",
            ),
        ];
        for (host, protocol, expected, source) in table {
            let mut extra = vec![("GHE_HOST", host)];
            if let Some(protocol) = protocol {
                extra.push(("GHE_PROTOCOL", protocol));
            }
            let config = config_with(&extra).unwrap();
            assert_eq!(base_of(&config), expected, "{source}");
        }
    }

    #[test]
    fn default_base_is_api_github_com() {
        let config = config_with(&[]).unwrap();
        assert_eq!(base_of(&config), "https://api.github.com");
    }

    #[test]
    fn escaped_newlines_in_private_key_are_accepted() {
        let escaped = pkcs1().replace('\n', "\\n");
        let config = Config::from_env(vars(&[("APP_ID", "42"), ("PRIVATE_KEY", &escaped)]));
        assert!(config.is_ok(), "{:?}", config.err());
    }

    #[test]
    fn single_line_private_key_gets_its_newlines_back() {
        let one_line = pkcs1().trim().replace('\n', " ");
        let config = Config::from_env(vars(&[("APP_ID", "42"), ("PRIVATE_KEY", &one_line)]));
        assert!(config.is_ok(), "{:?}", config.err());
    }

    #[test]
    fn base64_private_key_is_accepted() {
        let encoded = STANDARD.encode(pkcs1());
        let config = Config::from_env(vars(&[("APP_ID", "42"), ("PRIVATE_KEY", &encoded)]));
        assert!(config.is_ok(), "{:?}", config.err());
    }

    #[test]
    fn pkcs8_private_key_is_accepted() {
        let config = Config::from_env(vars(&[
            ("APP_ID", "42"),
            ("PRIVATE_KEY_PATH", pkcs8_path().to_str().unwrap()),
        ]));
        assert!(config.is_ok(), "{:?}", config.err());
    }

    #[test]
    fn private_key_env_without_rsa_markers_is_rejected_like_probot() {
        let pkcs8 = pkcs8();
        let err = Config::from_env(vars(&[("APP_ID", "42"), ("PRIVATE_KEY", &pkcs8)])).unwrap_err();
        assert!(matches!(err, ConfigError::PrivateKeyUnvalidated), "{err}");
    }

    #[test]
    fn private_key_with_valid_markers_and_garbage_body_is_accepted() {
        let garbage = "-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----\n";
        let config = Config::from_env(vars(&[("APP_ID", "42"), ("PRIVATE_KEY", garbage)]));
        assert!(config.is_ok(), "{:?}", config.err());
    }

    #[test]
    fn missing_private_key_file_is_an_error() {
        let err = Config::from_env(vars(&[
            ("APP_ID", "42"),
            ("PRIVATE_KEY_PATH", "/nonexistent/key.pem"),
        ]))
        .unwrap_err();
        assert!(
            matches!(err, ConfigError::PrivateKeyFileMissing(_)),
            "{err}"
        );
    }

    #[test]
    fn missing_private_key_is_an_error() {
        let err = Config::from_env(vars(&[("APP_ID", "42")])).unwrap_err();
        assert!(matches!(err, ConfigError::PrivateKeyMissing), "{err}");
    }

    #[test]
    fn retry_is_enabled_by_default() {
        assert!(config_with(&[]).unwrap().retry.enabled);
    }

    #[cfg(feature = "test-hooks")]
    #[test]
    fn test_switch_disables_retry_when_exactly_true() {
        for (value, enabled) in [("true", false), ("TRUE", true), ("1", true), ("", true)] {
            let config = config_with(&[("MERGEABLE_TEST_DISABLE_RETRY", value)]).unwrap();
            assert_eq!(config.retry.enabled, enabled, "{value:?}");
        }
    }

    #[cfg(not(feature = "test-hooks"))]
    #[test]
    fn test_switch_is_ignored_without_test_hooks() {
        let config = config_with(&[("MERGEABLE_TEST_DISABLE_RETRY", "true")]).unwrap();
        assert!(config.retry.enabled);
    }

    #[test]
    fn endpoint_flags_need_exact_true() {
        for (value, expected) in [
            (Some("true"), true),
            (Some("TRUE"), false),
            (Some("1"), false),
            (Some(""), false),
            (None, false),
        ] {
            let mut extra = vec![];
            if let Some(value) = value {
                extra.push(("ENABLE_GITHUB_RATELIMIT_ENDPOINT", value));
                extra.push(("ENABLE_METRICS_ENDPOINT", value));
            }
            let config = config_with(&extra).unwrap();
            assert_eq!(config.enable_ratelimit_endpoint, expected, "{value:?}");
            assert_eq!(config.enable_metrics_endpoint, expected, "{value:?}");
        }
    }

    #[test]
    fn missing_app_id_is_an_error() {
        for app_id in [
            None,
            Some(""),
            Some("  "),
            Some("abc"),
            Some("0"),
            Some("0x0"),
            Some("12abc"),
        ] {
            let mut pairs = vec![("PRIVATE_KEY", pkcs1())];
            if let Some(app_id) = app_id {
                pairs.push(("APP_ID", app_id));
            }
            let err = Config::from_env(vars(&pairs)).unwrap_err();
            assert!(matches!(err, ConfigError::AppId), "{app_id:?}");
            assert!(err.to_string().contains("APP_ID"));
        }
    }

    #[test]
    fn port_is_number_or_3000_like_probot() {
        for (value, expected) in [
            (None, 3000),
            (Some("8080"), 8080),
            (Some(" 8080 "), 8080),
            (Some("0x1F90"), 8080),
            (Some("1e3"), 1000),
            (Some(""), 3000),
            (Some("abc"), 3000),
            (Some("0"), 3000),
            (Some("65535"), 65535),
        ] {
            let extra: Vec<_> = value.map(|v| ("PORT", v)).into_iter().collect();
            assert_eq!(config_with(&extra).unwrap().port, expected, "{value:?}");
        }
    }

    #[test]
    fn port_that_listen_rejects_is_an_error_naming_port() {
        for value in ["-1", "65536", "80.5", "Infinity"] {
            let err = config_with(&[("PORT", value)]).unwrap_err();
            assert!(matches!(err, ConfigError::Port(_)), "{value}");
            assert!(err.to_string().contains("PORT"), "{value}");
        }
    }

    #[test]
    fn js_number_follows_ecmascript_string_to_number() {
        let table: [(&str, Option<f64>); 22] = [
            ("", Some(0.0)),
            ("  \t\n ", Some(0.0)),
            ("12", Some(12.0)),
            ("  12 ", Some(12.0)),
            ("+12", Some(12.0)),
            ("-12", Some(-12.0)),
            (".5", Some(0.5)),
            ("5.", Some(5.0)),
            ("1e3", Some(1000.0)),
            ("1E+3", Some(1000.0)),
            ("1.5e-1", Some(0.15)),
            ("0x10", Some(16.0)),
            ("0X1f", Some(31.0)),
            ("0o17", Some(15.0)),
            ("0b101", Some(5.0)),
            ("Infinity", Some(f64::INFINITY)),
            ("-Infinity", Some(f64::NEG_INFINITY)),
            ("12abc", None),
            ("+0x10", None),
            ("0x", None),
            ("1_000", None),
            ("inf", None),
        ];
        for (text, expected) in table {
            let got = Some(js_number(text)).filter(|n| !n.is_nan());
            assert_eq!(
                got.map(f64::to_bits),
                expected.map(f64::to_bits),
                "{text:?}"
            );
        }
        for text in [".", "e5", "1e", "nan", "0b2", "--1", "1 2"] {
            assert!(js_number(text).is_nan(), "{text:?}");
        }
    }

    #[test]
    fn host_is_unset_when_empty_like_probot() {
        assert_eq!(config_with(&[]).unwrap().host, None);
        assert_eq!(config_with(&[("HOST", "")]).unwrap().host, None);
        assert_eq!(
            config_with(&[("HOST", "127.0.0.1")])
                .unwrap()
                .host
                .as_deref(),
            Some("127.0.0.1")
        );
    }

    #[test]
    fn webhook_settings_default_like_probot() {
        let config = config_with(&[]).unwrap();
        assert_eq!(config.webhook_secret, "development");
        assert_eq!(config.webhook_path, "/api/github/webhooks");
        let config =
            config_with(&[("WEBHOOK_SECRET", "s3cret"), ("WEBHOOK_PATH", "/hook")]).unwrap();
        assert_eq!(config.webhook_secret, "s3cret");
        assert_eq!(config.webhook_path, "/hook");
    }

    #[test]
    fn app_id_and_node_env_are_read() {
        let config = config_with(&[("NODE_ENV", "production")]).unwrap();
        assert_eq!(config.app_id.to_bits(), 42.0_f64.to_bits());
        assert_eq!(config.node_env.as_deref(), Some("production"));
    }

    #[test]
    fn app_id_is_a_javascript_number() {
        for value in [" 42 ", "0x2A", "4.2e1"] {
            let config = config_with(&[("APP_ID", value)]).unwrap();
            assert_eq!(config.app_id.to_bits(), 42.0_f64.to_bits(), "{value:?}");
        }
    }
}
