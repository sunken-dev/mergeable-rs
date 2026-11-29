//! The `mergeable` binary.

#[allow(
    dead_code,
    reason = "the settings are read by the routes that use them, not by the binary's startup"
)]
mod config;

use std::ffi::OsString;

use config::Config;

/// A lookup of text values: a value that is not valid UTF-8 reads with U+FFFD in its place,
/// as Node's `process.env` decodes it.
fn lossy(lookup: impl Fn(&str) -> Option<OsString>) -> impl Fn(&str) -> Option<String> {
    move |name| lookup(name).map(|value| value.to_string_lossy().into_owned())
}

fn main() -> anyhow::Result<()> {
    let lookup = |name: &str| std::env::var_os(name);
    let _clock = mergeable_core::clock::clock_from_env(lookup)?;
    let _config = Config::from_env(lossy(lookup))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::lossy;

    #[cfg(unix)]
    #[test]
    fn non_utf8_value_reads_lossily_like_node() {
        use std::os::unix::ffi::OsStringExt as _;

        let lookup = |_: &str| Some(OsString::from_vec(vec![b'a', 0xff, b'b']));
        assert_eq!(lossy(lookup)("X").as_deref(), Some("a\u{FFFD}b"));
    }
}
