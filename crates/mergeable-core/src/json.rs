//! JSON as `JSON.parse` reads it, at any depth.
//!
//! V8's `JSON.parse` has no nesting limit (measured in mergeable-js-sut:6f55264: a signed
//! webhook body nested 5,000,000 arrays deep is accepted). `serde_json` stops at 128 levels
//! unless its `unbounded_depth` feature lifts the limit, and then needs `serde_stacker` to
//! grow the stack while it recurses (`serde_json`'s `disable_recursion_limit` documentation).
//! A deep [`serde_json::Value`] also overflows the stack when it is dropped, printed or
//! compared recursively, so a parsed document is held as a [`Json`], whose drop is iterative
//! and whose `Debug` does not descend (decision 8 item 6).

use std::fmt;
use std::ops::Deref;

use serde::Deserialize as _;
use serde_json::Value;

/// A parsed JSON document of any depth.
#[derive(Default)]
pub struct Json(Value);

impl Json {
    /// Parses `text` as `JSON.parse` accepts it, without a depth limit.
    ///
    /// # Errors
    /// Fails where `serde_json` rejects the text: invalid JSON, and also a lone surrogate escape
    /// or a number outside the `f64` range, which `JSON.parse` accepts (decision 8 item 6).
    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        let mut deserializer = serde_json::Deserializer::from_str(text);
        deserializer.disable_recursion_limit();
        let value = Value::deserialize(serde_stacker::Deserializer::new(&mut deserializer))?;
        let json = Self(value);
        deserializer.end()?;
        Ok(json)
    }
}

impl Deref for Json {
    type Target = Value;

    fn deref(&self) -> &Value {
        &self.0
    }
}

impl From<Value> for Json {
    fn from(value: Value) -> Self {
        Self(value)
    }
}

impl fmt::Debug for Json {
    /// Names the kind of value only, so that a deep document is never walked.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match &self.0 {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        };
        write!(formatter, "Json({kind})")
    }
}

impl Drop for Json {
    fn drop(&mut self) {
        let mut pending = vec![std::mem::take(&mut self.0)];
        while let Some(mut value) = pending.pop() {
            match &mut value {
                Value::Array(items) => pending.append(items),
                Value::Object(members) => {
                    pending.extend(
                        std::mem::take(members)
                            .into_iter()
                            .map(|(_, member)| member),
                    );
                }
                Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Json;

    fn nested(depth: usize, open: &str, close: &str) -> String {
        format!("{}0{}", open.repeat(depth), close.repeat(depth))
    }

    #[test]
    fn deep_documents_parse_and_drop() {
        for depth in [129, 100_000] {
            let arrays = Json::parse(&nested(depth, "[", "]")).unwrap();
            assert!(arrays.is_array(), "{depth}");
            let objects = Json::parse(&nested(depth, "{\"a\":", "}")).unwrap();
            assert!(objects.is_object(), "{depth}");
            assert_eq!(format!("{objects:?}"), "Json(object)");
        }
    }

    #[test]
    fn parses_like_serde_json_otherwise() {
        let json = Json::parse(" {\"a\":[1,\"x\",null],\"a\":2} ").unwrap();
        assert_eq!(*json, serde_json::json!({"a": 2}));
        for text in ["", "{", "{} x", "[1,]", "\u{feff}{}"] {
            assert!(Json::parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn lone_surrogates_and_numbers_beyond_f64_are_rejected() {
        let lone = format!("{{\"a\":\"{}ud800\"}}", '\\');
        assert!(Json::parse(&lone).is_err());
        assert!(Json::parse("{\"a\":1e400}").is_err());
    }
}
