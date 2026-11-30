//! Normalization of a scenario run into the comparable golden form.
//!
//! Every masking or rewriting step is one entry of [`RULES`], with the reason it
//! is needed (design sections 5.3 and 5.4). Anything no rule touches is compared
//! verbatim: in particular timestamps, because both SUTs read the injected clock.
//!
//! # Canonical forms of the observation
//!
//! Before any rule runs, the fakes record a request in a parsed form
//! (`crate::observe`, `Handler::record`). These three canonicalizations are not
//! [`RULES`] entries and have no near-miss test of their own; the test
//! `observe::tests::requests_are_recorded_in_the_listed_canonical_forms` pins
//! each one.
//!
//! - **query-decoding** (`query_values`): the query string is parsed as
//!   `application/x-www-form-urlencoded` into a map from name to the list of its
//!   values. Reason: the query is compared as data, as Octokit and the port
//!   build it from parameters. It hides how a value is encoded (`+`, `%20` and
//!   `%2F` read as space, space and `/`), the order of differently named
//!   parameters, and `flag` versus `flag=`; invalid UTF-8 after decoding is
//!   replaced lossily. It cannot hide a different value, name, number of
//!   repeats, or the order of the values of one name. The path is not decoded
//!   (decision 1).
//! - **header-joining**: header names are lowercase (HTTP), and a header sent
//!   on several lines is recorded as one value joined with `, ` in arrival
//!   order. Reason: HTTP treats the two forms as the same header. It hides
//!   whether a kept header (`accept`, `authorization`, `content-type`) came
//!   as one line or several; it cannot hide a different value or value order.
//! - **body-json-parsing** (`parse_body`): a non-empty body that parses as
//!   JSON is recorded as the JSON value, whatever its `content-type` (which is
//!   compared on its own); any other body as its text, decoded lossily. Reason:
//!   two serializations of the same JSON are the same request to GitHub, Jira
//!   or the web host. It hides whitespace, object key order, escape forms
//!   (`"\u0041"` is `"A"`), duplicate keys (the last one wins) and the
//!   difference between the JSON string `"x"` and the text `x`. It cannot hide
//!   a different value, type (`1` and `1.0` stay different), structure, or
//!   array order.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::LazyLock;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use regex::Regex;
use rsa::PublicKey;
use rsa::pkcs1::DecodeRsaPrivateKey as _;
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::signature::Verifier as _;
use sha2::Sha256;

use crate::expected::{Expected, ExpectedRequest, OrderingConstraint};
use crate::observe::{
    Fakes, HostView, INSTALLATION_TOKEN_PREFIX, Observed, RecordedRequest, TrafficClass,
};

/// Placeholder of the fake GitHub's base URL.
pub const FAKE_GITHUB: &str = "{{fake_github}}";
/// Placeholder of the fake Jira's base URL.
pub const FAKE_JIRA: &str = "{{fake_jira}}";
/// Placeholder of the fake web host's base URL.
pub const FAKE_WEB: &str = "{{fake_web}}";
/// Placeholder for the fake webhook proxy's base URL.
pub const FAKE_PROXY: &str = "{{fake_proxy}}";

/// Headers that carry mergeable behaviour; all others are dropped.
const KEPT_HEADERS: [&str; 3] = ["accept", "authorization", "content-type"];
/// Path prefix marking a GitHub request sent outside `/api/v3`.
const NO_API_PREFIX: &str = "<no-api-prefix>";
const APP_JWT: &str = "<app-jwt>";
/// Placeholder of a runtime error message at an error site; see [`crate::compare`].
pub(crate) const JS_ERROR: &str = "<js-error>";
/// What mergeable's templates render before the description of an errored
/// validation: `{{{statusIcon status}}} ***{{{ description }}}***`.
pub(crate) const ERROR_DESCRIPTION_OPEN: &str = ":heavy_exclamation_mark: ***";
/// What closes a description.
pub(crate) const DESCRIPTION_CLOSE: &str = "***";
/// Label of the `{{{details.error}}}` line of mergeable's error templates.
pub(crate) const ERROR_LINE_LABEL: &str = "Error : ";
/// Placeholder of a runtime stack trace; see [`crate::compare`].
pub(crate) const JS_STACK: &str = "<js-stack>";
/// What the internal-error path (reference `lib/flex/lib/processWorkflow.js:122-123`)
/// renders before the fenced `err.stack` (or `err.toString()`).
pub(crate) const STACK_OPEN: &str = "This is a mergeable bug, please report it on our issue tracker: https://github.com/mergeability/mergeable/issues/new\n\n```\n";
/// What closes the fenced stack.
pub(crate) const STACK_CLOSE: &str = "\n```";
/// How the and/or option processor (reference
/// `lib/validators/options_processor/options/lib/andOrProcessor.js:32-39`)
/// starts an errored description; each errored item follows as
/// [`AND_OR_ITEM_OPEN`] `<description>` [`AND_OR_ITEM_CLOSE`].
pub(crate) const AND_OR_ERROR_OPEN: &str = "Error occurred: \n";
/// What mergeable's action-error comment (reference
/// `lib/flex/lib/processWorkflow.js:138-145`) renders before `err.toString()`,
/// which runs to the end of the comment body.
pub(crate) const ACTION_ERROR_OPEN: &str = "####  :x: Error Occurred while executing an Action \n\n If you believe this is an unexpected error, please report it on our issue tracker: https://github.com/mergeability/mergeable/issues/new \n##### Error Details \n-------------------- \n";
/// What the and/or/not validators render before the error of registering an
/// unknown sub-validator (reference
/// `lib/validators/lib/logicalConnectiveValidatorProcessor.js:30-38`,
/// `'Unsupported validator ' + err`) as an errored description.
pub(crate) const UNSUPPORTED_VALIDATOR_OPEN: &str = "Unsupported validator ";
/// How a registration error renders (`${err}` of reference
/// `lib/register.js:51-61`, `new Error('<Kind> have thrown ' + err)`) when
/// `lib/flex/lib/processWorkflow.js:19-35` posts it as the whole check-run summary.
pub(crate) const REGISTER_ERROR_OPENS: [&str; 3] = [
    "Error: Filters have thrown ",
    "Error: Validators have thrown ",
    "Error: Actions have thrown ",
];
/// What ends an item of mergeable's invalid-configuration summary (reference
/// `lib/flex/lib/logAndProcessConfigErrors.js:57-66`): the next item or the footer.
pub(crate) const SUMMARY_ITEM_ENDS: [&str; 2] = ["\n- ", "\n\nSee the [documentation]"];
/// Placeholder of an error text authored by Probot's config plugin; see [`crate::compare`].
pub(crate) const CONFIG_PLUGIN_ERROR: &str = "<config-plugin-error>";
/// How every error message of `@probot/octokit-plugin-config` starts.
const CONFIG_PLUGIN_TAG: &str = "[@probot/octokit-plugin-config] ";
/// Placeholder of Octokit's error text (`HttpError: <message> - <documentation_url>`);
/// see [`crate::compare`].
pub(crate) const OCTOKIT_ERROR: &str = "<octokit-error>";
/// Placeholder of ioredis' error text (`ReplyError: <server reply>`); see
/// [`crate::compare`].
pub(crate) const REDIS_ERROR: &str = "<redis-error>";
/// How Probot's response to a webhook whose handler threw starts:
/// `{"error":"<err.toString()>"}` as compact JSON.
pub(crate) const HANDLER_ERROR_OPEN: &str = r#"{"error":""#;
/// How that response ends.
pub(crate) const HANDLER_ERROR_CLOSE: &str = r#""}"#;
/// Title of the check run reference `lib/flex/lib/processWorkflow.js:47-79`
/// posts with `summary: ${err}` when a filter throws.
const INVALID_FILTERS_TITLE: &str = "Invalid Filters";
/// What starts an errored and/or item.
pub(crate) const AND_OR_ITEM_OPEN: &str = "- ";
/// What ends an errored and/or item.
pub(crate) const AND_OR_ITEM_CLOSE: &str = " \n";
/// Names of mergeable's own error classes (reference `lib/errors/`).
const MERGEABLE_ERROR_NAMES: [&str; 2] = ["UnSupportedSettingError", "TeamNotFoundError"];
/// Starts of the error descriptions and thrown `Error` messages mergeable
/// authors (reference `lib/`: `constructError`/`constructErrorOutput`
/// descriptions, `*_ERROR` constants and `throw ...Error(...)` texts).
const MERGEABLE_ERROR_PREFIXES: [&str; 19] = [
    "Error occurred: ",
    "Failed to ",
    "Input type invalid",
    "Input type is an object and requires providing a",
    "'match' type invalid",
    "Options max and total cannot be used together",
    "each team id needs to be given in",
    "A problem occured with JIRA initilization",
    "Unsupported filter ",
    "Unsupported validator ",
    "Unknown Merge method, ",
    "Unknown mode, ",
    "Internal error!",
    "Class extending",
    "class extending",
    "Filters have thrown",
    "Validators have thrown",
    "Actions have thrown",
    "Logger has ",
];
/// Inner parts of mergeable-authored error texts built around names.
const MERGEABLE_ERROR_INFIXES: [&str; 3] = [
    " option is not supported",
    " is expected to be of type: ",
    " does NOT exist",
];

/// Splits `<Name>: <message>` (how an error object renders) into its parts; a
/// text without an alphanumeric name prefix is all message.
fn split_error_name(text: &str) -> (Option<&str>, &str) {
    match text.split_once(": ") {
        Some((name, message)) if !name.is_empty() && name.chars().all(char::is_alphanumeric) => {
            (Some(name), message)
        }
        _ => (None, text),
    }
}

/// Whether `text` is an error mergeable authors itself: one of its error
/// classes, or a message (optionally behind `<Name>: `) it writes.
pub(crate) fn is_mergeable_authored(text: &str) -> bool {
    let (name, message) = split_error_name(text);
    MERGEABLE_ERROR_NAMES.contains(&text)
        || name.is_some_and(|name| MERGEABLE_ERROR_NAMES.contains(&name))
        || [text, message].iter().any(|text| {
            MERGEABLE_ERROR_PREFIXES
                .iter()
                .any(|prefix| text.starts_with(prefix))
                || MERGEABLE_ERROR_INFIXES
                    .iter()
                    .any(|infix| text.contains(infix))
        })
}

/// Built-in V8 error class names; plain `Error` is excluded because
/// mergeable throws `new Error(...)` itself.
const V8_ERROR_NAMES: [&str; 6] = [
    "TypeError",
    "RangeError",
    "SyntaxError",
    "ReferenceError",
    "URIError",
    "EvalError",
];
const YAML_ERROR: &str = "<yaml-error>";
/// Longest JWT lifetime GitHub accepts, in seconds.
const MAX_JWT_LIFETIME: i64 = 600;

/// What a run is normalized against.
#[derive(Debug, Clone)]
pub struct NormalizeCtx {
    /// Base URLs of the fakes, in every host view, with their placeholders.
    pub fake_bases: Vec<(String, &'static str)>,
    /// GitHub App id the SUT runs as; the `iss` of a valid app JWT.
    pub app_id: String,
    /// Public half of the harness app key; verifies app JWTs.
    pub app_key: PublicKey,
    /// The injected clock of the scenario at start; validates app JWT `iat` and `exp`.
    pub now: jiff::Timestamp,
    /// The latest instant of the injected clock during the run: `now` plus
    /// every scheduler tick. An app JWT is valid when it is valid at some
    /// instant from `now` to `clock_end`.
    pub clock_end: jiff::Timestamp,
}

impl NormalizeCtx {
    /// The context of a run against `fakes` with the clock frozen at `now`.
    ///
    /// # Errors
    /// Fails when the harness test key cannot be produced.
    pub fn new(fakes: &Fakes, now: jiff::Timestamp) -> anyhow::Result<Self> {
        let key = rsa::PrivateKey::from_pkcs1_pem(crate::keys::test_private_key_pem()?)?;
        let fake_bases = [HostView::Container, HostView::Local]
            .into_iter()
            .flat_map(|view| {
                [
                    (fakes.github.base(view), FAKE_GITHUB),
                    (fakes.jira.base(view), FAKE_JIRA),
                    (fakes.web.base(view), FAKE_WEB),
                    (fakes.proxy.base(view), FAKE_PROXY),
                ]
            })
            .collect();
        Ok(Self {
            fake_bases,
            app_id: crate::sut::APP_ID.to_owned(),
            app_key: key.to_public_key(),
            now,
            clock_end: now,
        })
    }
}

/// One normalization step.
#[derive(Debug, Clone, Copy)]
pub struct Rule {
    /// Identifier; `tests/self_test.rs` has `rule_<name>_near_miss_kept` for it.
    pub name: &'static str,
    /// Why the rule is needed, in one line.
    pub reason: &'static str,
    /// Rewrites the run in place.
    pub apply: fn(&mut Observed, &NormalizeCtx),
}

/// Every normalization rule, applied in this order.
pub const RULES: &[Rule] = &[
    Rule {
        name: "drop_auth_traffic",
        reason: "installation-token requests are Probot/Octokit plumbing, excluded by design section 2",
        apply: drop_auth_traffic,
    },
    Rule {
        name: "keep_behaviour_headers",
        reason: "only accept, content-type and authorization carry mergeable behaviour; user-agent, request ids and Octokit version headers do not",
        apply: keep_behaviour_headers,
    },
    Rule {
        name: "installation_token",
        reason: "the fake issues per-installation tokens; the installation id stays visible, any other token is kept",
        apply: installation_token,
    },
    Rule {
        name: "app_jwt",
        reason: "the app key is regenerated per machine, so a verified app JWT is never byte-stable",
        apply: app_jwt,
    },
    Rule {
        name: "api_prefix",
        reason: "GitHub paths are compared relative to /api/v3; a request outside it is marked, not hidden",
        apply: api_prefix,
    },
    Rule {
        name: "fake_host",
        reason: "fake ports are allocated per run and the SUT sees the relay host instead of the local one",
        apply: fake_host,
    },
    Rule {
        name: "js_error",
        reason: "V8 runtime error text is not reproducible (design section 5.4); masked only at the error sites of mergeable's templates (incl. the action-error comment, processWorkflow.js:138-145, GitHub API error items, configuration.js:202-205, the Invalid Filters summary, processWorkflow.js:47-79, and Probot's handler-error response), where compare accepts any non-mergeable message",
        apply: js_error,
    },
    Rule {
        name: "js_error_name",
        reason: "a bare V8 error class name (TypeError, ...) at an error site is runtime text (design section 5.4); plain Error can be mergeable's own",
        apply: js_error_name,
    },
    Rule {
        name: "js_stack",
        reason: "the stack fenced by the internal-error path (reference lib/flex/lib/processWorkflow.js:122-123) is Node.js runtime text (design section 2 non-goal)",
        apply: js_stack,
    },
    Rule {
        name: "node_module_error",
        reason: "Node's module-resolution error (Cannot find module plus its Require stack of container paths) is runtime text (design section 5.4); masked at error sites: whole descriptions, and/or items (andOrProcessor.js:32-39) after 'Unsupported validator ' (logicalConnectiveValidatorProcessor.js:30-38) and after '<Kind> have thrown ' in the check-run summary of processWorkflow.js:19-35",
        apply: node_module_error,
    },
    Rule {
        name: "yaml_error",
        reason: "js-yaml's parse error text is library-authored (design section 5.4); mergeable's prefix stays compared",
        apply: yaml_error,
    },
    Rule {
        name: "config_plugin_error",
        reason: "@probot/octokit-plugin-config's error text is library-authored (design section 5.4); masked only as the error of a GitHub API error item (configuration.js:202-205, settings.js:145-147)",
        apply: config_plugin_error,
    },
    Rule {
        name: "octokit_error",
        reason: "Octokit's HttpError text is library-authored (design section 5.4); masked only at mergeable's error sites (descriptions, and/or items, Error : lines, the internal-error stack header, the action-error comment, GitHub API error items) and as the whole error of Probot's handler-error response and of the Invalid Filters summary (processWorkflow.js:47-79)",
        apply: octokit_error,
    },
    Rule {
        name: "metrics_runtime",
        reason: "the nodejs_* and process_* families of GET /metrics are Node.js runtime state (design section 2, pre-approved); every other family stays compared",
        apply: metrics_runtime,
    },
    Rule {
        name: "metrics_timing",
        reason: "http_request_duration_seconds bucket counts and _sum in GET /metrics depend on wall-clock request duration; names, labels, bucket boundaries and _count stay compared",
        apply: metrics_timing,
    },
    Rule {
        name: "metrics_exposition",
        reason: "the /metrics exposition layout comes from the metrics crate (ruling 2a-R4, decision 10): blank lines, family, sample and label order, the spelling of a value's number and families without samples are hidden; family names, types, HELP texts, label sets, bucket bounds and sample values stay compared, and an unparseable body stays raw",
        apply: metrics_exposition,
    },
    Rule {
        name: "redis_error",
        reason: "ioredis' ReplyError text (the Redis server's reply) is library-authored (design section 5.4); masked at the same error sites as octokit_error (e.g. the GitHub API error item of configuration.js:202-205 when the config cache fails)",
        apply: redis_error,
    },
    Rule {
        name: "format_date_space",
        reason: "Node's ICU can put U+202F before AM/PM in {{formatDate}} output (design section 2 non-goal); the image's Node 20.20.2 prints an ASCII space (harness/corpora/dates), the rule covers other Node/ICU builds",
        apply: format_date_space,
    },
];

/// Normalizes a run with [`RULES`]; the recorder writes the result as golden.
#[must_use]
pub fn normalize(observed: Observed, ctx: &NormalizeCtx) -> Expected {
    normalize_with(observed, ctx, RULES)
}

/// Normalizes a run with the given rules, in order, and derives the ordering
/// constraints of its GitHub requests.
#[must_use]
pub fn normalize_with(mut observed: Observed, ctx: &NormalizeCtx, rules: &[Rule]) -> Expected {
    for rule in rules {
        (rule.apply)(&mut observed, ctx);
    }
    let ordering = check_run_ordering(&observed.requests);
    let convert = |requests: Vec<RecordedRequest>| -> Vec<ExpectedRequest> {
        requests
            .into_iter()
            .map(|request| ExpectedRequest {
                method: request.method,
                path: request.path,
                query: request.query,
                headers: request.headers,
                body: request.body,
            })
            .collect()
    };
    Expected {
        requests: convert(observed.requests),
        jira_requests: convert(observed.jira_requests),
        web_requests: convert(observed.web_requests),
        proxy_requests: convert(observed.proxy_requests),
        deliveries: observed.deliveries,
        http: observed.http,
        ordering,
        sut_exited: observed.sut_exited,
        racy_reads: Vec::new(),
    }
}

fn all_requests(observed: &mut Observed) -> impl Iterator<Item = &mut RecordedRequest> {
    observed
        .requests
        .iter_mut()
        .chain(&mut observed.jira_requests)
        .chain(&mut observed.web_requests)
        .chain(&mut observed.proxy_requests)
}

/// Rewrites every text the SUT produced: request bodies (each JSON string),
/// query values, delivery and HTTP response bodies.
fn rewrite_texts(observed: &mut Observed, rewrite: impl Fn(&str) -> String) {
    fn json(value: &mut serde_json::Value, rewrite: &impl Fn(&str) -> String) {
        match value {
            serde_json::Value::String(text) => *text = rewrite(text),
            serde_json::Value::Array(items) => {
                for item in items {
                    json(item, rewrite);
                }
            }
            serde_json::Value::Object(map) => {
                for item in map.values_mut() {
                    json(item, rewrite);
                }
            }
            _ => {}
        }
    }
    for request in all_requests(observed) {
        if let Some(body) = &mut request.body {
            json(body, &rewrite);
        }
        for value in request.query.values_mut().flatten() {
            *value = rewrite(value);
        }
    }
    for delivery in &mut observed.deliveries {
        delivery.body = rewrite(&delivery.body);
    }
    for record in &mut observed.http {
        record.body = rewrite(&record.body);
    }
}

fn drop_auth_traffic(observed: &mut Observed, _: &NormalizeCtx) {
    for requests in [
        &mut observed.requests,
        &mut observed.jira_requests,
        &mut observed.web_requests,
    ] {
        requests.retain(|request| request.class == TrafficClass::Behaviour);
    }
}

fn keep_behaviour_headers(observed: &mut Observed, _: &NormalizeCtx) {
    for request in all_requests(observed) {
        request
            .headers
            .retain(|name, _| KEPT_HEADERS.contains(&name.as_str()));
    }
}

/// Rewrites the credential of each GitHub `authorization` header, keeping the scheme.
fn rewrite_github_credential(
    observed: &mut Observed,
    rewrite: impl Fn(&str, &str) -> Option<String>,
) {
    for request in &mut observed.requests {
        if let Some(value) = request.headers.get_mut("authorization")
            && let Some((scheme, credential)) = value.split_once(' ')
            && let Some(placeholder) = rewrite(scheme, credential)
        {
            *value = format!("{scheme} {placeholder}");
        }
    }
}

fn installation_token(observed: &mut Observed, _: &NormalizeCtx) {
    rewrite_github_credential(observed, |_, credential| {
        credential
            .strip_prefix(INSTALLATION_TOKEN_PREFIX)
            .filter(|id| !id.is_empty())
            .map(|id| format!("<installation-token:{id}>"))
    });
}

fn app_jwt(observed: &mut Observed, ctx: &NormalizeCtx) {
    rewrite_github_credential(observed, |scheme, credential| {
        (scheme.eq_ignore_ascii_case("bearer") && is_valid_app_jwt(credential, ctx))
            .then(|| APP_JWT.to_owned())
    });
}

/// Whether `token` is an RS256 JWT signed with the harness app key, issued by
/// the app, and valid for at most ten minutes at some instant of the run's
/// injected clock (from `now` to `clock_end`, which scheduler ticks advance).
/// The check covers that whole window, not the instant the request was sent:
/// the recorded request carries no send time, so a JWT minted before a tick
/// and one minted after it are accepted alike.
fn is_valid_app_jwt(token: &str, ctx: &NormalizeCtx) -> bool {
    let check = || -> Option<bool> {
        let mut parts = token.split('.');
        let (header, claims, signature) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() {
            return None;
        }
        let decode_json = |part: &str| -> Option<serde_json::Value> {
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).ok()?).ok()
        };
        let signature =
            Signature::try_from(URL_SAFE_NO_PAD.decode(signature).ok()?.as_slice()).ok()?;
        let signed = VerifyingKey::<Sha256>::new(ctx.app_key.clone())
            .verify(format!("{header}.{claims}").as_bytes(), &signature)
            .is_ok();
        let header = decode_json(header)?;
        let claims = decode_json(claims)?;
        let iss_matches = match &claims["iss"] {
            serde_json::Value::String(iss) => *iss == ctx.app_id,
            serde_json::Value::Number(iss) => iss.to_string() == ctx.app_id,
            _ => false,
        };
        let (iat, exp) = (claims["iat"].as_i64()?, claims["exp"].as_i64()?);
        // Valid at some instant t of the run's clock: iat <= t < exp and
        // exp - t <= MAX_JWT_LIFETIME, with now <= t <= clock_end.
        let earliest = ctx.now.as_second().max(iat).max(exp - MAX_JWT_LIFETIME);
        let latest = ctx.clock_end.as_second().min(exp - 1);
        Some(signed && header["alg"] == "RS256" && iss_matches && earliest <= latest)
    };
    check() == Some(true)
}

/// Path of the Prometheus endpoint (index.js, `ENABLE_METRICS_ENDPOINT`).
const METRICS_PATH: &str = "/metrics";
/// Value of a timing-derived metric sample.
pub const TIMING: &str = "<timing>";

fn metrics_bodies(observed: &mut Observed) -> impl Iterator<Item = &mut String> {
    observed
        .http
        .iter_mut()
        .filter(|record| record.path.split('?').next() == Some(METRICS_PATH))
        .map(|record| &mut record.body)
}

/// Runtime families of prom-client's default metrics.
const RUNTIME_FAMILY_PREFIXES: [&str; 2] = ["nodejs_", "process_"];

/// The metric family a line of the Prometheus text format belongs to: the
/// name after `# HELP`/`# TYPE`, or the sample name.
fn metric_family(line: &str) -> &str {
    let name = line
        .strip_prefix("# HELP ")
        .or_else(|| line.strip_prefix("# TYPE "))
        .unwrap_or(line);
    name.split([' ', '{']).next().unwrap_or(name)
}

/// Drops the blocks (families, separated by a blank line) of the runtime
/// families; every other block stays as it is.
fn metrics_runtime(observed: &mut Observed, _: &NormalizeCtx) {
    for body in metrics_bodies(observed) {
        let ends_with_newline = body.ends_with('\n');
        let kept: Vec<&str> = body
            .trim_end_matches('\n')
            .split("\n\n")
            .filter(|block| {
                let family = metric_family(block.lines().next().unwrap_or(""));
                !RUNTIME_FAMILY_PREFIXES
                    .iter()
                    .any(|prefix| family.starts_with(prefix))
            })
            .collect();
        let mut text = kept.join("\n\n");
        if ends_with_newline && !text.is_empty() {
            text.push('\n');
        }
        *body = text;
    }
}

/// Replaces the value of `http_request_duration_seconds_bucket` and `_sum`
/// samples by [`TIMING`].
fn metrics_timing(observed: &mut Observed, _: &NormalizeCtx) {
    const TIMED: [&str; 2] = [
        "http_request_duration_seconds_bucket",
        "http_request_duration_seconds_sum",
    ];
    for body in metrics_bodies(observed) {
        *body = body
            .split_inclusive('\n')
            .map(|line| {
                let content = line.trim_end_matches('\n');
                match content.rsplit_once(' ') {
                    Some((sample, _)) if TIMED.contains(&metric_family(content)) => {
                        format!("{sample} {TIMING}{}", &line[content.len()..])
                    }
                    _ => line.to_owned(),
                }
            })
            .collect();
    }
}

/// A metric family of a parsed `/metrics` body.
#[derive(Debug, Default)]
struct ExpositionFamily {
    help: Option<String>,
    kind: Option<String>,
    samples: Vec<ExpositionSample>,
}

/// A sample of a parsed `/metrics` body.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ExpositionSample {
    name: String,
    /// Sorted by name; values unescaped.
    labels: Vec<(String, String)>,
    /// The canonical spelling of the value.
    value: String,
}

/// Rewrites a `/metrics` body into one canonical text of the Prometheus text
/// format 0.0.4 (decision 10): families with samples, sorted by name; samples
/// sorted by name and labels; labels sorted by name; values re-spelled from
/// the parsed number. A body that does not parse completely stays as it is.
fn metrics_exposition(observed: &mut Observed, _: &NormalizeCtx) {
    for body in metrics_bodies(observed) {
        if let Some(families) = parse_exposition(body) {
            *body = render_exposition(families);
        }
    }
}

fn parse_exposition(body: &str) -> Option<BTreeMap<String, ExpositionFamily>> {
    let mut families: BTreeMap<String, ExpositionFamily> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in body.split('\n').filter(|line| !line.is_empty()) {
        if let Some(rest) = line.strip_prefix("# HELP ") {
            let (name, help) = rest.split_once(' ').unwrap_or((rest, ""));
            let family = declare_family(&mut families, &mut current, name)?;
            if family
                .help
                .replace(unescape_exposition(help, false)?)
                .is_some()
            {
                return None;
            }
        } else if let Some(rest) = line.strip_prefix("# TYPE ") {
            let (name, kind) = rest.split_once(' ')?;
            if !["counter", "gauge", "histogram", "summary", "untyped"].contains(&kind) {
                return None;
            }
            let family = declare_family(&mut families, &mut current, name)?;
            if family.kind.replace(kind.to_owned()).is_some() {
                return None;
            }
        } else {
            let sample = parse_sample(line)?;
            let name = sample.name.as_str();
            let family_name = current.as_deref()?;
            let family = families.get_mut(family_name)?;
            let suffixes: &[&str] = match family.kind.as_deref() {
                Some("histogram") => &["_bucket", "_sum", "_count"],
                Some("summary") => &["", "_sum", "_count"],
                _ => &[""],
            };
            let in_family = suffixes
                .iter()
                .any(|suffix| name.strip_suffix(suffix) == Some(family_name));
            if !in_family {
                return None;
            }
            family.samples.push(sample);
        }
    }
    Some(families)
}

/// The family `name` declares; a family is declared in one block of lines.
fn declare_family<'a>(
    families: &'a mut BTreeMap<String, ExpositionFamily>,
    current: &mut Option<String>,
    name: &str,
) -> Option<&'a mut ExpositionFamily> {
    if !is_metric_name(name) {
        return None;
    }
    if current.as_deref() != Some(name) {
        if families.contains_key(name) {
            return None;
        }
        *current = Some(name.to_owned());
    }
    Some(families.entry(name.to_owned()).or_default())
}

fn is_metric_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == ':')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
}

/// `name{labels} value`, with the labels sorted by name and the value
/// canonical; [`TIMING`] only where `metrics_timing` puts it.
fn parse_sample(line: &str) -> Option<ExpositionSample> {
    let name_end = line.find(['{', ' ']).unwrap_or(line.len());
    let name = &line[..name_end];
    if !is_metric_name(name) {
        return None;
    }
    let mut rest = &line[name_end..];
    let mut labels = Vec::new();
    if let Some(after_brace) = rest.strip_prefix('{') {
        rest = after_brace;
        loop {
            if let Some(after) = rest.strip_prefix('}') {
                rest = after;
                break;
            }
            let (label, after_eq) = rest.split_once("=\"")?;
            if !is_metric_name(label) || label.contains(':') {
                return None;
            }
            let (value, after_value) = split_label_value(after_eq)?;
            labels.push((label.to_owned(), value));
            rest = after_value.strip_prefix(',').unwrap_or(after_value);
            if !after_value.starts_with([',', '}']) {
                return None;
            }
        }
    }
    let value = rest.strip_prefix(' ')?;
    let value = if value == TIMING {
        let timed = [
            "http_request_duration_seconds_bucket",
            "http_request_duration_seconds_sum",
        ];
        timed.contains(&name).then(|| TIMING.to_owned())?
    } else {
        canonical_sample_value(value)?
    };
    labels.sort();
    if labels.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return None;
    }
    Some(ExpositionSample {
        name: name.to_owned(),
        labels,
        value,
    })
}

/// The unescaped label value before its closing quote, and the text after it.
fn split_label_value(text: &str) -> Option<(String, &str)> {
    let mut escaped = false;
    for (i, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return Some((unescape_exposition(&text[..i], true)?, &text[i + 1..])),
            _ => {}
        }
    }
    None
}

/// Undoes the text format's escapes: `\\` and `\n`, and `\"` in label values.
fn unescape_exposition(text: &str, label_value: bool) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            '\\' => out.push('\\'),
            'n' => out.push('\n'),
            '"' if label_value => out.push('"'),
            _ => return None,
        }
    }
    Some(out)
}

fn escape_exposition(text: &str, label_value: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '"' if label_value => out.push_str("\\\""),
            _ => out.push(c),
        }
    }
    out
}

/// A sample value as one spelling of the `f64` it parses to; `-0` and `0` keep different
/// spellings, as they are different `f64` values.
fn canonical_sample_value(text: &str) -> Option<String> {
    let number: f64 = text.parse().ok()?;
    Some(if number.is_nan() {
        "NaN".to_owned()
    } else if number == f64::INFINITY {
        "+Inf".to_owned()
    } else if number == f64::NEG_INFINITY {
        "-Inf".to_owned()
    } else {
        number.to_string()
    })
}

fn render_exposition(families: BTreeMap<String, ExpositionFamily>) -> String {
    let mut blocks = Vec::new();
    for (name, mut family) in families {
        if family.samples.is_empty() {
            continue;
        }
        family.samples.sort();
        let mut block = String::new();
        if let Some(help) = &family.help {
            let _ = writeln!(block, "# HELP {name} {}", escape_exposition(help, false));
        }
        if let Some(kind) = &family.kind {
            let _ = writeln!(block, "# TYPE {name} {kind}");
        }
        for sample in &family.samples {
            block.push_str(&sample.name);
            if !sample.labels.is_empty() {
                let labels: Vec<String> = sample
                    .labels
                    .iter()
                    .map(|(label, value)| format!("{label}=\"{}\"", escape_exposition(value, true)))
                    .collect();
                let _ = write!(block, "{{{}}}", labels.join(","));
            }
            let _ = writeln!(block, " {}", sample.value);
        }
        blocks.push(block);
    }
    blocks.join("\n")
}

fn api_prefix(observed: &mut Observed, _: &NormalizeCtx) {
    for request in &mut observed.requests {
        if !request.api_prefix {
            request.path = format!("{NO_API_PREFIX}{}", request.path);
            request.api_prefix = true;
        }
    }
}

fn fake_host(observed: &mut Observed, ctx: &NormalizeCtx) {
    rewrite_texts(observed, |text| {
        ctx.fake_bases
            .iter()
            .fold(text.to_owned(), |text, (base, placeholder)| {
                replace_base(&text, base, placeholder)
            })
    });
}

/// Replaces `base` where it ends a URL authority: followed by the end of the
/// text, whitespace, a quote, closing punctuation or `/`, `?`, `#`. A base
/// without port (`http://relay`) thus never matches the start of another
/// authority (`http://relay:8080`, `http://relay-proxy.example`).
fn replace_base(text: &str, base: &str, placeholder: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(base) {
        let end = at + base.len();
        let ends_authority = rest[end..].chars().next().is_none_or(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '/' | '?' | '#' | '"' | '\'' | '`' | ')' | ']' | '}' | '>' | ',' | ';'
                )
        });
        let continues = !ends_authority;
        out.push_str(&rest[..at]);
        out.push_str(if continues { base } else { placeholder });
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn js_error(observed: &mut Observed, _: &NormalizeCtx) {
    rewrite_texts(observed, |text| {
        let message = |text: &str| is_v8_message(text).then_some(JS_ERROR);
        let error = |text: &str| is_v8_error(text).then_some(JS_ERROR);
        let text = mask_one_line_and_or_items(text, message);
        let text = mask_action_error(&text, error);
        let text = mask_github_api_errors(&text, error);
        mask_error_lines(&mask_bold_descriptions(&text, message), error)
    });
    mask_whole_error_sites(observed, |error| is_v8_error(error).then_some(JS_ERROR));
}

fn js_error_name(observed: &mut Observed, _: &NormalizeCtx) {
    let name = |text: &str| V8_ERROR_NAMES.contains(&text).then_some(JS_ERROR);
    rewrite_texts(observed, |text| {
        let text = mask_one_line_and_or_items(text, name);
        let text = mask_action_error(&text, name);
        mask_error_lines(&mask_bold_descriptions(&text, name), name)
    });
}

fn js_stack(observed: &mut Observed, _: &NormalizeCtx) {
    rewrite_texts(observed, mask_stacks);
}

fn node_module_error(observed: &mut Observed, _: &NormalizeCtx) {
    rewrite_texts(observed, |text| {
        mask_register_error(&mask_node_module_errors(text))
    });
}

/// Masks the module error in a text that is entirely a registration error, as
/// posted as check-run summary by reference `lib/flex/lib/processWorkflow.js:19-35`
/// (`${err}` of `register.js:51-61`): one of [`REGISTER_ERROR_OPENS`], then an
/// optional `Error: ` name and the whole Node module error.
fn mask_register_error(text: &str) -> String {
    for open in REGISTER_ERROR_OPENS {
        if let Some(error) = text.strip_prefix(open) {
            let module_error = error.strip_prefix("Error: ").unwrap_or(error);
            if node_module_error_len(module_error) == Some(module_error.len()) {
                return format!("{open}{JS_ERROR}");
            }
        }
    }
    text.to_owned()
}

/// Length of the Node module-resolution error at the start of `text`:
/// `Cannot find module '<x>'`, optionally followed by its `Require stack:`
/// of absolute paths, one `- <path>` line each.
fn node_module_error_len(text: &str) -> Option<usize> {
    static NODE_MODULE_ERROR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^Cannot find module '[^'\n]*'(?:\nRequire stack:(?:\n- /\S*)+)?")
            .expect("valid regex")
    });
    NODE_MODULE_ERROR.find(text).map(|found| found.end())
}

/// Masks Node module-resolution errors in errored descriptions: a whole
/// description, an and/or item, or the error (with its optional `Error: `
/// name) after [`UNSUPPORTED_VALIDATOR_OPEN`].
fn mask_node_module_errors(text: &str) -> String {
    mask_errored_descriptions(text, |description| {
        let is_module_error = |text: &str| node_module_error_len(text) == Some(text.len());
        if is_module_error(description) {
            JS_ERROR.to_owned()
        } else if let Some(error) = description.strip_prefix(UNSUPPORTED_VALIDATOR_OPEN)
            && is_module_error(error.strip_prefix("Error: ").unwrap_or(error))
        {
            format!("{UNSUPPORTED_VALIDATOR_OPEN}{JS_ERROR}")
        } else {
            mask_and_or_items(description, |item| {
                node_module_error_len(item).map(|len| (len, JS_ERROR))
            })
        }
    })
}

/// Rewrites each errored description ([`ERROR_DESCRIPTION_OPEN`] …
/// [`DESCRIPTION_CLOSE`]) with `mask`.
fn mask_errored_descriptions(text: &str, mask: impl Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find(ERROR_DESCRIPTION_OPEN) {
        let start = open + ERROR_DESCRIPTION_OPEN.len();
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(close) = rest.find(DESCRIPTION_CLOSE) else {
            break;
        };
        out.push_str(&mask(&rest[..close]));
        rest = &rest[close..];
    }
    out.push_str(rest);
    out
}

/// In an and/or error description, replaces each item whose text is runtime
/// or library text with a placeholder. `runtime_len` gives the length of that
/// text at the start of an item and its placeholder, if any; the text must end
/// where the item does.
fn mask_and_or_items(
    description: &str,
    runtime_len: impl Fn(&str) -> Option<(usize, &'static str)>,
) -> String {
    let Some(mut items) = description.strip_prefix(AND_OR_ERROR_OPEN) else {
        return description.to_owned();
    };
    let mut out = AND_OR_ERROR_OPEN.to_owned();
    while let Some(item) = items.strip_prefix(AND_OR_ITEM_OPEN) {
        let runtime =
            runtime_len(item).filter(|&(len, _)| item[len..].starts_with(AND_OR_ITEM_CLOSE));
        let (len, text) = match runtime {
            Some(found) => found,
            None => match item.find(AND_OR_ITEM_CLOSE) {
                Some(len) => (len, &item[..len]),
                None => break,
            },
        };
        out.push_str(AND_OR_ITEM_OPEN);
        out.push_str(text);
        out.push_str(AND_OR_ITEM_CLOSE);
        items = &item[len + AND_OR_ITEM_CLOSE.len()..];
    }
    out.push_str(items);
    out
}

/// Masks the error of an action-error comment, everything after
/// [`ACTION_ERROR_OPEN`], when it is one line for which `mask` gives a placeholder.
fn mask_action_error(text: &str, mask: impl Fn(&str) -> Option<&'static str>) -> String {
    match text.find(ACTION_ERROR_OPEN) {
        Some(open) => {
            let start = open + ACTION_ERROR_OPEN.len();
            let error = &text[start..];
            match mask(error).filter(|_| !error.contains('\n')) {
                Some(placeholder) => format!("{}{placeholder}", &text[..start]),
                None => text.to_owned(),
            }
        }
        None => text.to_owned(),
    }
}

/// Masks one-line and/or items for which `mask` gives a placeholder.
fn mask_one_line_and_or_items(
    text: &str,
    mask: impl Fn(&str) -> Option<&'static str> + Copy,
) -> String {
    mask_errored_descriptions(text, |description| {
        mask_and_or_items(description, |item| {
            let len = item.find(AND_OR_ITEM_CLOSE)?;
            if item[..len].contains('\n') {
                return None;
            }
            mask(&item[..len]).map(|placeholder| (len, placeholder))
        })
    })
}

/// Whether `error` renders a V8 error: `<name>: <message>` or a bare message.
fn is_v8_error(error: &str) -> bool {
    is_v8_message(split_error_name(error).1) && !is_mergeable_authored(error)
}

/// Whether `message` is a V8 runtime error message.
fn is_v8_message(message: &str) -> bool {
    !is_mergeable_authored(message)
        && (message.starts_with("Cannot read properties of")
            || message.starts_with("Invalid regular expression:")
            || ["is not a function", "is not iterable", "is not defined"]
                .iter()
                .any(|phrase| message.contains(phrase)))
}

/// Masks V8 messages rendered as the description of an errored validation,
/// [`ERROR_DESCRIPTION_OPEN`] `<description>` [`DESCRIPTION_CLOSE`] on one line.
fn mask_bold_descriptions(text: &str, mask: impl Fn(&str) -> Option<&'static str>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find(ERROR_DESCRIPTION_OPEN) {
        let inner_start = open + ERROR_DESCRIPTION_OPEN.len();
        out.push_str(&rest[..inner_start]);
        rest = &rest[inner_start..];
        if let Some(len) = rest.find(DESCRIPTION_CLOSE)
            && !rest[..len].contains('\n')
            && let Some(placeholder) = mask(&rest[..len])
        {
            out.push_str(placeholder);
            rest = &rest[len..];
        }
    }
    out.push_str(rest);
    out
}

/// Masks the runtime error rendered on an [`ERROR_LINE_LABEL`] line of
/// mergeable's error templates: the whole `{{{details.error}}}`.
fn mask_error_lines(text: &str, mask: impl Fn(&str) -> Option<&'static str>) -> String {
    text.split_inclusive('\n')
        .map(|line| {
            let (content, newline) = line
                .strip_suffix('\n')
                .map_or((line, ""), |content| (content, "\n"));
            let indent = content.len() - content.trim_start().len();
            let Some(error) = content[indent..].strip_prefix(ERROR_LINE_LABEL) else {
                return line.to_owned();
            };
            match mask(error) {
                Some(placeholder) => {
                    let label = &content[..indent + ERROR_LINE_LABEL.len()];
                    format!("{label}{placeholder}{newline}")
                }
                None => line.to_owned(),
            }
        })
        .collect()
}

/// Masks the stack fenced between [`STACK_OPEN`] and [`STACK_CLOSE`]: its
/// first line (`<name>: <message>`) becomes `<js-error>` when V8-authored, and
/// the frames after it (one or more `at ...` lines) become `<js-stack>`.
/// Content without frames, or of another shape, is kept.
fn mask_stacks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(STACK_OPEN) {
        let start = at + STACK_OPEN.len();
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(len) = rest.find(STACK_CLOSE) else {
            break;
        };
        let (header, frames) = rest[..len].split_once('\n').unwrap_or((&rest[..len], ""));
        if !frames.is_empty()
            && frames
                .lines()
                .all(|frame| frame.trim_start().starts_with("at "))
        {
            out.push_str(if is_v8_error(header) {
                JS_ERROR
            } else {
                header
            });
            out.push_str(JS_STACK);
            rest = &rest[len..];
        }
    }
    out.push_str(rest);
    out
}

fn yaml_error(observed: &mut Observed, _: &NormalizeCtx) {
    rewrite_texts(observed, mask_yaml_errors);
}

/// Masks the js-yaml message after `Invalid YML format > `. It ends where
/// mergeable's error summary continues: at the next `\n- ` item or at the
/// `\n\nSee the [documentation]` footer. Without either marker the text is kept.
fn mask_yaml_errors(text: &str) -> String {
    const PREFIX: &str = "Invalid YML format > ";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(PREFIX) {
        let tail_start = at + PREFIX.len();
        let tail = &rest[tail_start..];
        out.push_str(&rest[..tail_start]);
        rest = tail;
        if let Some(len) = summary_item_len(tail) {
            out.push_str(YAML_ERROR);
            rest = &tail[len..];
        }
    }
    out.push_str(rest);
    out
}

/// Length of a summary item's text at the start of `text`: up to the next
/// item or the footer of mergeable's invalid-configuration summary (reference
/// `lib/flex/lib/logAndProcessConfigErrors.js:57-66`); `None` without either.
pub(crate) fn summary_item_len(text: &str) -> Option<usize> {
    SUMMARY_ITEM_ENDS
        .iter()
        .filter_map(|end| text.find(end))
        .min()
}

/// Whether `before` ends with the GitHub API error text of reference
/// `lib/configuration/configuration.js:204` or `lib/settings/settings.js:146`,
/// right before their `${error}`.
pub(crate) fn ends_with_github_api_error_open(before: &str) -> bool {
    static OPEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"Github API Error occurred while fetching the (?:config|settings) file at [^\n]* \n Error from api: \z")
            .expect("valid regex")
    });
    OPEN.is_match(before)
}

/// Replaces the error of each GitHub API error item of the invalid
/// configuration summary (see [`ends_with_github_api_error_open`]) with the
/// placeholder `mask` returns for it. The error runs to the item's end
/// ([`summary_item_len`]) and must be one line; otherwise it is kept.
fn mask_github_api_errors(text: &str, mask: impl Fn(&str) -> Option<&'static str>) -> String {
    static OPEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"Github API Error occurred while fetching the (?:config|settings) file at [^\n]* \n Error from api: ")
            .expect("valid regex")
    });
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for open in OPEN.find_iter(text) {
        let rest = &text[open.end()..];
        let Some(len) = summary_item_len(rest).filter(|&len| !rest[..len].contains('\n')) else {
            continue;
        };
        if let Some(placeholder) = mask(&rest[..len]) {
            out.push_str(&text[copied..open.end()]);
            out.push_str(placeholder);
            copied = open.end() + len;
        }
    }
    out.push_str(&text[copied..]);
    out
}

fn config_plugin_error(observed: &mut Observed, _: &NormalizeCtx) {
    rewrite_texts(observed, |text| {
        mask_github_api_errors(text, |error| {
            error
                .strip_prefix("Error: ")
                .unwrap_or(error)
                .starts_with(CONFIG_PLUGIN_TAG)
                .then_some(CONFIG_PLUGIN_ERROR)
        })
    });
}

fn octokit_error(observed: &mut Observed, _: &NormalizeCtx) {
    mask_library_error_sites(observed, "HttpError: ", OCTOKIT_ERROR);
}

fn redis_error(observed: &mut Observed, _: &NormalizeCtx) {
    mask_library_error_sites(observed, "ReplyError: ", REDIS_ERROR);
}

/// Replaces one-line library error text (`<class>: <message>`, starting with
/// `class_prefix`, never mergeable-authored) by `placeholder` at every known
/// error site: errored descriptions, and/or items, `Error : ` lines, the
/// internal-error stack header, the action-error comment, GitHub API error
/// items, Probot's handler-error response and the Invalid Filters summary.
fn mask_library_error_sites(
    observed: &mut Observed,
    class_prefix: &str,
    placeholder: &'static str,
) {
    let library = |text: &str| {
        (text.starts_with(class_prefix) && !text.contains('\n') && !is_mergeable_authored(text))
            .then_some(placeholder)
    };
    rewrite_texts(observed, |text| {
        let text = mask_one_line_and_or_items(text, library);
        let text = mask_action_error(&text, library);
        let text = mask_github_api_errors(&text, library);
        let text = mask_stack_headers(&text, library);
        mask_error_lines(&mask_bold_descriptions(&text, library), library)
    });
    mask_whole_error_sites(observed, library);
}

/// Masks the first line of a fenced stack whose frames are already
/// `<js-stack>` (see [`mask_stacks`]) when `mask` gives a placeholder for it.
fn mask_stack_headers(text: &str, mask: impl Fn(&str) -> Option<&'static str>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(STACK_OPEN) {
        let start = at + STACK_OPEN.len();
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        if let Some(len) = rest.find(JS_STACK)
            && rest[len..].starts_with(&format!("{JS_STACK}{STACK_CLOSE}"))
            && !rest[..len].contains('\n')
            && let Some(placeholder) = mask(&rest[..len])
        {
            out.push_str(placeholder);
            rest = &rest[len..];
        }
    }
    out.push_str(rest);
    out
}

/// Replaces errors that make up a whole site with the placeholder `mask`
/// returns for them; one-line errors only. The sites:
/// - a delivery response that is exactly Probot's handler-error response
///   ([`HANDLER_ERROR_OPEN`] `<error>` [`HANDLER_ERROR_CLOSE`], compact JSON
///   with the single key `error`);
/// - the summary of a GitHub request body whose `output.title` is
///   [`INVALID_FILTERS_TITLE`].
fn mask_whole_error_sites(observed: &mut Observed, mask: impl Fn(&str) -> Option<&'static str>) {
    let mask = |error: &str| mask(error).filter(|_| !error.contains('\n'));
    for delivery in &mut observed.deliveries {
        if let Some(placeholder) = handler_error(&delivery.body).and_then(|error| mask(&error)) {
            delivery.body = serde_json::json!({ "error": placeholder }).to_string();
        }
    }
    for request in &mut observed.requests {
        let Some(output) = request
            .body
            .as_mut()
            .and_then(|body| body.get_mut("output"))
        else {
            continue;
        };
        if output["title"] != INVALID_FILTERS_TITLE {
            continue;
        }
        if let Some(summary) = output.get_mut("summary")
            && let Some(placeholder) = summary.as_str().and_then(mask)
        {
            *summary = placeholder.into();
        }
    }
}

/// The error of a body that is exactly Probot's handler-error response.
fn handler_error(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let object = value.as_object()?;
    let error = object.get("error")?.as_str()?;
    let compact = value.to_string();
    (object.len() == 1 && compact == body).then(|| error.to_owned())
}

fn format_date_space(observed: &mut Observed, _: &NormalizeCtx) {
    /// Output of `toLocaleString('en-US', {dateStyle: 'medium', timeStyle: 'short'})`.
    static FORMAT_DATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"\b(?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec) \d{1,2}, \d{4}, \d{1,2}:\d{2}\x{202F}(?:AM|PM)\b",
        )
        .expect("valid regex")
    });
    rewrite_texts(observed, |text| {
        FORMAT_DATE
            .replace_all(text, |captures: &regex::Captures<'_>| {
                captures[0].replace('\u{202f}', " ")
            })
            .into_owned()
    });
}

/// A check-run `PATCH` must follow the `POST` whose stub response created
/// that check-run id in the same repository.
fn check_run_ordering(requests: &[RecordedRequest]) -> Vec<OrderingConstraint> {
    requests
        .iter()
        .enumerate()
        .filter(|(_, request)| request.method == "PATCH")
        .filter_map(|(after, update)| {
            let (repo, id) = update.path.rsplit_once("/check-runs/")?;
            let create_path = format!("{repo}/check-runs");
            let before = requests.iter().position(|create| {
                create.method == "POST"
                    && create.path == create_path
                    && create
                        .response_body
                        .as_ref()
                        .is_some_and(|body| json_id(&body["id"]).as_deref() == Some(id))
            })?;
            Some(OrderingConstraint { before, after })
        })
        .collect()
}

fn json_id(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Number(id) => Some(id.to_string()),
        serde_json::Value::String(id) => Some(id.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use rsa::PrivateKey;
    use rsa::pkcs1v15::SigningKey;
    use rsa::signature::{SignatureEncoding as _, Signer as _};
    use serde_json::json;

    use super::*;
    use crate::compare::{Side, compare};
    use crate::expected::{DeliveryResult, HttpRecord};
    use crate::keys::test_private_key_pem;

    const NOW: i64 = 1_704_067_200; // 2024-01-01T00:00:00Z

    fn harness_key() -> PrivateKey {
        PrivateKey::from_pkcs1_pem(test_private_key_pem().unwrap()).unwrap()
    }

    fn ctx() -> NormalizeCtx {
        NormalizeCtx {
            fake_bases: vec![
                ("http://127.0.0.1:4001".into(), FAKE_GITHUB),
                ("http://relay:8080".into(), FAKE_GITHUB),
                ("http://127.0.0.1:4002".into(), FAKE_JIRA),
                ("http://relay".into(), FAKE_JIRA),
                ("http://127.0.0.1:4003".into(), FAKE_WEB),
                ("http://relay:8082".into(), FAKE_WEB),
            ],
            app_id: "1".into(),
            app_key: harness_key().to_public_key(),
            now: jiff::Timestamp::from_second(NOW).unwrap(),
            clock_end: jiff::Timestamp::from_second(NOW).unwrap(),
        }
    }

    fn jwt(key: &PrivateKey, claims: &serde_json::Value) -> String {
        let encode = |value: &serde_json::Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let input = format!(
            "{}.{}",
            encode(&json!({"alg": "RS256", "typ": "JWT"})),
            encode(claims)
        );
        let signature = SigningKey::<Sha256>::new(key.clone()).sign(input.as_bytes());
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature.to_bytes()))
    }

    fn request(method: &str, path: &str) -> RecordedRequest {
        RecordedRequest {
            method: method.into(),
            path: path.into(),
            api_prefix: true,
            query: BTreeMap::new(),
            headers: BTreeMap::new(),
            body: None,
            class: TrafficClass::Behaviour,
            response_body: None,
        }
    }

    fn with_header(mut request: RecordedRequest, name: &str, value: &str) -> RecordedRequest {
        request.headers.insert(name.into(), value.into());
        request
    }

    fn with_body(mut request: RecordedRequest, body: serde_json::Value) -> RecordedRequest {
        request.body = Some(body);
        request
    }

    fn github(requests: Vec<RecordedRequest>) -> Observed {
        Observed {
            requests,
            ..Observed::default()
        }
    }

    fn auth_of(observed: Observed) -> Option<String> {
        normalize(observed, &ctx()).requests[0]
            .headers
            .get("authorization")
            .cloned()
    }

    fn github_auth(value: &str) -> Option<String> {
        auth_of(github(vec![with_header(
            request("GET", "/x"),
            "authorization",
            value,
        )]))
    }

    fn text_after_normalize(text: &str) -> String {
        let observed = github(vec![with_body(
            request("POST", "/repos/o/r/check-runs"),
            json!({"output": {"text": text}}),
        )]);
        let normalized = normalize(observed, &ctx());
        normalized.requests[0].body.as_ref().unwrap()["output"]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn proxy_requests_are_normalized_like_the_others() {
        let observed = Observed {
            proxy_requests: vec![with_header(
                with_header(request("GET", "/mergeable"), "accept", "text/event-stream"),
                "user-agent",
                "smee-client",
            )],
            ..Observed::default()
        };
        let normalized = normalize(observed, &ctx());
        assert_eq!(normalized.proxy_requests.len(), 1);
        assert_eq!(normalized.proxy_requests[0].path, "/mergeable");
        assert_eq!(
            normalized.proxy_requests[0].headers,
            BTreeMap::from([("accept".to_owned(), "text/event-stream".to_owned())])
        );
    }

    #[test]
    fn app_jwt_minted_after_a_tick_is_valid_within_the_ticked_clock() {
        let hour = 3600;
        let token = jwt(
            &harness_key(),
            &json!({"iat": NOW + hour - 30, "exp": NOW + hour + 570, "iss": "1"}),
        );
        let observed = || {
            github(vec![with_header(
                request("GET", "/app/installations"),
                "authorization",
                &format!("bearer {token}"),
            )])
        };
        let authorization = |ctx: &NormalizeCtx| {
            normalize(observed(), ctx).requests[0].headers["authorization"].clone()
        };
        let mut ticked = ctx();
        ticked.clock_end = jiff::Timestamp::from_second(NOW + hour).unwrap();
        assert_eq!(authorization(&ticked), format!("bearer {APP_JWT}"));
        assert_eq!(authorization(&ctx()), format!("bearer {token}"));
        ticked.clock_end = jiff::Timestamp::from_second(NOW + hour - 31).unwrap();
        assert_eq!(authorization(&ticked), format!("bearer {token}"));
    }

    fn metrics(body: &str) -> Observed {
        Observed {
            http: vec![HttpRecord {
                method: "GET".into(),
                path: "/metrics".into(),
                status: 200,
                body: body.into(),
            }],
            ..Observed::default()
        }
    }

    const METRICS: &str = "# HELP github_ratelimit_remaining_total The total amount of Rate Limit requests remaining\n# TYPE github_ratelimit_remaining_total gauge\ngithub_ratelimit_remaining_total{installationId=\"1\"} 4999\n\n# HELP http_request_duration_seconds Duration of HTTP requests in seconds\n# TYPE http_request_duration_seconds histogram\nhttp_request_duration_seconds_bucket{le=\"0.05\",route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\nhttp_request_duration_seconds_bucket{le=\"+Inf\",route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\nhttp_request_duration_seconds_sum{route=\"/nope\",method=\"GET\",status=\"4XX\"} 0.001028805\nhttp_request_duration_seconds_count{route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\n\n# HELP process_cpu_user_seconds_total Total user CPU time spent in seconds.\n# TYPE process_cpu_user_seconds_total counter\nprocess_cpu_user_seconds_total 0.123803\n\n# HELP http_requests_total Counter for total requests received\n# TYPE http_requests_total counter\nhttp_requests_total{route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\n\n# HELP nodejs_version_info Node.js version info.\n# TYPE nodejs_version_info gauge\nnodejs_version_info{version=\"v20.20.2\",major=\"20\",minor=\"20\",patch=\"2\"} 1\n";

    #[test]
    fn metrics_runtime_families_are_removed_and_timings_masked() {
        let before_exposition: Vec<Rule> = RULES
            .iter()
            .copied()
            .filter(|rule| rule.name != "metrics_exposition")
            .collect();
        let normalized = normalize_with(metrics(METRICS), &ctx(), &before_exposition);
        assert_eq!(
            normalized.http[0].body,
            "# HELP github_ratelimit_remaining_total The total amount of Rate Limit requests remaining\n# TYPE github_ratelimit_remaining_total gauge\ngithub_ratelimit_remaining_total{installationId=\"1\"} 4999\n\n# HELP http_request_duration_seconds Duration of HTTP requests in seconds\n# TYPE http_request_duration_seconds histogram\nhttp_request_duration_seconds_bucket{le=\"0.05\",route=\"/nope\",method=\"GET\",status=\"4XX\"} <timing>\nhttp_request_duration_seconds_bucket{le=\"+Inf\",route=\"/nope\",method=\"GET\",status=\"4XX\"} <timing>\nhttp_request_duration_seconds_sum{route=\"/nope\",method=\"GET\",status=\"4XX\"} <timing>\nhttp_request_duration_seconds_count{route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\n\n# HELP http_requests_total Counter for total requests received\n# TYPE http_requests_total counter\nhttp_requests_total{route=\"/nope\",method=\"GET\",status=\"4XX\"} 1\n"
        );
    }

    #[test]
    fn metrics_rules_touch_only_the_metrics_endpoint() {
        let mut observed = metrics(METRICS);
        observed.http[0].path = "/ping".into();
        assert_eq!(normalize(observed, &ctx()).http[0].body, METRICS);
        let mut with_query = metrics(METRICS);
        with_query.http[0].path = "/metrics?x=1".into();
        assert!(
            !normalize(with_query, &ctx()).http[0]
                .body
                .contains("nodejs_")
        );
    }

    #[test]
    fn only_accept_content_type_authorization_headers_kept() {
        let mut recorded = request("GET", "/x");
        for (name, value) in [
            ("accept", "application/vnd.github.v3+json"),
            ("content-type", "application/json"),
            ("authorization", "token x"),
            ("user-agent", "octokit-rest.js/18"),
            ("x-github-request-id", "abc"),
            ("x-octokit-version", "1"),
        ] {
            recorded = with_header(recorded, name, value);
        }
        let headers = &normalize(github(vec![recorded]), &ctx()).requests[0].headers;
        assert_eq!(
            headers.keys().map(String::as_str).collect::<Vec<_>>(),
            ["accept", "authorization", "content-type"]
        );
    }

    #[test]
    fn auth_traffic_is_dropped() {
        let mut token = request("POST", "/app/installations/1/access_tokens");
        token.class = TrafficClass::Auth;
        let normalized = normalize(github(vec![token, request("GET", "/x")]), &ctx());
        assert_eq!(normalized.requests.len(), 1);
        assert_eq!(normalized.requests[0].path, "/x");
    }

    #[test]
    fn github_installation_token_placeholdered_other_auth_kept() {
        assert_eq!(
            github_auth("token harness-installation-token-12").as_deref(),
            Some("token <installation-token:12>")
        );
        assert_eq!(
            github_auth("Bearer harness-installation-token-3").as_deref(),
            Some("Bearer <installation-token:3>")
        );
        for kept in [
            "token some-other-token",
            "token harness-installation-token-",
            "basic dXNlcjpwYXNz",
        ] {
            assert_eq!(github_auth(kept).as_deref(), Some(kept));
        }
    }

    #[test]
    fn installation_tokens_of_different_installations_differ() {
        let one = normalize(
            github(vec![with_header(
                request("GET", "/x"),
                "authorization",
                "token harness-installation-token-1",
            )]),
            &ctx(),
        );
        let two = normalize(
            github(vec![with_header(
                request("GET", "/x"),
                "authorization",
                "token harness-installation-token-2",
            )]),
            &ctx(),
        );
        assert!(compare(&one, &two, Side::Reference).is_err());
    }

    #[test]
    fn valid_app_jwt_placeholdered_foreign_jwt_kept() {
        let claims = json!({"iat": NOW - 30, "exp": NOW + 570, "iss": "1"});
        let valid = jwt(&harness_key(), &claims);
        assert_eq!(
            github_auth(&format!("bearer {valid}")).as_deref(),
            Some("bearer <app-jwt>")
        );
        let numeric_iss = jwt(
            &harness_key(),
            &json!({"iat": NOW - 60, "exp": NOW + 540, "iss": 1}),
        );
        assert_eq!(
            github_auth(&format!("Bearer {numeric_iss}")).as_deref(),
            Some("Bearer <app-jwt>")
        );

        let foreign_key = PrivateKey::new(&mut rand::rng(), 1024).unwrap();
        let kept = [
            jwt(&foreign_key, &claims),
            jwt(
                &harness_key(),
                &json!({"iat": NOW - 30, "exp": NOW + 570, "iss": "2"}),
            ),
            jwt(
                &harness_key(),
                &json!({"iat": NOW - 700, "exp": NOW - 100, "iss": "1"}),
            ),
            jwt(
                &harness_key(),
                &json!({"iat": NOW + 10, "exp": NOW + 570, "iss": "1"}),
            ),
            jwt(
                &harness_key(),
                &json!({"iat": NOW - 30, "exp": NOW + 601, "iss": "1"}),
            ),
            format!("{valid}x"),
            "not.a.jwt".to_owned(),
        ];
        for token in kept {
            let value = format!("bearer {token}");
            assert_eq!(github_auth(&value), Some(value));
        }
    }

    #[test]
    fn base_without_port_matches_only_a_whole_authority() {
        let kept = "http://relay:8080/x http://relay-proxy.example/y http://relay.example.com/z";
        assert_eq!(replace_base(kept, "http://relay", FAKE_JIRA), kept);
        assert_eq!(
            replace_base(
                "a http://relay/b http://relay\"c\" http://relay",
                "http://relay",
                FAKE_JIRA
            ),
            "a {{fake_jira}}/b {{fake_jira}}\"c\" {{fake_jira}}"
        );
    }

    #[test]
    fn jira_basic_auth_kept_verbatim() {
        let observed = Observed {
            jira_requests: vec![
                with_header(
                    request("GET", "/rest/api/2/issue/A-1"),
                    "authorization",
                    "Basic dXNlcjpwYXNz",
                ),
                with_header(
                    request("GET", "/rest/api/2/issue/A-2"),
                    "authorization",
                    "token harness-installation-token-1",
                ),
                request("GET", "/rest/api/2/issue/A-3"),
            ],
            ..Observed::default()
        };
        let normalized = normalize(observed, &ctx());
        let auth: Vec<_> = normalized
            .jira_requests
            .iter()
            .map(|request| request.headers.get("authorization").map(String::as_str))
            .collect();
        assert_eq!(
            auth,
            [
                Some("Basic dXNlcjpwYXNz"),
                Some("token harness-installation-token-1"),
                None
            ]
        );
    }

    #[test]
    fn missing_api_prefix_is_marked_in_the_path() {
        let mut outside = request("GET", "/repos/o/r");
        outside.api_prefix = false;
        let normalized = normalize(github(vec![outside, request("GET", "/repos/o/r")]), &ctx());
        assert_eq!(normalized.requests[0].path, "<no-api-prefix>/repos/o/r");
        assert_eq!(normalized.requests[1].path, "/repos/o/r");
    }

    #[test]
    fn repeated_query_values_are_kept() {
        let mut recorded = request("GET", "/x");
        recorded
            .query
            .insert("a".into(), vec!["1".into(), "2".into()]);
        let normalized = normalize(github(vec![recorded]), &ctx());
        assert_eq!(normalized.requests[0].query["a"], ["1", "2"]);
    }

    #[test]
    fn fake_host_is_placeholdered() {
        let text = "gh http://127.0.0.1:4001/a http://relay:8080/b \
                    jira http://127.0.0.1:4002/c http://relay/d \
                    web http://127.0.0.1:4003/e http://relay:8082/f \
                    other http://127.0.0.1:40011/g http://example.com:4001/h";
        assert_eq!(
            text_after_normalize(text),
            "gh {{fake_github}}/a {{fake_github}}/b \
             jira {{fake_jira}}/c {{fake_jira}}/d \
             web {{fake_web}}/e {{fake_web}}/f \
             other http://127.0.0.1:40011/g http://example.com:4001/h"
        );
    }

    #[test]
    fn fake_host_is_placeholdered_in_query_and_responses() {
        let mut recorded = request("GET", "/x");
        recorded
            .query
            .insert("u".into(), vec!["http://relay:8082/a.diff".into()]);
        let observed = Observed {
            requests: vec![recorded],
            deliveries: vec![DeliveryResult {
                status: 200,
                body: "see http://127.0.0.1:4001".into(),
            }],
            http: vec![HttpRecord {
                method: "GET".into(),
                path: "/metrics".into(),
                status: 200,
                body: "http://relay".into(),
            }],
            ..Observed::default()
        };
        let normalized = normalize(observed, &ctx());
        assert_eq!(normalized.requests[0].query["u"], ["{{fake_web}}/a.diff"]);
        assert_eq!(normalized.deliveries[0].body, "see {{fake_github}}");
        assert_eq!(normalized.http[0].body, "{{fake_jira}}");
    }

    #[test]
    fn js_error_placeholder_replaces_only_message() {
        let text = " * :heavy_exclamation_mark: ***TypeError***\n\
                    \x20      Input : x\n\
                    \x20      Error : TypeError: Cannot read properties of undefined (reading 'map')\n";
        assert_eq!(
            text_after_normalize(text),
            " * :heavy_exclamation_mark: ***<js-error>***\n\
             \x20      Input : x\n\
             \x20      Error : <js-error>\n"
        );
    }

    #[test]
    fn bold_description_masked_only_at_error_status_icon() {
        let text = " * :x: ***Cannot read properties of undefined (reading 'x')***\n\
                    ***foo is not defined***";
        assert_eq!(text_after_normalize(text), text);
    }

    #[test]
    fn v8_error_text_placeholdered() {
        for message in [
            "Cannot read properties of undefined (reading 'length')",
            "Invalid regular expression: /(/: Unterminated group",
            "settings.map is not a function",
            "items is not iterable",
            "foo is not defined",
        ] {
            assert_eq!(
                text_after_normalize(&format!(
                    " * :heavy_exclamation_mark: ***{message}***\nnext"
                )),
                " * :heavy_exclamation_mark: ***<js-error>***\nnext",
                "{message}"
            );
            assert_eq!(
                text_after_normalize(&format!("Error : {message}")),
                "Error : <js-error>",
                "{message}"
            );
        }
    }

    #[test]
    fn v8_error_class_name_at_error_site_placeholdered() {
        for name in [
            "TypeError",
            "RangeError",
            "SyntaxError",
            "ReferenceError",
            "URIError",
            "EvalError",
        ] {
            assert_eq!(
                text_after_normalize(&format!(
                    " * :heavy_exclamation_mark: ***{name}***\n  Error : {name}\n"
                )),
                " * :heavy_exclamation_mark: ***<js-error>***\n  Error : <js-error>\n",
                "{name}"
            );
        }
        let kept = " * :heavy_exclamation_mark: ***Error***\n * :x: ***TypeError***\nTypeError\n";
        assert_eq!(text_after_normalize(kept), kept);
    }

    const STACK_OPEN: &str = "       Error : This is a mergeable bug, please report it on our issue tracker: https://github.com/mergeability/mergeable/issues/new\n\nFENCE\n";

    fn internal_error(stack: &str) -> String {
        let open = STACK_OPEN.replace("FENCE", "```");
        format!(" * :heavy_exclamation_mark: ***Internal error!***\n{open}{stack}\n```\n\n\n")
    }

    #[test]
    fn internal_error_stack_placeholdered() {
        let v8 = "TypeError: Cannot read properties of undefined (reading 'x')\n    at validate (/app/lib/validators/title.js:12:3)\n    at async Promise.all (index 0)";
        assert_eq!(
            text_after_normalize(&internal_error(v8)),
            internal_error("<js-error><js-stack>")
        );
        let authored =
            "Error: Validators have thrown x\n    at register (/app/lib/register.js:56:15)";
        assert_eq!(
            text_after_normalize(&internal_error(authored)),
            internal_error("Error: Validators have thrown x<js-stack>")
        );
        let without_frames = internal_error("TypeError: x is not a function");
        assert_eq!(text_after_normalize(&without_frames), without_frames);
    }

    #[test]
    fn mergeable_authored_error_wrapping_v8_text_kept() {
        let wrapped = "Validators have thrown TypeError: x is not a function";
        let text =
            format!(" * :heavy_exclamation_mark: ***{wrapped}***\n  Error : Error: {wrapped}\n");
        assert_eq!(text_after_normalize(&text), text);
        assert_eq!(
            text_after_normalize(&internal_error(&format!(
                "Error: {wrapped}\n    at register (/app/lib/register.js:56:15)"
            ))),
            internal_error(&format!("Error: {wrapped}<js-stack>"))
        );
    }

    #[test]
    fn stack_without_frames_shape_is_kept() {
        let text = internal_error("TypeError: x is not a function\nnot a frame");
        assert_eq!(text_after_normalize(&text), text);
        let outside = "    at validate (/app/lib/validators/title.js:12:3)\n";
        assert_eq!(text_after_normalize(outside), outside);
    }

    /// The check-run text of the recorded golden of
    /// `validators/options/missing_module` (reference andOrProcessor.js:32-39).
    const MISSING_MODULE_TEXT: &str = "#### :heavy_exclamation_mark: Validator: TITLE\n\
        Status ERROR\n \
        * :heavy_exclamation_mark: ***Error occurred: \n\
        - Cannot find module './options/team'\n\
        Require stack:\n\
        - /app/lib/validators/options_processor/options.js\n\
        - /app/lib/validators/validator.js\n\
        - /app/lib/validators/title.js\n\
        - /app/lib/register.js\n\
        - /app/lib/flex/lib/processWorkflow.js\n\
        - /app/lib/interceptors/push.js\n\
        - /app/lib/interceptors/index.js\n\
        - /app/lib/flex/flex.js\n\
        - /app/lib/mergeable.js\n\
        - /app/index.js \n\
        ***\n       Input : some title\n";

    #[test]
    fn node_module_error_placeholdered_in_and_or_description() {
        assert_eq!(
            text_after_normalize(MISSING_MODULE_TEXT),
            "#### :heavy_exclamation_mark: Validator: TITLE\n\
             Status ERROR\n \
             * :heavy_exclamation_mark: ***Error occurred: \n\
             - <js-error> \n\
             ***\n       Input : some title\n"
        );
        assert_eq!(
            text_after_normalize(
                " * :heavy_exclamation_mark: ***Error occurred: \n\
                 - Input type invalid, expected string as input \n\
                 - Cannot find module 'x'\nRequire stack:\n- /app/a.js \n\
                 - Cannot find module 'y' \n***"
            ),
            " * :heavy_exclamation_mark: ***Error occurred: \n\
             - Input type invalid, expected string as input \n\
             - <js-error> \n\
             - <js-error> \n***"
        );
    }

    /// The comment mergeable posts when an action throws (reference
    /// lib/flex/lib/processWorkflow.js:138-145), ending with `error`.
    fn action_error_comment(error: &str) -> String {
        format!(
            "####  :x: Error Occurred while executing an Action \n\n \
             If you believe this is an unexpected error, please report it on our issue tracker: https://github.com/mergeability/mergeable/issues/new \n\
             ##### Error Details \n\
             -------------------- \n\
             {error}"
        )
    }

    #[test]
    fn action_error_comment_runtime_error_placeholdered() {
        for error in [
            "TypeError: Cannot read properties of undefined (reading 'toUpperCase')",
            "x.map is not a function",
            "RangeError",
        ] {
            assert_eq!(
                text_after_normalize(&action_error_comment(error)),
                action_error_comment("<js-error>"),
                "{error}"
            );
        }
    }

    #[test]
    fn action_error_comment_mergeable_error_and_text_outside_kept() {
        for kept in [
            action_error_comment("UnSupportedSettingError: Unknown mode, supported modes are add, delete, replace"),
            action_error_comment("Error"),
            action_error_comment("TypeError: Cannot read properties of undefined (reading 'x')\nmore"),
            "##### Error Details \n-------------------- \nTypeError: Cannot read properties of undefined (reading 'x')".to_owned(),
        ] {
            assert_eq!(text_after_normalize(&kept), kept);
        }
    }

    #[test]
    fn and_or_error_description_is_mergeable_authored() {
        assert!(is_mergeable_authored("Error occurred: \n- foo \n"));
        assert!(is_mergeable_authored("Error occurred: "));
        assert!(!is_mergeable_authored("Error occurred while parsing"));
    }

    #[test]
    fn v8_error_placeholdered_in_and_or_items() {
        assert_eq!(
            text_after_normalize(
                " * :heavy_exclamation_mark: ***Error occurred: \n\
                 - Input type invalid, expected string as input \n\
                 - Cannot read properties of undefined (reading 'x') \n\
                 - TypeError \n\
                 - Error \n\
                 - Validators have thrown TypeError: x is not a function \n***\n\
                 - Cannot read properties of undefined (reading 'y') \n"
            ),
            " * :heavy_exclamation_mark: ***Error occurred: \n\
             - Input type invalid, expected string as input \n\
             - <js-error> \n\
             - <js-error> \n\
             - Error \n\
             - Validators have thrown TypeError: x is not a function \n***\n\
             - Cannot read properties of undefined (reading 'y') \n"
        );
    }

    #[test]
    fn node_module_error_placeholdered_as_whole_description() {
        for message in [
            "Cannot find module './options/team'",
            "Cannot find module './options/team'\nRequire stack:\n- /app/lib/validators/options_processor/options.js\n- /app/index.js",
        ] {
            assert_eq!(
                text_after_normalize(&format!(" * :heavy_exclamation_mark: ***{message}***\n")),
                " * :heavy_exclamation_mark: ***<js-error>***\n",
                "{message}"
            );
        }
    }

    /// The description the and/or/not validators render for an unknown
    /// sub-validator (reference logicalConnectiveValidatorProcessor.js:30-38), as
    /// recorded in `validators/and/unsupported_validator_error`.
    const UNSUPPORTED_VALIDATOR_TEXT: &str = " * :heavy_exclamation_mark: ***Unsupported validator Error: Cannot find module './validators/missing'\n\
        Require stack:\n\
        - /app/lib/register.js\n\
        - /app/lib/flex/lib/processWorkflow.js\n\
        - /app/lib/interceptors/push.js\n\
        - /app/lib/interceptors/index.js\n\
        - /app/lib/flex/flex.js\n\
        - /app/lib/mergeable.js\n\
        - /app/index.js***\n       Input : \n";

    #[test]
    fn unsupported_validator_node_error_placeholdered_after_mergeable_prefix() {
        assert_eq!(
            text_after_normalize(UNSUPPORTED_VALIDATOR_TEXT),
            " * :heavy_exclamation_mark: ***Unsupported validator <js-error>***\n       Input : \n"
        );
        assert_eq!(
            text_after_normalize(
                " * :heavy_exclamation_mark: ***Unsupported validator Cannot find module 'x'***"
            ),
            " * :heavy_exclamation_mark: ***Unsupported validator <js-error>***"
        );
    }

    #[test]
    fn unsupported_validator_prefix_and_other_text_kept() {
        for kept in [
            " * :heavy_exclamation_mark: ***Unsupported validator Error: something else***",
            " * :x: ***Unsupported validator Error: Cannot find module 'x'***",
            " * :heavy_exclamation_mark: ***Unsupported filter Error: Cannot find module 'x'***",
            " * :heavy_exclamation_mark: ***Unsupported validator Error: Cannot find module 'x'\nRequire stack:\n- app/relative.js***",
            "Unsupported validator Error: Cannot find module 'x'",
        ] {
            assert_eq!(text_after_normalize(kept), kept);
        }
    }

    /// The check-run summary processWorkflow.js:19-35 posts when registering an
    /// unknown validator throws (register.js:51-61), as recorded in
    /// `actions/checks/unknown_validator_check_run`.
    const REGISTER_ERROR_SUMMARY: &str = "Error: Validators have thrown Error: Cannot find module './validators/missing'\n\
        Require stack:\n\
        - /app/lib/register.js\n\
        - /app/lib/flex/lib/processWorkflow.js\n\
        - /app/lib/interceptors/push.js\n\
        - /app/lib/interceptors/index.js\n\
        - /app/lib/flex/flex.js\n\
        - /app/lib/mergeable.js\n\
        - /app/index.js";

    #[test]
    fn register_error_summary_node_part_placeholdered() {
        assert_eq!(
            text_after_normalize(REGISTER_ERROR_SUMMARY),
            "Error: Validators have thrown <js-error>"
        );
        for kind in ["Filters", "Actions"] {
            assert_eq!(
                text_after_normalize(&format!(
                    "Error: {kind} have thrown Error: Cannot find module './x/missing'\nRequire stack:\n- /app/lib/register.js"
                )),
                format!("Error: {kind} have thrown <js-error>")
            );
        }
    }

    #[test]
    fn register_error_summary_prefix_and_other_text_kept() {
        for kept in [
            "Error: Validators have thrown TypeError: x",
            "note: Error: Validators have thrown Error: Cannot find module 'x'",
            "Error: Rules have thrown Error: Cannot find module 'x'",
            "Error: Validators have thrown Error: Cannot find module 'x'\nRequire stack:\n- app/relative.js",
            "Error: Validators have thrown Error: Cannot find module 'x'\nmore",
        ] {
            assert_eq!(text_after_normalize(kept), kept);
        }
    }

    /// The invalid-configuration summary of reference
    /// lib/configuration/configuration.js:202-205 and
    /// lib/flex/lib/logAndProcessConfigErrors.js:57-66 for the given error.
    fn github_api_error_summary(file: &str, kind: &str, error: &str) -> String {
        format!(
            "Errors were found in the configuration (.github/mergeable.yml):\n\
             - Github API Error occurred while fetching the {kind} file at {file} \n Error from api: {error}\n\n\
             See the [documentation](https://github.com/mergeability/mergeable) for details on configuration."
        )
    }

    #[test]
    fn github_api_error_v8_text_placeholdered() {
        for (file, kind) in [
            (".github/mergeable.yml", "config"),
            (".github/mergeable.settings.yml", "settings"),
        ] {
            assert_eq!(
                text_after_normalize(&github_api_error_summary(
                    file,
                    kind,
                    "TypeError: Cannot read properties of null (reading 'version')"
                )),
                github_api_error_summary(file, kind, "<js-error>")
            );
        }
    }

    #[test]
    fn github_api_error_config_plugin_text_placeholdered() {
        let plugin = "Error: [@probot/octokit-plugin-config] Configuration could not be parsed from https://ghe.example/api/v3/repos/o/r/contents/.github%2Fmergeable.yml (invalid YAML)";
        assert_eq!(
            text_after_normalize(&github_api_error_summary(
                ".github/mergeable.yml",
                "config",
                plugin
            )),
            github_api_error_summary(".github/mergeable.yml", "config", "<config-plugin-error>")
        );
    }

    #[test]
    fn github_api_error_other_text_kept() {
        let plugin = "Error: [@probot/octokit-plugin-config] Configuration could not be parsed from u (invalid YAML)";
        for kept in [
            github_api_error_summary(".github/mergeable.yml", "config", "RequestError: Not Found"),
            format!("Error from api: {plugin}\n\nSee the [documentation]"),
            "Error from api: TypeError: Cannot read properties of null (reading 'version')\n- next"
                .to_owned(),
            format!(
                "- Github API Error occurred while fetching the config file at .github/mergeable.yml \n Error from api: {plugin}"
            ),
            plugin.to_owned(),
        ] {
            assert_eq!(text_after_normalize(&kept), kept);
        }
    }

    const HTTP_ERROR: &str = "HttpError: Server Error - https://docs.github.com/rest";

    #[test]
    fn octokit_error_placeholdered_at_every_error_site() {
        let cases = [
            (
                format!(" * :heavy_exclamation_mark: ***{HTTP_ERROR}***\n"),
                " * :heavy_exclamation_mark: ***<octokit-error>***\n".to_owned(),
            ),
            (
                format!(" * :heavy_exclamation_mark: ***Error occurred: \n- {HTTP_ERROR} \n***"),
                " * :heavy_exclamation_mark: ***Error occurred: \n- <octokit-error> \n***"
                    .to_owned(),
            ),
            (
                format!("       Error : {HTTP_ERROR}\n"),
                "       Error : <octokit-error>\n".to_owned(),
            ),
            (
                internal_error(&format!(
                    "{HTTP_ERROR}\n    at f (/app/lib/github/api.js:1:1)"
                )),
                internal_error("<octokit-error><js-stack>"),
            ),
            (
                action_error_comment(HTTP_ERROR),
                action_error_comment("<octokit-error>"),
            ),
            (
                github_api_error_summary(".github/mergeable.yml", "config", HTTP_ERROR),
                github_api_error_summary(".github/mergeable.yml", "config", "<octokit-error>"),
            ),
        ];
        for (raw, masked) in cases {
            assert_eq!(text_after_normalize(&raw), masked, "{raw}");
        }
    }

    #[test]
    fn octokit_error_text_kept_outside_error_sites() {
        for kept in [
            format!(" * :x: ***{HTTP_ERROR}***\n"),
            format!(
                " * :heavy_exclamation_mark: ***Error occurred: \n- {HTTP_ERROR}\nsecond line \n***"
            ),
            format!("       Errors : {HTTP_ERROR}\n"),
            format!("note: {HTTP_ERROR}"),
            internal_error(&format!("{HTTP_ERROR}\nnot a frame")),
            action_error_comment("HttpError Server Error"),
            "       Error : Error: HttpError: a\n".to_owned(),
        ] {
            assert_eq!(text_after_normalize(&kept), kept);
        }
    }

    #[test]
    fn octokit_error_line_site_masks_only_the_first_line_of_a_multi_line_error() {
        assert_eq!(
            text_after_normalize("       Error : HttpError: a\n b"),
            "       Error : <octokit-error>\n b"
        );
    }

    const REDIS_ERROR: &str =
        "ReplyError: WRONGPASS invalid username-password pair or user is disabled.";

    #[test]
    fn redis_error_placeholdered_at_every_error_site() {
        let cases = [
            (
                format!(" * :heavy_exclamation_mark: ***{REDIS_ERROR}***\n"),
                " * :heavy_exclamation_mark: ***<redis-error>***\n".to_owned(),
            ),
            (
                format!(" * :heavy_exclamation_mark: ***Error occurred: \n- {REDIS_ERROR} \n***"),
                " * :heavy_exclamation_mark: ***Error occurred: \n- <redis-error> \n***".to_owned(),
            ),
            (
                format!("       Error : {REDIS_ERROR}\n"),
                "       Error : <redis-error>\n".to_owned(),
            ),
            (
                internal_error(&format!(
                    "{REDIS_ERROR}\n    at f (/app/lib/cache/cache.js:1:1)"
                )),
                internal_error("<redis-error><js-stack>"),
            ),
            (
                action_error_comment(REDIS_ERROR),
                action_error_comment("<redis-error>"),
            ),
            (
                github_api_error_summary(".github/mergeable.yml", "config", REDIS_ERROR),
                github_api_error_summary(".github/mergeable.yml", "config", "<redis-error>"),
            ),
        ];
        for (raw, masked) in cases {
            assert_eq!(text_after_normalize(&raw), masked, "{raw}");
        }
        assert_eq!(
            delivery_body_after_normalize(&format!(r#"{{"error":"{REDIS_ERROR}"}}"#)),
            r#"{"error":"<redis-error>"}"#
        );
    }

    #[test]
    fn redis_error_text_kept_outside_error_sites() {
        for kept in [
            format!(" * :x: ***{REDIS_ERROR}***\n"),
            format!("note: {REDIS_ERROR}"),
            format!("       Errors : {REDIS_ERROR}\n"),
            github_api_error_summary(".github/mergeable.yml", "config", "ReplyError WRONGPASS"),
            github_api_error_summary(".github/mergeable.yml", "config", "Error: ReplyError: x"),
            action_error_comment(&format!("{REDIS_ERROR}\nmore")),
        ] {
            assert_eq!(text_after_normalize(&kept), kept);
        }
    }

    fn delivery_body_after_normalize(body: &str) -> String {
        let observed = Observed {
            deliveries: vec![DeliveryResult {
                status: 500,
                body: body.to_owned(),
            }],
            ..Observed::default()
        };
        normalize(observed, &ctx()).deliveries[0].body.clone()
    }

    fn check_run_output_after_normalize(output: &serde_json::Value) -> serde_json::Value {
        let observed = github(vec![with_body(
            request("POST", "/repos/o/r/check-runs"),
            json!({"status": "completed", "conclusion": "cancelled", "output": output}),
        )]);
        normalize(observed, &ctx()).requests[0]
            .body
            .as_ref()
            .unwrap()["output"]
            .clone()
    }

    #[test]
    fn handler_error_response_library_and_runtime_text_placeholdered() {
        assert_eq!(
            delivery_body_after_normalize(
                r#"{"error":"HttpError: Server Error - https://docs.github.com/rest"}"#
            ),
            r#"{"error":"<octokit-error>"}"#
        );
        assert_eq!(
            delivery_body_after_normalize(
                r#"{"error":"TypeError: Cannot read properties of undefined (reading 'x')"}"#
            ),
            r#"{"error":"<js-error>"}"#
        );
    }

    #[test]
    fn handler_error_response_other_text_kept() {
        for kept in [
            r#"{"error":"Error: Validators have thrown x"}"#,
            r#"{"error":"HttpError: x","extra":1}"#,
            r#"{ "error": "HttpError: x" }"#,
            r#"{"error":"HttpError: a\nb"}"#,
            "HttpError: Server Error - https://docs.github.com/rest",
        ] {
            assert_eq!(delivery_body_after_normalize(kept), kept);
        }
    }

    #[test]
    fn invalid_filters_summary_library_and_runtime_text_placeholdered() {
        assert_eq!(
            check_run_output_after_normalize(
                &json!({"title": "Invalid Filters", "summary": "HttpError: Server Error - https://docs.github.com/rest"})
            ),
            json!({"title": "Invalid Filters", "summary": "<octokit-error>"})
        );
        assert_eq!(
            check_run_output_after_normalize(
                &json!({"title": "Invalid Filters", "summary": "TypeError: x is not a function"})
            ),
            json!({"title": "Invalid Filters", "summary": "<js-error>"})
        );
    }

    #[test]
    fn invalid_filters_summary_other_text_kept() {
        for output in [
            json!({"title": "Invalid Filters", "summary": "Error: Failed to run the test"}),
            json!({"title": "Invalid Filters or Validators or Actions", "summary": "HttpError: x"}),
            json!({"title": "Other", "summary": "HttpError: x"}),
            json!({"title": "Invalid Filters", "summary": "HttpError: a\nb"}),
        ] {
            assert_eq!(check_run_output_after_normalize(&output), output);
        }
        assert_eq!(
            text_after_normalize("HttpError: Server Error - https://docs.github.com/rest"),
            "HttpError: Server Error - https://docs.github.com/rest"
        );
    }

    #[test]
    fn node_module_error_text_outside_an_error_site_kept() {
        for kept in [
            "Cannot find module 'x'\nRequire stack:\n- /app/a.js\n",
            " * :x: ***Cannot find module 'x'***\n",
            " * :heavy_exclamation_mark: ***Error occurred: \n- Cannot find module 'x'\nRequire stack:\n- app/relative.js \n***",
            " * :heavy_exclamation_mark: ***Failed to x: Cannot find module 'x'***\n",
        ] {
            assert_eq!(text_after_normalize(kept), kept);
        }
    }

    #[test]
    fn mergeable_authored_error_text_kept() {
        let text = " * :heavy_exclamation_mark: ***The 'foo' option is not supported for 'title' validator, please see README for all available options***\n\
                    Cannot read properties of undefined (reading 'x') outside a known site\n\
                    Error : something mergeable said\n";
        assert_eq!(text_after_normalize(text), text);
    }

    #[test]
    fn yaml_error_tail_placeholdered() {
        let summary = "Errors were found in the configuration (.github/mergeable.yml):\n\
                       - Invalid YML format > bad indentation of a mapping entry at line 3, column 5:\n\
                       \x20       - do: title\n\
                       \x20       ^\n\
                       - second error\n\n\
                       See the [documentation](https://github.com/mergeability/mergeable) for details on configuration.";
        assert_eq!(
            text_after_normalize(summary),
            "Errors were found in the configuration (.github/mergeable.yml):\n\
             - Invalid YML format > <yaml-error>\n\
             - second error\n\n\
             See the [documentation](https://github.com/mergeability/mergeable) for details on configuration."
        );
        assert_eq!(
            text_after_normalize("- Invalid YML format > bad\n\nSee the [documentation]"),
            "- Invalid YML format > <yaml-error>\n\nSee the [documentation]"
        );
    }

    #[test]
    fn yaml_error_without_end_marker_is_kept() {
        let text = "- Invalid YML format > end of the stream";
        assert_eq!(text_after_normalize(text), text);
    }

    #[test]
    fn format_date_narrow_space_normalized() {
        assert_eq!(
            text_after_normalize(
                "due Jan 5, 2024, 3:04\u{202f}PM and Dec 31, 2023, 11:59\u{202f}AM"
            ),
            "due Jan 5, 2024, 3:04 PM and Dec 31, 2023, 11:59 AM"
        );
        let kept = "3:04\u{202f}PM alone, a\u{202f}b";
        assert_eq!(text_after_normalize(kept), kept);
    }

    #[test]
    fn timestamps_are_not_normalized() {
        let text = "completed_at 2024-01-01T00:00:00.000Z";
        assert_eq!(text_after_normalize(text), text);
    }

    #[test]
    fn check_run_patch_is_ordered_after_its_create() {
        let mut create = request("POST", "/repos/o/r/check-runs");
        create.response_body = Some(json!({"id": 7}));
        let mut other = request("POST", "/repos/o/r/check-runs");
        other.response_body = Some(json!({"id": 8}));
        let normalized = normalize(
            github(vec![
                other,
                create,
                request("GET", "/x"),
                request("PATCH", "/repos/o/r/check-runs/7"),
                request("PATCH", "/repos/o/other/check-runs/8"),
            ]),
            &ctx(),
        );
        assert_eq!(
            normalized.ordering,
            [OrderingConstraint {
                before: 1,
                after: 3
            }]
        );
    }

    #[tokio::test]
    async fn ctx_covers_both_host_views_of_every_fake() {
        let fakes = Fakes::start(&crate::observe::scenario_from_yaml("{}")).await;
        let ctx = NormalizeCtx::new(&fakes, jiff::Timestamp::from_second(NOW).unwrap()).unwrap();
        let expected: Vec<(String, &str)> = [HostView::Container, HostView::Local]
            .into_iter()
            .flat_map(|view| {
                [
                    (fakes.github.base(view), FAKE_GITHUB),
                    (fakes.jira.base(view), FAKE_JIRA),
                    (fakes.web.base(view), FAKE_WEB),
                    (fakes.proxy.base(view), FAKE_PROXY),
                ]
            })
            .collect();
        assert_eq!(ctx.fake_bases, expected);
        assert_eq!(ctx.fake_bases[0].0, "http://relay:8080");
        assert_eq!(ctx.app_id, "1");
        assert_eq!(ctx.app_key, harness_key().to_public_key());
    }

    #[test]
    fn rules_have_unique_identifier_names_and_one_line_reasons() {
        let mut names: Vec<_> = RULES.iter().map(|rule| rule.name).collect();
        for rule in RULES {
            assert!(
                rule.name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "{}",
                rule.name
            );
            assert!(
                !rule.reason.is_empty() && !rule.reason.contains('\n'),
                "{}",
                rule.name
            );
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), RULES.len());
    }
}
