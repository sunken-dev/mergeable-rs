//! JSON values and response data as JavaScript holds them.

use mergeable_core::js::{json_number, number_to_string};

/// A JSON value as `JSON.parse` builds it: numbers are doubles, and object members keep their
/// order, a repeated name keeping its first place and its last value. A response body decodes
/// into it where JavaScript passes the parsed value on as it is.
///
/// Decoding follows `serde_json`'s nesting limit of 128 levels.
#[derive(Debug, PartialEq)]
pub enum JsonValue {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number.
    Number(f64),
    /// A string.
    String(String),
    /// An array.
    Array(Vec<JsonValue>),
    /// An object's members in order.
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    /// The member `name` of an object; `None` for other values.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&JsonValue> {
        match self {
            Self::Object(members) => members
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// `ToString`, as a template literal interpolates the value.
    pub(crate) fn to_js_string(&self) -> String {
        match self {
            Self::Null => "null".to_owned(),
            Self::Bool(value) => value.to_string(),
            Self::Number(number) => number_to_string(*number),
            Self::String(text) => text.clone(),
            Self::Array(items) => items
                .iter()
                .map(|item| match item {
                    Self::Null => String::new(),
                    item => item.to_js_string(),
                })
                .collect::<Vec<_>>()
                .join(","),
            Self::Object(_) => "[object Object]".to_owned(),
        }
    }

    /// `JSON.stringify`: array-index member names first in ascending order, as JavaScript
    /// orders an object's keys, then the others in insertion order.
    #[must_use]
    pub fn stringify(&self) -> String {
        match self {
            Self::Null => "null".to_owned(),
            Self::Bool(value) => value.to_string(),
            Self::Number(number) => json_number(*number),
            Self::String(text) => json_string(text),
            Self::Array(items) => {
                let items: Vec<String> = items.iter().map(Self::stringify).collect();
                format!("[{}]", items.join(","))
            }
            Self::Object(members) => {
                let mut ordered: Vec<&(String, JsonValue)> = members.iter().collect();
                ordered.sort_by_key(|(key, _)| array_index(key).map_or((1, 0), |index| (0, index)));
                let members: Vec<String> = ordered
                    .iter()
                    .map(|(key, value)| format!("{}:{}", json_string(key), value.stringify()))
                    .collect();
                format!("{{{}}}", members.join(","))
            }
        }
    }
}

/// `JSON.stringify` of a string; `serde_json` escapes the same characters, with lowercase hex.
fn json_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

/// The index of an array-index property name: a canonical integer below 2^32 - 1.
fn array_index(key: &str) -> Option<u32> {
    let index: u32 = key.parse().ok()?;
    (index != u32::MAX && index.to_string() == key).then_some(index)
}

/// A response body as Octokit's `data` (`@octokit/request` 8.2.0 `getResponseData`): the
/// parsed JSON, the text of a text body as a string, or the bytes of any other body, which
/// JavaScript holds as an `ArrayBuffer`.
#[derive(Debug, PartialEq)]
pub enum Data {
    /// A JSON body, or a text body as [`JsonValue::String`].
    Value(JsonValue),
    /// A binary body.
    Binary(Vec<u8>),
}

impl<'de> serde::Deserialize<'de> for Data {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(DataVisitor)
    }
}

/// [`JsonValueVisitor`] plus bytes.
struct DataVisitor;

impl<'de> serde::de::Visitor<'de> for DataVisitor {
    type Value = Data;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a JSON value, a string or bytes")
    }

    fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Data, E> {
        JsonValueVisitor.visit_bool(value).map(Data::Value)
    }

    fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Data, E> {
        JsonValueVisitor.visit_i64(value).map(Data::Value)
    }

    fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Data, E> {
        JsonValueVisitor.visit_u64(value).map(Data::Value)
    }

    fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Data, E> {
        JsonValueVisitor.visit_f64(value).map(Data::Value)
    }

    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Data, E> {
        JsonValueVisitor.visit_str(value).map(Data::Value)
    }

    fn visit_string<E: serde::de::Error>(self, value: String) -> Result<Data, E> {
        JsonValueVisitor.visit_string(value).map(Data::Value)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Data, E> {
        JsonValueVisitor.visit_unit().map(Data::Value)
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, seq: A) -> Result<Data, A::Error> {
        JsonValueVisitor.visit_seq(seq).map(Data::Value)
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Data, A::Error> {
        JsonValueVisitor.visit_map(map).map(Data::Value)
    }

    fn visit_bytes<E: serde::de::Error>(self, value: &[u8]) -> Result<Data, E> {
        Ok(Data::Binary(value.to_vec()))
    }

    fn visit_byte_buf<E: serde::de::Error>(self, value: Vec<u8>) -> Result<Data, E> {
        Ok(Data::Binary(value))
    }
}

impl<'de> serde::Deserialize<'de> for JsonValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(JsonValueVisitor)
    }
}

struct JsonValueVisitor;

impl<'de> serde::de::Visitor<'de> for JsonValueVisitor {
    type Value = JsonValue;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_bool<E>(self, value: bool) -> Result<JsonValue, E> {
        Ok(JsonValue::Bool(value))
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "JSON.parse reads numbers as doubles"
    )]
    fn visit_i64<E>(self, value: i64) -> Result<JsonValue, E> {
        Ok(JsonValue::Number(value as f64))
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "JSON.parse reads numbers as doubles"
    )]
    fn visit_u64<E>(self, value: u64) -> Result<JsonValue, E> {
        Ok(JsonValue::Number(value as f64))
    }

    fn visit_f64<E>(self, value: f64) -> Result<JsonValue, E> {
        Ok(JsonValue::Number(value))
    }

    fn visit_str<E>(self, value: &str) -> Result<JsonValue, E> {
        Ok(JsonValue::String(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<JsonValue, E> {
        Ok(JsonValue::String(value))
    }

    fn visit_unit<E>(self) -> Result<JsonValue, E> {
        Ok(JsonValue::Null)
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<JsonValue, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(JsonValue::Array(items))
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<JsonValue, A::Error> {
        let mut members: Vec<(String, JsonValue)> = Vec::new();
        while let Some((key, value)) = map.next_entry::<String, JsonValue>()? {
            match members.iter_mut().find(|(existing, _)| *existing == key) {
                Some(member) => member.1 = value,
                None => members.push((key, value)),
            }
        }
        Ok(JsonValue::Object(members))
    }
}

#[cfg(test)]
mod tests {
    use super::JsonValue;

    #[test]
    fn decimals_round_like_json_parse() {
        // JSON.stringify(JSON.parse(text)) in mergeable-js-sut:6f55264 (Node 20.20.2).
        let value: JsonValue =
            serde_json::from_str("[9.013289605635609,7.6109899058273065]").unwrap();
        assert_eq!(value.stringify(), "[9.01328960563561,7.6109899058273065]");
    }

    #[test]
    fn json_stringify_orders_index_keys_first() {
        let value: JsonValue =
            serde_json::from_str(r#"{"b":1,"2":[true,null],"1":"x\n","01":{},"4294967295":1.0}"#)
                .unwrap();
        assert_eq!(
            value.stringify(),
            r#"{"1":"x\n","2":[true,null],"b":1,"01":{},"4294967295":1}"#
        );
    }
}
