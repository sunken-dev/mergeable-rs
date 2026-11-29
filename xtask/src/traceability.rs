//! `cargo xtask traceability`: the completeness check of plan Task 18 step 5.
//!
//! `TRACEABILITY.md` needs a row for every test case of the reference's Jest
//! suites (`__tests__/**/*.test.js` and `scheduler/test.js`), each row of a
//! `test.each` table being a case of its own, and no row may be `deferred:`
//! or `pending`. `docs/migration/doc-coverage.md` needs a row for every
//! `docs/**/*.rst` page of the reference, and no row may be pending, deferred
//! or without scenarios (`none`).
//!
//! Every scenario id a row names must exist under `harness/scenarios`, and a
//! row must name at least one scenario unless it starts with one of the
//! accepted reasons ([`TRACEABILITY_REASONS`], [`DOC_REASONS`]).
//!
//! The test cases are read from the test sources, not by running Jest: the
//! titles of `describe`, `test` and `it` calls and the rows of `test.each`
//! tables, named as Jest names them. Any other form of these calls is an
//! error, so no case can be missed silently.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

const TRACEABILITY: &str = "TRACEABILITY.md";
const DOC_COVERAGE: &str = "docs/migration/doc-coverage.md";
const REFERENCE_DIR: &str = "reference/mergeable";
const SCENARIOS_DIR: &str = "harness/scenarios";
/// Unit tests are keyed by their path below this directory, all other test
/// files by their path from the reference root.
const UNIT_DIR: &str = "__tests__/unit/";
/// Prefix of a `TRACEABILITY.md` row that maps behaviour no JS test covers.
const NO_JS_TEST: &str = "(no JS test)";
/// Prefixes of a `TRACEABILITY.md` mapping that maps a test to no scenario.
const TRACEABILITY_REASONS: [&str; 2] = ["not observable:", "unreachable through the app:"];
/// Scenario columns of a `doc-coverage.md` row that map a page part to no
/// scenario.
const DOC_REASONS: [&str; 2] = ["not observable", "not behavioural"];
/// Sections of `doc-coverage.md` and the `docs/` directories of their pages
/// (`""`: the root pages).
const DOC_SECTIONS: [(&str, &[&str]); 4] = [
    ("# Validator documentation coverage", &["validators"]),
    (
        "# Option and operator documentation coverage",
        &["options", "operators"],
    ),
    (
        "# Action and filter documentation coverage",
        &["actions", "filters"],
    ),
    ("# Root documentation coverage", &[""]),
];

/// One Jest test case.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Case {
    /// Titles of the enclosing `describe` blocks, outermost first.
    describes: Vec<String>,
    title: String,
}

impl Case {
    /// Jest's full name: the describe titles and the title, space separated.
    fn full_name(&self) -> String {
        self.name_with(self.describes.len())
    }

    /// The title preceded by its `innermost` describe titles.
    fn name_with(&self, innermost: usize) -> String {
        let mut parts: Vec<&str> = self.describes[self.describes.len() - innermost..]
            .iter()
            .map(String::as_str)
            .collect();
        parts.push(&self.title);
        parts.join(" ")
    }

    /// Whether a row may name the case `name`: the title, preceded by any
    /// number of its innermost describe titles.
    fn answers_to(&self, name: &str) -> bool {
        (0..=self.describes.len()).any(|innermost| self.name_with(innermost) == name)
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Ident(String),
    Str(String),
    /// A template literal with substitutions.
    Template,
    Number(String),
    Regex,
    Punct(char),
}

#[derive(Debug, Clone, PartialEq)]
struct Spanned {
    token: Token,
    line: usize,
}

/// Just enough of a JavaScript lexer to find calls and literals: strings,
/// template literals, regular expressions and comments are recognised so
/// their content is never mistaken for code.
struct Lexer {
    chars: Vec<char>,
    pos: usize,
    line: usize,
}

/// Keywords after which a `/` starts a regular expression.
const REGEX_KEYWORDS: [&str; 12] = [
    "return", "typeof", "case", "do", "else", "in", "of", "new", "delete", "void", "throw", "await",
];

impl Lexer {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.pos + ahead).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek(0)?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    fn skip_trivia(&mut self) -> Result<(), String> {
        loop {
            match (self.peek(0), self.peek(1)) {
                (Some(c), _) if c.is_whitespace() => {
                    self.bump();
                }
                (Some('/'), Some('/')) => {
                    while self.peek(0).is_some_and(|c| c != '\n') {
                        self.bump();
                    }
                }
                (Some('/'), Some('*')) => {
                    let line = self.line;
                    self.bump();
                    self.bump();
                    loop {
                        match self.bump() {
                            Some('*') if self.peek(0) == Some('/') => {
                                self.bump();
                                break;
                            }
                            Some(_) => {}
                            None => return Err(format!("line {line}: unterminated comment")),
                        }
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn next(&mut self, previous: Option<&Token>) -> Result<Option<Spanned>, String> {
        self.skip_trivia()?;
        let line = self.line;
        let Some(c) = self.bump() else {
            return Ok(None);
        };
        let token = match c {
            c if c.is_alphabetic() || c == '_' || c == '$' => {
                let mut ident = String::from(c);
                while let Some(c) = self
                    .peek(0)
                    .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
                {
                    ident.push(c);
                    self.bump();
                }
                Token::Ident(ident)
            }
            c if c.is_ascii_digit() => {
                let mut number = String::from(c);
                while let Some(c) = self
                    .peek(0)
                    .filter(|c| c.is_alphanumeric() || *c == '.' || *c == '_')
                {
                    number.push(c);
                    self.bump();
                }
                Token::Number(number)
            }
            '\'' | '"' => Token::Str(self.string(c, line)?),
            '`' => self.template(line)?,
            '/' if regex_may_follow(previous) => {
                self.regex(line)?;
                Token::Regex
            }
            c => Token::Punct(c),
        };
        Ok(Some(Spanned { token, line }))
    }

    fn string(&mut self, quote: char, line: usize) -> Result<String, String> {
        let mut text = String::new();
        loop {
            match self.bump() {
                Some(c) if c == quote => return Ok(text),
                Some('\\') => {
                    if let Some(c) = self.escape(line)? {
                        text.push(c);
                    }
                }
                Some('\n') | None => return Err(format!("line {line}: unterminated string")),
                Some(c) => text.push(c),
            }
        }
    }

    /// The character of an escape sequence after its backslash; `None` for a
    /// line continuation.
    fn escape(&mut self, line: usize) -> Result<Option<char>, String> {
        let bad = || format!("line {line}: bad escape sequence");
        let c = self.bump().ok_or_else(bad)?;
        let hex = |lexer: &mut Self, digits: usize| -> Result<char, String> {
            let text: String = (0..digits).filter_map(|_| lexer.bump()).collect();
            u32::from_str_radix(&text, 16)
                .ok()
                .and_then(char::from_u32)
                .ok_or_else(bad)
        };
        Ok(Some(match c {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'b' => '\u{8}',
            'f' => '\u{c}',
            'v' => '\u{b}',
            '0' => '\0',
            'x' => hex(self, 2)?,
            'u' if self.peek(0) == Some('{') => {
                self.bump();
                let mut text = String::new();
                while let Some(c) = self.bump().filter(|c| *c != '}') {
                    text.push(c);
                }
                u32::from_str_radix(&text, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(bad)?
            }
            'u' => hex(self, 4)?,
            '\n' => return Ok(None),
            c => c,
        }))
    }

    /// A template literal: its text when it has no substitutions.
    fn template(&mut self, line: usize) -> Result<Token, String> {
        let mut text = String::new();
        let mut substituted = false;
        loop {
            match self.bump() {
                Some('`') => {
                    return Ok(if substituted {
                        Token::Template
                    } else {
                        Token::Str(text)
                    });
                }
                Some('\\') => {
                    if let Some(c) = self.escape(line)? {
                        text.push(c);
                    }
                }
                Some('$') if self.peek(0) == Some('{') => {
                    self.bump();
                    self.substitution(line)?;
                    substituted = true;
                }
                Some(c) => text.push(c),
                None => return Err(format!("line {line}: unterminated template literal")),
            }
        }
    }

    /// Skips the expression of a template substitution up to its closing brace.
    fn substitution(&mut self, line: usize) -> Result<(), String> {
        let mut depth = 0usize;
        let mut previous = None;
        loop {
            let Some(spanned) = self.next(previous.as_ref())? else {
                return Err(format!("line {line}: unterminated template literal"));
            };
            match spanned.token {
                Token::Punct('{') => depth += 1,
                Token::Punct('}') if depth == 0 => return Ok(()),
                Token::Punct('}') => depth -= 1,
                _ => {}
            }
            previous = Some(spanned.token);
        }
    }

    fn regex(&mut self, line: usize) -> Result<(), String> {
        let mut in_class = false;
        loop {
            match self.bump() {
                Some('\\') => {
                    self.bump();
                }
                Some('[') => in_class = true,
                Some(']') => in_class = false,
                Some('/') if !in_class => break,
                Some('\n') | None => return Err(format!("line {line}: unterminated regex")),
                Some(_) => {}
            }
        }
        while self.peek(0).is_some_and(char::is_alphabetic) {
            self.bump();
        }
        Ok(())
    }
}

/// Whether a `/` after `previous` starts a regular expression rather than
/// being a division.
fn regex_may_follow(previous: Option<&Token>) -> bool {
    match previous {
        None => true,
        Some(Token::Punct(c)) => !matches!(c, ')' | ']' | '}'),
        Some(Token::Ident(word)) => REGEX_KEYWORDS.contains(&word.as_str()),
        Some(_) => false,
    }
}

fn tokenize(source: &str) -> Result<Vec<Spanned>, String> {
    let mut lexer = Lexer {
        chars: source.chars().collect(),
        pos: 0,
        line: 1,
    };
    let mut tokens: Vec<Spanned> = Vec::new();
    while let Some(spanned) = lexer.next(tokens.last().map(|s| &s.token))? {
        tokens.push(spanned);
    }
    Ok(tokens)
}

/// A literal value of a `test.each` table.
#[derive(Debug, Clone, PartialEq)]
enum Value {
    Undefined,
    Null,
    Bool(bool),
    Number(String),
    Str(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    /// `String(value)` for a primitive.
    fn primitive_text(&self) -> Option<String> {
        Some(match self {
            Self::Undefined => "undefined".to_owned(),
            Self::Null => "null".to_owned(),
            Self::Bool(b) => b.to_string(),
            Self::Number(n) | Self::Str(n) => n.clone(),
            Self::Array(_) | Self::Object(_) => return None,
        })
    }

    /// Node's `util.inspect` of a primitive value inside an object.
    fn inspect_primitive(&self) -> Option<String> {
        match self {
            Self::Str(text) if !text.contains(['\'', '\\', '\n']) => Some(format!("'{text}'")),
            Self::Str(_) | Self::Array(_) | Self::Object(_) => None,
            other => other.primitive_text(),
        }
    }
}

/// Reads tokens from a position on; errors name the line.
struct Parser<'a> {
    tokens: &'a [Spanned],
    pos: usize,
}

impl Parser<'_> {
    fn token(&self, ahead: usize) -> Option<&Token> {
        self.tokens.get(self.pos + ahead).map(|s| &s.token)
    }

    fn line(&self) -> usize {
        self.tokens
            .get(self.pos)
            .or(self.tokens.last())
            .map_or(1, |s| s.line)
    }

    fn expect(&mut self, punct: char, what: &str) -> Result<(), String> {
        if self.token(0) == Some(&Token::Punct(punct)) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("line {}: expected `{punct}` {what}", self.line()))
        }
    }

    fn eat(&mut self, punct: char) -> bool {
        let found = self.token(0) == Some(&Token::Punct(punct));
        if found {
            self.pos += 1;
        }
        found
    }

    fn value(&mut self) -> Result<Value, String> {
        let line = self.line();
        let unsupported = || format!("line {line}: unsupported test.each table value");
        let token = self.token(0).ok_or_else(unsupported)?.clone();
        self.pos += 1;
        Ok(match token {
            Token::Str(text) => Value::Str(text),
            Token::Number(number) => Value::Number(number),
            Token::Punct('-') => match self.token(0) {
                Some(Token::Number(number)) => {
                    let value = Value::Number(format!("-{number}"));
                    self.pos += 1;
                    value
                }
                _ => return Err(unsupported()),
            },
            Token::Ident(word) => match word.as_str() {
                "undefined" => Value::Undefined,
                "null" => Value::Null,
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                _ => return Err(unsupported()),
            },
            Token::Punct('[') => {
                let mut items = Vec::new();
                while !self.eat(']') {
                    items.push(self.value()?);
                    if !self.eat(',') {
                        self.expect(']', "after an array item")?;
                        break;
                    }
                }
                Value::Array(items)
            }
            Token::Punct('{') => {
                let mut entries = Vec::new();
                while !self.eat('}') {
                    let key = match self.token(0) {
                        Some(Token::Ident(key) | Token::Str(key)) => key.clone(),
                        _ => return Err(unsupported()),
                    };
                    self.pos += 1;
                    self.expect(':', "after an object key")?;
                    entries.push((key, self.value()?));
                    if !self.eat(',') {
                        self.expect('}', "after an object entry")?;
                        break;
                    }
                }
                Value::Object(entries)
            }
            _ => return Err(unsupported()),
        })
    }
}

/// The array a `const`/`let`/`var` declaration of the file binds to `name`.
fn named_table(tokens: &[Spanned], name: &str, line: usize) -> Result<Vec<Value>, String> {
    let start = tokens
        .windows(3)
        .position(|w| {
            matches!(&w[0].token, Token::Ident(k) if ["const", "let", "var"].contains(&k.as_str()))
                && w[1].token == Token::Ident(name.to_owned())
                && w[2].token == Token::Punct('=')
        })
        .ok_or_else(|| {
            format!("line {line}: test.each table rows `{name}` are not declared in the file")
        })?;
    let mut parser = Parser {
        tokens,
        pos: start + 3,
    };
    match parser.value()? {
        Value::Array(rows) => Ok(rows),
        _ => Err(format!(
            "line {line}: test.each table rows `{name}` are not an array"
        )),
    }
}

/// The test titles Jest (jest-each 29, array tables) gives the rows of a
/// `test.each` table.
fn each_titles(title: &str, rows: &[Value], line: usize) -> Result<Vec<String>, String> {
    let has_placeholder = title.replace("%%", "").contains('%');
    let all_arrays = rows.iter().all(|row| matches!(row, Value::Array(_)));
    let all_objects = rows
        .iter()
        .all(|row| matches!(row, Value::Array(_) | Value::Object(_)));
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            if !has_placeholder && !all_arrays && all_objects {
                interpolate_variables(title, row, line)
            } else {
                let arguments = match row {
                    Value::Array(items) if all_arrays => items.as_slice(),
                    other => std::slice::from_ref(other),
                };
                printf_title(title, arguments, index, line)
            }
        })
        .collect()
}

/// `$key` in the title becomes `String(row.key)`.
fn interpolate_variables(title: &str, row: &Value, line: usize) -> Result<String, String> {
    let Value::Object(entries) = row else {
        return Err(format!("line {line}: unsupported test.each row"));
    };
    let mut out = String::new();
    let mut rest = title;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let len = after
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let key = &after[..len];
        if after[len..].starts_with('.') {
            return Err(format!(
                "line {line}: unsupported test.each keypath after `${key}`"
            ));
        }
        if let Some((_, value)) = entries.iter().find(|(k, _)| k == key) {
            out.push_str(&value.primitive_text().ok_or_else(|| {
                format!("line {line}: unsupported nested test.each value for `${key}`")
            })?);
        } else {
            out.push('$');
            out.push_str(key);
        }
        rest = &after[len..];
    }
    out.push_str(rest);
    Ok(out.replace("%%", "%"))
}

/// `%#` becomes the row index and each `%s` the next argument, as
/// `util.format` renders it; `%%` is a literal `%`.
fn printf_title(
    title: &str,
    arguments: &[Value],
    index: usize,
    line: usize,
) -> Result<String, String> {
    let mut out = String::new();
    let mut arguments = arguments.iter();
    let mut chars = title.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('%') | None => out.push('%'),
            Some('#') => out.push_str(&index.to_string()),
            Some('s') => match arguments.next() {
                Some(value) => out.push_str(&format_s(value, line)?),
                None => out.push_str("%s"),
            },
            Some(other) => {
                return Err(format!(
                    "line {line}: unsupported test.each placeholder %{other}"
                ));
            }
        }
    }
    Ok(out)
}

/// `util.format('%s', value)` for the values the tables use.
fn format_s(value: &Value, line: usize) -> Result<String, String> {
    match value {
        Value::Object(entries) if entries.is_empty() => Ok("{}".to_owned()),
        Value::Object(entries) => {
            let mut parts = Vec::new();
            for (key, value) in entries {
                let text = value.inspect_primitive().ok_or_else(|| {
                    format!("line {line}: unsupported nested test.each value for `{key}`")
                })?;
                let plain = key
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '$');
                parts.push(if plain {
                    format!("{key}: {text}")
                } else {
                    format!("'{key}': {text}")
                });
            }
            let text = format!("{{ {} }}", parts.join(", "));
            // util.inspect breaks longer objects over several lines.
            if text.len() > 60 {
                return Err(format!(
                    "line {line}: test.each row too long to name: {text}"
                ));
            }
            Ok(text)
        }
        Value::Array(_) => Err(format!("line {line}: unsupported nested test.each value")),
        primitive => Ok(primitive.primitive_text().unwrap_or_default()),
    }
}

/// The test cases of one test file, in source order.
fn cases_of(source: &str) -> Result<Vec<Case>, String> {
    let tokens = tokenize(source)?;
    let mut cases = Vec::new();
    // Open brackets; true for the parenthesis of a describe call.
    let mut open: Vec<(char, bool)> = Vec::new();
    let mut describes: Vec<String> = Vec::new();
    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
    };
    while let Some(token) = parser.token(0).cloned() {
        let line = parser.line();
        let after_dot = parser.pos > 0 && tokens[parser.pos - 1].token == Token::Punct('.');
        match token {
            Token::Punct(c @ ('(' | '[' | '{')) => open.push((c, false)),
            Token::Punct(c @ (')' | ']' | '}')) => {
                let expected = match c {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                match open.pop() {
                    Some((opened, describe)) if opened == expected => {
                        if describe {
                            describes.pop();
                        }
                    }
                    _ => return Err(format!("line {line}: unbalanced `{c}`")),
                }
            }
            Token::Ident(name)
                if !after_dot && ["describe", "test", "it"].contains(&name.as_str()) =>
            {
                match parser.token(1) {
                    Some(Token::Punct('.')) => {
                        let method = match parser.token(2) {
                            Some(Token::Ident(method)) => method.clone(),
                            _ => String::new(),
                        };
                        if name == "describe" || method != "each" {
                            return Err(format!("line {line}: unsupported {name}.{method}"));
                        }
                        parser.pos += 3;
                        parser.expect('(', "after test.each")?;
                        let rows = match parser.token(0).cloned() {
                            Some(Token::Ident(table)) => {
                                parser.pos += 1;
                                named_table(&tokens, &table, line)?
                            }
                            _ => match parser.value()? {
                                Value::Array(rows) => rows,
                                _ => {
                                    return Err(format!(
                                        "line {line}: test.each table rows are not an array"
                                    ));
                                }
                            },
                        };
                        parser.expect(')', "after the test.each table")?;
                        let Some(Token::Punct('(')) = parser.token(0) else {
                            return Err(format!("line {line}: expected the test.each title"));
                        };
                        let title = call_title(&parser, line)?;
                        for title in each_titles(&title, &rows, line)? {
                            cases.push(Case {
                                describes: describes.clone(),
                                title,
                            });
                        }
                        // The title's parenthesis is opened on the next turn.
                        continue;
                    }
                    Some(Token::Punct('(')) => {
                        parser.pos += 1;
                        let title = call_title(&parser, line)?;
                        if name == "describe" {
                            open.push(('(', true));
                            describes.push(title);
                        } else {
                            open.push(('(', false));
                            cases.push(Case {
                                describes: describes.clone(),
                                title,
                            });
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        parser.pos += 1;
    }
    if let Some((c, _)) = open.last() {
        return Err(format!("unbalanced `{c}` at the end of the file"));
    }
    Ok(cases)
}

/// The title of a call whose `(` is the parser's current token: a string
/// literal followed by a comma.
fn call_title(parser: &Parser<'_>, line: usize) -> Result<String, String> {
    match (parser.token(1), parser.token(2)) {
        (Some(Token::Str(title)), Some(Token::Punct(','))) => Ok(title.clone()),
        _ => Err(format!("line {line}: the title is not a string literal")),
    }
}

/// Key of a test file in `TRACEABILITY.md`, from its path relative to the
/// reference root.
fn test_key(path: &str) -> &str {
    path.strip_prefix(UNIT_DIR).unwrap_or(path)
}

/// Every test file of the reference with its cases, keyed by [`test_key`].
fn reference_test_cases(reference: &Path) -> Result<BTreeMap<String, Vec<Case>>, String> {
    let mut files = vec!["scheduler/test.js".to_owned()];
    collect_test_files(&reference.join("__tests__"), "__tests__", &mut files)?;
    let mut cases = BTreeMap::new();
    for file in files {
        let path = reference.join(&file);
        let source =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let found = cases_of(&source).map_err(|e| format!("{}: {e}", path.display()))?;
        cases.insert(test_key(&file).to_owned(), found);
    }
    Ok(cases)
}

fn collect_test_files(dir: &Path, prefix: &str, files: &mut Vec<String>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{}: name is not UTF-8", path.display()))?;
        let relative = format!("{prefix}/{name}");
        if path.is_dir() {
            collect_test_files(&path, &relative, files)?;
        } else if name.ends_with(".test.js") {
            files.push(relative);
        }
    }
    Ok(())
}

/// Whether a mapping (scenario ids or note) leaves the row incomplete: one of
/// its `; `-separated items is `deferred: …` or `pending: …`. Scenario ids
/// that merely contain such a word (`team_pending_pass`) do not count.
fn incomplete(text: &str) -> bool {
    text.split("; ").any(|item| {
        let item = item.trim_start();
        item.starts_with("deferred:") || item.starts_with("pending:")
    })
}

/// The scenario ids of `harness/scenarios`, to resolve the ids a row names.
struct Scenarios {
    ids: BTreeSet<String>,
    /// First path segments of the ids (`actions`, `validators`, …).
    areas: BTreeSet<String>,
}

impl Scenarios {
    fn new(ids: impl IntoIterator<Item = String>) -> Self {
        let ids: BTreeSet<String> = ids.into_iter().collect();
        let areas = ids
            .iter()
            .filter_map(|id| id.split_once('/'))
            .map(|(area, _)| area.to_owned())
            .collect();
        Self { ids, areas }
    }

    /// The scenario references in `text`: words of the form `<area>/<name>`
    /// whose first segment is a scenario area. A reference resolves when it
    /// is a scenario id or a directory of scenarios (also written `<dir>/*`).
    /// Returns how many resolve and the ones that resolve to nothing. Words with other characters (`lib/x.js`, `and/or`)
    /// are prose, not references.
    fn resolve<'a>(&self, text: &'a str) -> (usize, Vec<&'a str>) {
        let mut resolved = 0;
        let mut missing = Vec::new();
        for word in text.split_whitespace() {
            let word = word
                .trim_start_matches(['(', '[', '`', '"', '\''])
                .trim_end_matches([')', ']', ',', ';', ':', '.', '`', '"', '\'']);
            let Some((area, _)) = word.split_once('/') else {
                continue;
            };
            let (path, glob) = match word.strip_suffix("/*") {
                Some(dir) => (dir, true),
                None => (word, false),
            };
            let id_shaped = path.split('/').all(|part| {
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            });
            if !id_shaped || !self.areas.contains(area) {
                continue;
            }
            let dir = format!("{path}/");
            let is_dir = self
                .ids
                .range(dir.clone()..)
                .next()
                .is_some_and(|id| id.starts_with(&dir));
            let exists = is_dir || (!glob && self.ids.contains(path));
            if exists {
                resolved += 1;
            } else {
                missing.push(word);
            }
        }
        (resolved, missing)
    }
}

/// Problems of the scenario references of a row at `at`: ids that do not
/// exist, and a row that names no scenario although `names_reason` is false.
fn reference_problems(
    scenarios: &Scenarios,
    at: &str,
    ids: &str,
    note: &str,
    names_reason: bool,
) -> Vec<String> {
    let (resolved, mut missing) = scenarios.resolve(ids);
    missing.extend(scenarios.resolve(note).1);
    let mut problems: Vec<String> = missing
        .into_iter()
        .map(|id| format!("{at}: no scenario {id}"))
        .collect();
    if resolved == 0 && !names_reason {
        problems.push(format!(
            "{at}: names no scenario and gives no accepted reason"
        ));
    }
    problems
}

/// Problems of `TRACEABILITY.md` against the reference's test cases and
/// scenarios.
fn traceability_problems(
    cases: &BTreeMap<String, Vec<Case>>,
    scenarios: &Scenarios,
    markdown: &str,
) -> Vec<String> {
    let mut problems = Vec::new();
    let mut matched: BTreeMap<&str, Vec<bool>> = cases
        .iter()
        .map(|(file, cases)| (file.as_str(), vec![false; cases.len()]))
        .collect();
    for (index, line) in markdown.lines().enumerate() {
        let Some(row) = line.strip_prefix("| ") else {
            continue;
        };
        let Some((key, mapping)) = row.split_once(" | ") else {
            continue;
        };
        if key == "JS test" {
            continue;
        }
        let at = format!("{TRACEABILITY}:{}: {key}", index + 1);
        let mapping = mapping.trim_end().trim_end_matches('|').trim_end();
        if incomplete(mapping) {
            problems.push(format!("{at}: {mapping}"));
        } else {
            let names_reason = TRACEABILITY_REASONS
                .iter()
                .any(|reason| mapping.starts_with(reason));
            problems.extend(reference_problems(
                scenarios,
                &at,
                mapping,
                "",
                names_reason,
            ));
        }
        if key.starts_with(NO_JS_TEST) {
            continue;
        }
        let Some((file, name)) = key.split_once("::") else {
            problems.push(format!("{at}: expected `<test file>::<test name>`"));
            continue;
        };
        let (Some(file_cases), Some(done)) = (cases.get(file), matched.get_mut(file)) else {
            problems.push(format!("{at}: no such JS test"));
            continue;
        };
        let open: Vec<usize> = (0..file_cases.len())
            .filter(|&i| !done[i] && file_cases[i].answers_to(name))
            .collect();
        let exact = open
            .iter()
            .copied()
            .find(|&i| file_cases[i].full_name() == name);
        let full_names: BTreeSet<String> =
            open.iter().map(|&i| file_cases[i].full_name()).collect();
        match (exact, open.first()) {
            (Some(i), _) => done[i] = true,
            (None, Some(&i)) if full_names.len() == 1 => done[i] = true,
            (None, Some(_)) => problems.push(format!(
                "{at}: ambiguous ({}); name the describe titles",
                full_names.into_iter().collect::<Vec<_>>().join(", ")
            )),
            (None, None) if file_cases.iter().any(|case| case.answers_to(name)) => {
                problems.push(format!("{at}: a second row for the same JS test"));
            }
            (None, None) => problems.push(format!("{at}: no such JS test")),
        }
    }
    for (file, file_cases) in cases {
        for (case, done) in file_cases.iter().zip(&matched[file.as_str()]) {
            if !done {
                problems.push(format!("no row for JS test {file}::{}", case.full_name()));
            }
        }
    }
    problems
}

/// The `docs/`-relative paths of the reference's `.rst` pages.
fn reference_doc_pages(
    docs: &Path,
    prefix: &str,
    pages: &mut BTreeSet<String>,
) -> Result<(), String> {
    let entries = std::fs::read_dir(docs).map_err(|e| format!("{}: {e}", docs.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|e| format!("{}: {e}", docs.display()))?
            .path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{}: name is not UTF-8", path.display()))?;
        let relative = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        if path.is_dir() {
            reference_doc_pages(&path, &relative, pages)?;
        } else if path.extension().is_some_and(|e| e == "rst") {
            pages.insert(relative);
        }
    }
    Ok(())
}

/// Problems of `doc-coverage.md` against the reference's doc pages: a row is
/// `<page>#<part> | <scenario ids> | <note>`, its page resolved in the
/// directories of the section it is in, its scenario ids resolved against
/// `scenarios`.
fn doc_coverage_problems(
    pages: &BTreeSet<String>,
    scenarios: &Scenarios,
    markdown: &str,
) -> Vec<String> {
    let mut problems = Vec::new();
    let mut covered = BTreeSet::new();
    let mut section: Option<&[&str]> = None;
    for (index, line) in markdown.lines().enumerate() {
        let at = format!("{DOC_COVERAGE}:{}", index + 1);
        if line.starts_with("# ") {
            section = DOC_SECTIONS
                .iter()
                .find(|(heading, _)| *heading == line)
                .map(|(_, dirs)| *dirs);
            if section.is_none() {
                problems.push(format!("{at}: unknown section `{line}`"));
            }
            continue;
        }
        let Some((target, mapping)) = line.split_once(" | ") else {
            continue;
        };
        let Some((page, _)) = target.split_once('#') else {
            continue;
        };
        if page.is_empty() || target.contains(char::is_whitespace) {
            continue;
        }
        let at = format!("{at}: {target}");
        let Some(dirs) = section else {
            problems.push(format!("{at}: outside a coverage section"));
            continue;
        };
        let found = dirs.iter().map(|dir| {
            if dir.is_empty() {
                format!("{page}.rst")
            } else {
                format!("{dir}/{page}.rst")
            }
        });
        if let Some(path) = found.into_iter().find(|path| pages.contains(path)) {
            covered.insert(path);
        } else {
            let dirs: Vec<String> = dirs.iter().map(|dir| format!("{dir}/")).collect();
            problems.push(format!("{at}: no such page in {}", dirs.join(", ")));
        }
        let mapping = mapping.trim_end();
        let (ids, note) = mapping.split_once(" | ").unwrap_or((mapping, ""));
        if ids == "none" || incomplete(ids) || incomplete(note) {
            problems.push(format!("{at}: {mapping}"));
        } else {
            let names_reason = DOC_REASONS.contains(&ids);
            problems.extend(reference_problems(scenarios, &at, ids, note, names_reason));
        }
    }
    for page in pages.difference(&covered) {
        problems.push(format!("no row for docs/{page}"));
    }
    problems
}

fn check(root: &Path) -> Result<Vec<String>, String> {
    let reference = root.join(REFERENCE_DIR);
    let cases = reference_test_cases(&reference)?;
    let mut pages = BTreeSet::new();
    reference_doc_pages(&reference.join("docs"), "", &mut pages)?;
    let scenarios = Scenarios::new(
        harness::scenario::load_all(&root.join(SCENARIOS_DIR))
            .map_err(|e| format!("{SCENARIOS_DIR}: {e}"))?
            .into_iter()
            .map(|scenario| scenario.id),
    );
    let read =
        |file: &str| std::fs::read_to_string(root.join(file)).map_err(|e| format!("{file}: {e}"));
    eprintln!(
        "xtask traceability: {} JS test cases in {} files, {} doc pages",
        cases.values().map(Vec::len).sum::<usize>(),
        cases.len(),
        pages.len()
    );
    let mut problems = traceability_problems(&cases, &scenarios, &read(TRACEABILITY)?);
    problems.extend(doc_coverage_problems(
        &pages,
        &scenarios,
        &read(DOC_COVERAGE)?,
    ));
    Ok(problems)
}

/// Runs `cargo xtask traceability` from the workspace `root`.
pub fn run(root: &Path) -> ExitCode {
    match check(root) {
        Ok(problems) if problems.is_empty() => {
            eprintln!("xtask traceability: every JS test case and doc page is mapped");
            ExitCode::SUCCESS
        }
        Ok(problems) => {
            let mut message = String::new();
            for problem in &problems {
                let _ = writeln!(message, "  {problem}");
            }
            eprintln!(
                "xtask traceability: {} problems:\n{message}",
                problems.len()
            );
            ExitCode::FAILURE
        }
        Err(message) => {
            eprintln!("xtask traceability: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(source: &str) -> Vec<String> {
        cases_of(source)
            .unwrap()
            .iter()
            .map(Case::full_name)
            .collect()
    }

    #[test]
    fn tests_are_named_with_their_describe_titles() {
        let source = "
describe('outer', () => {
  test('a', () => {})
  describe(\"inner\", () => {
    it('b', async () => { expect(x).toBe(1) })
  })
  test('c', () => {})
})
test('top', () => {})
";
        assert_eq!(
            titles(source),
            ["outer a", "outer inner b", "outer c", "top"]
        );
    }

    #[test]
    fn strings_comments_regexes_and_templates_hide_test_calls() {
        let source = r#"
// test('in a line comment', () => {})
/* describe('in a block comment', () => { test('x', () => {}) }) */
const s = "test('in a string', () => {})"
const r = /test\('in a regex' [)}]/g
const t = `test('in a template ${ "}" + `nested ${1}` } ', () => {})`
if (/x/.test('not a case')) {}
test('real', () => { const d = a / b / c })
"#;
        assert_eq!(titles(source), ["real"]);
    }

    #[test]
    fn titles_keep_escapes_decoded() {
        assert_eq!(
            titles(r"test('it\'s \u0041 \\ tab\t', () => {})"),
            ["it's A \\ tab\t"]
        );
    }

    #[test]
    fn each_row_of_a_printf_table_is_a_case() {
        let source = "
test.each([
  undefined,
  'pull_request',
])('called for %s events', async (eventName) => {})
describe('meta', () => {
  test.each([
    { draft: true, projects: false },
    { draft: false, projects: 'x' },
  ])('will set %s correctly', async () => {})
})
test.each([[1, 'a'], [2, 'b']])('%s and %s at %#', () => {})
";
        assert_eq!(
            titles(source),
            [
                "called for undefined events",
                "called for pull_request events",
                "meta will set { draft: true, projects: false } correctly",
                "meta will set { draft: false, projects: 'x' } correctly",
                "1 and a at 0",
                "2 and b at 1",
            ]
        );
    }

    #[test]
    fn object_rows_fill_dollar_variables_from_a_named_table() {
        let source = "
describe('annotations', () => {
  const tests = [
    { name: 'first works', message: 'm' },
    { name: '50% done', message: 'n' },
  ]
  test.each(tests)('$name', async ({ message }) => {})
})
";
        assert_eq!(
            titles(source),
            ["annotations first works", "annotations 50% done"]
        );
    }

    #[test]
    fn unsupported_call_forms_are_errors_with_their_line() {
        for (source, problem) in [
            ("\ntest.skip('x', () => {})", "test.skip"),
            ("\ndescribe.each([1])('x %s', () => {})", "describe.each"),
            ("\ntest(name, () => {})", "title"),
            ("\ntest.each(rows)('x %s', () => {})", "table rows"),
            ("\ntest.each([fn()])('x %s', () => {})", "table value"),
            ("\ntest.each([1])('x %p', () => {})", "%p"),
            ("\ntest.each([{ a: { b: 1 } }])('x %s', () => {})", "nested"),
            (
                "\ntest.each([{ a: { b: 1 } }])('x $a.b', () => {})",
                "keypath",
            ),
        ] {
            let error = cases_of(source).unwrap_err();
            assert!(error.contains(problem), "{source}: {error}");
            assert!(error.contains("line 2"), "{source}: {error}");
        }
        assert!(
            cases_of("test('x', () => {")
                .unwrap_err()
                .contains("unbalanced")
        );
        assert!(cases_of("test('x)").unwrap_err().contains("unterminated"));
    }

    fn reference_cases() -> BTreeMap<String, Vec<Case>> {
        let mut cases = BTreeMap::new();
        cases.insert(
            "a.test.js".to_owned(),
            cases_of("describe('d', () => { test('x', f); test('y', f) }); test('x', f); test('dup', f); test('dup', f)").unwrap(),
        );
        cases.insert(
            "b.test.js".to_owned(),
            cases_of("describe('e', () => { describe('f', () => { test('z', f) }) })").unwrap(),
        );
        cases
    }

    /// The scenarios the test tables name.
    fn scenarios() -> Scenarios {
        Scenarios::new(
            [
                "s/one",
                "s/two",
                "s/three",
                "s/four",
                "s/five",
                "s/six",
                "s/seven",
                "s/a",
                "s/b",
                "s/c",
                "s/x",
                "s/y",
                "s/team_pending_pass",
                "s/team_pending_membership_fail",
                "s/deep/z",
                "v/a",
                "v/b",
                "f/b",
                "o/a",
            ]
            .map(str::to_owned),
        )
    }

    fn table(rows: &str) -> String {
        format!(
            "# Traceability\n\nprose | with a bar\n\n| JS test | Scenario ids / not observable |\n|---|---|\n{rows}"
        )
    }

    #[test]
    fn rows_may_name_a_case_by_title_or_with_its_innermost_describes() {
        let rows = table(
            "| a.test.js::d x | s/one |\n| a.test.js::x | s/two |\n| a.test.js::y | s/three |\n\
             | a.test.js::dup | s/four |\n| a.test.js::dup | s/five |\n| b.test.js::f z | s/six |\n\
             | (no JS test) lib/x.js | s/seven |\n",
        );
        assert_eq!(
            traceability_problems(&reference_cases(), &scenarios(), &rows),
            Vec::<String>::new()
        );
    }

    #[test]
    fn missing_unknown_duplicate_and_ambiguous_rows_are_problems() {
        let rows = table(
            "| a.test.js::y | s/one |\n| a.test.js::y | s/two |\n| a.test.js::nope | s/three |\n\
             | c.test.js::x | s/four |\n| a.test.js::dup | s/five |\n| b.test.js::e f z | s/six |\n\
             | b.test.js::z | s/seven |\n",
        );
        assert_eq!(
            traceability_problems(&reference_cases(), &scenarios(), &rows),
            [
                "TRACEABILITY.md:8: a.test.js::y: a second row for the same JS test",
                "TRACEABILITY.md:9: a.test.js::nope: no such JS test",
                "TRACEABILITY.md:10: c.test.js::x: no such JS test",
                "TRACEABILITY.md:13: b.test.js::z: a second row for the same JS test",
                "no row for JS test a.test.js::d x",
                "no row for JS test a.test.js::x",
                "no row for JS test a.test.js::dup",
            ]
        );
        let ambiguous = table("| a.test.js::x | s/one |\n");
        let mut cases = reference_cases();
        cases.insert(
            "a.test.js".to_owned(),
            cases_of(
                "describe('d', () => { test('x', f) }); describe('e', () => { test('x', f) })",
            )
            .unwrap(),
        );
        assert_eq!(
            traceability_problems(&cases, &scenarios(), &ambiguous)[0],
            "TRACEABILITY.md:7: a.test.js::x: ambiguous (d x, e x); name the describe titles"
        );
    }

    #[test]
    fn exact_full_name_wins_over_a_describe_suffix() {
        let mut cases = BTreeMap::new();
        cases.insert(
            "a.test.js".to_owned(),
            cases_of("describe('d', () => { test('x', f) }); test('x', f)").unwrap(),
        );
        let rows = table("| a.test.js::x | s/one |\n| a.test.js::d x | s/two |\n");
        assert_eq!(
            traceability_problems(&cases, &scenarios(), &rows),
            Vec::<String>::new()
        );
    }

    #[test]
    fn deferred_and_pending_rows_are_incomplete() {
        let rows = table(
            "| a.test.js::d x | deferred: later — Task 99 |\n| a.test.js::d y | pending: decision |\n\
             | a.test.js::x | s/team_pending_pass; s/y pending: mid-item |\n| a.test.js::dup | s/a |\n\
             | a.test.js::dup | s/b; deferred: the rest — Task 99 |\n| b.test.js::z | s/c |\n",
        );
        assert_eq!(
            traceability_problems(&reference_cases(), &scenarios(), &rows),
            [
                "TRACEABILITY.md:7: a.test.js::d x: deferred: later — Task 99",
                "TRACEABILITY.md:8: a.test.js::d y: pending: decision",
                "TRACEABILITY.md:11: a.test.js::dup: s/b; deferred: the rest — Task 99",
            ]
        );
    }

    #[test]
    fn mapped_scenarios_must_exist() {
        let rows = table(
            "| a.test.js::d x | s/one, s/gone |\n| a.test.js::d y | s/two (see s/renamed, lib/x.js and/or s/deep) |\n\
             | a.test.js::x | s/* |\n| a.test.js::dup | s/deep/* |\n| a.test.js::dup | nope/* is not an area, s/missing/* is |\n\
             | b.test.js::f z | not observable: unlike s/vanished |\n",
        );
        assert_eq!(
            traceability_problems(&reference_cases(), &scenarios(), &rows),
            [
                "TRACEABILITY.md:7: a.test.js::d x: no scenario s/gone",
                "TRACEABILITY.md:8: a.test.js::d y: no scenario s/renamed",
                "TRACEABILITY.md:11: a.test.js::dup: no scenario s/missing/*",
                "TRACEABILITY.md:11: a.test.js::dup: names no scenario and gives no accepted reason",
                "TRACEABILITY.md:12: b.test.js::f z: no scenario s/vanished",
            ]
        );
    }

    #[test]
    fn a_row_names_a_scenario_or_an_accepted_reason() {
        let rows = table(
            "| a.test.js::d x |  |\n| a.test.js::d y | covered elsewhere |\n\
             | a.test.js::x | not observable: internal |\n| a.test.js::dup | unreachable through the app: no config |\n\
             | a.test.js::dup | s/gone |\n| b.test.js::f z | not observable |\n",
        );
        assert_eq!(
            traceability_problems(&reference_cases(), &scenarios(), &rows),
            [
                "TRACEABILITY.md:7: a.test.js::d x: names no scenario and gives no accepted reason",
                "TRACEABILITY.md:8: a.test.js::d y: names no scenario and gives no accepted reason",
                "TRACEABILITY.md:11: a.test.js::dup: no scenario s/gone",
                "TRACEABILITY.md:11: a.test.js::dup: names no scenario and gives no accepted reason",
                "TRACEABILITY.md:12: b.test.js::f z: names no scenario and gives no accepted reason",
            ]
        );
    }

    #[test]
    fn doc_rows_name_existing_scenarios_or_an_accepted_reason() {
        let markdown = "# Root documentation coverage\n\
            usage#a | s/x, s/gone | see s/deep and s/old\n\
            usage#b | not behavioural | a link\n\
            usage#c | not observable | internal\n\
            usage#d | covered elsewhere | \n\
            usage#e |  | \n";
        assert_eq!(
            doc_coverage_problems(&pages(&["usage.rst"]), &scenarios(), markdown),
            [
                "docs/migration/doc-coverage.md:2: usage#a: no scenario s/gone",
                "docs/migration/doc-coverage.md:2: usage#a: no scenario s/old",
                "docs/migration/doc-coverage.md:5: usage#d: names no scenario and gives no accepted reason",
                "docs/migration/doc-coverage.md:6: usage#e: names no scenario and gives no accepted reason",
            ]
        );
    }

    #[test]
    fn unit_tests_are_keyed_below_the_unit_directory_and_others_from_the_root() {
        assert_eq!(
            test_key("__tests__/unit/actions/a.test.js"),
            "actions/a.test.js"
        );
        assert_eq!(
            test_key("__tests__/e2e/smoke.test.js"),
            "__tests__/e2e/smoke.test.js"
        );
        assert_eq!(test_key("scheduler/test.js"), "scheduler/test.js");
    }

    fn pages(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|p| (*p).to_owned()).collect()
    }

    #[test]
    fn every_page_needs_a_row_in_the_section_of_its_directory() {
        let markdown = "intro | not a row\n# Validator documentation coverage\n\nage#example | v/a | \nauthor#team | v/b | note\n\
             # Action and filter documentation coverage\nauthor#team | f/b | \n\
             # Root documentation coverage\n## usage.rst\nusage#install | not behavioural | a link\n## Page index\nusage.rst | 1 | \n";
        let all = pages(&[
            "validators/age.rst",
            "validators/author.rst",
            "filters/author.rst",
            "usage.rst",
        ]);
        assert_eq!(
            doc_coverage_problems(&all, &scenarios(), markdown),
            Vec::<String>::new()
        );
        let more = pages(&[
            "validators/age.rst",
            "validators/author.rst",
            "filters/author.rst",
            "usage.rst",
            "options/max.rst",
            "filters/payload.rst",
        ]);
        assert_eq!(
            doc_coverage_problems(&more, &scenarios(), markdown),
            [
                "no row for docs/filters/payload.rst",
                "no row for docs/options/max.rst"
            ]
        );
    }

    #[test]
    fn rows_of_unknown_pages_or_outside_a_section_are_problems() {
        let markdown = "max#x | o/a | \n# Option and operator documentation coverage\nmax#x | o/a | \nage#y | v/a | \n# Other coverage\n";
        assert_eq!(
            doc_coverage_problems(&pages(&["options/max.rst"]), &scenarios(), markdown),
            [
                "docs/migration/doc-coverage.md:1: max#x: outside a coverage section",
                "docs/migration/doc-coverage.md:4: age#y: no such page in options/, operators/",
                "docs/migration/doc-coverage.md:5: unknown section `# Other coverage`",
            ]
        );
    }

    #[test]
    fn pending_deferred_and_scenario_less_doc_rows_are_incomplete() {
        let markdown = "# Root documentation coverage\n\
            usage#a | none | pending design decision (x): y\n\
            usage#b | deferred: later | \n\
            usage#c | s/team_pending_membership_fail | changelog pending-checks\n\
            usage#d | not behavioural | a link\n\
            usage#e | s/x | covered in part; pending: the rest\n";
        assert_eq!(
            doc_coverage_problems(&pages(&["usage.rst"]), &scenarios(), markdown),
            [
                "docs/migration/doc-coverage.md:2: usage#a: none | pending design decision (x): y",
                "docs/migration/doc-coverage.md:3: usage#b: deferred: later |",
                "docs/migration/doc-coverage.md:6: usage#e: s/x | covered in part; pending: the rest",
            ]
        );
    }

    #[test]
    fn pinned_reference_has_the_cases_jest_runs() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let cases = reference_test_cases(&root.join(REFERENCE_DIR)).unwrap();
        assert_eq!(cases.values().map(Vec::len).sum::<usize>(), 643);
        assert_eq!(cases.len(), 69);
        let mut pages = BTreeSet::new();
        reference_doc_pages(&root.join(REFERENCE_DIR).join("docs"), "", &mut pages).unwrap();
        assert_eq!(pages.len(), 52);
        let names =
            |file: &str| -> Vec<String> { cases[file].iter().map(Case::full_name).collect() };
        assert!(names("validators/stale.test.js").contains(
            &"metadata queries will set { draft: false, milestones: true, projects: false } correctly".to_owned()
        ));
        assert!(names("actions/lib/searchAndReplaceSpecialAnnotation.test.js").contains(
            &"searchAndReplaceSpecialAnnotations @@annotation is replaced, prepending @ remains".to_owned()
        ));
        assert!(
            names("actions/close.test.js")
                .contains(&"check that close is called for undefined events".to_owned())
        );
        assert!(
            names("__tests__/e2e/smoke.test.js")
                .contains(&"smoke tests that mergeable run properly for an PR".to_owned())
        );
    }
}
