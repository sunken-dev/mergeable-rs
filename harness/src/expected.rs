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
    /// Query parameters.
    #[serde(default)]
    pub query: BTreeMap<String, String>,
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
}
