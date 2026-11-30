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

/// `JSON.stringify` of a number: `null` unless it is finite.
pub(crate) fn json_number(number: f64) -> String {
    if number.is_finite() {
        number_to_string(number)
    } else {
        "null".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::{json_number, number_to_string};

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
    fn json_numbers_are_null_when_not_finite() {
        assert_eq!(json_number(42.0), "42");
        assert_eq!(json_number(f64::INFINITY), "null");
        assert_eq!(json_number(f64::NAN), "null");
    }
}
