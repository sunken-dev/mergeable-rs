//! Known crash causes of the JS SUT that `cargo xtask diff-fuzz` may refuse
//! (gatekeeper, phase-1 exit ruling C).
//!
//! The map `harness/fuzz/pinned-crashes.yml` lists, for each cause, the app
//! frames of the crash's stack trace and the recorded scenario that pins the
//! cause: a scenario that runs the same throwing statement and names the bug
//! in `bugs:`. A refused fuzz case is pinned when the app frames of its crash
//! equal an entry's `stack`; every other refusal fails the fuzz run.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Where the JS SUT's image keeps the app; frames below it outside
/// `node_modules` are the app's own.
const APP_ROOT: &str = "/app/";

/// One pinned crash cause.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedCrash {
    /// The app frames of the crash, innermost first ([`app_frames`]).
    pub stack: Vec<String>,
    /// Id of the scenario that runs the same throwing statement.
    pub scenario: String,
    /// The `BUGS.md` id the scenario pins.
    pub bug: String,
}

/// The checked-in map, relative to the workspace root.
#[must_use]
pub fn map_path(root: &Path) -> PathBuf {
    root.join("harness/fuzz/pinned-crashes.yml")
}

/// Loads the map at `path`.
///
/// # Errors
/// Fails when the file cannot be read or parsed, an entry has an empty
/// `stack`, or two entries have the same `stack`.
pub fn load(path: &Path) -> Result<Vec<PinnedCrash>, String> {
    let text = fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let pins: Vec<PinnedCrash> =
        serde_saphyr::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
    for (index, pin) in pins.iter().enumerate() {
        if pin.stack.is_empty() {
            return Err(format!("{}: [{index}] has an empty stack", path.display()));
        }
        if pins[..index]
            .iter()
            .any(|earlier| earlier.stack == pin.stack)
        {
            return Err(format!(
                "{}: [{index}] repeats the stack of an earlier entry",
                path.display()
            ));
        }
    }
    Ok(pins)
}

/// The app frames of the first stack trace in a JS SUT's output, innermost
/// first, as `<path>:<line>` relative to the app root (`lib/actions/labels.js:6`).
///
/// The SUT logs one JSON object per line, so the first lines starting with
/// `at ` are Node's report of the uncaught exception or unhandled rejection
/// that ended the process; frames of an error's `cause` follow later and are
/// not read. Frames in `node_modules` or Node internals are skipped.
#[must_use]
pub fn app_frames(output: &str) -> Vec<String> {
    output
        .lines()
        .map(str::trim_start)
        .skip_while(|line| !line.starts_with("at "))
        .take_while(|line| line.starts_with("at "))
        .filter_map(app_frame)
        .collect()
}

/// `<path>:<line>` of a stack frame line in the app, if it is one.
fn app_frame(line: &str) -> Option<String> {
    let (_, location) = line.split_once(APP_ROOT)?;
    let location = location.split([')', ' ']).next().unwrap_or_default();
    let mut parts = location.rsplitn(3, ':');
    let (_column, line_number, path) = (parts.next()?, parts.next()?, parts.next()?);
    let numeric = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    (numeric(line_number) && !path.starts_with("node_modules/"))
        .then(|| format!("{path}:{line_number}"))
}

/// The entry whose `stack` equals `frames`.
#[must_use]
pub fn find<'a>(pins: &'a [PinnedCrash], frames: &[String]) -> Option<&'a PinnedCrash> {
    pins.iter().find(|pin| pin.stack == frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::run;
    use crate::scenario::load as load_scenario;
    use crate::sut::JsSut;

    fn workspace() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
    }

    fn checked_in() -> Vec<PinnedCrash> {
        load(&map_path(&workspace())).unwrap()
    }

    /// Node 20's report of a rejection from an awaited request (abridged
    /// from diff-fuzz seed 20261127, case 1.1).
    const REJECTED_REQUEST: &str = r#"{"level":50,"name":"GithubAPI/issues.listComments","errors":"HttpError: Not Found"}
/app/node_modules/@octokit/request/dist-node/index.js:124
      const error = new import_request_error.RequestError(toErrorMessage(data), status, {
                    ^

RequestError [HttpError]: Not Found
    at /app/node_modules/@octokit/request/dist-node/index.js:124:21
    at process.processTicksAndRejections (node:internal/process/task_queues:95:5)
    at async sendRequestWithRetries (/app/node_modules/@octokit/auth-app/dist-node/index.js:410:12)
    at async Object.next (/app/node_modules/@octokit/plugin-paginate-rest/dist-node/index.js:76:28)
    at async GithubAPI.listComments (/app/lib/github/api.js:183:14)
    at async fetchCommentsByMergeable (/app/lib/actions/comment.js:14:20)
    at async updateItemWithComment (/app/lib/actions/comment.js:7:25) {
  status: 404,
  response: {
    url: 'http://relay:8080/api/v3/repos/shine2lay/MergeableTest/issues/49/comments',
  }
}

Node.js v20.20.2
"#;

    /// A `TypeError` thrown in an anonymous app function (case 2.176).
    const THROWN_TYPE_ERROR: &str = "/app/lib/actions/labels.js:6
  patterns.some((pattern) => minimatch(label, pattern))
           ^

TypeError: Cannot read properties of undefined (reading 'some')
    at matchesPatterns (/app/lib/actions/labels.js:6:12)
    at /app/lib/actions/labels.js:16:55
    at Array.filter (<anonymous>)
    at Object.deleteLabels [as delete] (/app/lib/actions/labels.js:16:38)
    at process.processTicksAndRejections (node:internal/process/task_queues:95:5)

Node.js v20.20.2
";

    /// A Handlebars helper error, with a frame inside `eval` (case 1.25).
    const HELPER_ERROR: &str = "TypeError: Cannot read properties of undefined (reading 'toUpperCase')
    at Object.<anonymous> (/app/lib/actions/handlebars/populateTemplate.js:12:14)
    at Object.wrapper (/app/node_modules/handlebars/dist/cjs/handlebars/internal/wrapHelper.js:15:19)
    at Object.eval [as main] (eval at createFunctionContext (/app/node_modules/handlebars/dist/cjs/handlebars/compiler/javascript-compiler.js:262:23), <anonymous>:10:115)
    at mergePR (/app/lib/actions/merge.js:16:36)
    at process.processTicksAndRejections (node:internal/process/task_queues:95:5)
";

    fn frames(list: &[&str]) -> Vec<String> {
        list.iter().map(|&frame| frame.to_owned()).collect()
    }

    #[test]
    fn app_frames_skip_libraries_and_node_internals() {
        assert_eq!(
            app_frames(REJECTED_REQUEST),
            frames(&[
                "lib/github/api.js:183",
                "lib/actions/comment.js:14",
                "lib/actions/comment.js:7"
            ])
        );
        assert_eq!(
            app_frames(THROWN_TYPE_ERROR),
            frames(&[
                "lib/actions/labels.js:6",
                "lib/actions/labels.js:16",
                "lib/actions/labels.js:16"
            ])
        );
        assert_eq!(
            app_frames(HELPER_ERROR),
            frames(&[
                "lib/actions/handlebars/populateTemplate.js:12",
                "lib/actions/merge.js:16"
            ])
        );
    }

    #[test]
    fn only_the_first_stack_trace_is_read() {
        let with_cause = format!(
            "{HELPER_ERROR}  [cause]: Error: inner
    at inner (/app/lib/other.js:1:1)
"
        );
        assert_eq!(app_frames(&with_cause), app_frames(HELPER_ERROR));
        let two = format!(
            "{HELPER_ERROR}
Error: later
    at later (/app/lib/other.js:1:1)
"
        );
        assert_eq!(app_frames(&two), app_frames(HELPER_ERROR));
    }

    #[test]
    fn output_without_an_app_frame_has_none() {
        let none: [String; 0] = [];
        assert_eq!(app_frames(""), none);
        assert_eq!(
            app_frames("{\"level\":30,\"msg\":\"at /app/lib/x.js:1:1\"}\nexit"),
            none
        );
        let libraries =
            "Error: x\n    at f (/app/node_modules/a/lib/b.js:3:4)\n    at node:internal/x:1:1\n";
        assert_eq!(app_frames(libraries), none);
        assert_eq!(app_frames("Error: x\n    at f (/app/lib/a.js:x:4)\n"), none);
    }

    #[test]
    fn frames_find_their_pin_only_when_equal() {
        let pins = [PinnedCrash {
            stack: frames(&["lib/actions/merge.js:16"]),
            scenario: "actions/merge/x".to_owned(),
            bug: "BUG-015".to_owned(),
        }];
        assert_eq!(
            find(&pins, &frames(&["lib/actions/merge.js:16"])),
            Some(&pins[0])
        );
        assert_eq!(find(&pins, &frames(&["lib/actions/merge.js:17"])), None);
        assert_eq!(
            find(&pins, &frames(&["lib/a.js:1", "lib/actions/merge.js:16"])),
            None
        );
        assert_eq!(find(&pins, &[]), None);
    }

    #[test]
    fn map_rejects_empty_and_repeated_stacks() {
        let dir = std::env::temp_dir().join(format!("pinned-crashes-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let entry = "- stack: [lib/a.js:1]\n  scenario: s\n  bug: BUG-001\n";
        for (name, text, problem) in [
            (
                "empty.yml",
                "- stack: []\n  scenario: s\n  bug: BUG-001\n",
                "empty stack",
            ),
            (
                "repeated.yml",
                &format!("{entry}{entry}"),
                "repeats the stack",
            ),
            (
                "unknown.yml",
                "- stack: [lib/a.js:1]\n  scenario: s\n  bug: B\n  note: x\n",
                "note",
            ),
        ] {
            let path = dir.join(name);
            fs::write(&path, text).unwrap();
            let error = load(&path).unwrap_err();
            assert!(error.contains(problem), "{name}: {error}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Ruling C's "pinned": each entry names a recorded crash scenario that
    /// pins its bug.
    #[test]
    fn every_pin_names_a_recorded_crash_scenario_of_its_bug() {
        let pins = checked_in();
        assert_ne!(pins.len(), 0);
        let scenarios = workspace().join("harness/scenarios");
        for pin in &pins {
            let scenario = load_scenario(&scenarios.join(format!("{}.yml", pin.scenario)))
                .unwrap_or_else(|error| panic!("{}: {error}", pin.scenario));
            assert!(
                scenario.bugs.contains(&pin.bug),
                "{} lacks bugs: {}",
                pin.scenario,
                pin.bug
            );
            assert!(
                scenario
                    .expected
                    .as_ref()
                    .is_some_and(|expected| expected.sut_exited.is_some()),
                "{} has no golden in which the SUT exits",
                pin.scenario
            );
        }
    }

    /// Ruling C's "same throwing statement": each pinning scenario's crash
    /// has exactly the entry's app frames.
    #[tokio::test]
    #[ignore = "needs docker"]
    async fn every_pinning_scenario_crashes_at_its_stack() {
        let scenarios = workspace().join("harness/scenarios");
        for pin in checked_in() {
            let scenario = load_scenario(&scenarios.join(format!("{}.yml", pin.scenario))).unwrap();
            let (result, output) = run(&scenario, &JsSut, None).await.unwrap();
            assert!(
                result.sut_exited.is_some(),
                "{}: the SUT did not exit",
                pin.scenario
            );
            assert_eq!(
                app_frames(&output),
                pin.stack,
                "{}:\n{output}",
                pin.scenario
            );
        }
    }
}
