//! JavaScript's conversions that the app's inputs go through.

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

#[cfg(test)]
mod tests {
    use super::string_to_number;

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
}
