//! Webhook delivery: signing and sending.

use std::fmt::Write as _;

use hmac::{Hmac, KeyInit as _, Mac as _};
use sha2::Sha256;

use anyhow::Context as _;

pub use crate::expected::DeliveryResult;
use crate::sut::RunningSut;

/// Prefix of the per-run secret the SUT verifies deliveries with (see `SutEnv::for_container`).
pub const WEBHOOK_SECRET: &str = "harness-secret";

/// Path Probot serves webhooks on by default.
pub const WEBHOOK_PATH: &str = "/api/github/webhooks";

/// The `X-Hub-Signature-256` value for `body`: `sha256=` and the lowercase hex
/// HMAC-SHA256 of the body under `secret`.
///
/// # Panics
/// Never: HMAC accepts keys of any length.
#[must_use]
pub fn sign(body: &[u8], secret: &str) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(body);
    let digest = mac.finalize().into_bytes();
    let mut signature = String::from("sha256=");
    for byte in digest {
        let _ = write!(signature, "{byte:02x}");
    }
    signature
}

/// Sends `payload` as webhook `event` with a valid signature and returns the
/// SUT's response.
///
/// # Errors
/// Fails when the payload cannot be serialized or the SUT cannot be reached.
pub async fn deliver(
    sut: &RunningSut,
    delivery_id: &str,
    event: &str,
    payload: &serde_json::Value,
) -> anyhow::Result<DeliveryResult> {
    let body = serde_json::to_vec(payload).context("serializing webhook payload")?;
    let signature = sign(&body, sut.webhook_secret());
    deliver_raw(sut, delivery_id, event, &body, &signature).await
}

/// Sends `body` as webhook `event` with the given `X-Hub-Signature-256` value.
///
/// # Errors
/// Fails when the SUT cannot be reached.
pub async fn deliver_raw(
    sut: &RunningSut,
    delivery_id: &str,
    event: &str,
    body: &[u8],
    signature: &str,
) -> anyhow::Result<DeliveryResult> {
    let response = sut
        .request(
            "POST",
            WEBHOOK_PATH,
            &[
                ("content-type", "application/json"),
                ("x-github-event", event),
                ("x-github-delivery", delivery_id),
                ("x-hub-signature-256", signature),
            ],
            body,
        )
        .await;
    match response {
        Ok(response) => Ok(DeliveryResult {
            status: response.status,
            body: response.body,
        }),
        Err(error) => {
            let died = match sut.exited().await {
                Ok(Some(code)) => format!(
                    "; SUT exited with code {code}\n{}",
                    sut.logs().await.unwrap_or_default()
                ),
                _ => String::new(),
            };
            Err(error.context(format!("delivering {event}{died}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_matches_github_example() {
        // Values from GitHub's "Validating webhook deliveries" page.
        assert_eq!(
            sign(b"Hello, World!", "It's a Secret to Everybody"),
            "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17"
        );
    }

    #[test]
    fn signature_depends_on_secret_and_body() {
        let base = sign(b"body", WEBHOOK_SECRET);
        assert_ne!(base, sign(b"body", "other"));
        assert_ne!(base, sign(b"other", WEBHOOK_SECRET));
    }
}
