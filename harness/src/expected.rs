//! Recorded outcome of a scenario: the golden that both SUTs are compared against.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Response a SUT gave to a webhook delivery.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryResult {
    /// HTTP status of the delivery response.
    pub status: u16,
    /// Response body.
    pub body: String,
}

/// Status recorded for the trigger during which the SUT exited, whatever it answered.
pub const SUT_EXITED_STATUS: u16 = 0;
/// Body recorded for the trigger during which the SUT exited.
pub const SUT_EXITED_BODY: &str = "<sut-exited>";

impl DeliveryResult {
    /// The marker recorded for a delivery during which the SUT exited.
    #[must_use]
    pub fn sut_exited() -> Self {
        Self {
            status: SUT_EXITED_STATUS,
            body: SUT_EXITED_BODY.to_owned(),
        }
    }

    /// Whether this is the [`DeliveryResult::sut_exited`] marker.
    #[must_use]
    pub fn is_sut_exited(&self) -> bool {
        self.status == SUT_EXITED_STATUS && self.body == SUT_EXITED_BODY
    }
}

/// Response a SUT gave to a harness-issued HTTP call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpRecord {
    /// HTTP method of the call.
    pub method: String,
    /// Request path of the call.
    pub path: String,
    /// HTTP status of the response.
    pub status: u16,
    /// Response body.
    pub body: String,
}

impl HttpRecord {
    /// The marker recorded for an HTTP call during which the SUT exited.
    #[must_use]
    pub fn sut_exited(method: &str, path: &str) -> Self {
        Self {
            method: method.to_owned(),
            path: path.to_owned(),
            status: SUT_EXITED_STATUS,
            body: SUT_EXITED_BODY.to_owned(),
        }
    }

    /// Whether this is an [`HttpRecord::sut_exited`] marker.
    #[must_use]
    pub fn is_sut_exited(&self) -> bool {
        self.status == SUT_EXITED_STATUS && self.body == SUT_EXITED_BODY
    }
}

/// Normalized outbound request a SUT made to a fake.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectedRequest {
    /// HTTP method.
    pub method: String,
    /// Request path.
    pub path: String,
    /// Query parameters; every value of a repeated name, in the order sent.
    #[serde(default)]
    pub query: BTreeMap<String, Vec<String>>,
    /// Headers that carry behaviour.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// JSON request body, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<serde_json::Value>,
}

/// Requirement that one recorded request precedes another.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderingConstraint {
    /// Index into `requests` of the request that must come first.
    pub before: usize,
    /// Index into `requests` of the request that must come later.
    pub after: usize,
}

/// Everything a scenario run is expected to produce.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expected {
    /// Requests made to the fake GitHub.
    #[serde(default)]
    pub requests: Vec<ExpectedRequest>,
    /// Requests made to the fake Jira.
    #[serde(default)]
    pub jira_requests: Vec<ExpectedRequest>,
    /// Requests made to the fake web host (e.g. `diff_url` fetches).
    #[serde(default)]
    pub web_requests: Vec<ExpectedRequest>,
    /// Requests made to the fake webhook proxy (`WEBHOOK_PROXY_URL`); omitted when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proxy_requests: Vec<ExpectedRequest>,
    /// Responses to the webhook deliveries, in delivery order.
    #[serde(default)]
    pub deliveries: Vec<DeliveryResult>,
    /// Responses to the harness HTTP calls, in call order.
    #[serde(default)]
    pub http: Vec<HttpRecord>,
    /// Ordering requirements between `requests`.
    #[serde(default)]
    pub ordering: Vec<OrderingConstraint>,
    /// Exit code of the SUT process if it had exited when the run ended (see
    /// `RunningSut::exited`); absent when it was still running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sut_exited: Option<i64>,
    /// GitHub reads whose number is racy at the SUT exit, copied from the
    /// scenario's declaration; requests they match are not in `requests`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub racy_reads: Vec<RacyRead>,
}

/// Identical copies of a GitHub read that a run sends a varying number of
/// times because they race the SUT's exit (gatekeeper decision 3, amended).
/// The declaration is a complete normalized request without body; a request
/// counts under it only when it equals that request exactly. The scenario
/// declares the deterministic `floor`, kept as ordinary golden requests; the
/// range bounds the copies beyond those, so every run sends between
/// `floor + min` and `floor + max` copies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RacyRead {
    /// `GET` or `HEAD`.
    pub method: String,
    /// Request path, as compared (percent-encoded as sent).
    pub path: String,
    /// Query, every value of a repeated name in order; `{}` when empty.
    pub query: BTreeMap<String, Vec<String>>,
    /// Behaviour headers, as normalized; `{}` when none.
    pub headers: BTreeMap<String, String>,
    /// Copies every run sends deterministically, justified in `reason`; the
    /// golden keeps the first `floor` copies as ordinary requests.
    pub floor: usize,
    /// Fewest extra copies a run may send.
    pub min: usize,
    /// Most extra copies a run may send.
    pub max: usize,
    /// Code reference explaining the race, e.g.
    /// `processWorkflow.js:162 removeErrorComments -> comment.js:49-56`.
    pub reason: String,
}

impl RacyRead {
    /// The request this declaration stands for.
    #[must_use]
    pub fn request(&self) -> ExpectedRequest {
        ExpectedRequest {
            method: self.method.clone(),
            path: self.path.clone(),
            query: self.query.clone(),
            headers: self.headers.clone(),
            body: None,
        }
    }

    /// Whether `request` is a copy of the declared request.
    #[must_use]
    pub fn matches(&self, request: &ExpectedRequest) -> bool {
        *request == self.request()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sut_exited_defaults_to_none_and_is_omitted_when_none() {
        let expected: Expected = serde_json::from_str("{}").unwrap();
        assert_eq!(expected.sut_exited, None);
        assert!(
            !serde_json::to_string(&expected)
                .unwrap()
                .contains("sut_exited")
        );
    }

    #[test]
    fn sut_exited_round_trips() {
        let expected: Expected = serde_json::from_str(r#"{"sut_exited": 1}"#).unwrap();
        assert_eq!(expected.sut_exited, Some(1));
        assert!(
            serde_json::to_string(&expected)
                .unwrap()
                .contains(r#""sut_exited":1"#)
        );
    }
}
