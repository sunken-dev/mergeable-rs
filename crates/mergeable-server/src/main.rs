//! The `mergeable` binary.

mod app;
mod config;
mod dotenv;

use std::collections::HashMap;
use std::ffi::OsString;
use std::net::Ipv4Addr;
use std::sync::Arc;

use anyhow::Context as _;
use app::AppState;
use config::Config;
use tokio::net::TcpListener;
use tracing::info;
use tracing_subscriber::filter::LevelFilter;

/// A `LOG_LEVEL` that pino rejects at startup.
#[derive(Debug, thiserror::Error)]
#[error("unknown level {0}")]
struct UnknownLogLevel(String);

/// The level named by `LOG_LEVEL`: pino's levels, which Probot 13's `getLog` takes as given,
/// and `info` when it is unset or empty.
fn log_level(value: Option<&str>) -> Result<LevelFilter, UnknownLogLevel> {
    match value.unwrap_or_default() {
        "" | "info" => Ok(LevelFilter::INFO),
        "trace" => Ok(LevelFilter::TRACE),
        "debug" => Ok(LevelFilter::DEBUG),
        "warn" => Ok(LevelFilter::WARN),
        "error" | "fatal" => Ok(LevelFilter::ERROR),
        "silent" => Ok(LevelFilter::OFF),
        other => Err(UnknownLogLevel(other.to_owned())),
    }
}

/// A lookup that prefers the process environment: like `dotenv.config()`, a variable that
/// is set, even to the empty string or to a value that is not UTF-8, is not overridden by
/// `.env` (dotenv main.js:99-104).
fn layered<'a>(
    process: impl Fn(&str) -> Option<OsString> + 'a,
    dotenv: &'a HashMap<String, String>,
) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |name| process(name).or_else(|| dotenv.get(name).map(OsString::from))
}

/// A lookup of text values: a value that is not valid UTF-8 reads with U+FFFD in its place,
/// as Node's `process.env` decodes it.
fn lossy(lookup: impl Fn(&str) -> Option<OsString>) -> impl Fn(&str) -> Option<String> {
    move |name| lookup(name).map(|value| value.to_string_lossy().into_owned())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let dotenv = std::fs::read(".env").map_or_else(
        |_| HashMap::new(),
        |bytes| dotenv::parse(&String::from_utf8_lossy(&bytes)),
    );
    let lookup = layered(|name| std::env::var_os(name), &dotenv);
    let text = lossy(&lookup);
    tracing_subscriber::fmt()
        .with_max_level(log_level(text("LOG_LEVEL").as_deref())?)
        .init();
    let clock = mergeable_core::clock::clock_from_env(&lookup)?;
    let config = Arc::new(Config::from_env(&text)?);
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, config.port))
        .await
        .with_context(|| format!("cannot listen on port {}", config.port))?;
    info!("Listening on http://{}", listener.local_addr()?);
    let router = app::router(AppState { config, clock });
    // Neither Probot nor mergeable installs a signal handler, so SIGTERM and SIGINT end the
    // process at once, as they end the Node app: no connection is drained.
    match app::serve(listener, router).await {}
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsString;

    use super::{layered, log_level, lossy};
    use tracing_subscriber::filter::LevelFilter;

    #[test]
    fn process_environment_beats_dotenv() {
        let process = HashMap::from([("APP_ID", ""), ("PORT", "9000")]);
        let dotenv = HashMap::from([
            ("APP_ID".to_owned(), "7".to_owned()),
            ("PORT".to_owned(), "8080".to_owned()),
            ("WEBHOOK_SECRET".to_owned(), "from-file".to_owned()),
        ]);
        let lookup = layered(|name| process.get(name).map(OsString::from), &dotenv);
        assert_eq!(lookup("APP_ID"), Some(OsString::new()));
        assert_eq!(lookup("PORT"), Some(OsString::from("9000")));
        assert_eq!(lookup("WEBHOOK_SECRET"), Some(OsString::from("from-file")));
        assert_eq!(lookup("GHE_HOST"), None);
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_process_value_is_not_overridden() {
        use std::os::unix::ffi::OsStringExt as _;

        let dotenv = HashMap::from([("PRIVATE_KEY".to_owned(), "from-file".to_owned())]);
        let raw = OsString::from_vec(vec![0xff, 0xfe]);
        let lookup = layered(|_| Some(raw.clone()), &dotenv);
        assert_eq!(
            lookup("PRIVATE_KEY"),
            Some(OsString::from_vec(vec![0xff, 0xfe]))
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_value_reads_lossily_like_node() {
        use std::os::unix::ffi::OsStringExt as _;

        let lookup = |_: &str| Some(OsString::from_vec(vec![b'a', 0xff, b'b']));
        assert_eq!(lossy(lookup)("X").as_deref(), Some("a\u{FFFD}b"));
    }

    #[test]
    fn log_level_follows_pino() {
        for (value, level) in [
            (None, LevelFilter::INFO),
            (Some(""), LevelFilter::INFO),
            (Some("trace"), LevelFilter::TRACE),
            (Some("debug"), LevelFilter::DEBUG),
            (Some("info"), LevelFilter::INFO),
            (Some("warn"), LevelFilter::WARN),
            (Some("error"), LevelFilter::ERROR),
            (Some("fatal"), LevelFilter::ERROR),
            (Some("silent"), LevelFilter::OFF),
        ] {
            assert_eq!(log_level(value).unwrap(), level, "{value:?}");
        }
        for value in ["INFO", "verbose", " info"] {
            assert_eq!(
                log_level(Some(value)).unwrap_err().to_string(),
                format!("unknown level {value}")
            );
        }
    }
}
