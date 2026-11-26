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
