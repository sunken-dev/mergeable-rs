//! Recording fakes of Jira and of the web host serving `diff_url` and similar.
//!
//! Both serve only the scenario's stubs (no GHE prefix, no built-in endpoints)
//! and record all traffic like the fake GitHub.

use crate::observe::{FakeServer, HostView, Kind, RecordedRequest};
use crate::scenario::Scenario;

macro_rules! stub_only_fake {
    ($(#[$doc:meta])* $name:ident, $kind:expr, $stubs:ident) => {
        $(#[$doc])*
        pub struct $name {
            server: FakeServer,
        }

        impl $name {
            /// Starts the server; recording begins immediately.
            ///
            /// # Panics
            /// Panics when a stub has no responses or no listener can be bound.
            pub async fn start(scenario: &Scenario) -> Self {
                Self {
                    server: FakeServer::start($kind, &scenario.$stubs, &[]).await,
                }
            }

            pub(crate) fn server(&self) -> &FakeServer {
                &self.server
            }

            /// Base URL of the server.
            #[must_use]
            pub fn base(&self, view: HostView) -> String {
                self.server.base(view)
            }

            /// Every request received so far, in arrival order.
            #[allow(clippy::unused_async, clippy::unused_async_trait_impl, reason = "async interface shared by all fakes")]
            pub async fn recorded(&self) -> Vec<RecordedRequest> {
                self.server.recorded()
            }

            /// The requests that no stub answered.
            #[allow(clippy::unused_async, clippy::unused_async_trait_impl, reason = "async interface shared by all fakes")]
            pub async fn unmatched(&self) -> Vec<RecordedRequest> {
                self.server.unmatched()
            }
        }
    };
}

stub_only_fake!(
    /// The fake Jira server.
    FakeJira,
    Kind::Jira,
    jira
);

stub_only_fake!(
    /// The fake web host.
    FakeWeb,
    Kind::Web,
    web
);

/// The fake webhook proxy (smee-style SSE source for `WEBHOOK_PROXY_URL`).
///
/// It has no stubs: it only records. Probot connects to a webhook proxy
/// through `smee-client`, a devDependency of the reference that the
/// production install (`npm ci --omit=dev`, `harness/js-sut/Dockerfile`)
/// leaves out, so the JS app never contacts it; any request it receives is
/// unmatched and fails the run.
pub struct FakeProxy {
    server: FakeServer,
}

impl FakeProxy {
    /// Starts the server; recording begins immediately.
    ///
    /// # Panics
    /// Panics when no listener can be bound.
    pub async fn start() -> Self {
        Self {
            server: FakeServer::start(Kind::Proxy, &[], &[]).await,
        }
    }

    pub(crate) fn server(&self) -> &FakeServer {
        &self.server
    }

    /// Base URL of the server.
    #[must_use]
    pub fn base(&self, view: HostView) -> String {
        self.server.base(view)
    }

    /// Every request received so far, in arrival order.
    #[allow(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "async interface shared by all fakes"
    )]
    pub async fn recorded(&self) -> Vec<RecordedRequest> {
        self.server.recorded()
    }

    /// The requests that nothing answered: every request.
    #[allow(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "async interface shared by all fakes"
    )]
    pub async fn unmatched(&self) -> Vec<RecordedRequest> {
        self.server.unmatched()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observe::{Fakes, TrafficClass, scenario_from_yaml};

    const SCENARIO: &str = "
stubs:
  - request: {method: GET, path: /gh}
    responses: [{status: 200}]
jira:
  - request: {method: GET, path: /rest/api/2/issue/ABC-1}
    responses: [{status: 200, body: {key: ABC-1}}]
web:
  - request: {method: GET, path: /a.diff}
    responses: [{status: 200, headers: {content-type: text/plain}, body: 'raw diff'}]
";

    #[tokio::test]
    async fn each_fake_serves_only_its_own_stubs() {
        let fakes = Fakes::start(&scenario_from_yaml(SCENARIO)).await;
        let get = |base: String, path: &str| {
            let url = format!("{base}{path}");
            async move { reqwest::get(url).await.unwrap() }
        };

        let issue = get(fakes.jira.base(HostView::Local), "/rest/api/2/issue/ABC-1").await;
        assert_eq!(issue.status(), 200);
        assert_eq!(issue.text().await.unwrap(), r#"{"key":"ABC-1"}"#);
        let diff = get(fakes.web.base(HostView::Local), "/a.diff").await;
        assert_eq!(diff.text().await.unwrap(), "raw diff");
        let crossed = get(fakes.jira.base(HostView::Local), "/gh").await;
        assert_eq!(crossed.status(), 599);

        assert_eq!(fakes.jira.recorded().await.len(), 2);
        assert_eq!(fakes.jira.unmatched().await[0].path, "/gh");
        assert_eq!(fakes.web.recorded().await.len(), 1);
        assert_eq!(fakes.web.unmatched().await.len(), 0);
        assert_eq!(fakes.github.recorded().await.len(), 0);
    }

    #[tokio::test]
    async fn api_v3_is_not_special_outside_github() {
        let fakes = Fakes::start(&scenario_from_yaml("{}")).await;
        reqwest::get(format!("{}/api/v3/x", fakes.web.base(HostView::Local)))
            .await
            .unwrap();
        let recorded = fakes.web.recorded().await;
        assert_eq!(recorded[0].path, "/api/v3/x");
        assert!(!recorded[0].api_prefix);
        assert_eq!(recorded[0].class, TrafficClass::Behaviour);
    }

    #[tokio::test]
    async fn container_views_use_relay_ports() {
        let fakes = Fakes::start(&scenario_from_yaml("{}")).await;
        assert_eq!(fakes.github.base(HostView::Container), "http://relay:8080");
        assert_eq!(fakes.jira.base(HostView::Container), "http://relay");
        assert_eq!(fakes.web.base(HostView::Container), "http://relay:8082");
    }
}
