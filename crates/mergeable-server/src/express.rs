//! Express 4.18.2's `res.json` and `res.send` (with etag 1.8.1 and fresh 0.5.2), as
//! `mergeable-js-sut:6f55264` installs them: the content type, a weak `ETag`, the length, and a
//! 304 for a fresh conditional `GET` or `HEAD`.

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, Method, Response, StatusCode, header};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sha1::{Digest as _, Sha1};

use crate::connection::ImplicitLength;

/// `res.json(value)` with `body` as `JSON.stringify(value)`; `None` is `undefined`, which
/// `res.send` answers without a body, length or `ETag`. Header order and the 304 were checked
/// against Express 4.18.2 in `mergeable-js-sut:6f55264`.
pub fn send_json(method: &Method, request: &HeaderMap, body: Option<String>) -> Response<Body> {
    let etag = body.as_deref().map(weak_etag);
    let fresh =
        (*method == Method::GET || *method == Method::HEAD) && is_fresh(request, etag.as_deref());
    let mut response = Response::new(Body::empty());
    if fresh {
        // res.send drops the type and length of a 304 and ends it without data; an empty body
        // without an exact size hint gets no content-length either.
        *response.body_mut() = no_length();
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        if let Some(etag) = etag {
            response
                .headers_mut()
                .insert(header::ETAG, header_value(&etag));
        }
        return response;
    }
    // res.json sets "application/json", to which res.set adds the charset.
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    if let Some(body) = body {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(body.len()));
        if let Some(etag) = etag {
            headers.insert(header::ETAG, header_value(&etag));
        }
        if *method != Method::HEAD {
            *response.body_mut() = Body::from(body);
        }
    } else if *method == Method::HEAD {
        // Node sends no length for a HEAD answer it ends without data.
        *response.body_mut() = no_length();
    } else {
        // `res.end()` without data: Node sends `Content-Length: 0`.
        response.extensions_mut().insert(ImplicitLength);
    }
    response
}

/// An empty body without an exact size hint, so that no `content-length` is written for it.
fn no_length() -> Body {
    Body::from_stream(futures_util::stream::empty::<
        Result<Bytes, std::convert::Infallible>,
    >())
}

fn header_value(etag: &str) -> HeaderValue {
    HeaderValue::from_str(etag).unwrap_or_else(|_| HeaderValue::from_static(""))
}

/// etag 1.8.1's weak tag: the UTF-8 length in hex and the first 27 characters of the
/// SHA-1's base64.
pub fn weak_etag(body: &str) -> String {
    let hash = STANDARD.encode(Sha1::digest(body.as_bytes()));
    format!("W/\"{:x}-{}\"", body.len(), &hash[..27])
}

/// fresh 0.5.2 for a response with `etag` and no `Last-Modified`, as Express's `req.fresh`
/// asks it for a 200. Node joins repeated `If-None-Match` and `Cache-Control` values with
/// `, ` and keeps the first `If-Modified-Since`.
fn is_fresh(request: &HeaderMap, etag: Option<&str>) -> bool {
    let modified_since = first(request, &header::IF_MODIFIED_SINCE);
    let none_match = joined(request, &header::IF_NONE_MATCH);
    if modified_since.is_empty() && none_match.is_empty() {
        return false;
    }
    let cache_control = joined(request, &header::CACHE_CONTROL);
    if has_no_cache(&cache_control) {
        return false;
    }
    if !none_match.is_empty() && none_match != "*" {
        let Some(etag) = etag else {
            return false;
        };
        let matched = token_list(&none_match).iter().any(|token| {
            *token == etag
                || token.strip_prefix("W/") == Some(etag)
                || etag.strip_prefix("W/") == Some(*token)
        });
        if !matched {
            return false;
        }
    }
    // Without a Last-Modified the If-Modified-Since check is always stale.
    modified_since.is_empty()
}

/// fresh's `/(?:^|,)\s*?no-cache\s*?(?:,|$)/`.
fn has_no_cache(cache_control: &str) -> bool {
    cache_control
        .split(',')
        .any(|directive| directive.trim_matches(is_js_space) == "no-cache")
}

/// The characters of JavaScript's `\s` that a Latin-1 header value can hold.
fn is_js_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}')
}

/// fresh's `parseTokenList`: split at commas, leading spaces skipped.
fn token_list(text: &str) -> Vec<&str> {
    let mut list = Vec::new();
    let (mut start, mut end) = (0, 0);
    for (i, byte) in text.bytes().enumerate() {
        match byte {
            b' ' => {
                if start == end {
                    start = i + 1;
                    end = i + 1;
                }
            }
            b',' => {
                list.push(&text[start..end]);
                start = i + 1;
                end = i + 1;
            }
            _ => end = i + 1,
        }
    }
    list.push(&text[start..end]);
    list
}

/// A header value as Node reads it: each byte one Latin-1 character.
fn latin1(value: &HeaderValue) -> String {
    value
        .as_bytes()
        .iter()
        .map(|&byte| char::from(byte))
        .collect()
}

fn first(headers: &HeaderMap, name: &header::HeaderName) -> String {
    headers.get(name).map_or_default(latin1)
}

fn joined(headers: &HeaderMap, name: &header::HeaderName) -> String {
    headers
        .get_all(name)
        .iter()
        .map(latin1)
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderMap;

    use super::{is_fresh, weak_etag};

    #[test]
    fn etag_is_etag_1_8_1s_weak_tag() {
        // Express's tags for its OPTIONS body "GET,HEAD", for res.json({x: 1}) (read in
        // mergeable-js-sut:6f55264) and for the empty body.
        assert_eq!(
            weak_etag(r#"{"x":1}"#),
            "W/\"7-hyT8IWXwQvrL2RlGJ+R0i7dXGyc\""
        );
        assert_eq!(weak_etag("GET,HEAD"), "W/\"8-ZRAf8oNBS3Bjb/SU2GYZCmbtmXg\"");
        assert_eq!(weak_etag(""), "W/\"0-2jmj7l5rSw0yVb/vlWAYkK/YBwk\"");
    }

    #[test]
    fn freshness_follows_fresh_0_5_2() {
        let etag = "W/\"8-x\"";
        let headers = |pairs: &[(&'static str, &'static str)]| {
            let mut map = HeaderMap::new();
            for (name, value) in pairs {
                map.append(*name, value.parse().unwrap());
            }
            map
        };
        for (pairs, expected) in [
            (&[][..], false),
            (&[("if-none-match", "W/\"8-x\"")][..], true),
            (&[("if-none-match", "\"8-x\"")][..], true),
            (&[("if-none-match", "\"a\", W/\"8-x\"")][..], true),
            (
                &[("if-none-match", "\"a\""), ("if-none-match", "W/\"8-x\"")][..],
                true,
            ),
            (&[("if-none-match", "*")][..], true),
            (&[("if-none-match", "\"a\"")][..], false),
            (
                &[
                    ("if-none-match", "W/\"8-x\""),
                    ("cache-control", "max-age=0, no-cache"),
                ][..],
                false,
            ),
            (
                &[
                    ("if-none-match", "W/\"8-x\""),
                    ("cache-control", "no-cache-x"),
                ][..],
                true,
            ),
            (
                &[
                    ("if-none-match", "W/\"8-x\""),
                    ("if-modified-since", "Mon, 01 Jan 2024 00:00:00 GMT"),
                ][..],
                false,
            ),
            (
                &[("if-modified-since", "Mon, 01 Jan 2024 00:00:00 GMT")][..],
                false,
            ),
        ] {
            assert_eq!(is_fresh(&headers(pairs), Some(etag)), expected, "{pairs:?}");
        }
        assert!(is_fresh(&headers(&[("if-none-match", "*")]), None));
        assert!(!is_fresh(&headers(&[("if-none-match", "\"a\"")]), None));
    }
}
