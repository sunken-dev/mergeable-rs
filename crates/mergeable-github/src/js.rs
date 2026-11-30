//! JavaScript's formatting of values, which Octokit's messages and the app JWT carry.

/// The most digits `Number::toString` writes before it switches to exponent notation.
const MAX_FIXED_DIGITS: i32 = 21;

/// `Number::toString` (ECMA-262 §6.1.6.1.20), from the shortest digits that round-trip, which
/// is also what Rust's `{:e}` writes.
pub(crate) fn number_to_string(number: f64) -> String {
    if number.is_nan() {
        return "NaN".to_owned();
    }
    if number == 0.0 {
        return "0".to_owned();
    }
    if number < 0.0 {
        return format!("-{}", number_to_string(-number));
    }
    if number.is_infinite() {
        return "Infinity".to_owned();
    }
    let scientific = format!("{number:e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let digits: String = mantissa.chars().filter(|&c| c != '.').collect();
    let k = i32::try_from(digits.len()).unwrap_or(i32::MAX);
    let n = exponent.parse::<i32>().unwrap_or(0) + 1;
    let zeros = |count: i32| "0".repeat(usize::try_from(count).unwrap_or(0));
    if k <= n && n <= MAX_FIXED_DIGITS {
        format!("{digits}{}", zeros(n - k))
    } else if 0 < n && n <= MAX_FIXED_DIGITS {
        let (integer, fraction) = digits.split_at(usize::try_from(n).unwrap_or(0));
        format!("{integer}.{fraction}")
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", zeros(-n))
    } else {
        let (first, rest) = digits.split_at(1);
        let point = if rest.is_empty() { "" } else { "." };
        let sign = if n > 0 { '+' } else { '-' };
        format!("{first}{point}{rest}e{sign}{}", (n - 1).abs())
    }
}

/// `Number(text)` (ECMA-262 §7.1.4.1.1, `StringToNumber`): surrounding white space is
/// ignored, an empty text is 0, and text that is no numeric literal is `NaN`.
pub(crate) fn string_to_number(text: &str) -> f64 {
    let text = text.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{FEFF}');
    if text.is_empty() {
        return 0.0;
    }
    let radix = |prefix: [&str; 2], radix| {
        prefix
            .iter()
            .find_map(|prefix| text.strip_prefix(prefix))
            .map(|digits| {
                if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
                    return f64::NAN;
                }
                digits.chars().fold(0.0, |number, c| {
                    number * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0))
                })
            })
    };
    if let Some(number) = radix(["0x", "0X"], 16)
        .or_else(|| radix(["0o", "0O"], 8))
        .or_else(|| radix(["0b", "0B"], 2))
    {
        return number;
    }
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    if unsigned == "Infinity" {
        return if text.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    if !unsigned.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        || !unsigned
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
    {
        return f64::NAN;
    }
    text.parse().unwrap_or(f64::NAN)
}

/// `ToInt32` (ECMA-262 §7.1.6), which `~~` applies: the number truncated and wrapped to 32
/// bits, 0 for `NaN` and infinities.
pub(crate) fn to_int32(number: f64) -> i32 {
    if !number.is_finite() {
        return 0;
    }
    let wrapped = number.trunc().rem_euclid(4_294_967_296.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is a whole number in 0..2^32, so the cast is exact"
    )]
    let bits = wrapped as u32;
    bits.cast_signed()
}

/// `JSON.stringify` of a number: `null` unless it is finite.
pub(crate) fn json_number(number: f64) -> String {
    if number.is_finite() {
        number_to_string(number)
    } else {
        "null".to_owned()
    }
}

/// A JSON value as `JSON.parse` builds it: numbers are doubles, and object members keep their
/// order, a repeated name keeping its first place and its last value.
#[derive(Debug, PartialEq)]
pub(crate) enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    /// The member `name` of an object.
    pub(crate) fn get(&self, name: &str) -> Option<&JsonValue> {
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
    pub(crate) fn stringify(&self) -> String {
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
    use super::{JsonValue, json_number, number_to_string};

    #[test]
    fn numbers_format_like_javascript() {
        // Number.prototype.toString results of Node 20 (ECMA-262 Number::toString).
        let table = [
            (42.0, "42"),
            (42.5, "42.5"),
            (-3.0, "-3"),
            (0.1, "0.1"),
            (-0.0, "0"),
            (1e21, "1e+21"),
            (123_456_789_012_345_680_000.0, "123456789012345680000"),
            (1e-6, "0.000001"),
            (1.5e-6, "0.0000015"),
            (1e-7, "1e-7"),
            (1.2345e-7, "1.2345e-7"),
            (2.5e25, "2.5e+25"),
            (5e-324, "5e-324"),
            (f64::MAX, "1.7976931348623157e+308"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
        ];
        for (number, expected) in table {
            assert_eq!(number_to_string(number), expected, "{number:?}");
        }
    }

    #[test]
    fn strings_convert_to_numbers_like_javascript() {
        // Number(text) in Node 20.
        for (text, number) in [
            ("1700000000", 1_700_000_000.0),
            (" 12\n", 12.0),
            ("", 0.0),
            ("  ", 0.0),
            ("+5", 5.0),
            ("-5.5", -5.5),
            (".5", 0.5),
            ("5.", 5.0),
            ("1e3", 1000.0),
            ("0x1F", 31.0),
            ("0b101", 5.0),
            ("0o17", 15.0),
            ("-Infinity", f64::NEG_INFINITY),
            ("\u{FEFF}7\u{A0}", 7.0),
        ] {
            assert_eq!(super::string_to_number(text), number, "{text:?}");
        }
        for text in [
            "abc", "1,5", "inf", "NaN", "infinity", "-0x1", "0x", "1_0", "e5", "\u{85}1",
        ] {
            assert!(super::string_to_number(text).is_nan(), "{text:?}");
        }
    }

    #[test]
    fn to_int32_wraps_like_javascript() {
        // ~~x in Node 20.
        for (number, int) in [
            (1_700_000_000.9, 1_700_000_000),
            (-1.9, -1),
            (2_147_483_648.0, -2_147_483_648),
            (4_294_967_297.0, 1),
            (f64::NAN, 0),
            (f64::INFINITY, 0),
        ] {
            assert_eq!(super::to_int32(number), int, "{number}");
        }
    }

    #[test]
    fn json_numbers_are_null_when_not_finite() {
        assert_eq!(json_number(42.0), "42");
        assert_eq!(json_number(f64::INFINITY), "null");
        assert_eq!(json_number(f64::NAN), "null");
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
