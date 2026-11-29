//! The `mergeable` binary.

#[allow(
    dead_code,
    reason = "the settings are read by the routes that use them, not by the binary's startup"
)]
mod config;
mod dotenv;

use std::collections::HashMap;
use std::ffi::OsString;

use config::Config;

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

fn main() -> anyhow::Result<()> {
    let dotenv = std::fs::read(".env").map_or_else(
        |_| HashMap::new(),
        |bytes| dotenv::parse(&String::from_utf8_lossy(&bytes)),
    );
    let lookup = layered(|name| std::env::var_os(name), &dotenv);
    let _clock = mergeable_core::clock::clock_from_env(&lookup)?;
    let _config = Config::from_env(lossy(&lookup))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsString;

    use super::{layered, lossy};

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
}
