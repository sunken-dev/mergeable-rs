//! Requests to the GitHub API, shaped as Octokit shapes them.

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

/// What `encodeURIComponent` encodes, plus `!'()*`: everything except `A-Za-z0-9-._~`.
const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// What `encodeURI` encodes, minus `[` and `]`.
const RESERVED: &AsciiSet = &UNRESERVED
    .remove(b';')
    .remove(b',')
    .remove(b'/')
    .remove(b'?')
    .remove(b':')
    .remove(b'@')
    .remove(b'&')
    .remove(b'=')
    .remove(b'+')
    .remove(b'$')
    .remove(b'!')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')')
    .remove(b'#')
    .remove(b'[')
    .remove(b']');

/// Expands a route template as `@octokit/endpoint` 9.0.4 does (`dist-node/index.js`
/// `expand`, `getValues`, `encodeUnreserved` and `encodeReserved`).
///
/// Each `{name}` or `{name,name}` expression becomes its values, joined by `,`. A value is
/// percent-encoded except for `A-Za-z0-9-._~`, so `/` becomes `%2F`; a missing or empty value
/// expands to nothing. Text outside the expressions is encoded as `encodeURI` does, keeping
/// existing `%XX` escapes; a brace that opens or closes no expression stays as it is. One
/// trailing `/` of the result is removed unless the result is `/`. RFC 6570 operators and
/// modifiers are not supported; Octokit's REST routes do not use them.
#[must_use]
pub fn expand(template: &str, params: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while !rest.is_empty() {
        if let Some(expression) = rest
            .strip_prefix('{')
            .and_then(|tail| tail.split_once('}'))
            .map(|(inside, _)| inside)
            .filter(|inside| !inside.is_empty() && !inside.contains('{'))
        {
            debug_assert!(
                !expression.starts_with(['+', '#', '.', '/', ';', '?', '&'])
                    && !expression.contains([':', '*']),
                "unsupported RFC 6570 expression {{{expression}}}"
            );
            let values: Vec<String> = expression
                .split(',')
                .map(|name| {
                    params
                        .iter()
                        .find(|(key, _)| *key == name)
                        .map_or_default(|(_, value)| {
                            utf8_percent_encode(value, UNRESERVED).to_string()
                        })
                })
                .collect();
            out.push_str(&values.join(","));
            rest = &rest[expression.len() + 2..];
        } else if let Some(tail) = rest.strip_prefix(['{', '}']) {
            out.push_str(&rest[..1]);
            rest = tail;
        } else {
            let (literal, tail) = rest.split_at(rest.find(['{', '}']).unwrap_or(rest.len()));
            push_reserved(&mut out, literal);
            rest = tail;
        }
    }
    if out != "/" && out.ends_with('/') {
        out.pop();
    }
    out
}

/// `encodeReserved`: splits off `%XX` escapes and `encodeURI`-encodes the rest, except a part
/// that holds `%` followed by a hex digit, which Octokit leaves as it is.
fn push_reserved(out: &mut String, literal: &str) {
    let mut rest = literal;
    while !rest.is_empty() {
        let escape = rest.char_indices().find(|&(i, c)| {
            c == '%'
                && rest
                    .as_bytes()
                    .get(i + 1..i + 3)
                    .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
        });
        let (part, escape_len) = match escape {
            Some((i, _)) => (&rest[..i], 3),
            None => (rest, 0),
        };
        let keep_raw = part
            .as_bytes()
            .windows(2)
            .any(|pair| pair[0] == b'%' && pair[1].is_ascii_hexdigit());
        if keep_raw || part.is_empty() {
            out.push_str(part);
        } else {
            out.extend(utf8_percent_encode(part, RESERVED));
        }
        out.push_str(&rest[part.len()..part.len() + escape_len]);
        rest = &rest[part.len() + escape_len..];
    }
}

#[cfg(test)]
mod tests {
    use super::expand;

    /// (template, params, expected path)
    type Row = (
        &'static str,
        &'static [(&'static str, &'static str)],
        &'static str,
    );

    #[test]
    fn expand_encodes_like_octokit() {
        // The first rows are the paths of the decision-1
        // goldens (actions/assign/check_user_special_characters_encoded,
        // validators/contents/file_path_special_characters_encoded); the rest were
        // produced by @octokit/endpoint 9.0.4 in mergeable-js-sut:6f55264.
        let table: &[Row] = &[
            (
                "/repos/{owner}/{repo}/assignees/{assignee}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", "MergeableTest"),
                    ("assignee", "a b"),
                ],
                "/repos/shine2lay/MergeableTest/assignees/a%20b",
            ),
            (
                "/repos/{owner}/{repo}/assignees/{assignee}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", "MergeableTest"),
                    ("assignee", "c#d"),
                ],
                "/repos/shine2lay/MergeableTest/assignees/c%23d",
            ),
            (
                "/repos/{owner}/{repo}/assignees/{assignee}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", "MergeableTest"),
                    ("assignee", "e/f"),
                ],
                "/repos/shine2lay/MergeableTest/assignees/e%2Ff",
            ),
            (
                "/repos/{owner}/{repo}/assignees/{assignee}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", "MergeableTest"),
                    ("assignee", "g?h"),
                ],
                "/repos/shine2lay/MergeableTest/assignees/g%3Fh",
            ),
            (
                "/repos/{owner}/{repo}/assignees/{assignee}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", "MergeableTest"),
                    ("assignee", "ünï"),
                ],
                "/repos/shine2lay/MergeableTest/assignees/%C3%BCn%C3%AF",
            ),
            (
                "/repos/{owner}/{repo}/contents/{path}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", ".github"),
                    ("path", ".github/mergeable.settings.yml"),
                ],
                "/repos/shine2lay/.github/contents/.github%2Fmergeable.settings.yml",
            ),
            (
                "/repos/{owner}/{repo}/contents/{path}",
                &[
                    ("owner", "shine2lay"),
                    ("repo", "MergeableTest"),
                    ("path", "docs/a b#c?d ü.md"),
                ],
                "/repos/shine2lay/MergeableTest/contents/docs%2Fa%20b%23c%3Fd%20%C3%BC.md",
            ),
            ("/r/{p}", &[("p", "-._~")], "/r/-._~"),
            ("/r/{p}", &[("p", "!'()*")], "/r/%21%27%28%29%2A"),
            ("/r/{p}", &[("p", "%41")], "/r/%2541"),
            ("/r/{p}", &[("p", "a+b")], "/r/a%2Bb"),
            ("/r/{p}", &[("p", "\u{1F600}")], "/r/%F0%9F%98%80"),
            ("/r/{p}", &[("p", "AZaz09")], "/r/AZaz09"),
            ("/r/{p}", &[("p", "{x}")], "/r/%7Bx%7D"),
            ("/r/{p}", &[("p", "\u{0}\u{7f}")], "/r/%00%7F"),
            ("/r/{p}", &[("p", "")], "/r"),
            ("/r/{p}", &[], "/r"),
            ("/r/{p}/x", &[("p", "")], "/r//x"),
            ("/r/{p}/x", &[], "/r//x"),
            (
                "/repos/{owner}/{repo}",
                &[("owner", "o"), ("repo", "r/s")],
                "/repos/o/r%2Fs",
            ),
            ("/", &[], "/"),
            ("/ü/{p}", &[("p", "y")], "/%C3%BC/y"),
            ("/x{/{p}", &[("p", "y")], "/x{/y"),
            ("/x}/{p}", &[("p", "y")], "/x}/y"),
            ("/{{p}", &[("p", "y")], "/{y"),
            ("/%4/{p}", &[("p", "y")], "/%4/y"),
            ("/%41/{p}", &[("p", "y")], "/%41/y"),
            ("/%zz%41/{p}", &[("p", "y")], "/%25zz%41/y"),
            ("/[a]/{p}", &[("p", "y")], "/[a]/y"),
            ("/r/{a,p}", &[("p", "y")], "/r/,y"),
            ("/r/{p,a}", &[("p", "y")], "/r/y,"),
        ];
        for &(template, params, expected) in table {
            assert_eq!(expand(template, params), expected, "{template} {params:?}");
        }
    }
}
