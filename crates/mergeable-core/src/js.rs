//! JavaScript's conversions of numbers and text, as the app's inputs and outputs go through them.

/// `Number(text)` per ECMAScript `StringToNumber` (ECMA-262 §7.1.4.1.1): surrounding white
/// space is ignored, an empty text is 0, and a text that is no numeric literal is `NaN`.
#[must_use]
pub fn string_to_number(text: &str) -> f64 {
    let text = text.trim_matches(is_js_whitespace);
    if text.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(digits) = text.strip_prefix(prefix) {
            return radix_value(digits, radix);
        }
    }
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    if unsigned == "Infinity" {
        return if text.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    if is_decimal_literal(unsigned) {
        text.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}

fn radix_value(digits: &str, radix: u32) -> f64 {
    if digits.is_empty() {
        return f64::NAN;
    }
    let mut value = 0.0;
    for c in digits.chars() {
        match c.to_digit(radix) {
            Some(digit) => value = value * f64::from(radix) + f64::from(digit),
            None => return f64::NAN,
        }
    }
    value
}

/// An unsigned `StrDecimalLiteral`: `digits[.digits?] | .digits`, then an optional exponent.
fn is_decimal_literal(text: &str) -> bool {
    let all_digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (text, None),
    };
    let (integer, fraction) = match mantissa.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (mantissa, None),
    };
    let has_digit = !integer.is_empty() || fraction.is_some_and(|f| !f.is_empty());
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['+', '-']).unwrap_or(e);
        !e.is_empty() && all_digits(e)
    });
    has_digit && all_digits(integer) && fraction.is_none_or(all_digits) && exponent_ok
}

/// ECMAScript `WhiteSpace` and `LineTerminator` code points.
#[must_use]
pub fn is_js_whitespace(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{FEFF}'
}

/// The most digits `Number::toString` writes before it switches to exponent notation.
const MAX_FIXED_DIGITS: i32 = 21;

/// `Number::toString` (ECMA-262 §6.1.6.1.20), from the shortest digits that round-trip, which
/// is also what Rust's `{:e}` writes.
#[must_use]
pub fn number_to_string(number: f64) -> String {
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

/// `ToInt32` (ECMA-262 §7.1.6), which `~~` applies: the number truncated and wrapped to 32
/// bits, 0 for `NaN` and infinities.
#[must_use]
pub fn to_int32(number: f64) -> i32 {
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
#[must_use]
pub fn json_number(number: f64) -> String {
    if number.is_finite() {
        number_to_string(number)
    } else {
        "null".to_owned()
    }
}

/// `decodeURIComponent`, which Express applies to a route parameter (`decode_param` in
/// `router/layer.js`); `None` where it throws a `URIError`: a `%` without two hex digits, or
/// escapes that do not form UTF-8.
#[must_use]
pub fn decode_uri_component(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

#[cfg(test)]
mod tests {
    use super::{decode_uri_component, json_number, number_to_string, string_to_number, to_int32};

    #[test]
    fn strings_convert_to_numbers_like_javascript() {
        // Number(text) in Node 20 (mergeable-js-sut:6f55264).
        let table: [(&str, Option<f64>); 28] = [
            ("", Some(0.0)),
            ("  \t\n ", Some(0.0)),
            ("12", Some(12.0)),
            ("  12 ", Some(12.0)),
            (" 12\n", Some(12.0)),
            ("\u{FEFF}7\u{A0}", Some(7.0)),
            ("1700000000", Some(1_700_000_000.0)),
            ("+12", Some(12.0)),
            ("-12", Some(-12.0)),
            ("-5.5", Some(-5.5)),
            (".5", Some(0.5)),
            ("5.", Some(5.0)),
            ("1e3", Some(1000.0)),
            ("1E+3", Some(1000.0)),
            ("1.5e-1", Some(0.15)),
            ("0x10", Some(16.0)),
            ("0X1f", Some(31.0)),
            ("0o17", Some(15.0)),
            ("0b101", Some(5.0)),
            ("Infinity", Some(f64::INFINITY)),
            ("-Infinity", Some(f64::NEG_INFINITY)),
            ("12abc", None),
            ("+0x10", None),
            ("-0x1", None),
            ("0x", None),
            ("1_000", None),
            ("inf", None),
            ("\u{85}1", None),
        ];
        for (text, expected) in table {
            let got = Some(string_to_number(text)).filter(|n| !n.is_nan());
            assert_eq!(
                got.map(f64::to_bits),
                expected.map(f64::to_bits),
                "{text:?}"
            );
        }
        for text in [
            ".", "e5", "1e", "nan", "NaN", "infinity", "0b2", "--1", "1 2", "1,5", "abc",
        ] {
            assert!(string_to_number(text).is_nan(), "{text:?}");
        }
    }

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
            assert_eq!(to_int32(number), int, "{number}");
        }
    }

    #[test]
    fn json_numbers_are_null_when_not_finite() {
        assert_eq!(json_number(42.0), "42");
        assert_eq!(json_number(f64::INFINITY), "null");
        assert_eq!(json_number(f64::NAN), "null");
    }

    #[test]
    fn decode_uri_component_throws_where_javascript_does() {
        for (text, expected) in [
            ("abc", Some("abc")),
            ("%31", Some("1")),
            ("%2f%2F", Some("//")),
            ("%C3%A9", Some("\u{e9}")),
            ("%", None),
            ("%2", None),
            ("%zz", None),
            ("%C3", None),
            ("%ED%A0%80", None),
            ("%C0%AF", None),
        ] {
            assert_eq!(decode_uri_component(text).as_deref(), expected, "{text}");
        }
    }
}
