//! Errors of GitHub requests, with the messages Octokit gives them.
//!
//! The rules are `@octokit/request` 8.2.0's `fetchWrapper`, `getResponseData` and
//! `toErrorMessage` (`dist-node/index.js`) as installed in `mergeable-js-sut:6f55264`.

use crate::js::JsonValue;

/// A failed GitHub request. `Display` is the message JavaScript code sees.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// GitHub answered with an error status: Octokit's `RequestError`.
    #[error("{message}")]
    Http {
        /// The response status; 500 for a body Octokit fails to read an error message from.
        status: u16,
        /// Octokit's message for the response.
        message: String,
        /// The URL of the response.
        url: String,
    },
    /// The request got no response. The message is the one Node 20's `fetch` (undici) gives
    /// the failure where it is known, else reqwest's text.
    #[error("{0}")]
    Transport(String),
    /// A successful response's body does not have the expected shape.
    #[error("{0}")]
    Decode(String),
    /// The private key cannot sign the app JWT; the message is jsonwebtoken's.
    #[error("{0}")]
    AppKey(String),
}

impl Error {
    /// The `status` of Octokit's `RequestError` for this error: the response's, and 500 for a
    /// request that got no response, as `fetchWrapper` reports a failed `fetch`
    /// (`dist-node/index.js:143-160`). `None` for an error JavaScript raises outside a request.
    #[must_use]
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Http { status, .. } => Some(*status),
            Self::Transport(_) => Some(500),
            Self::Decode(_) | Self::AppKey(_) => None,
        }
    }
}

/// A response body as `getResponseData` reads it.
#[derive(Debug)]
pub(crate) enum Body {
    /// Valid JSON under a JSON content type.
    Json(String),
    /// Text: a text or UTF-8 content type, none, or invalid JSON under a JSON content type,
    /// which Octokit reads as `""`.
    Text(String),
    /// Any other content type, read as an `ArrayBuffer`.
    Binary(Vec<u8>),
}

impl Body {
    pub(crate) fn read(content_type: Option<&str>, bytes: &[u8]) -> Self {
        let text = || {
            let text = String::from_utf8_lossy(bytes);
            text.strip_prefix('\u{FEFF}').unwrap_or(&text).to_owned()
        };
        match content_type {
            Some(content_type) if content_type.contains("application/json") => {
                let text = text();
                if serde_json::from_str::<serde::de::IgnoredAny>(&text).is_ok() {
                    Self::Json(text)
                } else {
                    Self::Text(String::new())
                }
            }
            Some(content_type)
                if !content_type.starts_with("text/")
                    && !content_type.ends_with("charset=utf-8") =>
            {
                Self::Binary(bytes.to_vec())
            }
            _ => Self::Text(text()),
        }
    }
}

/// The error for a response with status 400 or more: `toErrorMessage` of the body. A JSON body
/// that is a number, `true`, `false` or `null` makes `toErrorMessage` throw a `TypeError`,
/// which Octokit turns into a status-500 error with the `TypeError`'s message.
pub(crate) fn http_error(status: u16, body: &Body, url: String) -> Error {
    let (status, message) = match body {
        Body::Text(text) => (status, text.clone()),
        Body::Binary(_) => (status, "Unknown error: {}".to_owned()),
        Body::Json(text) => match serde_json::from_str(text) {
            Ok(value) => match json_error_message(&value) {
                Ok(message) => (status, message),
                Err(type_error) => (500, type_error),
            },
            Err(error) => (status, error.to_string()),
        },
    };
    Error::Http {
        status,
        message,
        url,
    }
}

fn json_error_message(data: &JsonValue) -> Result<String, String> {
    match data {
        JsonValue::String(text) => Ok(text.clone()),
        JsonValue::Object(_) | JsonValue::Array(_) => {
            let suffix = data
                .get("documentation_url")
                .map_or_default(|url| format!(" - {}", url.to_js_string()));
            let Some(message) = data.get("message") else {
                return Ok(format!("Unknown error: {}", data.stringify()));
            };
            let message = message.to_js_string();
            Ok(match data.get("errors") {
                Some(JsonValue::Array(errors)) => {
                    let errors: Vec<String> = errors.iter().map(JsonValue::stringify).collect();
                    format!("{message}: {}{suffix}", errors.join(", "))
                }
                _ => format!("{message}{suffix}"),
            })
        }
        JsonValue::Null | JsonValue::Bool(_) | JsonValue::Number(_) => Err(format!(
            "Cannot use 'in' operator to search for 'documentation_url' in {}",
            data.to_js_string()
        )),
    }
}
