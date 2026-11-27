//! Comparison of a normalized run with its golden.
//!
//! Requests are compared per fake as multisets: arrival order only matters
//! where the golden's ordering constraints require it. How strictly a run is
//! compared also depends on which system made it, see [`Side`].
//!
//! Texts are compared verbatim, except a golden `<js-error>` placeholder at an
//! error site of mergeable's templates (design section 5.4: the Rust app must
//! fail at the same place, with its own message). There it stands for any
//! non-empty one-line message that mergeable does not author itself:
//! - description of an errored validation, `:heavy_exclamation_mark: ***<js-error>***`:
//!   the message runs to the next `***`. The status icon is compared verbatim,
//!   so a passed or failed validation's description never matches;
//! - a `{{{details.error}}}` line, `Error : <js-error>` at the start of a line
//!   (after indentation): the message runs to the end of the line;
//! - the first line of the stack fenced by the internal-error path, directly
//!   followed by `<js-stack>`: the message runs to the end of the line;
//! - the error ending mergeable's action-error comment (reference
//!   `lib/flex/lib/processWorkflow.js:138-145`), `##### Error Details` …
//!   `<js-error>` at the end of the text: the message runs to the end;
//! - the error after `Unsupported validator ` in an errored description
//!   (reference `lib/validators/lib/logicalConnectiveValidatorProcessor.js:30-38`),
//!   `:heavy_exclamation_mark: ***Unsupported validator <js-error>***`: the
//!   message runs to the next `***`;
//! - a whole text `Error: <Kind> have thrown <js-error>`, the check-run summary of
//!   reference `lib/flex/lib/processWorkflow.js:19-35`: the message runs to the end;
//! - the error of a GitHub API error item of the invalid-configuration summary
//!   (reference `lib/configuration/configuration.js:202-205`,
//!   `lib/settings/settings.js:145-147`), `... Error from api: <js-error>`: the
//!   message runs to the item's end (next `\n- ` or the documentation footer);
//! - an item `\n- <js-error> \n` of an errored and/or description
//!   (`:heavy_exclamation_mark: ***Error occurred: \n`): the message runs to the
//!   item's closing ` \n`.
//!
//! A golden `<js-stack>` directly before that fence's close (with only the
//! stack's first line since its open) stands for any text, possibly empty, up
//! to the close.
//!
//! A golden `<config-plugin-error>` (library text, design section 5.4) at that
//! GitHub API error item stands for the same kind of message as `<js-error>`
//! there: the port's own one-line, non-mergeable message up to the item's end.
//!
//! The library-text placeholders `<octokit-error>` (Octokit's `HttpError` text)
//! and `<redis-error>` (ioredis' `ReplyError` text) stand for the same message
//! as `<js-error>` at each of the sites above.
//!
//! A golden `<js-error>`, `<octokit-error>` or `<redis-error>` that makes up a
//! whole text (the Invalid Filters summary of reference
//! `lib/flex/lib/processWorkflow.js:47-79`), or the whole error of Probot's
//! handler-error response `{"error":"<js-error>"}`, stands for the port's own
//! one-line, non-mergeable message (JSON-decoded in the response).
//!
//! A placeholder anywhere else only matches itself.

use std::collections::BTreeSet;
use std::fmt;

use crate::expected::{
    DeliveryResult, Expected, ExpectedRequest, HttpRecord, OrderingConstraint, RacyRead,
};
use crate::normalize::{
    ACTION_ERROR_OPEN, AND_OR_ERROR_OPEN, AND_OR_ITEM_CLOSE, AND_OR_ITEM_OPEN, CONFIG_PLUGIN_ERROR,
    DESCRIPTION_CLOSE, ERROR_DESCRIPTION_OPEN, ERROR_LINE_LABEL, HANDLER_ERROR_CLOSE,
    HANDLER_ERROR_OPEN, JS_ERROR, JS_STACK, OCTOKIT_ERROR, REDIS_ERROR, REGISTER_ERROR_OPENS,
    STACK_CLOSE, STACK_OPEN, UNSUPPORTED_VALIDATOR_OPEN, ends_with_github_api_error_open,
    is_mergeable_authored, summary_item_len,
};

/// The fake a request was sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    /// Fake GitHub.
    Github,
    /// Fake Jira.
    Jira,
    /// Fake web host.
    Web,
    /// Fake webhook proxy.
    Proxy,
}

/// Which system produced the run compared with the golden.
///
/// On every side except an undefined port, GitHub requests are first bound
/// to the golden's requests; the left-over exact copies of one of the golden's
/// `racy_reads` are only counted, and their number must lie in the declared
/// range (gatekeeper decision 3, amended). Everything else is compared as usual.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The JS reference the goldens are recorded from (`cargo xtask record`,
    /// `MERGEABLE_SUT=js`): everything is compared exactly, a SUT exit and
    /// the `<sut-exited>` marker included.
    Reference,
    /// The Rust port. Where the reference crashed (golden `sut_exited` set),
    /// the port must survive: its `sut_exited` must be absent and a golden
    /// `<sut-exited>` response matches any response; requests are still
    /// compared exactly. With `undefined` (design section 5.4) only safety is
    /// checked: the port did not exit, made no request other than GET or HEAD
    /// to any fake; every other difference is ignored.
    Port {
        /// The scenario is marked `undefined: true`.
        undefined: bool,
    },
}

/// One difference between the golden and a run.
#[derive(Debug, Clone, PartialEq)]
pub enum Mismatch {
    /// The golden request was not made.
    Missing {
        /// Fake the request belongs to.
        host: Host,
        /// The golden request.
        request: ExpectedRequest,
    },
    /// A request the golden does not have was made.
    Extra {
        /// Fake the request was sent to.
        host: Host,
        /// The request made.
        request: ExpectedRequest,
    },
    /// A request was made to the golden's method and path, but differs.
    BodyDiff {
        /// Fake the requests belong to.
        host: Host,
        /// The golden request.
        expected: ExpectedRequest,
        /// The request made.
        actual: ExpectedRequest,
        /// Differing query, headers and body fields, one per line.
        diff: String,
    },
    /// The requests of an ordering constraint arrived in the wrong order.
    Order(OrderingConstraint),
    /// A webhook delivery got a different response.
    Delivery {
        /// Index of the delivery.
        index: usize,
        /// The golden response.
        expected: DeliveryResult,
        /// The response given.
        actual: DeliveryResult,
    },
    /// The number of delivery responses differs.
    DeliveryCount {
        /// Golden count.
        expected: usize,
        /// Actual count.
        actual: usize,
    },
    /// A harness HTTP call got a different response.
    Http {
        /// Index of the call.
        index: usize,
        /// The golden response.
        expected: HttpRecord,
        /// The response given.
        actual: HttpRecord,
    },
    /// The number of HTTP call responses differs.
    HttpCount {
        /// Golden count.
        expected: usize,
        /// Actual count.
        actual: usize,
    },
    /// The number of requests matching a golden racy-read declaration is out of its range.
    RacyReadCount {
        /// The declaration.
        read: RacyRead,
        /// Matching requests the run sent.
        actual: usize,
    },
    /// The port wrote to a fake in an undefined scenario.
    UndefinedWrite {
        /// Fake the request was sent to.
        host: Host,
        /// The request made.
        request: ExpectedRequest,
    },
    /// The SUT exited differently (or exited where it should have kept running).
    SutExited {
        /// Golden exit code; `None` when the SUT was still running.
        expected: Option<i64>,
        /// Actual exit code.
        actual: Option<i64>,
    },
}

/// Renders mismatches for a person, one paragraph per mismatch.
#[must_use]
pub fn report(mismatches: &[Mismatch]) -> String {
    mismatches
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n\n")
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Github => "GitHub",
            Self::Jira => "Jira",
            Self::Web => "web",
            Self::Proxy => "proxy",
        })
    }
}

fn pretty(value: &impl serde::Serialize) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|error| format!("<unprintable: {error}>"))
}

fn exit_state(code: Option<i64>) -> String {
    code.map_or_else(
        || "still running".to_owned(),
        |code| format!("exit code {code}"),
    )
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { host, request } => write!(
                f,
                "missing {host} request {} {}:\n{}",
                request.method,
                request.path,
                pretty(request)
            ),
            Self::Extra { host, request } => write!(
                f,
                "extra {host} request {} {}:\n{}",
                request.method,
                request.path,
                pretty(request)
            ),
            Self::BodyDiff {
                host,
                expected,
                diff,
                ..
            } => write!(
                f,
                "{host} request {} {} differs:\n{diff}",
                expected.method, expected.path
            ),
            Self::Order(constraint) => write!(
                f,
                "order: requests[{}] must arrive before requests[{}]",
                constraint.before, constraint.after
            ),
            Self::Delivery {
                index,
                expected,
                actual,
            } => write!(
                f,
                "delivery {index}: expected {}, got {}",
                pretty(expected),
                pretty(actual)
            ),
            Self::DeliveryCount { expected, actual } => {
                write!(f, "deliveries: expected {expected}, got {actual}")
            }
            Self::Http {
                index,
                expected,
                actual,
            } => write!(
                f,
                "http call {index}: expected {}, got {}",
                pretty(expected),
                pretty(actual)
            ),
            Self::HttpCount { expected, actual } => {
                write!(f, "http calls: expected {expected}, got {actual}")
            }
            Self::RacyReadCount { read, actual } => write!(
                f,
                "racy read {} {}: expected {} to {} extra copies, got {actual} ({})",
                read.method, read.path, read.min, read.max, read.reason
            ),
            Self::UndefinedWrite { host, request } => write!(
                f,
                "undefined scenario: {host} request {} {} writes:\n{}",
                request.method,
                request.path,
                pretty(request)
            ),
            Self::SutExited { expected, actual } => write!(
                f,
                "SUT exit: expected {}, got {}",
                exit_state(*expected),
                exit_state(*actual)
            ),
        }
    }
}

/// Compares a normalized run (`actual`) with the golden (`expected`).
/// `actual.ordering` is not used: the golden's constraints are checked
/// against the arrival order of `actual.requests`.
///
/// # Errors
/// Returns every mismatch found.
pub fn compare(expected: &Expected, actual: &Expected, side: Side) -> Result<(), Vec<Mismatch>> {
    let mut mismatches = Vec::new();
    if side == (Side::Port { undefined: true }) {
        check_undefined(actual, &mut mismatches);
        return if mismatches.is_empty() {
            Ok(())
        } else {
            Err(mismatches)
        };
    }
    let matched = compare_requests(
        Host::Github,
        &expected.requests,
        &actual.requests,
        &expected.racy_reads,
        &mut mismatches,
    );
    for constraint in &expected.ordering {
        if let (Some(Some(before)), Some(Some(after))) = (
            matched.get(constraint.before),
            matched.get(constraint.after),
        ) && before > after
        {
            mismatches.push(Mismatch::Order(constraint.clone()));
        }
    }
    compare_requests(
        Host::Jira,
        &expected.jira_requests,
        &actual.jira_requests,
        &[],
        &mut mismatches,
    );
    compare_requests(
        Host::Web,
        &expected.web_requests,
        &actual.web_requests,
        &[],
        &mut mismatches,
    );
    compare_requests(
        Host::Proxy,
        &expected.proxy_requests,
        &actual.proxy_requests,
        &[],
        &mut mismatches,
    );
    compare_responses(expected, actual, side, &mut mismatches);
    let exit_differs = match side {
        Side::Reference => expected.sut_exited != actual.sut_exited,
        Side::Port { .. } => actual.sut_exited.is_some(),
    };
    if exit_differs {
        mismatches.push(Mismatch::SutExited {
            expected: expected.sut_exited,
            actual: actual.sut_exited,
        });
    }
    if mismatches.is_empty() {
        Ok(())
    } else {
        Err(mismatches)
    }
}

/// For each golden request, the index of the actual request it is bound
/// to: the k-th golden request among equal ones binds to the k-th equal
/// actual request in arrival order; `None` when there is none left.
#[must_use]
pub fn arrival_positions(
    expected: &[ExpectedRequest],
    actual: &[ExpectedRequest],
) -> Vec<Option<usize>> {
    bind_equal(expected, actual).0
}

fn bind_equal(
    expected: &[ExpectedRequest],
    actual: &[ExpectedRequest],
) -> (Vec<Option<usize>>, Vec<bool>) {
    let mut used = vec![false; actual.len()];
    let matched = expected
        .iter()
        .map(|wanted| {
            let index = (0..actual.len())
                .find(|&index| !used[index] && request_matches(wanted, &actual[index]))?;
            used[index] = true;
            Some(index)
        })
        .collect();
    (matched, used)
}

/// Binds golden requests to equal actual requests ([`arrival_positions`]),
/// counts the remaining actual requests that are copies of a racy-read
/// declaration (their number must lie in its range), and reports what is
/// left over. Returns, per golden request, the index of the actual request it
/// matched.
fn compare_requests(
    host: Host,
    expected: &[ExpectedRequest],
    actual: &[ExpectedRequest],
    racy: &[RacyRead],
    mismatches: &mut Vec<Mismatch>,
) -> Vec<Option<usize>> {
    let (matched, mut used) = bind_equal(expected, actual);
    let mut extras = vec![0; racy.len()];
    for (index, request) in actual.iter().enumerate() {
        if !used[index]
            && let Some(read) = racy.iter().position(|read| read.matches(request))
        {
            extras[read] += 1;
            used[index] = true;
        }
    }
    for (read, count) in racy.iter().zip(extras) {
        if !(read.min..=read.max).contains(&count) {
            mismatches.push(Mismatch::RacyReadCount {
                read: read.clone(),
                actual: count,
            });
        }
    }
    for (wanted, _) in expected
        .iter()
        .zip(&matched)
        .filter(|(_, found)| found.is_none())
    {
        let similar = (0..actual.len()).find(|&index| {
            !used[index]
                && actual[index].method == wanted.method
                && actual[index].path == wanted.path
        });
        mismatches.push(match similar {
            Some(index) => {
                used[index] = true;
                Mismatch::BodyDiff {
                    host,
                    expected: wanted.clone(),
                    actual: actual[index].clone(),
                    diff: describe_diff(wanted, &actual[index]),
                }
            }
            None => Mismatch::Missing {
                host,
                request: wanted.clone(),
            },
        });
    }
    for (request, _) in actual.iter().zip(&used).filter(|(_, used)| !**used) {
        mismatches.push(Mismatch::Extra {
            host,
            request: request.clone(),
        });
    }
    matched
}

/// Safety of the port in an undefined scenario: it must not exit and must
/// not send anything but GET or HEAD requests.
fn check_undefined(actual: &Expected, mismatches: &mut Vec<Mismatch>) {
    let hosts = [
        (Host::Github, &actual.requests),
        (Host::Jira, &actual.jira_requests),
        (Host::Web, &actual.web_requests),
        (Host::Proxy, &actual.proxy_requests),
    ];
    for (host, requests) in hosts {
        for request in requests {
            if !["GET", "HEAD"].contains(&request.method.as_str()) {
                mismatches.push(Mismatch::UndefinedWrite {
                    host,
                    request: request.clone(),
                });
            }
        }
    }
    if actual.sut_exited.is_some() {
        mismatches.push(Mismatch::SutExited {
            expected: None,
            actual: actual.sut_exited,
        });
    }
}

fn compare_responses(
    expected: &Expected,
    actual: &Expected,
    side: Side,
    mismatches: &mut Vec<Mismatch>,
) {
    let port = matches!(side, Side::Port { .. });
    if expected.deliveries.len() != actual.deliveries.len() {
        mismatches.push(Mismatch::DeliveryCount {
            expected: expected.deliveries.len(),
            actual: actual.deliveries.len(),
        });
    }
    for (index, (wanted, got)) in expected
        .deliveries
        .iter()
        .zip(&actual.deliveries)
        .enumerate()
    {
        if port && wanted.is_sut_exited() {
            continue;
        }
        if wanted.status != got.status || !text_matches(&wanted.body, &got.body) {
            mismatches.push(Mismatch::Delivery {
                index,
                expected: wanted.clone(),
                actual: got.clone(),
            });
        }
    }
    if expected.http.len() != actual.http.len() {
        mismatches.push(Mismatch::HttpCount {
            expected: expected.http.len(),
            actual: actual.http.len(),
        });
    }
    for (index, (wanted, got)) in expected.http.iter().zip(&actual.http).enumerate() {
        if port
            && wanted.is_sut_exited()
            && (&wanted.method, &wanted.path) == (&got.method, &got.path)
        {
            continue;
        }
        if (&wanted.method, &wanted.path, wanted.status) != (&got.method, &got.path, got.status)
            || !text_matches(&wanted.body, &got.body)
        {
            mismatches.push(Mismatch::Http {
                index,
                expected: wanted.clone(),
                actual: got.clone(),
            });
        }
    }
}

fn request_matches(expected: &ExpectedRequest, actual: &ExpectedRequest) -> bool {
    expected.method == actual.method
        && expected.path == actual.path
        && expected.query == actual.query
        && expected.headers == actual.headers
        && match (&expected.body, &actual.body) {
            (Some(wanted), Some(got)) => json_matches(wanted, got),
            (wanted, got) => wanted == got,
        }
}

fn json_matches(expected: &serde_json::Value, actual: &serde_json::Value) -> bool {
    use serde_json::Value;
    match (expected, actual) {
        (Value::String(wanted), Value::String(got)) => text_matches(wanted, got),
        (Value::Array(wanted), Value::Array(got)) => {
            wanted.len() == got.len() && wanted.iter().zip(got).all(|(w, g)| json_matches(w, g))
        }
        (Value::Object(wanted), Value::Object(got)) => {
            wanted.len() == got.len()
                && wanted
                    .iter()
                    .all(|(key, w)| got.get(key).is_some_and(|g| json_matches(w, g)))
        }
        _ => expected == actual,
    }
}

/// Where the text standing for a placeholder at an error site ends.
enum SiteEnd {
    /// At the next [`DESCRIPTION_CLOSE`]; a runtime error message.
    DescriptionClose,
    /// At the end of the line; a runtime error message.
    LineEnd,
    /// At the next [`STACK_CLOSE`]; any stack text, possibly empty.
    StackClose,
    /// At the next [`AND_OR_ITEM_CLOSE`]; a runtime error message.
    ItemClose,
    /// At the end of the text; a runtime error message.
    TextEnd,
    /// At the closing quote of the handler-error response; a runtime error
    /// message, JSON-escaped.
    JsonStringEnd,
    /// At the end of the invalid-configuration summary item; a runtime error message.
    SummaryItemEnd,
}

/// The first golden placeholder at an error site at or after `from`: its offset, its length and
/// where the text it stands for ends.
fn next_error_site(expected: &str, from: usize) -> Option<(usize, usize, SiteEnd)> {
    let mut placeholders: Vec<(usize, &str)> = expected
        .match_indices(JS_ERROR)
        .chain(expected.match_indices(JS_STACK))
        .chain(expected.match_indices(CONFIG_PLUGIN_ERROR))
        .chain(expected.match_indices(OCTOKIT_ERROR))
        .chain(expected.match_indices(REDIS_ERROR))
        .filter(|&(at, _)| at >= from)
        .collect();
    placeholders.sort_unstable();
    placeholders.into_iter().find_map(|(at, placeholder)| {
        let (before, after) = (&expected[..at], &expected[at + placeholder.len()..]);
        site_end(placeholder, before, after).map(|end| (at, placeholder.len(), end))
    })
}

fn site_end(placeholder: &str, before: &str, after: &str) -> Option<SiteEnd> {
    if [OCTOKIT_ERROR, REDIS_ERROR, JS_ERROR].contains(&placeholder) {
        if before.is_empty() && after.is_empty() {
            return Some(SiteEnd::TextEnd);
        }
        if before == HANDLER_ERROR_OPEN && after == HANDLER_ERROR_CLOSE {
            return Some(SiteEnd::JsonStringEnd);
        }
    }
    if placeholder == CONFIG_PLUGIN_ERROR {
        return (ends_with_github_api_error_open(before) && summary_item_len(after) == Some(0))
            .then_some(SiteEnd::SummaryItemEnd);
    }
    if placeholder == JS_STACK {
        let header_start = before.rfind(STACK_OPEN)? + STACK_OPEN.len();
        return (!before[header_start..].contains('\n') && after.starts_with(STACK_CLOSE))
            .then_some(SiteEnd::StackClose);
    }
    if before.ends_with(ERROR_DESCRIPTION_OPEN) && after.starts_with(DESCRIPTION_CLOSE) {
        return Some(SiteEnd::DescriptionClose);
    }
    if before.ends_with(&format!(
        "{ERROR_DESCRIPTION_OPEN}{UNSUPPORTED_VALIDATOR_OPEN}"
    )) && after.starts_with(DESCRIPTION_CLOSE)
    {
        return Some(SiteEnd::DescriptionClose);
    }
    if REGISTER_ERROR_OPENS.contains(&before) && after.is_empty() {
        return Some(SiteEnd::TextEnd);
    }
    if ends_with_github_api_error_open(before) && summary_item_len(after) == Some(0) {
        return Some(SiteEnd::SummaryItemEnd);
    }
    if before.ends_with(ACTION_ERROR_OPEN) && after.is_empty() {
        return Some(SiteEnd::TextEnd);
    }
    if before.ends_with(STACK_OPEN) && after.starts_with(JS_STACK) {
        return Some(SiteEnd::LineEnd);
    }
    if before.ends_with(&format!("\n{AND_OR_ITEM_OPEN}"))
        && after.starts_with(AND_OR_ITEM_CLOSE)
        && let Some(open) = before.rfind(ERROR_DESCRIPTION_OPEN)
    {
        let description = &before[open + ERROR_DESCRIPTION_OPEN.len()..];
        if description.starts_with(AND_OR_ERROR_OPEN) && !description.contains(DESCRIPTION_CLOSE) {
            return Some(SiteEnd::ItemClose);
        }
    }
    let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
    let at_line_start = before[line_start..]
        .strip_suffix(ERROR_LINE_LABEL)
        .is_some_and(|indent| indent.chars().all(|c| c == ' ' || c == '\t'));
    (at_line_start && (after.is_empty() || after.starts_with('\n'))).then_some(SiteEnd::LineEnd)
}

/// Whether `actual` equals the golden text `expected`, where each placeholder at
/// an error site stands for one runtime error message (see the module docs).
fn text_matches(expected: &str, actual: &str) -> bool {
    let (mut from, mut actual) = (0, actual);
    while let Some((at, placeholder_len, end)) = next_error_site(expected, from) {
        let Some(rest) = actual.strip_prefix(&expected[from..at]) else {
            return false;
        };
        let len = match end {
            SiteEnd::DescriptionClose => rest
                .find(DESCRIPTION_CLOSE)
                .filter(|&len| is_runtime_error_message(&rest[..len])),
            SiteEnd::LineEnd => Some(rest.find('\n').unwrap_or(rest.len()))
                .filter(|&len| is_runtime_error_message(&rest[..len])),
            SiteEnd::StackClose => rest.find(STACK_CLOSE),
            SiteEnd::TextEnd => {
                Some(rest.len()).filter(|&len| is_runtime_error_message(&rest[..len]))
            }
            SiteEnd::SummaryItemEnd => {
                summary_item_len(rest).filter(|&len| is_runtime_error_message(&rest[..len]))
            }
            SiteEnd::JsonStringEnd => {
                rest.strip_suffix(HANDLER_ERROR_CLOSE)
                    .map(str::len)
                    .filter(|&len| {
                        serde_json::from_str::<String>(&format!("\"{}\"", &rest[..len]))
                            .is_ok_and(|message| is_runtime_error_message(&message))
                    })
            }
            SiteEnd::ItemClose => rest
                .find(AND_OR_ITEM_CLOSE)
                .filter(|&len| is_runtime_error_message(&rest[..len])),
        };
        let Some(len) = len else {
            return false;
        };
        from = at + placeholder_len;
        actual = &rest[len..];
    }
    expected[from..] == *actual
}

/// Whether `message` can stand for a golden `<js-error>`: one non-empty line
/// that mergeable does not author.
fn is_runtime_error_message(message: &str) -> bool {
    !message.trim().is_empty() && !message.contains('\n') && !is_mergeable_authored(message)
}

/// One line per differing query name, header or JSON body field.
fn describe_diff(expected: &ExpectedRequest, actual: &ExpectedRequest) -> String {
    let mut lines = Vec::new();
    let names: BTreeSet<&String> = expected.query.keys().chain(actual.query.keys()).collect();
    for name in names {
        let (wanted, got) = (expected.query.get(name), actual.query.get(name));
        if wanted != got {
            lines.push(format!("query {name}: {wanted:?} != {got:?}"));
        }
    }
    let names: BTreeSet<&String> = expected
        .headers
        .keys()
        .chain(actual.headers.keys())
        .collect();
    for name in names {
        let (wanted, got) = (expected.headers.get(name), actual.headers.get(name));
        if wanted != got {
            lines.push(format!("header {name}: {wanted:?} != {got:?}"));
        }
    }
    let absent = serde_json::Value::Null;
    match (&expected.body, &actual.body) {
        (Some(wanted), Some(got)) => json_diff("body", wanted, got, &mut lines),
        (wanted, got) if wanted != got => lines.push(format!(
            "body: {} != {}",
            wanted.as_ref().unwrap_or(&absent),
            got.as_ref().unwrap_or(&absent)
        )),
        _ => {}
    }
    lines.join("\n")
}

/// Adds a line per differing leaf, addressed by JSON pointer below `at`.
fn json_diff(
    at: &str,
    expected: &serde_json::Value,
    actual: &serde_json::Value,
    lines: &mut Vec<String>,
) {
    use serde_json::Value;
    match (expected, actual) {
        (Value::Object(wanted), Value::Object(got)) => {
            let keys: BTreeSet<&String> = wanted.keys().chain(got.keys()).collect();
            for key in keys {
                let path = format!("{at}/{}", key.replace('~', "~0").replace('/', "~1"));
                match (wanted.get(key), got.get(key)) {
                    (Some(wanted), Some(got)) => json_diff(&path, wanted, got, lines),
                    (Some(wanted), None) => lines.push(format!("{path}: {wanted} != <absent>")),
                    (None, Some(got)) => lines.push(format!("{path}: <absent> != {got}")),
                    (None, None) => {}
                }
            }
        }
        (Value::Array(wanted), Value::Array(got)) if wanted.len() == got.len() => {
            for (index, (wanted, got)) in wanted.iter().zip(got).enumerate() {
                json_diff(&format!("{at}/{index}"), wanted, got, lines);
            }
        }
        _ if !json_matches(expected, actual) => {
            lines.push(format!("{at}: {expected} != {actual}"));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;

    fn request(method: &str, path: &str, body: serde_json::Value) -> ExpectedRequest {
        ExpectedRequest {
            method: method.into(),
            path: path.into(),
            query: BTreeMap::new(),
            headers: BTreeMap::from([(
                "authorization".into(),
                "token <installation-token:1>".into(),
            )]),
            body: Some(body),
        }
    }

    fn create() -> ExpectedRequest {
        request(
            "POST",
            "/repos/o/r/check-runs",
            json!({"name": "Mergeable", "status": "in_progress"}),
        )
    }

    fn update() -> ExpectedRequest {
        request(
            "PATCH",
            "/repos/o/r/check-runs/7",
            json!({"conclusion": "success"}),
        )
    }

    fn github(requests: Vec<ExpectedRequest>, ordering: Vec<OrderingConstraint>) -> Expected {
        Expected {
            requests,
            jira_requests: Vec::new(),
            web_requests: Vec::new(),
            proxy_requests: Vec::new(),
            deliveries: Vec::new(),
            http: Vec::new(),
            ordering,
            sut_exited: None,
            racy_reads: Vec::new(),
        }
    }

    fn crashed(requests: Vec<ExpectedRequest>) -> Expected {
        Expected {
            deliveries: vec![DeliveryResult::sut_exited()],
            http: vec![HttpRecord::sut_exited("GET", "/metrics")],
            sut_exited: Some(1),
            ..github(requests, Vec::new())
        }
    }

    fn survived(requests: Vec<ExpectedRequest>) -> Expected {
        Expected {
            deliveries: vec![DeliveryResult {
                status: 200,
                body: "ok".into(),
            }],
            http: vec![HttpRecord {
                method: "GET".into(),
                path: "/metrics".into(),
                status: 200,
                body: "up 1".into(),
            }],
            ..github(requests, Vec::new())
        }
    }

    const PORT: Side = Side::Port { undefined: false };
    const PORT_UNDEFINED: Side = Side::Port { undefined: true };

    #[test]
    fn reference_must_crash_exactly_like_the_golden() {
        let golden = crashed(vec![create()]);
        assert_eq!(compare(&golden, &golden, Side::Reference), Ok(()));
        let mismatches = compare(&golden, &survived(vec![create()]), Side::Reference).unwrap_err();
        assert!(
            mismatches
                .iter()
                .any(|m| matches!(m, Mismatch::SutExited { .. }))
        );
        assert!(
            mismatches
                .iter()
                .any(|m| matches!(m, Mismatch::Delivery { .. }))
        );
        assert!(
            mismatches
                .iter()
                .any(|m| matches!(m, Mismatch::Http { .. }))
        );
    }

    #[test]
    fn port_must_survive_where_the_reference_crashed() {
        let golden = crashed(vec![create()]);
        assert_eq!(compare(&golden, &survived(vec![create()]), PORT), Ok(()));
        assert_eq!(
            compare(&golden, &golden, PORT),
            Err(vec![Mismatch::SutExited {
                expected: Some(1),
                actual: Some(1),
            }])
        );
        let extra = compare(&golden, &survived(vec![create(), update()]), PORT).unwrap_err();
        assert!(matches!(extra[..], [Mismatch::Extra { .. }]), "{extra:?}");
    }

    #[test]
    fn port_must_not_exit_and_marker_only_matches_in_a_crash_golden() {
        let golden = survived(vec![create()]);
        let mut exited = golden.clone();
        exited.sut_exited = Some(1);
        assert!(compare(&golden, &exited, PORT).is_err());
        let mut different = golden.clone();
        different.deliveries[0].status = 500;
        assert!(compare(&golden, &different, PORT).is_err());
    }

    #[test]
    fn undefined_port_only_checks_safety() {
        let golden = survived(vec![create(), update()]);
        let mut reads = Expected {
            deliveries: Vec::new(),
            ..github(
                vec![request("GET", "/repos/o/r/pulls/1", json!(null))],
                Vec::new(),
            )
        };
        reads.jira_requests = vec![request("HEAD", "/rest/api/2/issue/A-1", json!(null))];
        reads.web_requests = vec![request("GET", "/a.diff", json!(null))];
        assert_eq!(compare(&golden, &reads, PORT_UNDEFINED), Ok(()));
        assert!(compare(&golden, &reads, PORT).is_err());

        for (host, method) in [
            (Host::Github, "PATCH"),
            (Host::Jira, "POST"),
            (Host::Web, "PUT"),
        ] {
            let mut writes = reads.clone();
            let write = request(method, "/x", json!({}));
            match host {
                Host::Github => writes.requests.push(write),
                Host::Jira => writes.jira_requests.push(write),
                Host::Web => writes.web_requests.push(write),
                Host::Proxy => writes.proxy_requests.push(write),
            }
            let mismatches = compare(&golden, &writes, PORT_UNDEFINED).unwrap_err();
            assert!(
                matches!(&mismatches[..], [Mismatch::UndefinedWrite { host: found, .. }] if *found == host),
                "{mismatches:?}"
            );
        }
        let mut exited = reads.clone();
        exited.sut_exited = Some(1);
        assert!(matches!(
            compare(&golden, &exited, PORT_UNDEFINED).unwrap_err()[..],
            [Mismatch::SutExited { .. }]
        ));
    }

    #[test]
    fn proxy_requests_are_compared_on_every_side() {
        let golden = github(Vec::new(), Vec::new());
        let mut actual = golden.clone();
        actual.proxy_requests = vec![request("GET", "/mergeable", json!(null))];
        for side in [Side::Reference, Side::Port { undefined: false }] {
            let found = compare(&golden, &actual, side).unwrap_err();
            assert!(
                matches!(&found[..], [Mismatch::Extra { host: Host::Proxy, request }] if request.path == "/mergeable"),
                "{found:?}"
            );
        }
        actual.proxy_requests[0].method = "POST".into();
        let found = compare(&golden, &actual, Side::Port { undefined: true }).unwrap_err();
        assert!(
            matches!(
                &found[..],
                [Mismatch::UndefinedWrite {
                    host: Host::Proxy,
                    ..
                }]
            ),
            "{found:?}"
        );
        assert_eq!(compare(&actual, &actual, Side::Reference), Ok(()));
    }

    #[test]
    fn report_names_every_mismatch() {
        let golden = Expected {
            deliveries: vec![DeliveryResult {
                status: 200,
                body: "ok".into(),
            }],
            ..github(vec![create(), update()], Vec::new())
        };
        let mut changed = update();
        changed.body = Some(json!({"conclusion": "failure"}));
        let actual = Expected {
            sut_exited: Some(1),
            ..github(
                vec![
                    changed,
                    request("PUT", "/repos/o/r/issues/1/labels", json!(["x"])),
                ],
                Vec::new(),
            )
        };
        let mismatches = compare(&golden, &actual, Side::Reference).unwrap_err();
        let text = report(&mismatches);
        for needle in [
            "missing GitHub request POST /repos/o/r/check-runs",
            "\"status\": \"in_progress\"",
            "GitHub request PATCH /repos/o/r/check-runs/7 differs",
            "failure",
            "extra GitHub request PUT /repos/o/r/issues/1/labels",
            "deliveries: expected 1, got 0",
            "SUT exit: expected still running, got exit code 1",
        ] {
            assert!(text.contains(needle), "{needle:?} not in\n{text}");
        }
        assert_eq!(text.matches("\n\n").count() + 1, mismatches.len(), "{text}");
    }

    #[test]
    fn placeholder_outside_an_error_site_matches_only_itself() {
        assert!(text_matches("a <js-error> b", "a <js-error> b"));
        assert!(!text_matches("a <js-error> b", "a boom b"));
        assert!(!text_matches("x Error : <js-error>", "x Error : boom"));
        assert!(text_matches(
            "  Error : <js-error>\nnext",
            "  Error : boom\nnext"
        ));
        assert!(!text_matches(
            "  Error : <js-error>\nnext",
            "  Error : boom\nother"
        ));
    }

    #[test]
    fn stack_placeholder_matches_any_stack_inside_the_fence_only() {
        let golden = format!("{STACK_OPEN}<js-error><js-stack>{STACK_CLOSE}\n");
        for stack in ["boom", "boom\n  0: frame", "boom<js-stack>"] {
            assert!(
                text_matches(&golden, &format!("{STACK_OPEN}{stack}{STACK_CLOSE}\n")),
                "{stack}"
            );
        }
        assert!(!text_matches(
            &golden,
            &format!("{STACK_OPEN}boom{STACK_CLOSE}\nmore")
        ));
        assert!(!text_matches(
            &golden,
            &format!("{STACK_OPEN}Failed to x{STACK_CLOSE}\n")
        ));
        assert!(!text_matches("x <js-stack>\n```", "x anything\n```"));
    }

    /// Every JS file under the pinned reference's `lib/`.
    fn reference_sources() -> Vec<(std::path::PathBuf, String)> {
        fn walk(dir: &std::path::Path, out: &mut Vec<(std::path::PathBuf, String)>) {
            for entry in std::fs::read_dir(dir).expect("reference/mergeable/lib is checked out") {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|ext| ext == "js") {
                    out.push((path.clone(), std::fs::read_to_string(&path).unwrap()));
                }
            }
        }
        let lib =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../reference/mergeable/lib");
        let mut out = Vec::new();
        walk(&lib, &mut out);
        assert!(
            out.len() > 50,
            "reference lib looks incomplete: {} files",
            out.len()
        );
        out
    }

    /// A JS string literal's text, with each substitution as `x`.
    fn literal_text(raw: &str) -> String {
        let substitution = regex::Regex::new(r"\$\{[^}]*\}").unwrap();
        substitution
            .replace_all(&raw.replace("\\'", "'"), "x")
            .into_owned()
    }

    #[test]
    fn reference_error_texts_never_match_a_placeholder() {
        let constant = regex::Regex::new(r"const\s+\w*ERROR\w*\s*=\s*'((?:[^'\\]|\\.)*)'").unwrap();
        let throw = regex::Regex::new(
            r"throw\s+(?:new\s+)?(\w*Error)\(\s*(?:'((?:[^'\\]|\\.)*)'|`([^`]*)`)",
        )
        .unwrap();
        let class_name = regex::Regex::new(r"this\.name\s*=\s*'(\w+)'").unwrap();
        let mut texts = Vec::new();
        for (path, source) in reference_sources() {
            for found in constant.captures_iter(&source) {
                texts.push((path.clone(), literal_text(&found[1])));
            }
            for found in throw.captures_iter(&source) {
                let message = literal_text(found.get(2).or(found.get(3)).unwrap().as_str());
                texts.push((path.clone(), format!("{}: {message}", &found[1])));
                // Only plain `Error`s reach an error site by their message alone
                // (options processors render `err.message`).
                if &found[1] == "Error" {
                    texts.push((path.clone(), format!("{message}x")));
                }
            }
            for found in class_name.captures_iter(&source) {
                texts.push((path.clone(), found[1].to_owned()));
                texts.push((path.clone(), format!("{}: x/x", &found[1])));
            }
        }
        assert!(
            texts.len() > 60,
            "too few reference texts found: {}",
            texts.len()
        );
        let accepted: Vec<_> = texts
            .iter()
            .filter(|(_, text)| is_runtime_error_message(text))
            .collect();
        assert!(
            accepted.is_empty(),
            "mergeable-authored texts accepted as runtime errors: {accepted:#?}"
        );
    }

    #[test]
    fn reordered_concurrent_requests_compare_equal() {
        let labels = request("GET", "/repos/o/r/issues/1/labels", json!(null));
        let files = request("GET", "/repos/o/r/pulls/1/files", json!(null));
        let expected = github(
            vec![labels.clone(), files.clone(), labels.clone()],
            Vec::new(),
        );
        let actual = github(vec![labels.clone(), labels, files], Vec::new());
        assert_eq!(compare(&expected, &actual, Side::Reference), Ok(()));
    }

    #[test]
    fn check_run_update_before_create_is_order_mismatch() {
        let constraint = OrderingConstraint {
            before: 0,
            after: 1,
        };
        let expected = github(vec![create(), update()], vec![constraint.clone()]);
        assert_eq!(
            compare(
                &expected,
                &github(vec![create(), update()], Vec::new()),
                Side::Reference
            ),
            Ok(())
        );
        let actual = github(vec![update(), create()], Vec::new());
        assert_eq!(
            compare(&expected, &actual, Side::Reference),
            Err(vec![Mismatch::Order(constraint)])
        );
    }

    #[test]
    fn same_method_and_path_pairs_into_body_diff() {
        let expected = github(vec![update()], Vec::new());
        let mut changed = update();
        changed.body = Some(json!({"conclusion": "failure"}));
        changed.headers.insert(
            "authorization".into(),
            "token <installation-token:2>".into(),
        );
        let Err(mismatches) = compare(
            &expected,
            &github(vec![changed.clone()], Vec::new()),
            Side::Reference,
        ) else {
            panic!("difference not detected");
        };
        assert_eq!(
            mismatches,
            [Mismatch::BodyDiff {
                host: Host::Github,
                expected: update(),
                actual: changed,
                diff: "header authorization: Some(\"token <installation-token:1>\") != Some(\"token <installation-token:2>\")\n\
                       body/conclusion: \"success\" != \"failure\""
                    .into(),
            }]
        );
    }

    #[test]
    fn mismatches_name_the_host() {
        let issue = request("GET", "/rest/api/2/issue/A-1", json!(null));
        let mut expected = github(Vec::new(), Vec::new());
        expected.jira_requests.push(issue.clone());
        let mut actual = github(Vec::new(), Vec::new());
        actual.web_requests.push(issue.clone());
        assert_eq!(
            compare(&expected, &actual, Side::Reference),
            Err(vec![
                Mismatch::Missing {
                    host: Host::Jira,
                    request: issue.clone()
                },
                Mismatch::Extra {
                    host: Host::Web,
                    request: issue
                },
            ])
        );
    }

    #[test]
    fn response_counts_and_exit_are_compared() {
        let mut expected = github(Vec::new(), Vec::new());
        expected.deliveries.push(DeliveryResult {
            status: 200,
            body: "ok".into(),
        });
        expected.sut_exited = None;
        let mut actual = github(Vec::new(), Vec::new());
        actual.http.push(HttpRecord {
            method: "GET".into(),
            path: "/metrics".into(),
            status: 200,
            body: String::new(),
        });
        actual.sut_exited = Some(1);
        assert_eq!(
            compare(&expected, &actual, Side::Reference),
            Err(vec![
                Mismatch::DeliveryCount {
                    expected: 1,
                    actual: 0
                },
                Mismatch::HttpCount {
                    expected: 0,
                    actual: 1
                },
                Mismatch::SutExited {
                    expected: None,
                    actual: Some(1)
                },
            ])
        );
    }
}
