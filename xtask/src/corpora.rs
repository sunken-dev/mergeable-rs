//! `cargo xtask corpora`: evaluates the library differential corpora with the
//! JS reference's libraries and keeps their results.
//!
//! Each library under `harness/corpora/<library>/` has hand-maintained inputs
//! (`cases.yml`) and the JS outputs generated from them (`js-results.jsonl`,
//! one `{"id", "input", "output"}` object per line, in case order).
//! `harness/corpora/js-eval.cjs` computes the outputs inside the JS SUT image
//! (Node 20 and the reference's exact library versions), without network and
//! with the clock frozen at [`DEFAULT_NOW`] in time zone UTC.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use harness::docker::{JS_SUT_IMAGE, LABEL, run_id};
use harness::run::DEFAULT_NOW;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::coverage::docker;

/// Corpora directory, relative to the workspace root.
const CORPORA_DIR: &str = "harness/corpora";
/// Inputs of one library.
const CASES: &str = "cases.yml";
/// JS outputs of one library.
const RESULTS: &str = "js-results.jsonl";
/// Evaluation script, in [`CORPORA_DIR`].
const JS_EVAL: &str = "js-eval.cjs";
/// Evaluation input file (`{library: [case input, ...]}`).
const INPUT: &str = "input.json";
/// Directory of the evaluation container that receives [`JS_EVAL`] and [`INPUT`].
const CONTAINER_DIR: &str = "/corpora";

/// Options of `cargo xtask corpora`.
#[derive(clap::Args)]
pub struct Args {
    /// Write nothing; fail when a `js-results.jsonl` differs from a fresh evaluation.
    #[arg(long)]
    check: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Library {
    Regex,
    Yaml,
    /// The YAML cases through the js-yaml 4 of `@probot/octokit-plugin-config`.
    YamlProbot,
    Glob,
    Handlebars,
    Dates,
}

impl Library {
    const ALL: [Library; 6] = [
        Library::Regex,
        Library::Yaml,
        Library::YamlProbot,
        Library::Glob,
        Library::Handlebars,
        Library::Dates,
    ];

    fn name(self) -> &'static str {
        match self {
            Library::Regex => "regex",
            Library::Yaml => "yaml",
            Library::YamlProbot => "yaml-probot",
            Library::Glob => "glob",
            Library::Handlebars => "handlebars",
            Library::Dates => "dates",
        }
    }

    /// The library whose `cases.yml` this one evaluates.
    fn cases_from(self) -> Library {
        match self {
            Library::YamlProbot => Library::Yaml,
            other => other,
        }
    }
}

/// `new RegExp(pattern, flags).exec(input)`.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RegexCase {
    id: String,
    pattern: String,
    flags: String,
    input: String,
}

/// `yaml.safeLoad(source)`.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct YamlCase {
    id: String,
    source: String,
}

/// `minimatch(path, pattern, options)`.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct GlobCase {
    id: String,
    pattern: String,
    path: String,
    #[serde(default)]
    options: GlobOptions,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct GlobOptions {
    #[serde(default)]
    dot: bool,
}

/// `handlebars.compile(template)(context)` with mergeable's helpers.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct HandlebarsCase {
    id: String,
    template: String,
    context: Value,
}

/// One of the date computations of mergeable, chosen by the fields present:
/// - `input` (any JSON value, `null` included): the `formatDate` helper;
/// - `a`, `b`: the days from `b` to `a` as the `age` validator computes them;
/// - `time_zone` (any JSON value), optional `now`: weekday and hour of the
///   `stale` validator's `time_constraint` (the frozen clock unless `now`);
/// - `days` (any JSON value): the `stale` validator's `updated:<` cutoff.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DatesCase {
    id: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    input: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    a: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    b: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    time_zone: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    now: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    days: Option<Value>,
}

/// Deserializes a field that is present (even as `null`) to `Some`.
fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

impl DatesCase {
    fn shape_problem(&self) -> Option<String> {
        let fields = [
            self.input.is_some(),
            self.a.is_some(),
            self.b.is_some(),
            self.time_zone.is_some(),
            self.now.is_some(),
            self.days.is_some(),
        ];
        match fields {
            [true, false, false, false, false, false]
            | [false, true, true, false, false, false]
            | [false, false, false, true, _, false]
            | [false, false, false, false, false, true] => None,
            _ => Some(format!(
                "case {}: needs exactly one of `input`, `a` with `b`, `time_zone` (with optional `now`) or `days`",
                self.id
            )),
        }
    }
}

/// One case: its id and the input handed to `js-eval.cjs`.
#[derive(Debug)]
struct Case {
    id: String,
    input: Value,
}

/// Parses a library's `cases.yml` (a sequence of cases with unique `id`s).
fn load_cases(library: Library, yaml: &str) -> Result<Vec<Case>, String> {
    match library {
        Library::Regex => parse_cases::<RegexCase>(yaml, |_| None),
        Library::Yaml | Library::YamlProbot => parse_cases::<YamlCase>(yaml, |_| None),
        Library::Glob => parse_cases::<GlobCase>(yaml, |_| None),
        Library::Handlebars => parse_cases::<HandlebarsCase>(yaml, |_| None),
        Library::Dates => parse_cases(yaml, DatesCase::shape_problem),
    }
}

/// Parses cases of type `T`; `problem` names what makes a case invalid beyond its type.
fn parse_cases<T: DeserializeOwned + Serialize>(
    yaml: &str,
    problem: fn(&T) -> Option<String>,
) -> Result<Vec<Case>, String> {
    let typed: Vec<T> = serde_saphyr::from_str(yaml).map_err(|e| e.to_string())?;
    let mut seen = BTreeSet::new();
    typed
        .iter()
        .map(|case| {
            if let Some(problem) = problem(case) {
                return Err(problem);
            }
            let Ok(Value::Object(mut input)) = serde_json::to_value(case) else {
                return Err("a case is not a mapping".to_owned());
            };
            let Some(Value::String(id)) = input.remove("id") else {
                return Err("a case has no string id".to_owned());
            };
            if id.is_empty() {
                return Err("empty case id".to_owned());
            }
            if !seen.insert(id.clone()) {
                return Err(format!("duplicate case id '{id}'"));
            }
            Ok(Case {
                id,
                input: Value::Object(input),
            })
        })
        .collect()
}

/// `js-results.jsonl` text: one `{"id", "input", "output"}` line per case,
/// `output` being the JS output (JSON text) as `js-eval.cjs` printed it.
fn render_results(cases: &[Case], outputs: &[String]) -> Result<String, String> {
    if cases.len() != outputs.len() {
        return Err(format!(
            "{} cases but {} outputs",
            cases.len(),
            outputs.len()
        ));
    }
    let mut text = String::new();
    for (case, output) in cases.iter().zip(outputs) {
        serde_json::from_str::<Value>(output)
            .map_err(|e| format!("case {}: output is not JSON ({e}): {output}", case.id))?;
        let _ = writeln!(
            text,
            r#"{{"id":{},"input":{},"output":{output}}}"#,
            Value::String(case.id.clone()),
            case.input
        );
    }
    Ok(text)
}

/// Splits `js-eval.cjs`'s stdout (`{library: [output JSON text, ...]}`).
fn split_outputs(stdout: &str) -> Result<BTreeMap<Library, Vec<String>>, String> {
    let mut all: BTreeMap<String, Vec<String>> = serde_json::from_str(stdout)
        .map_err(|e| format!("js-eval.cjs printed no valid result ({e}): {stdout}"))?;
    let outputs = Library::ALL
        .into_iter()
        .map(|library| {
            all.remove(library.name())
                .map(|outputs| (library, outputs))
                .ok_or_else(|| format!("js-eval.cjs printed no {} results", library.name()))
        })
        .collect::<Result<_, _>>()?;
    match all.keys().next() {
        Some(unknown) => Err(format!(
            "js-eval.cjs printed results of unknown library {unknown}"
        )),
        None => Ok(outputs),
    }
}

/// `js-eval.cjs`'s input: `{library: [case input, ...]}`.
fn evaluation_input(cases: &BTreeMap<Library, Vec<Case>>) -> Value {
    cases
        .iter()
        .map(|(library, cases)| {
            let inputs = cases.iter().map(|case| case.input.clone()).collect();
            (library.name().to_owned(), Value::Array(inputs))
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// Why the results at `path` (`current`, `None` when absent) differ from
/// `fresh`, or `None` when they do not.
fn stale(path: &str, current: Option<&str>, fresh: &str) -> Option<String> {
    let Some(current) = current else {
        return Some(format!("{path} is missing"));
    };
    if current == fresh {
        return None;
    }
    let old = lines_by_id(current);
    let new = lines_by_id(fresh);
    let changed: Vec<&str> = new
        .iter()
        .filter(|(id, line)| old.get(*id).is_some_and(|old| old != *line))
        .map(|(id, _)| *id)
        .collect();
    let added: Vec<&str> = new
        .keys()
        .filter(|id| !old.contains_key(*id))
        .copied()
        .collect();
    let removed: Vec<&str> = old
        .keys()
        .filter(|id| !new.contains_key(*id))
        .copied()
        .collect();
    let parts: Vec<String> = [("changed", changed), ("added", added), ("removed", removed)]
        .into_iter()
        .filter(|(_, ids)| !ids.is_empty())
        .map(|(what, ids)| format!("{what} {}", ids.join(", ")))
        .collect();
    let reason = if parts.is_empty() {
        "order of cases changed".to_owned()
    } else {
        parts.join("; ")
    };
    Some(format!("{path} is out of date: {reason}"))
}

/// Lines of a results text by case id (lines without one are keyed by their text).
fn lines_by_id(text: &str) -> BTreeMap<&str, &str> {
    text.lines()
        .map(|line| (id_of(line).unwrap_or(line), line))
        .collect()
}

fn id_of(line: &str) -> Option<&str> {
    let rest = line.strip_prefix(r#"{"id":""#)?;
    rest.split_once('"').map(|(id, _)| id)
}

/// Removes the evaluation container when dropped.
struct EvalContainer(String);

impl Drop for EvalContainer {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "--force", &self.0])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Removes a staging directory when dropped.
struct StagingDir(PathBuf);

impl Drop for StagingDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs `js-eval.cjs` over `input` in a network-less container of the SUT
/// image and returns its stdout. Files travel by `docker cp` (bind mounts hang
/// on some hosts).
fn evaluate(corpora_dir: &Path, input: &Value) -> Result<String, String> {
    let staging = StagingDir(std::env::temp_dir().join(format!("mh-corpora-{}", run_id())));
    fs::create_dir_all(&staging.0).map_err(|e| format!("{}: {e}", staging.0.display()))?;
    fs::copy(corpora_dir.join(JS_EVAL), staging.0.join(JS_EVAL))
        .map_err(|e| format!("{JS_EVAL}: {e}"))?;
    fs::write(staging.0.join(INPUT), input.to_string()).map_err(|e| format!("{INPUT}: {e}"))?;
    let staging_dir = staging
        .0
        .to_str()
        .ok_or("temporary directory is not UTF-8")?;

    let name = format!("mh-corpora-{}", run_id());
    let now = format!("MERGEABLE_TEST_NOW={DEFAULT_NOW}");
    let script = format!("{CONTAINER_DIR}/{JS_EVAL}");
    let input_file = format!("{CONTAINER_DIR}/{INPUT}");
    docker(&[
        "create",
        "--name",
        &name,
        "--label",
        LABEL,
        "--network",
        "none",
        "--pull",
        "never",
        "--env",
        &now,
        "--env",
        "TZ=UTC",
        "--entrypoint",
        "node",
        JS_SUT_IMAGE,
        "--require",
        "/harness/preload.cjs",
        &script,
        &input_file,
    ])?;
    let container = EvalContainer(name);
    docker(&[
        "cp",
        &format!("{staging_dir}/."),
        &format!("{}:{CONTAINER_DIR}", container.0),
    ])?;
    let output = docker(&["start", "--attach", &container.0])?;
    String::from_utf8(output.stdout).map_err(|e| format!("js-eval.cjs output is not UTF-8: {e}"))
}

/// Evaluates every corpus; writes the results, or with `check` lists the
/// stale ones.
fn corpora(root: &Path, check: bool) -> Result<Vec<String>, String> {
    let dir = root.join(CORPORA_DIR);
    let mut cases = BTreeMap::new();
    for library in Library::ALL {
        let path = dir.join(library.cases_from().name()).join(CASES);
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let loaded = load_cases(library, &text).map_err(|e| format!("{}: {e}", path.display()))?;
        cases.insert(library, loaded);
    }
    let mut outputs = split_outputs(&evaluate(&dir, &evaluation_input(&cases))?)?;
    let mut problems = Vec::new();
    for (library, cases) in &cases {
        let outputs = outputs.remove(library).unwrap_or_default();
        let fresh =
            render_results(cases, &outputs).map_err(|e| format!("{}: {e}", library.name()))?;
        let relative = format!("{CORPORA_DIR}/{}/{RESULTS}", library.name());
        let path = root.join(&relative);
        let current = match fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{relative}: {e}")),
        };
        if check {
            problems.extend(stale(&relative, current.as_deref(), &fresh));
        } else if current.as_deref() != Some(fresh.as_str()) {
            fs::write(&path, &fresh).map_err(|e| format!("{relative}: {e}"))?;
            eprintln!("xtask corpora: wrote {relative} ({} cases)", cases.len());
        }
    }
    Ok(problems)
}

/// Runs `cargo xtask corpora` from the workspace `root`.
pub fn run(root: &Path, args: &Args) -> ExitCode {
    match corpora(root, args.check) {
        Ok(problems) if problems.is_empty() => {
            if args.check {
                eprintln!("xtask corpora: results are up to date");
            }
            ExitCode::SUCCESS
        }
        Ok(problems) => {
            for problem in &problems {
                eprintln!("xtask corpora: {problem}");
            }
            eprintln!("xtask corpora: run `cargo xtask corpora` and review the result changes");
            ExitCode::FAILURE
        }
        Err(message) => {
            eprintln!("xtask corpora: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ids(cases: &[Case]) -> Vec<&str> {
        cases.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn regex_cases_keep_their_order_and_drop_the_id_from_the_input() {
        let cases = load_cases(
            Library::Regex,
            "- id: b\n  pattern: 'a+'\n  flags: i\n  input: AAA\n- id: a\n  pattern: x\n  flags: ''\n  input: y\n",
        )
        .unwrap();
        assert_eq!(ids(&cases), ["b", "a"]);
        assert_eq!(
            cases[0].input,
            json!({"pattern": "a+", "flags": "i", "input": "AAA"})
        );
    }

    #[test]
    fn plain_scalars_stay_strings_where_the_case_expects_text() {
        let cases = load_cases(
            Library::Regex,
            "- id: yes-is-text\n  pattern: yes\n  flags: ''\n  input: 0755\n",
        )
        .unwrap();
        assert_eq!(
            cases[0].input,
            json!({"pattern": "yes", "flags": "", "input": "0755"})
        );
    }

    #[test]
    fn each_library_has_its_case_shape() {
        let yaml = load_cases(Library::Yaml, "- id: y\n  source: |\n    a: 1\n").unwrap();
        assert_eq!(yaml[0].input, json!({"source": "a: 1\n"}));
        let glob = load_cases(
            Library::Glob,
            "- id: g\n  pattern: '*.js'\n  path: a.js\n- id: d\n  pattern: '*'\n  path: .x\n  options: {dot: true}\n",
        )
        .unwrap();
        assert_eq!(
            glob[0].input,
            json!({"pattern": "*.js", "path": "a.js", "options": {"dot": false}})
        );
        assert_eq!(glob[1].input["options"], json!({"dot": true}));
        let handlebars = load_cases(
            Library::Handlebars,
            "- id: h\n  template: '{{a}}'\n  context: {a: [1, \"x\"]}\n",
        )
        .unwrap();
        assert_eq!(
            handlebars[0].input,
            json!({"template": "{{a}}", "context": {"a": [1, "x"]}})
        );
        let dates = load_cases(
            Library::Dates,
            "- id: f\n  input: '2024-01-01'\n- id: n\n  input: null\n- id: d\n  a: '2024-01-02T00:00:00Z'\n  b: '2024-01-01T00:00:00Z'\n",
        )
        .unwrap();
        assert_eq!(dates[0].input, json!({"input": "2024-01-01"}));
        assert_eq!(dates[1].input, json!({"input": null}));
        assert_eq!(
            dates[2].input,
            json!({"a": "2024-01-02T00:00:00Z", "b": "2024-01-01T00:00:00Z"})
        );
    }

    #[test]
    fn yaml_anchors_share_a_context_between_cases() {
        let cases = load_cases(
            Library::Handlebars,
            "- id: one\n  template: x\n  context: &ctx {a: 1}\n- id: two\n  template: y\n  context: *ctx\n",
        )
        .unwrap();
        assert_eq!(cases[1].input["context"], json!({"a": 1}));
    }

    #[test]
    fn duplicate_ids_are_rejected() {
        let error = load_cases(
            Library::Yaml,
            "- id: same\n  source: a\n- id: same\n  source: b\n",
        )
        .unwrap_err();
        assert!(error.contains("duplicate case id 'same'"), "{error}");
    }

    #[test]
    fn unknown_and_missing_fields_are_rejected() {
        assert!(load_cases(Library::Yaml, "- id: y\n  source: a\n  extra: 1\n").is_err());
        assert!(load_cases(Library::Regex, "- id: r\n  pattern: a\n  input: b\n").is_err());
        assert!(load_cases(Library::Glob, "- pattern: a\n  path: b\n").is_err());
        assert!(load_cases(Library::Dates, "- id: d\n  a: x\n").is_err());
        assert!(load_cases(Library::Dates, "- id: d\n  input: x\n  a: y\n  b: z\n").is_err());
        assert!(load_cases(Library::Dates, "- id: d\n  now: '2024-01-01T00:00:00Z'\n").is_err());
        assert!(load_cases(Library::Dates, "- id: d\n  days: 1\n  time_zone: UTC\n").is_err());
    }

    #[test]
    fn empty_ids_are_rejected() {
        let error = load_cases(Library::Yaml, "- id: ''\n  source: a\n").unwrap_err();
        assert!(error.contains("empty case id"), "{error}");
    }

    fn two_cases() -> Vec<Case> {
        load_cases(
            Library::Glob,
            "- id: g1\n  pattern: '*'\n  path: a\n- id: g2\n  pattern: b\n  path: a\n",
        )
        .unwrap()
    }

    #[test]
    fn results_are_one_line_per_case_with_the_js_output_verbatim() {
        let text = render_results(
            &two_cases(),
            &["true".to_owned(), r#"{"z":1,"a":2}"#.to_owned()],
        )
        .unwrap();
        assert_eq!(
            text,
            concat!(
                r#"{"id":"g1","input":{"options":{"dot":false},"path":"a","pattern":"*"},"output":true}"#,
                "\n",
                r#"{"id":"g2","input":{"options":{"dot":false},"path":"a","pattern":"b"},"output":{"z":1,"a":2}}"#,
                "\n"
            )
        );
    }

    #[test]
    fn results_need_one_valid_json_output_per_case() {
        let cases = two_cases();
        assert!(render_results(&cases, &["true".to_owned()]).is_err());
        assert!(render_results(&cases, &["true".to_owned(), "{".to_owned()]).is_err());
        assert!(render_results(&cases, &["true".to_owned(), "1 2".to_owned()]).is_err());
    }

    #[test]
    fn js_outputs_are_split_per_library_in_order() {
        let outputs = split_outputs(r#"{"regex": ["1"], "yaml": [], "yaml-probot": [], "glob": ["true", "false"], "handlebars": [], "dates": []}"#).unwrap();
        assert_eq!(outputs[&Library::Glob], ["true", "false"]);
        assert_eq!(outputs[&Library::Regex], ["1"]);
        assert!(split_outputs(r#"{"regex": []}"#).is_err());
        assert!(
            split_outputs(
                r#"{"regex": [], "yaml": [], "glob": [], "handlebars": [], "dates": []}"#
            )
            .is_err(),
            "yaml-probot results are required"
        );
        assert!(split_outputs("not json").is_err());
    }

    #[test]
    fn evaluation_input_lists_every_library_with_its_case_inputs() {
        let mut cases = BTreeMap::new();
        cases.insert(Library::Glob, two_cases());
        let input = evaluation_input(&cases);
        assert_eq!(
            input["glob"],
            json!([
                {"pattern": "*", "path": "a", "options": {"dot": false}},
                {"pattern": "b", "path": "a", "options": {"dot": false}}
            ])
        );
    }

    #[test]
    fn unchanged_results_are_not_stale() {
        assert_eq!(
            stale("p", Some("{\"id\":\"a\"}\n"), "{\"id\":\"a\"}\n"),
            None
        );
    }

    #[test]
    fn stale_results_name_changed_added_and_removed_ids() {
        let old = "{\"id\":\"a\",\"output\":1}\n{\"id\":\"b\",\"output\":1}\n";
        let new = "{\"id\":\"a\",\"output\":2}\n{\"id\":\"c\",\"output\":1}\n";
        let report = stale("p/js-results.jsonl", Some(old), new).unwrap();
        assert_eq!(
            report,
            "p/js-results.jsonl is out of date: changed a; added c; removed b"
        );
    }

    #[test]
    fn reordered_results_are_stale() {
        let old = "{\"id\":\"a\"}\n{\"id\":\"b\"}\n";
        let new = "{\"id\":\"b\"}\n{\"id\":\"a\"}\n";
        let report = stale("p", Some(old), new).unwrap();
        assert_eq!(report, "p is out of date: order of cases changed");
    }

    #[test]
    fn missing_results_are_stale() {
        assert_eq!(
            stale("p", None, "{\"id\":\"a\"}\n").unwrap(),
            "p is missing"
        );
    }

    #[test]
    fn every_library_has_a_corpus_directory() {
        let names: Vec<&str> = Library::ALL.iter().map(|l| l.name()).collect();
        assert_eq!(
            names,
            [
                "regex",
                "yaml",
                "yaml-probot",
                "glob",
                "handlebars",
                "dates"
            ]
        );
        let root = crate::workspace_root();
        for library in Library::ALL {
            assert!(
                root.join(CORPORA_DIR)
                    .join(library.cases_from().name())
                    .join(CASES)
                    .is_file(),
                "{} has no {CASES}",
                library.name()
            );
            assert!(root.join(CORPORA_DIR).join(library.name()).is_dir());
        }
    }

    #[test]
    fn every_corpus_loads() {
        let dir = crate::workspace_root().join(CORPORA_DIR);
        for library in Library::ALL {
            let path = dir.join(library.cases_from().name()).join(CASES);
            let text = fs::read_to_string(&path).unwrap();
            if let Err(error) = load_cases(library, &text) {
                panic!("{}: {error}", path.display());
            }
        }
    }

    #[test]
    fn stale_date_cases_have_their_shapes() {
        let cases = load_cases(
            Library::Dates,
            "- id: z\n  time_zone: America/New_York\n- id: zn\n  time_zone: null\n  now: '2024-01-07T03:00:00Z'\n- id: s\n  days: '2'\n",
        )
        .unwrap();
        assert_eq!(cases[0].input, json!({"time_zone": "America/New_York"}));
        assert_eq!(
            cases[1].input,
            json!({"time_zone": null, "now": "2024-01-07T03:00:00Z"})
        );
        assert_eq!(cases[2].input, json!({"days": "2"}));
    }

    #[test]
    fn yaml_probot_evaluates_the_yaml_cases() {
        assert_eq!(Library::YamlProbot.cases_from(), Library::Yaml);
        assert_eq!(Library::Glob.cases_from(), Library::Glob);
        let yaml = "- id: y\n  source: 'a: 1'\n";
        let cases = load_cases(Library::YamlProbot, yaml).unwrap();
        assert_eq!(
            cases[0].input,
            load_cases(Library::Yaml, yaml).unwrap()[0].input
        );
    }
}
