//! The `mergeable` binary.

mod app;
mod config;
mod connection;
mod dotenv;
mod express;
mod metrics;
mod ratelimit;
mod webhook;

use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use anyhow::Context as _;
use app::AppState;
use config::Config;
use socket2::{Domain, Socket, Type};
use tokio::net::{TcpListener, lookup_host};
use tracing::{error, info};
use tracing_subscriber::filter::LevelFilter;
use webhook::{NoHandlers, Webhooks};

/// The startup error for an empty OS CA store (gatekeeper decision 9 item 6).
const NO_TRUSTED_ROOT: &str = "github: the OS CA store holds no certificate, so every HTTPS request to GitHub fails to verify; install the OS CA bundle (ca-certificates)";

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

/// Listens as Node's `listen(port, host)` does: on the first address `host` resolves to, or,
/// without a host, on `::` (dual-stack) with `0.0.0.0` where IPv6 is unavailable.
async fn bind(host: Option<&str>, port: u16) -> io::Result<TcpListener> {
    if let Some(host) = host {
        let address = lookup_host((host, port)).await?.next().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{host} resolves to no address"),
            )
        })?;
        return TcpListener::bind(address).await;
    }
    match dual_stack(port) {
        Err(error)
            if !matches!(
                error.kind(),
                io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
            ) =>
        {
            TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await
        }
        result => result,
    }
}

/// A listener on `[::]` that accepts IPv4 clients too (`IPV6_V6ONLY` off), with the address
/// reuse and backlog libuv sets for Node.
fn dual_stack(port: u16) -> io::Result<TcpListener> {
    let socket = Socket::new(Domain::IPV6, Type::STREAM, None)?;
    socket.set_only_v6(false)?;
    socket.set_reuse_address(true)?;
    socket.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)).into())?;
    socket.listen(511)?;
    socket.set_nonblocking(true)?;
    TcpListener::from_std(socket.into())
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

/// The startup line naming the instant a set `MERGEABLE_TEST_NOW` pins the clock to; the
/// harness reads it to check that the test clock is in effect.
#[cfg(feature = "test-hooks")]
fn fixed_clock_line(
    test_now: Option<&std::ffi::OsStr>,
    clock: &dyn mergeable_core::clock::Clock,
) -> Option<String> {
    test_now.map(|_| format!("clock: fixed at {}", clock.now()))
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
    #[cfg(feature = "test-hooks")]
    if let Some(line) = fixed_clock_line(lookup("MERGEABLE_TEST_NOW").as_deref(), clock.as_ref()) {
        info!("{line}");
    }
    let config = Arc::new(Config::from_env(&text)?);
    #[cfg(feature = "test-hooks")]
    if !config.retry.enabled {
        info!("github: retries and throttling disabled");
    }
    let listener = bind(config.host.as_deref(), config.port)
        .await
        .with_context(|| format!("cannot listen on port {}", config.port))?;
    info!("Listening on http://{}", listener.local_addr()?);
    let webhooks = Arc::new(Webhooks::new(&config, Arc::new(NoHandlers)));
    let state = AppState::new(config, clock, webhooks).context("cannot build the GitHub client")?;
    if state.github.trusts_no_root() {
        error!("{NO_TRUSTED_ROOT}");
    }
    let router = app::router(state);
    // Neither Probot nor mergeable installs a signal handler, so SIGTERM and SIGINT end the
    // process at once, as they end the Node app: no connection is drained.
    match connection::serve(listener, router).await {}
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsString;

    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::{bind, layered, log_level, lossy};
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

    #[cfg(feature = "test-hooks")]
    #[test]
    fn a_set_test_now_is_logged_as_the_fixed_clock() {
        use mergeable_core::clock::{FixedClock, SystemClock};

        let fixed = FixedClock::parse("2024-01-01T00:00:00Z").unwrap();
        let set = OsString::from("2024-01-01T00:00:00Z");
        assert_eq!(
            super::fixed_clock_line(Some(&set), &fixed).as_deref(),
            Some("clock: fixed at 2024-01-01T00:00:00Z")
        );
        assert_eq!(super::fixed_clock_line(None, &SystemClock), None);
    }

    #[tokio::test]
    async fn unset_host_listens_dual_stack() {
        let has_ipv6_loopback = std::net::TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).is_ok();
        let listener = bind(None, 0).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let v4 = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        let (_, peer) = listener.accept().await.unwrap();
        assert_eq!(peer.ip().to_canonical(), Ipv4Addr::LOCALHOST);
        drop(v4);
        if has_ipv6_loopback {
            assert!(listener.local_addr().unwrap().is_ipv6());
            assert!(
                peer.is_ipv6(),
                "IPv4 clients arrive v4-mapped on the [::] socket"
            );
            tokio::net::TcpStream::connect((Ipv6Addr::LOCALHOST, port))
                .await
                .unwrap();
            let (_, peer) = listener.accept().await.unwrap();
            assert_eq!(peer.ip(), Ipv6Addr::LOCALHOST);
        }
    }

    #[tokio::test]
    async fn host_is_resolved_like_node_listen() {
        let listener = bind(Some("127.0.0.1"), 0).await.unwrap();
        assert_eq!(listener.local_addr().unwrap().ip(), Ipv4Addr::LOCALHOST);
        let listener = bind(Some("localhost"), 0).await.unwrap();
        assert!(listener.local_addr().unwrap().ip().is_loopback());
        assert!(bind(Some("no-such-host.invalid"), 0).await.is_err());
    }
}
