//! The time source of the app, injectable so tests can pin the current instant.

use std::ffi::OsString;
use std::sync::Arc;

use jiff::Timestamp;

/// A source of the current instant.
pub trait Clock: Send + Sync + std::fmt::Debug {
    /// The current instant.
    fn now(&self) -> Timestamp;
}

/// The wall clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }
}

/// A clock pinned to one instant.
#[cfg(feature = "test-hooks")]
#[derive(Debug, Clone, Copy)]
pub struct FixedClock(Timestamp);

/// The error of parsing a `MERGEABLE_TEST_NOW` value.
#[cfg(feature = "test-hooks")]
#[derive(Debug, thiserror::Error)]
#[error("MERGEABLE_TEST_NOW must be an RFC 3339 timestamp, got {value:?}: {source}")]
pub struct ParseFixedClockError {
    value: String,
    source: jiff::Error,
}

#[cfg(feature = "test-hooks")]
impl FixedClock {
    /// Pins the clock to an RFC 3339 timestamp such as `2024-01-01T00:00:00Z`.
    ///
    /// # Errors
    ///
    /// Returns an error when `value` is not a valid timestamp.
    pub fn parse(value: &str) -> Result<Self, ParseFixedClockError> {
        value
            .parse()
            .map(Self)
            .map_err(|source| ParseFixedClockError {
                value: value.to_owned(),
                source,
            })
    }
}

#[cfg(feature = "test-hooks")]
impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// The error of choosing the process clock from the environment.
#[derive(Debug, thiserror::Error)]
pub enum ClockError {
    /// `MERGEABLE_TEST_NOW` is set to a value that is not valid UTF-8.
    #[error("MERGEABLE_TEST_NOW is not valid UTF-8")]
    NotUnicode,
    /// `MERGEABLE_TEST_NOW` is not a valid timestamp.
    #[cfg(feature = "test-hooks")]
    #[error(transparent)]
    Parse(#[from] ParseFixedClockError),
}

/// The clock the process runs with, reading its variable through `vars`.
///
/// With the `test-hooks` feature, a set `MERGEABLE_TEST_NOW` pins the clock to
/// that instant and an unset one gives the wall clock. Without the feature the
/// variable is never read.
///
/// # Errors
///
/// With the `test-hooks` feature, returns an error when `MERGEABLE_TEST_NOW`
/// is set to something other than an RFC 3339 timestamp.
#[cfg(feature = "test-hooks")]
pub fn clock_from_env(
    vars: impl Fn(&str) -> Option<OsString>,
) -> Result<Arc<dyn Clock>, ClockError> {
    match vars("MERGEABLE_TEST_NOW") {
        Some(value) => {
            let value = value.into_string().map_err(|_| ClockError::NotUnicode)?;
            Ok(Arc::new(FixedClock::parse(&value)?))
        }
        None => Ok(Arc::new(SystemClock)),
    }
}

/// The clock the process runs with: the wall clock.
///
/// # Errors
///
/// Never fails without the `test-hooks` feature.
#[cfg(not(feature = "test-hooks"))]
pub fn clock_from_env(
    _vars: impl Fn(&str) -> Option<OsString>,
) -> Result<Arc<dyn Clock>, ClockError> {
    Ok(Arc::new(SystemClock))
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::process::Command;

    use super::*;

    type TestResult = Result<(), Box<dyn Error>>;

    const CHILD: &str = "MERGEABLE_CLOCK_TEST_CHILD";
    const TEST_NOW: &str = "MERGEABLE_TEST_NOW";

    fn is_child() -> bool {
        std::env::var_os(CHILD).is_some()
    }

    /// Runs one test of this module in a child process with the given
    /// environment, so the test process's own environment stays untouched.
    fn run_in_child(test: &str, configure: impl FnOnce(&mut Command)) -> TestResult {
        let mut command = Command::new(std::env::current_exe()?);
        command
            .args(["--exact", &format!("clock::tests::{test}")])
            .env(CHILD, "1")
            .env_remove(TEST_NOW);
        configure(&mut command);
        let output = command.output()?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "child failed: {stdout}");
        assert!(stdout.contains("1 passed"), "child ran no test: {stdout}");
        Ok(())
    }

    fn skew_from_wall_clock(clock: &dyn Clock) -> i64 {
        clock.now().duration_since(Timestamp::now()).as_secs().abs()
    }

    #[test]
    fn system_clock_tracks_the_wall_clock() {
        assert!(skew_from_wall_clock(&SystemClock) < 5);
    }

    #[cfg(not(feature = "test-hooks"))]
    #[test]
    fn system_clock_ignores_test_now_without_feature() -> TestResult {
        if is_child() {
            assert!(
                skew_from_wall_clock(clock_from_env(|name| std::env::var_os(name))?.as_ref()) < 5
            );
            return Ok(());
        }
        run_in_child("system_clock_ignores_test_now_without_feature", |c| {
            c.env(TEST_NOW, "2000-01-01T00:00:00Z");
        })
    }

    #[cfg(feature = "test-hooks")]
    mod test_hooks {
        use super::*;

        #[test]
        fn fixed_clock_returns_the_configured_instant() -> TestResult {
            let clock = FixedClock::parse("2024-01-01T00:00:00Z")?;
            let expected: Timestamp = "2024-01-01T00:00:00Z".parse()?;
            assert_eq!(clock.now(), expected);
            std::thread::sleep(std::time::Duration::from_millis(10));
            assert_eq!(clock.now(), expected);
            Ok(())
        }

        #[test]
        fn invalid_test_now_is_rejected() {
            let error = FixedClock::parse("nope").unwrap_err();
            assert!(error.to_string().contains(TEST_NOW), "{error}");
        }

        #[test]
        fn clock_from_env_reads_the_given_lookup() -> TestResult {
            let lookup = |name: &str| {
                (name == TEST_NOW).then(|| std::ffi::OsString::from("2000-01-01T00:00:00Z"))
            };
            let expected: Timestamp = "2000-01-01T00:00:00Z".parse()?;
            assert_eq!(clock_from_env(lookup)?.now(), expected);
            Ok(())
        }

        #[test]
        fn clock_from_env_honours_test_now() -> TestResult {
            if is_child() {
                let expected: Timestamp = "2000-01-01T00:00:00Z".parse()?;
                assert_eq!(
                    clock_from_env(|name| std::env::var_os(name))?.now(),
                    expected
                );
                return Ok(());
            }
            run_in_child("test_hooks::clock_from_env_honours_test_now", |c| {
                c.env(TEST_NOW, "2000-01-01T00:00:00Z");
            })
        }

        #[test]
        fn clock_from_env_rejects_an_invalid_test_now() -> TestResult {
            if is_child() {
                let error = clock_from_env(|name| std::env::var_os(name)).unwrap_err();
                assert!(matches!(error, ClockError::Parse(_)), "{error}");
                assert!(error.to_string().contains(TEST_NOW), "{error}");
                return Ok(());
            }
            run_in_child(
                "test_hooks::clock_from_env_rejects_an_invalid_test_now",
                |c| {
                    c.env(TEST_NOW, "nope");
                },
            )
        }

        #[cfg(unix)]
        #[test]
        fn clock_from_env_rejects_a_non_unicode_test_now() -> TestResult {
            use std::os::unix::ffi::OsStrExt;

            if is_child() {
                let error = clock_from_env(|name| std::env::var_os(name)).unwrap_err();
                assert!(matches!(error, ClockError::NotUnicode), "{error}");
                return Ok(());
            }
            run_in_child(
                "test_hooks::clock_from_env_rejects_a_non_unicode_test_now",
                |c| {
                    c.env(TEST_NOW, std::ffi::OsStr::from_bytes(b"\xff\xfe"));
                },
            )
        }

        #[test]
        fn clock_from_env_without_test_now_is_the_system_clock() -> TestResult {
            if is_child() {
                assert!(
                    skew_from_wall_clock(clock_from_env(|name| std::env::var_os(name))?.as_ref())
                        < 5
                );
                return Ok(());
            }
            run_in_child(
                "test_hooks::clock_from_env_without_test_now_is_the_system_clock",
                |_| {},
            )
        }
    }
}
