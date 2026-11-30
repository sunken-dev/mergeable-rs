//! A port of the parser of dotenv 16.4.5, which Probot's `run` uses to load `.env`
//! (`node_modules/dotenv/lib/main.js`, `parse` at lines 9-48).

use std::collections::HashMap;
use std::sync::OnceLock;

use fancy_regex::Regex;

use mergeable_core::js::is_js_whitespace;

/// ECMAScript `\s`: `WhiteSpace` and `LineTerminator` code points.
const JS_SPACE: &str =
    r"[\t-\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]";

/// JS's multiline `^` and `$` also match at U+2028 and U+2029; `(?m)` knows only `\n`, and
/// carriage returns are gone after normalization.
const LINE_START: &str = r"(?:^|(?<=[\x{2028}\x{2029}]))";
const LINE_END: &str = r"(?:$|(?=[\x{2028}\x{2029}]))";

/// The `LINE` pattern (main.js:9): an optional `export`, a key, `=` or `: `, then a
/// single-, double- or backtick-quoted value, or an unquoted one up to `#` or the end
/// of the line, and an optional comment. `\w`, `\s`, `.`, `^` and `$` are spelled out to keep
/// JS's ASCII and line-terminator meaning. The matcher backtracks as JS does.
fn line() -> &'static Regex {
    static LINE: OnceLock<Regex> = OnceLock::new();
    LINE.get_or_init(|| {
        let body = r#"\s*(?:export\s+)?([A-Za-z0-9_.-]+)(?:\s*=\s*?|:\s+?)(\s*'(?:\\'|[^'])*'|\s*"(?:\\"|[^"])*"|\s*`(?:\\`|[^`])*`|[^#\r\n]+)?\s*(?:#[^\n\x{2028}\x{2029}]*)?"#;
        let pattern = format!("(?m){LINE_START}{}{LINE_END}", body.replace(r"\s", JS_SPACE));
        Regex::new(&pattern).expect("the dotenv LINE pattern is valid")
    })
}

/// The pattern that removes surrounding quotes (main.js:36), a backreference to the opening
/// quote that must also close the value.
fn quotes() -> &'static Regex {
    static QUOTES: OnceLock<Regex> = OnceLock::new();
    QUOTES.get_or_init(|| {
        let pattern = format!(r#"(?m){LINE_START}(['"`])([\s\S]*)\1{LINE_END}"#);
        Regex::new(&pattern).expect("the dotenv quote pattern is valid")
    })
}

/// The value with its quotes removed, as `String.prototype.replace` with the global and
/// multiline flags does.
fn strip_quotes(value: &str) -> String {
    let mut stripped = String::with_capacity(value.len());
    let mut last = 0;
    for captures in quotes().captures_iter(value).map_while(Result::ok) {
        let (Some(whole), Some(inner)) = (captures.get(0), captures.get(2)) else {
            break;
        };
        stripped.push_str(&value[last..whole.start()]);
        stripped.push_str(inner.as_str());
        last = whole.end();
    }
    stripped.push_str(&value[last..]);
    stripped
}

/// The variables `source` defines; a later definition of a key wins.
///
/// Line breaks are normalized to `\n` (main.js:17-20); each value is trimmed and loses one
/// pair of surrounding quotes (main.js:30-39), and only a double-quoted value has `\n` and
/// `\r` escapes expanded (main.js:41-44). A line the matcher gives up on (its backtrack
/// limit) ends the parse.
pub fn parse(source: &str) -> HashMap<String, String> {
    let text = source.replace("\r\n", "\n").replace('\r', "\n");
    let mut vars = HashMap::new();
    for captures in line().captures_iter(&text).map_while(Result::ok) {
        let raw = captures.get(2).map_or("", |m| m.as_str());
        let value = raw.trim_matches(is_js_whitespace);
        let quote = value.chars().next();
        let value = strip_quotes(value);
        let value = if quote == Some('"') {
            value.replace("\\n", "\n").replace("\\r", "\r")
        } else {
            value
        };
        if let Some(key) = captures.get(1) {
            vars.insert(key.as_str().to_owned(), value);
        }
    }
    vars
}

#[cfg(test)]
mod tests {
    use super::parse;

    /// Each source with what dotenv 16.4.5 returns for it (`require("dotenv").parse`, run in
    /// image `mergeable-js-sut:6f55264`).
    #[test]
    fn parse_matches_dotenv() {
        let table: &[(&str, &[(&str, &str)])] = &[
            ("A=a#b", &[("A", "a")]),
            ("B: colon", &[("B", "colon")]),
            ("C=`tick`", &[("C", "tick")]),
            ("D=\"q\\\"x\"", &[("D", "q\\\"x")]),
            ("E=$A-x", &[("E", "$A-x")]),
            ("H=\"m\\tn\"", &[("H", "m\\tn")]),
            ("A=pa$word", &[("A", "pa$word")]),
            ("A=\"x$B\"", &[("A", "x$B")]),
            ("A=a b", &[("A", "a b")]),
            ("A=x # c", &[("A", "x")]),
            ("A= ", &[("A", "")]),
            ("A=\"q\" tail", &[("A", "\"q\" tail")]),
            (
                "PRIVATE_KEY=\"-----BEGIN RSA PRIVATE KEY-----\nMIIabc\ndef\n-----END RSA PRIVATE KEY-----\"",
                &[(
                    "PRIVATE_KEY",
                    "-----BEGIN RSA PRIVATE KEY-----\nMIIabc\ndef\n-----END RSA PRIVATE KEY-----",
                )],
            ),
            ("K='single \\n'", &[("K", "single \\n")]),
            ("L=\"dq \\n \\r end\"", &[("L", "dq \n \r end")]),
            ("export X=1", &[("X", "1")]),
            ("Y=1\r\nZ=2\rW=3", &[("Y", "1"), ("Z", "2"), ("W", "3")]),
            ("A=1\nA=2", &[("A", "2")]),
            ("M=\"a\" # c", &[("M", "a")]),
            ("N=", &[("N", "")]),
            ("O=  spaced  ", &[("O", "spaced")]),
            ("P='it\\'s'", &[("P", "it\\'s")]),
            ("Q.R-S=v", &[("Q.R-S", "v")]),
            ("T=\"open", &[("T", "\"open")]),
            ("U=a=b", &[("U", "a=b")]),
            ("V:w", &[]),
            ("# only comment", &[]),
            ("W = spaced", &[("W", "spaced")]),
            ("A=a\u{2028}B=b", &[("A", "a\u{2028}B=b")]),
            ("A=a\u{2029}", &[("A", "a")]),
            ("\u{2028}A=1", &[("A", "1")]),
            ("A=\"x\u{2028}y\"", &[("A", "x\u{2028}y")]),
            ("A=x #\u{2028}B=2", &[("A", "x"), ("B", "2")]),
            ("A=1\u{2028}\u{2029}B=2", &[("A", "1\u{2028}\u{2029}B=2")]),
            ("A= \u{2028}B=2", &[("A", "B=2")]),
            ("A=x\u{2028} y", &[("A", "x\u{2028} y")]),
            ("A=a\u{2028}#c", &[("A", "a")]),
            ("A: v\u{2028}B=3", &[("A", "v\u{2028}B=3")]),
            ("A='q'\u{2028}tail", &[("A", "q")]),
            ("export\u{2028}A=1", &[("A", "1")]),
            ("A=\"a\" \u{2028} B=1", &[("A", "a"), ("B", "1")]),
            ("A=`t`\u{2028}B", &[("A", "t")]),
            ("A=1 # c\u{2028}D=4", &[("A", "1"), ("D", "4")]),
        ];
        for (source, expected) in table {
            let got = parse(source);
            let want: std::collections::HashMap<String, String> = expected
                .iter()
                .map(|&(k, v)| (k.to_owned(), v.to_owned()))
                .collect();
            assert_eq!(got, want, "{source:?}");
        }
    }
}
