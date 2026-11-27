//! `cargo xtask coverage`: the JS coverage gate (design §5.3, item 3).
//!
//! Records every scenario against the JS SUT under V8 coverage (`record
//! --check --coverage`), merges the files with `c8 report` inside the SUT
//! image (V8 paths are `/app/...`), and fails when a line or branch of the
//! reference sources is neither covered nor justified in
//! `docs/migration/coverage-justifications.md`, or when a justification points
//! at something that is covered (or at nothing uncovered at all).
//!
//! The image's `c8` writes Istanbul's detailed `coverage-final.json` (the
//! `json-summary` reporter has totals only) next to the text table. A line is
//! uncovered when no statement starting on it was hit; a branch is uncovered
//! when one of its arms was never taken, reported at the arm's first line.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use harness::docker::{JS_SUT_IMAGE, LABEL, run_id};

const JUSTIFICATIONS: &str = "docs/migration/coverage-justifications.md";
const REFERENCE_DIR: &str = "reference/mergeable";
const COVERAGE_DIR: &str = "target/js-coverage";
const REPORT_DIR: &str = "target/js-coverage-report";
/// Where the V8 coverage files of all scenarios are copied to inside the report container.
const CONTAINER_INPUT: &str = "/cov";
/// Application root inside the SUT image; V8 reports paths below it.
const APP_ROOT: &str = "/app/";
/// Separates the target from the reason in a justification.
const SEPARATOR: &str = " — ";
const BRANCH_SUFFIX: &str = " (branch)";

/// Runs inside the report container: flattens the per-scenario coverage
/// directories (c8 reads one flat directory) and reports on the reference's
/// own sources only.
///
/// c8 holds every input file in memory at once; with all scenarios that is
/// gigabytes, mostly `node_modules` and Node internals, and the container is
/// OOM-killed. So each file is first cut down to the scripts below `/app/`
/// outside `node_modules` (a superset of what the `--include` globs keep;
/// c8 merges per script URL, so the dropped scripts never influence the
/// kept ones). c8's `--merge-async` is not used: its pairwise merging
/// changes which branches the report lists.
const REPORT_SCRIPT: &str = r"set -e
mkdir -p /v8 /out
cat > /tmp/prefilter.cjs <<'EOF'
const fs = require('fs')
const isAppSource = (url) => url.startsWith('file:///app/') && !url.includes('/node_modules/')
const paths = fs.readFileSync(0, 'utf8').split('\n').filter(Boolean)
paths.forEach((path, index) => {
  const coverage = JSON.parse(fs.readFileSync(path, 'utf8'))
  coverage.result = coverage.result.filter((script) => isAppSource(script.url))
  const sourceMaps = coverage['source-map-cache'] || {}
  for (const url of Object.keys(sourceMaps)) if (!isAppSource(url)) delete sourceMaps[url]
  fs.writeFileSync('/v8/' + index + '.json', JSON.stringify(coverage))
  fs.rmSync(path)
})
EOF
find /cov -type f -name '*.json' | sort | node /tmp/prefilter.cjs
cd /app
exec /harness/node_modules/.bin/c8 report --temp-directory /v8 --reports-dir /out \
  --reporter=json --reporter=text --all --src /app \
  --include index.js --include 'lib/**' --include scheduler/index.js";

/// Coverage facts of one source file; line numbers are 1-based.
#[derive(Debug, Default, PartialEq, Eq)]
struct FileCoverage {
    covered: BTreeSet<u32>,
    uncovered: BTreeSet<u32>,
    /// Lines on which every branch arm was taken.
    covered_branches: BTreeSet<u32>,
    /// Lines on which some branch arm was never taken.
    uncovered_branches: BTreeSet<u32>,
}

/// Coverage per file, keyed by the path relative to the app root.
type Report = BTreeMap<String, FileCoverage>;

/// What a justification excuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Line,
    Branch,
}

/// One entry of the justification file: `file:line — reason`,
/// `file:first-last — reason` or `file:line (branch) — reason`.
#[derive(Debug, PartialEq, Eq)]
struct Justification {
    file: String,
    first: u32,
    last: u32,
    kind: Kind,
    /// 1-based line in the justification file, for messages.
    source_line: usize,
}

impl Justification {
    fn target(&self) -> String {
        format_target(&self.file, self.first, self.last, self.kind)
    }

    fn lines(&self) -> impl Iterator<Item = u32> + use<> {
        self.first..=self.last
    }
}

fn format_target(file: &str, first: u32, last: u32, kind: Kind) -> String {
    let span = if first == last {
        first.to_string()
    } else {
        format!("{first}-{last}")
    };
    let suffix = match kind {
        Kind::Line => "",
        Kind::Branch => BRANCH_SUFFIX,
    };
    format!("{file}:{span}{suffix}")
}

/// Reads Istanbul's `coverage-final.json` as written by `c8 report --reporter=json`.
fn parse_report(json: &str) -> Result<Report, String> {
    let root: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("coverage report is not JSON: {e}"))?;
    let files = root
        .as_object()
        .ok_or("coverage report is not a JSON object")?;
    let mut report = Report::new();
    for (path, file) in files {
        let name = path
            .strip_prefix(APP_ROOT)
            .ok_or_else(|| format!("{path}: not below {APP_ROOT}"))?;
        report.insert(name.to_owned(), parse_file(path, file)?);
    }
    Ok(report)
}

fn parse_file(path: &str, file: &serde_json::Value) -> Result<FileCoverage, String> {
    let bad = |what: &str| format!("{path}: malformed {what} in the coverage report");
    let statements = file["statementMap"]
        .as_object()
        .ok_or_else(|| bad("statementMap"))?;
    let hits = file["s"].as_object().ok_or_else(|| bad("s"))?;
    let mut line_hits: BTreeMap<u32, u64> = BTreeMap::new();
    for (id, location) in statements {
        let line = line_of(&location["start"]).ok_or_else(|| bad("statementMap"))?;
        let count = hits
            .get(id)
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| bad("s"))?;
        let entry = line_hits.entry(line).or_default();
        *entry = (*entry).max(count);
    }

    let branches = file["branchMap"]
        .as_object()
        .ok_or_else(|| bad("branchMap"))?;
    let counts = file["b"].as_object().ok_or_else(|| bad("b"))?;
    let mut branch_lines: BTreeMap<u32, bool> = BTreeMap::new();
    for (id, branch) in branches {
        let locations = branch["locations"]
            .as_array()
            .ok_or_else(|| bad("branchMap"))?;
        let arms = counts
            .get(id)
            .and_then(serde_json::Value::as_array)
            .filter(|arms| arms.len() == locations.len())
            .ok_or_else(|| bad("b"))?;
        for (location, count) in locations.iter().zip(arms) {
            let line = line_of(&location["start"]).ok_or_else(|| bad("branchMap"))?;
            let taken = count.as_u64().ok_or_else(|| bad("b"))? > 0;
            let all_taken = branch_lines.entry(line).or_insert(true);
            *all_taken &= taken;
        }
    }

    let mut coverage = FileCoverage::default();
    for (line, count) in line_hits {
        if count > 0 {
            coverage.covered.insert(line);
        } else {
            coverage.uncovered.insert(line);
        }
    }
    for (line, all_taken) in branch_lines {
        if all_taken {
            coverage.covered_branches.insert(line);
        } else {
            coverage.uncovered_branches.insert(line);
        }
    }
    Ok(coverage)
}

fn line_of(position: &serde_json::Value) -> Option<u32> {
    u32::try_from(position["line"].as_u64()?).ok()
}

/// Reads the justification file: every list item (`- `) is an entry, all other
/// lines are prose.
fn parse_justifications(markdown: &str) -> Result<Vec<Justification>, String> {
    markdown
        .lines()
        .enumerate()
        .filter_map(|(index, line)| Some((index + 1, line.strip_prefix("- ")?)))
        .map(|(source_line, item)| {
            parse_entry(item, source_line)
                .map_err(|problem| format!("{JUSTIFICATIONS}:{source_line}: {problem}"))
        })
        .collect()
}

fn parse_entry(item: &str, source_line: usize) -> Result<Justification, String> {
    let (target, reason) = item
        .split_once(SEPARATOR)
        .ok_or("expected `file:line — reason`")?;
    if reason.trim().is_empty() {
        return Err("the reason is empty".to_owned());
    }
    let (target, kind) = match target.strip_suffix(BRANCH_SUFFIX) {
        Some(target) => (target, Kind::Branch),
        None => (target, Kind::Line),
    };
    let (file, span) = target
        .rsplit_once(':')
        .ok_or("expected `file:line` before the dash")?;
    let number = |text: &str| {
        text.parse::<u32>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("`{text}` is not a line number"))
    };
    let (first, last) = if let Some((first, last)) = span.split_once('-') {
        (number(first)?, number(last)?)
    } else {
        let line = number(span)?;
        (line, line)
    };
    if first > last {
        return Err(format!("the range {first}-{last} is backwards"));
    }
    if file.is_empty() {
        return Err("the file name is empty".to_owned());
    }
    Ok(Justification {
        file: file.to_owned(),
        first,
        last,
        kind,
        source_line,
    })
}

/// Consecutive line numbers as inclusive ranges.
fn ranges(lines: impl IntoIterator<Item = u32>) -> Vec<(u32, u32)> {
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for line in lines {
        match ranges.last_mut() {
            Some((_, last)) if *last + 1 == line => *last = line,
            _ => ranges.push((line, line)),
        }
    }
    ranges
}

/// Problems of the gate, in file order; empty when every gap is justified and
/// no justification is stale.
fn check(report: &Report, justifications: &[Justification]) -> Vec<String> {
    let mut problems = Vec::new();
    for (file, coverage) in report {
        for (kind, uncovered) in [
            (Kind::Line, &coverage.uncovered),
            (Kind::Branch, &coverage.uncovered_branches),
        ] {
            let unjustified = uncovered.iter().copied().filter(|line| {
                !justifications
                    .iter()
                    .any(|j| j.file == *file && j.kind == kind && (j.first..=j.last).contains(line))
            });
            for (first, last) in ranges(unjustified) {
                problems.push(format!(
                    "uncovered and unjustified: {}",
                    format_target(file, first, last, kind)
                ));
            }
        }
    }
    for justification in justifications {
        if let Some(problem) = stale(report, justification) {
            problems.push(format!(
                "{JUSTIFICATIONS}:{}: {}: {problem}",
                justification.source_line,
                justification.target()
            ));
        }
    }
    problems
}

/// Why a justification excuses nothing, if it does not.
fn stale(report: &Report, justification: &Justification) -> Option<String> {
    let Some(coverage) = report.get(&justification.file) else {
        return Some("stale: no such file among the covered sources".to_owned());
    };
    let (covered, uncovered) = match justification.kind {
        Kind::Line => (&coverage.covered, &coverage.uncovered),
        Kind::Branch => (&coverage.covered_branches, &coverage.uncovered_branches),
    };
    if let Some(line) = justification.lines().find(|line| covered.contains(line)) {
        return Some(format!("stale: line {line} is covered"));
    }
    if !justification.lines().any(|line| uncovered.contains(&line)) {
        return Some("stale: nothing uncovered there".to_owned());
    }
    None
}

/// Source files the gate must see in the report: `index.js`, `scheduler/index.js`
/// and every `.js` file below `lib/` of the reference checkout.
fn expected_sources(reference: &Path) -> Result<BTreeSet<String>, String> {
    let mut sources = BTreeSet::new();
    for file in ["index.js", "scheduler/index.js"] {
        if !reference.join(file).is_file() {
            return Err(format!("{}: no such file", reference.join(file).display()));
        }
        sources.insert(file.to_owned());
    }
    collect_js(&reference.join("lib"), "lib", &mut sources)?;
    Ok(sources)
}

fn collect_js(dir: &Path, prefix: &str, sources: &mut BTreeSet<String>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{}: name is not UTF-8", path.display()))?;
        let relative = format!("{prefix}/{name}");
        if path.is_dir() {
            collect_js(&path, &relative, sources)?;
        } else if path.extension().is_some_and(|e| e == "js") {
            sources.insert(relative);
        }
    }
    Ok(())
}

/// Differences between the report's files and the expected sources, in both
/// directions: a report that lacks files would pass the gate vacuously.
fn file_set_problems(report: &Report, expected: &BTreeSet<String>) -> Vec<String> {
    let missing = expected
        .iter()
        .filter(|file| !report.contains_key(*file))
        .map(|file| format!("missing from the coverage report: {file}"));
    let unexpected = report
        .keys()
        .filter(|file| !expected.contains(*file))
        .map(|file| format!("unexpected in the coverage report: {file}"));
    missing.chain(unexpected).collect()
}

/// Removes the report container when dropped.
struct ReportContainer(String);

impl Drop for ReportContainer {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "--force", "--volumes", &self.0])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

pub(crate) fn docker(args: &[&str]) -> Result<std::process::Output, String> {
    let output = Command::new("docker")
        .args(args)
        .output()
        .map_err(|e| format!("docker could not start: {e}"))?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(format!(
            "docker {} failed ({}): {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Runs `c8 report` in a network-less container of the SUT image over the
/// files in `coverage_dir`; leaves `coverage-final.json` and `coverage.txt`
/// in `report_dir`. Files travel by `docker cp` (bind mounts hang on some
/// hosts).
fn c8_report(coverage_dir: &Path, report_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(report_dir).map_err(|e| format!("{}: {e}", report_dir.display()))?;
    let name = format!("mh-covrep-{}", run_id());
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
        "--entrypoint",
        "sh",
        JS_SUT_IMAGE,
        "-c",
        REPORT_SCRIPT,
    ])?;
    let container = ReportContainer(name);
    let input = coverage_dir
        .to_str()
        .ok_or("coverage directory is not UTF-8")?;
    docker(&[
        "cp",
        &format!("{input}/."),
        &format!("{}:{CONTAINER_INPUT}", container.0),
    ])?;
    let output = docker(&["start", "--attach", &container.0])?;
    std::fs::write(report_dir.join("coverage.txt"), &output.stdout)
        .map_err(|e| format!("coverage.txt: {e}"))?;
    let json = report_dir.join("coverage-final.json");
    let json = json.to_str().ok_or("report directory is not UTF-8")?;
    docker(&[
        "cp",
        &format!("{}:/out/coverage-final.json", container.0),
        json,
    ])?;
    Ok(())
}

/// Whether `dir` holds at least one V8 coverage file below it.
fn has_coverage_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let path = entry.path();
            if path.is_dir() {
                has_coverage_files(&path)
            } else {
                path.extension().is_some_and(|e| e == "json")
            }
        })
    })
}

fn gate(root: &Path, jobs: u16) -> Result<Vec<String>, String> {
    let expected = expected_sources(&root.join(REFERENCE_DIR))?;
    let coverage_dir = root.join(COVERAGE_DIR);
    let report_dir = root.join(REPORT_DIR);
    if coverage_dir.exists() {
        std::fs::remove_dir_all(&coverage_dir)
            .map_err(|e| format!("{}: {e}", coverage_dir.display()))?;
    }
    let exe = std::env::current_exe().map_err(|e| format!("current executable: {e}"))?;
    let status = Command::new(exe)
        .args(record_args(jobs))
        .current_dir(root)
        .status()
        .map_err(|e| format!("record could not start: {e}"))?;
    if !status.success() {
        return Err(format!("`record --check` failed ({status})"));
    }
    if !has_coverage_files(&coverage_dir) {
        return Err(format!(
            "no V8 coverage files below {}",
            coverage_dir.display()
        ));
    }
    c8_report(&coverage_dir, &report_dir)?;
    let text = std::fs::read_to_string(report_dir.join("coverage.txt"))
        .map_err(|e| format!("coverage.txt: {e}"))?;
    eprintln!("{text}");
    let json = std::fs::read_to_string(report_dir.join("coverage-final.json"))
        .map_err(|e| format!("coverage-final.json: {e}"))?;
    let justifications = std::fs::read_to_string(root.join(JUSTIFICATIONS))
        .map_err(|e| format!("{JUSTIFICATIONS}: {e}"))?;
    let report = parse_report(&json)?;
    let mut problems = file_set_problems(&report, &expected);
    problems.extend(check(&report, &parse_justifications(&justifications)?));
    Ok(problems)
}

/// Options of `cargo xtask coverage`.
#[derive(clap::Args)]
pub struct Args {
    /// Number of scenarios recorded at the same time (`record --jobs`).
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u16).range(1..))]
    jobs: u16,
}

/// Arguments of the `record` run that produces the coverage files.
fn record_args(jobs: u16) -> Vec<String> {
    [
        "record",
        "--check",
        "--coverage",
        COVERAGE_DIR,
        "--jobs",
        &jobs.to_string(),
    ]
    .map(str::to_owned)
    .to_vec()
}

/// Runs `cargo xtask coverage` from the workspace `root`.
pub fn run(root: &Path, args: &Args) -> ExitCode {
    match gate(root, args.jobs) {
        Ok(problems) if problems.is_empty() => {
            eprintln!("xtask coverage: every uncovered line and branch is justified");
            ExitCode::SUCCESS
        }
        Ok(problems) => {
            let mut message = String::new();
            for problem in &problems {
                let _ = writeln!(message, "  {problem}");
            }
            eprintln!(
                "xtask coverage: {} problems (justify in {JUSTIFICATIONS} or add a scenario):\n{message}",
                problems.len()
            );
            ExitCode::FAILURE
        }
        Err(message) => {
            eprintln!("xtask coverage: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shaped like c8's `coverage-final.json`: lines 1 and 2 hit, line 3 never
    /// (two statements on line 4, one hit), a branch whose second arm
    /// (line 6) never ran, and one with both arms taken (line 8).
    const SAMPLE: &str = r#"{
      "/app/lib/a.js": {
        "path": "/app/lib/a.js",
        "statementMap": {
          "0": {"start": {"line": 1, "column": 0}, "end": {"line": 1, "column": 9}},
          "1": {"start": {"line": 2, "column": 0}, "end": {"line": 2, "column": 9}},
          "2": {"start": {"line": 3, "column": 0}, "end": {"line": 3, "column": 9}},
          "3": {"start": {"line": 4, "column": 0}, "end": {"line": 4, "column": 9}},
          "4": {"start": {"line": 4, "column": 10}, "end": {"line": 4, "column": 19}}
        },
        "s": {"0": 1, "1": 3, "2": 0, "3": 0, "4": 2},
        "branchMap": {
          "0": {"type": "branch", "line": 5, "locations": [
            {"start": {"line": 5, "column": 0}, "end": {"line": 5, "column": 5}},
            {"start": {"line": 6, "column": 0}, "end": {"line": 6, "column": 5}}]},
          "1": {"type": "branch", "line": 8, "locations": [
            {"start": {"line": 8, "column": 0}, "end": {"line": 8, "column": 5}}]}
        },
        "b": {"0": [4, 0], "1": [1]},
        "fnMap": {}, "f": {}
      },
      "/app/index.js": {
        "path": "/app/index.js",
        "statementMap": {"0": {"start": {"line": 1, "column": 0}, "end": {"line": 1, "column": 9}}},
        "s": {"0": 0},
        "branchMap": {}, "b": {}, "fnMap": {}, "f": {}
      }
    }"#;

    fn set(lines: &[u32]) -> BTreeSet<u32> {
        lines.iter().copied().collect()
    }

    fn sample() -> Report {
        parse_report(SAMPLE).unwrap()
    }

    fn entries(markdown: &str) -> Vec<Justification> {
        parse_justifications(markdown).unwrap()
    }

    #[test]
    fn report_gives_lines_and_branch_lines_relative_to_the_app_root() {
        let report = sample();
        assert_eq!(report.keys().collect::<Vec<_>>(), ["index.js", "lib/a.js"]);
        assert_eq!(
            report["lib/a.js"],
            FileCoverage {
                covered: set(&[1, 2, 4]),
                uncovered: set(&[3]),
                covered_branches: set(&[5, 8]),
                uncovered_branches: set(&[6]),
            }
        );
        assert_eq!(report["index.js"].uncovered, set(&[1]));
    }

    #[test]
    fn report_rejects_paths_outside_the_app_and_malformed_files() {
        assert!(
            parse_report(r#"{"/harness/x.js": {}}"#)
                .unwrap_err()
                .contains("not below /app/")
        );
        assert!(
            parse_report(r#"{"/app/x.js": {}}"#)
                .unwrap_err()
                .contains("malformed statementMap")
        );
        assert!(parse_report("[]").is_err());
        assert!(parse_report("nope").is_err());
    }

    #[test]
    fn entries_are_list_items_with_line_range_or_branch_targets() {
        let parsed = entries(
            "# Title\n\nprose - with a dash — and an em dash\n\
             - lib/a.js:3 — dead code\n\
             - lib/a.js:10-12 — error path\n\
             - lib/a.js:6 (branch) — never false\n",
        );
        assert_eq!(
            parsed,
            [
                Justification {
                    file: "lib/a.js".into(),
                    first: 3,
                    last: 3,
                    kind: Kind::Line,
                    source_line: 4
                },
                Justification {
                    file: "lib/a.js".into(),
                    first: 10,
                    last: 12,
                    kind: Kind::Line,
                    source_line: 5
                },
                Justification {
                    file: "lib/a.js".into(),
                    first: 6,
                    last: 6,
                    kind: Kind::Branch,
                    source_line: 6
                },
            ]
        );
        assert_eq!(entries("no entries\n"), []);
    }

    #[test]
    fn malformed_entries_are_rejected_with_their_line() {
        for (markdown, problem) in [
            ("- lib/a.js:3 - hyphen not dash\n", "expected"),
            ("- lib/a.js:3 — \n", "reason is empty"),
            ("- lib/a.js — reason\n", "file:line"),
            ("- lib/a.js:x — reason\n", "not a line number"),
            ("- lib/a.js:0 — reason\n", "not a line number"),
            ("- lib/a.js:5-3 — reason\n", "backwards"),
            ("- :3 — reason\n", "file name is empty"),
        ] {
            let error = parse_justifications(&format!("intro\n{markdown}")).unwrap_err();
            assert!(error.contains(problem), "{markdown}: {error}");
            assert!(error.contains(":2:"), "{markdown}: {error}");
        }
    }

    #[test]
    fn record_run_gets_check_coverage_dir_and_jobs() {
        assert_eq!(
            record_args(4),
            [
                "record",
                "--check",
                "--coverage",
                "target/js-coverage",
                "--jobs",
                "4"
            ]
        );
    }

    #[test]
    fn jobs_default_to_one_and_must_be_positive() {
        use clap::Parser as _;
        #[derive(clap::Parser)]
        struct Cli {
            #[command(flatten)]
            args: Args,
        }
        assert_eq!(Cli::try_parse_from(["x"]).unwrap().args.jobs, 1);
        assert_eq!(
            Cli::try_parse_from(["x", "--jobs", "3"]).unwrap().args.jobs,
            3
        );
        assert!(Cli::try_parse_from(["x", "--jobs", "0"]).is_err());
    }

    #[test]
    fn gate_lists_unjustified_gaps_as_ready_to_paste_targets() {
        let problems = check(&sample(), &[]);
        assert_eq!(
            problems,
            [
                "uncovered and unjustified: index.js:1",
                "uncovered and unjustified: lib/a.js:3",
                "uncovered and unjustified: lib/a.js:6 (branch)",
            ]
        );
    }

    #[test]
    fn gate_passes_when_every_gap_is_justified() {
        let justified = entries(
            "- index.js:1 — entry\n- lib/a.js:3 — dead\n- lib/a.js:6 (branch) — never false\n",
        );
        assert_eq!(check(&sample(), &justified), Vec::<String>::new());
    }

    #[test]
    fn justification_of_a_covered_line_in_a_range_is_stale() {
        let justified = entries(
            "- index.js:1 — entry\n- lib/a.js:2-3 — range with a covered line\n- lib/a.js:6 (branch) — never false\n",
        );
        let problems = check(&sample(), &justified);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains("stale: line 2 is covered"),
            "{problems:?}"
        );
    }

    fn names(files: &[&str]) -> BTreeSet<String> {
        files.iter().map(|f| (*f).to_owned()).collect()
    }

    fn report_of(files: &[&str]) -> Report {
        files
            .iter()
            .map(|f| ((*f).to_owned(), FileCoverage::default()))
            .collect()
    }

    #[test]
    fn expected_sources_are_index_scheduler_index_and_lib_js_files() {
        let dir = std::env::temp_dir().join(format!("mh-sources-{}", run_id()));
        for file in [
            "index.js",
            "scheduler/index.js",
            "scheduler/test.js",
            "lib/a.js",
            "lib/deep/b.js",
            "lib/deep/notes.md",
            "other/c.js",
        ] {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let sources = expected_sources(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            sources,
            names(&[
                "index.js",
                "scheduler/index.js",
                "lib/a.js",
                "lib/deep/b.js"
            ])
        );
    }

    #[test]
    fn missing_reference_checkout_is_an_error() {
        assert!(expected_sources(Path::new("/nonexistent/mergeable")).is_err());
    }

    #[test]
    fn report_with_exactly_the_expected_files_has_no_file_set_problem() {
        let files = ["index.js", "lib/a.js"];
        assert_eq!(
            file_set_problems(&report_of(&files), &names(&files)),
            Vec::<String>::new()
        );
    }

    #[test]
    fn empty_report_fails_the_file_set_check() {
        let problems = file_set_problems(&report_of(&[]), &names(&["index.js", "lib/a.js"]));
        assert_eq!(
            problems,
            [
                "missing from the coverage report: index.js",
                "missing from the coverage report: lib/a.js"
            ]
        );
    }

    #[test]
    fn partial_report_fails_the_file_set_check() {
        let problems =
            file_set_problems(&report_of(&["index.js"]), &names(&["index.js", "lib/a.js"]));
        assert_eq!(problems, ["missing from the coverage report: lib/a.js"]);
    }

    #[test]
    fn unexpected_file_in_the_report_fails_the_file_set_check() {
        let problems = file_set_problems(
            &report_of(&["index.js", "lib/extra.js"]),
            &names(&["index.js"]),
        );
        assert_eq!(
            problems,
            ["unexpected in the coverage report: lib/extra.js"]
        );
    }

    #[test]
    fn range_justifies_consecutive_gaps_and_tolerates_lines_without_code() {
        let report = parse_report(
            r#"{"/app/b.js": {"statementMap": {
              "0": {"start": {"line": 1}}, "1": {"start": {"line": 3}}},
              "s": {"0": 0, "1": 0}, "branchMap": {}, "b": {}}}"#,
        )
        .unwrap();
        assert_eq!(
            check(&report, &[]),
            [
                "uncovered and unjustified: b.js:1",
                "uncovered and unjustified: b.js:3"
            ]
        );
        assert_eq!(
            check(&report, &entries("- b.js:1-3 — whole block\n")),
            Vec::<String>::new()
        );
    }

    #[test]
    fn line_justification_does_not_excuse_a_branch_and_vice_versa() {
        let problems = check(
            &sample(),
            &entries(
                "- index.js:1 — entry\n- lib/a.js:3 (branch) — wrong kind\n- lib/a.js:6 — wrong kind\n",
            ),
        );
        assert!(
            problems.iter().any(|p| p.ends_with("lib/a.js:3")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.ends_with("lib/a.js:6 (branch)")),
            "{problems:?}"
        );
    }

    #[test]
    fn stale_justifications_are_reported_with_their_file_line() {
        let justified = entries(
            "x\n- index.js:1 — entry\n- lib/a.js:3 — dead\n- lib/a.js:6 (branch) — never false\n\
             - lib/a.js:2 — now covered\n\
             - lib/a.js:5 (branch) — now covered\n\
             - lib/a.js:99 — beyond the file\n\
             - lib/gone.js:1 — file removed\n",
        );
        let problems = check(&sample(), &justified);
        assert_eq!(problems.len(), 4, "{problems:?}");
        let text = problems.join("\n");
        assert!(
            text.contains(":5: lib/a.js:2: stale: line 2 is covered"),
            "{text}"
        );
        assert!(
            text.contains(":6: lib/a.js:5 (branch): stale: line 5 is covered"),
            "{text}"
        );
        assert!(
            text.contains(":7: lib/a.js:99: stale: nothing uncovered there"),
            "{text}"
        );
        assert!(
            text.contains(":8: lib/gone.js:1: stale: no such file"),
            "{text}"
        );
    }

    #[test]
    fn ranges_join_consecutive_lines() {
        assert_eq!(ranges([1, 2, 3, 5, 7, 8]), [(1, 3), (5, 5), (7, 8)]);
        assert_eq!(ranges([]), []);
    }
}
