//! Grammar-aware scenario generators for differential fuzzing (design
//! section 5.5, item 5).
//!
//! [`scenario_strategy`] generates scenarios in the world of the payload
//! fixture `pr.payload` (shine2lay/MergeableTest, pull request 49): one
//! `pull_request` delivery whose payload is a mutation of the fixture, a version 2
//! configuration built from the validator, filter and action grammar below,
//! and GitHub stubs, with varied responses, for every endpoint that grammar
//! reaches. The stub preset `pr_payload_flow` answers the check runs.
//!
//! The grammar's names and option keys are those of the reference's
//! `supportedSettings` tables (`lib/validators/*.js`, `lib/filters/*.js`,
//! `lib/actions/merge.js`) and, for actions without a table, of the action
//! documentation (`docs/actions/*.rst`). Settings that reach services this world
//! does not stub are left out: `jira` (Jira), author `team` and approvals
//! `limit.teams` (team API), approvals `required.owners` and `limit.owners`
//! (CODEOWNERS and compare API), size `lines.ignore_comments` (diff download),
//! baseRef `mediaType`, repository `topics`, and the validators `contents`,
//! `project` and `stale`.
//!
//! The configuration file is JSON, which js-yaml 3 (YAML 1.1) and YAML 1.2
//! parsers read alike: no generated string turns into a boolean or number.
//!
//! Every choice shrinks towards the simplest case: an optional setting
//! towards absence, a list towards its shortest length, alternatives
//! towards the first one listed.

pub mod pinned;

use std::collections::BTreeMap;
use std::fmt::Write as _;

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use proptest::collection::vec;
use proptest::option;
use proptest::prelude::any;
use proptest::sample::select;
use proptest::strategy::{BoxedStrategy, Strategy, Union, ValueTree};
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};

use crate::scenario::{Delivery, RepoFile, Scenario, Stub};

/// Repository of the payload fixture `pr.payload`.
const REPO: &str = "shine2lay/MergeableTest";
/// API path of [`REPO`].
const REPO_PATH: &str = "/repos/shine2lay/MergeableTest";
/// Number of the pull request of `pr.payload`.
const PULL: u64 = 49;
/// Organisation settings every case uses: configuration from the pull
/// request's head, no cache, no organisation default.
const SETTINGS: &str = "version: 1\nmergeable:\n  use_config_from_pull_request: true\n  use_config_cache: false\n  use_org_as_default_config: false\n";

/// Value kind of a setting.
#[derive(Clone, Copy)]
enum Kind {
    Count,
    Days,
    Boolean,
    Message,
    Regex,
    /// A regex or a list of them (`['string', 'array']` in the tables).
    RegexOrList,
    RegexFlag,
    /// A prefix or suffix, or a list of them.
    Match,
    Logins,
    Labels,
    Globs,
    File,
    Files,
    Teams,
    Template,
    Choice(&'static [&'static str]),
    Group(&'static [Setting]),
}

/// One key of a settings table.
#[derive(Clone, Copy)]
struct Setting {
    key: &'static str,
    kind: Kind,
    /// Always generated: the reference fails without it (e.g. `regex` of
    /// `must_include`, `count` of `min`). The others, which the reference
    /// reads only when present, may be absent.
    required: bool,
}

const fn req(key: &'static str, kind: Kind) -> Setting {
    Setting {
        key,
        kind,
        required: true,
    }
}

const fn opt(key: &'static str, kind: Kind) -> Setting {
    Setting {
        key,
        kind,
        required: false,
    }
}

const MESSAGE: Setting = opt("message", Kind::Message);
const REGEX_LIST_OPTION: &[Setting] = &[
    req("regex", Kind::RegexOrList),
    opt("regex_flag", Kind::RegexFlag),
    MESSAGE,
];
const REGEX_OPTION: &[Setting] = &[
    req("regex", Kind::Regex),
    opt("regex_flag", Kind::RegexFlag),
    MESSAGE,
];
const MATCH_OPTION: &[Setting] = &[req("match", Kind::Match), MESSAGE];
const COUNT_OPTION: &[Setting] = &[req("count", Kind::Count), MESSAGE];
const NO_EMPTY_OPTION: &[Setting] = &[req("enabled", Kind::Boolean), MESSAGE];
const DAYS_OPTION: &[Setting] = &[req("days", Kind::Days), MESSAGE];
const CHANGESET_REGEX_OPTION: &[Setting] = &[
    req("regex", Kind::RegexOrList),
    opt("regex_flag", Kind::RegexFlag),
    MESSAGE,
    opt("all", Kind::Boolean),
];

const NO_EMPTY: Setting = opt("no_empty", Kind::Group(NO_EMPTY_OPTION));
const MUST_INCLUDE: Setting = opt("must_include", Kind::Group(REGEX_LIST_OPTION));
const MUST_EXCLUDE: Setting = opt("must_exclude", Kind::Group(REGEX_LIST_OPTION));
const BEGINS_WITH: Setting = opt("begins_with", Kind::Group(MATCH_OPTION));
const ENDS_WITH: Setting = opt("ends_with", Kind::Group(MATCH_OPTION));
const MIN: Setting = opt("min", Kind::Group(COUNT_OPTION));
const MAX: Setting = opt("max", Kind::Group(COUNT_OPTION));
const TEXT_OPTIONS: &[Setting] = &[NO_EMPTY, MUST_INCLUDE, MUST_EXCLUDE, BEGINS_WITH, ENDS_WITH];

/// Validators and their settings; the simplest first.
const VALIDATORS: &[(&str, &[Setting])] = &[
    ("title", TEXT_OPTIONS),
    ("description", TEXT_OPTIONS),
    ("milestone", TEXT_OPTIONS),
    (
        "label",
        &[
            NO_EMPTY,
            MUST_INCLUDE,
            MUST_EXCLUDE,
            BEGINS_WITH,
            ENDS_WITH,
            MIN,
            MAX,
        ],
    ),
    ("baseRef", &[MUST_INCLUDE, MUST_EXCLUDE]),
    ("headRef", &[MUST_INCLUDE, MUST_EXCLUDE]),
    ("assignee", &[MIN, MAX]),
    (
        "age",
        &[
            opt("updated_at", Kind::Group(DAYS_OPTION)),
            opt("created_at", Kind::Group(DAYS_OPTION)),
        ],
    ),
    (
        "author",
        &[
            opt("must_include", Kind::Group(REGEX_OPTION)),
            opt("must_exclude", Kind::Group(REGEX_OPTION)),
            opt("one_of", Kind::Logins),
            opt("none_of", Kind::Logins),
        ],
    ),
    (
        "approvals",
        &[
            MIN,
            MAX,
            opt(
                "required",
                Kind::Group(&[
                    opt("reviewers", Kind::Logins),
                    opt("assignees", Kind::Boolean),
                    opt("requested_reviewers", Kind::Boolean),
                    MESSAGE,
                ]),
            ),
            opt(
                "block",
                Kind::Group(&[opt("changes_requested", Kind::Boolean), MESSAGE]),
            ),
            opt("limit", Kind::Group(&[opt("users", Kind::Logins)])),
            opt("exclude", Kind::Group(&[opt("users", Kind::Logins)])),
        ],
    ),
    (
        "changeset",
        &[
            NO_EMPTY,
            opt("must_include", Kind::Group(CHANGESET_REGEX_OPTION)),
            opt("must_exclude", Kind::Group(CHANGESET_REGEX_OPTION)),
            BEGINS_WITH,
            ENDS_WITH,
            MIN,
            MAX,
            opt(
                "files",
                Kind::Group(&[
                    opt("added", Kind::Boolean),
                    opt("modified", Kind::Boolean),
                    opt("removed", Kind::Boolean),
                ]),
            ),
        ],
    ),
    (
        "size",
        &[
            opt("match", Kind::Globs),
            opt("ignore", Kind::Globs),
            opt(
                "lines",
                Kind::Group(&[
                    opt("total", Kind::Group(COUNT_OPTION)),
                    opt("max", Kind::Group(COUNT_OPTION)),
                    opt("additions", Kind::Group(COUNT_OPTION)),
                    opt("deletions", Kind::Group(COUNT_OPTION)),
                ]),
            ),
        ],
    ),
    (
        "commit",
        &[opt(
            "message",
            Kind::Group(&[
                req("regex", Kind::Regex),
                opt("regex_flag", Kind::RegexFlag),
                MESSAGE,
                opt("message_type", Kind::Choice(&["custom", ""])),
                opt("skip_merge", Kind::Boolean),
                opt("oldest_only", Kind::Boolean),
                opt("newest_only", Kind::Boolean),
                opt("single_commit_only", Kind::Boolean),
            ]),
        )],
    ),
    (
        "lastComment",
        &[
            MUST_INCLUDE,
            MUST_EXCLUDE,
            opt(
                "comment_author",
                Kind::Group(&[
                    opt("one_of", Kind::Logins),
                    opt("none_of", Kind::Logins),
                    opt("no_bots", Kind::Boolean),
                ]),
            ),
        ],
    ),
    (
        "dependent",
        &[
            opt("files", Kind::Files),
            MESSAGE,
            opt(
                "changed",
                Kind::Group(&[
                    req("file", Kind::File),
                    opt("required", Kind::Files),
                    opt("files", Kind::Files),
                ]),
            ),
        ],
    ),
];

/// The logical operators of validators (key `validate`) and filters (key `filter`).
const OPERATORS: &[&str] = &["and", "or", "not"];

/// Filters and their settings, except `payload` (see [`PAYLOAD_CHECK`]).
const FILTERS: &[(&str, &[Setting])] = &[
    (
        "author",
        &[
            opt("must_include", Kind::Group(REGEX_OPTION)),
            opt("must_exclude", Kind::Group(REGEX_OPTION)),
            opt("one_of", Kind::Logins),
            opt("none_of", Kind::Logins),
        ],
    ),
    (
        "baseRef",
        &[
            opt("must_include", Kind::Group(REGEX_OPTION)),
            opt("must_exclude", Kind::Group(REGEX_OPTION)),
        ],
    ),
    (
        "repository",
        &[
            opt(
                "visibility",
                Kind::Choice(&["public", "private", "internal"]),
            ),
            opt(
                "name",
                Kind::Group(&[
                    opt("must_include", Kind::Group(REGEX_OPTION)),
                    opt("must_exclude", Kind::Group(REGEX_OPTION)),
                ]),
            ),
        ],
    ),
];

/// Payload fields the `payload` filter checks (`docs/filters/payload.rst`).
const PAYLOAD_FIELDS: &[(&str, &str)] = &[
    ("pull_request", "title"),
    ("pull_request", "body"),
    ("pull_request", "draft"),
    ("pull_request", "labels"),
    ("sender", "login"),
];

/// The checks of one `payload` filter field.
const PAYLOAD_CHECK: &[Setting] = &[
    opt(
        "must_include",
        Kind::Group(&[
            req("regex", Kind::Regex),
            opt("regex_flag", Kind::RegexFlag),
            opt("key", Kind::Choice(&["name"])),
        ]),
    ),
    opt(
        "must_exclude",
        Kind::Group(&[
            req("regex", Kind::Regex),
            opt("regex_flag", Kind::RegexFlag),
            opt("key", Kind::Choice(&["name"])),
        ]),
    ),
    opt("one_of", Kind::Logins),
    opt("none_of", Kind::Logins),
    opt("boolean", Kind::Group(&[req("match", Kind::Boolean)])),
];

/// Actions and their settings; the default action `checks` first.
const ACTIONS: &[(&str, &[Setting])] = &[
    (
        "checks",
        &[
            opt(
                "status",
                Kind::Choice(&[
                    "success",
                    "failure",
                    "neutral",
                    "cancelled",
                    "timed_out",
                    "action_required",
                ]),
            ),
            opt(
                "payload",
                Kind::Group(&[
                    opt("title", Kind::Template),
                    opt("summary", Kind::Template),
                    opt("text", Kind::Template),
                ]),
            ),
        ],
    ),
    (
        "comment",
        &[
            req("payload", Kind::Group(&[req("body", Kind::Template)])),
            opt("leave_old_comment", Kind::Boolean),
        ],
    ),
    (
        "labels",
        &[
            opt("add", Kind::Labels),
            opt("replace", Kind::Labels),
            opt("delete", Kind::Labels),
            opt("labels", Kind::Labels),
            opt("mode", Kind::Choice(&["add", "replace", "delete"])),
        ],
    ),
    ("assign", &[req("assignees", Kind::Logins)]),
    (
        "request_review",
        &[opt("reviewers", Kind::Logins), opt("teams", Kind::Teams)],
    ),
    ("close", &[]),
    (
        "merge",
        &[
            opt("merge_method", Kind::Choice(&["merge", "rebase", "squash"])),
            opt("commit_title", Kind::Template),
            opt("commit_message", Kind::Template),
        ],
    ),
];

/// Values of a rule's `when`; the first matches every pull request delivery,
/// the first [`USUAL_WHENS`] the delivery's action unless it is mutated.
const WHENS: &[&str] = &[
    "pull_request.*",
    "pull_request.edited",
    "pull_request.opened, pull_request.edited",
    "pull_request.opened",
    "pull_request.synchronize",
];
const USUAL_WHENS: usize = 3;

/// Pull request webhook actions the delivery may carry.
const PR_ACTIONS: &[&str] = &[
    "opened",
    "synchronize",
    "reopened",
    "labeled",
    "ready_for_review",
    "closed",
];

/// Users of the world: the author of `pr.payload` first.
const LOGINS: &[&str] = &["shine2lay", "userA", "userB", "octocat"];
/// The bot login mergeable derives without `APP_NAME`.
const BOT: &str = "Mergeable[bot]";
/// Logins a configuration names: users and the special annotations.
const CONFIG_LOGINS: &[&str] = &[
    "shine2lay",
    "userA",
    "userB",
    "octocat",
    "@author",
    "@sender",
    "@bot",
];
/// Every login an assign action can check (the annotations resolve to these).
const ASSIGNABLE: &[&str] = &["shine2lay", "userA", "userB", "octocat", BOT];

const TEXTS: &[&str] = &[
    "[WIP] Test3",
    "feat: add fuzzing",
    "fix: JIRA-12 crash",
    "",
    "WIP",
    "Ünïcödé ✓",
    "line one\nline two",
    "test1 thing",
];
const REGEXES: &[&str] = &["wip", "^feat", "JIRA-\\d+", "test$", ".*", "Ready", "["];
const REGEX_FLAGS: &[&str] = &["i", "none", "gi", ""];
const AFFIXES: &[&str] = &["[WIP]", "feat", "fix:", "test", ""];
const MESSAGES: &[&str] = &["Custom message", "@author please fix this", ""];
const LABELS: &[&str] = &["bug", "WIP", "Ready to Merge", "feature", "do not merge"];
const GLOBS: &[&str] = &["**/*.md", "src/**", "*.js", "docs/*"];
const FILENAMES: &[&str] = &[
    "README.md",
    "src/index.js",
    "docs/guide.md",
    "package.json",
    "src/lib/util.js",
];
const FILE_STATUSES: &[&str] = &["modified", "added", "removed", "renamed"];
const REVIEW_STATES: &[&str] = &["APPROVED", "CHANGES_REQUESTED", "COMMENTED", "DISMISSED"];
const COMMIT_MESSAGES: &[&str] = &[
    "feat: add fuzzing",
    "fix: JIRA-12 crash",
    "Merge branch 'main' into test3",
    "WIP",
    "",
];
const TEMPLATES: &[&str] = &[
    "plain text",
    "{{validationStatus}}",
    "{{toUpperCase validationStatus}}: {{passCount}} of {{validationCount}}",
    "{{#each validationSuites}}{{name}}={{status}} {{/each}}",
    "Hi @author, @sender on @repository at {{formatDate}}",
    "{{title}} / {{body}} / {{formatDate created_at}}",
    "{{unclosed",
];
const BRANCHES: &[&str] = &["master", "main", "feature/fuzz", "release-1.0"];
const RULE_NAMES: &[&str] = &["Fuzz rule", "Ünïcödé rule"];
const MILESTONES: &[&str] = &["v1.0", "Backlog", ""];
const TIMESTAMPS: &[&str] = &["2023-12-31T00:00:00Z", "2019-05-04T19:46:32Z"];
/// Ids of the generated issue comments; each has a `DELETE` stub.
const FIRST_COMMENT_ID: u64 = 900;
const MAX_COMMENTS: usize = 3;

/// Probability of generating an optional setting.
const OPTIONAL: f64 = 0.35;

fn text(values: &'static [&'static str]) -> BoxedStrategy<Value> {
    select(values).prop_map(Value::from).boxed()
}

fn list(values: &'static [&'static str]) -> BoxedStrategy<Value> {
    vec(select(values), 0..=3)
        .prop_map(|items| json!(items))
        .boxed()
}

fn one_or_list(values: &'static [&'static str]) -> BoxedStrategy<Value> {
    Union::new([
        text(values),
        vec(select(values), 1..=3)
            .prop_map(|items| json!(items))
            .boxed(),
    ])
    .boxed()
}

fn value(kind: Kind) -> BoxedStrategy<Value> {
    match kind {
        Kind::Count => (0u64..=4).prop_map(Value::from).boxed(),
        Kind::Days => select(&[1u64, 365, 5000][..]).prop_map(Value::from).boxed(),
        Kind::Boolean => any::<bool>().prop_map(Value::from).boxed(),
        Kind::Message => text(MESSAGES),
        Kind::Regex => text(REGEXES),
        Kind::RegexOrList => one_or_list(REGEXES),
        Kind::RegexFlag => text(REGEX_FLAGS),
        Kind::Match => one_or_list(AFFIXES),
        Kind::Logins => list(CONFIG_LOGINS),
        Kind::Labels => list(LABELS),
        Kind::Globs => list(GLOBS),
        Kind::File => text(FILENAMES),
        Kind::Files => list(FILENAMES),
        Kind::Teams => list(&["team-a", "team-b"]),
        Kind::Template => text(TEMPLATES),
        Kind::Choice(values) => text(values),
        Kind::Group(settings) => object(settings).prop_map(Value::Object).boxed(),
    }
}

/// An object of `settings`: every required key, some optional ones.
fn object(settings: &'static [Setting]) -> BoxedStrategy<Map<String, Value>> {
    let entries: Vec<BoxedStrategy<Option<(String, Value)>>> = settings
        .iter()
        .map(|setting| {
            let entry = value(setting.kind).prop_map(|value| (setting.key.to_owned(), value));
            if setting.required {
                entry.prop_map(Some).boxed()
            } else {
                option::weighted(OPTIONAL, entry).boxed()
            }
        })
        .collect();
    entries
        .prop_map(|entries| entries.into_iter().flatten().collect())
        .boxed()
}

/// One entry of `table` with `do: <name>`.
fn named(table: &'static [(&'static str, &'static [Setting])]) -> BoxedStrategy<Value> {
    Union::new(table.iter().map(|(name, settings)| {
        object(settings)
            .prop_map(move |mut map| {
                map.insert("do".to_owned(), (*name).into());
                Value::Object(map)
            })
            .boxed()
    }))
    .boxed()
}

/// `leaf` nested in up to two levels of and/or/not, whose list is under `key`.
fn with_operators(leaf: BoxedStrategy<Value>, key: &'static str) -> BoxedStrategy<Value> {
    leaf.prop_recursive(2, 8, 3, move |inner| {
        (select(OPERATORS), vec(inner, 1..=3))
            .prop_map(move |(operator, operands)| json!({"do": operator, key: operands}))
    })
    .boxed()
}

fn validator() -> BoxedStrategy<Value> {
    with_operators(named(VALIDATORS), "validate")
}

fn filter() -> BoxedStrategy<Value> {
    let payload = (select(PAYLOAD_FIELDS), object(PAYLOAD_CHECK))
        .prop_map(|((parent, field), check)| json!({"do": "payload", parent: {field: check}}));
    with_operators(
        Union::new([named(FILTERS), payload.boxed()]).boxed(),
        "filter",
    )
}

fn actions() -> BoxedStrategy<Option<Vec<Value>>> {
    option::weighted(OPTIONAL, vec(named(ACTIONS), 1..=2)).boxed()
}

fn when() -> BoxedStrategy<&'static str> {
    proptest::prop_oneof![
        4 => select(&WHENS[..USUAL_WHENS]),
        1 => select(&WHENS[USUAL_WHENS..]),
    ]
    .boxed()
}

fn rule() -> BoxedStrategy<Value> {
    (
        when(),
        option::weighted(0.2, select(RULE_NAMES)),
        option::weighted(OPTIONAL, vec(filter(), 1..=2)),
        vec(validator(), 0..=3),
        (actions(), actions(), actions()),
    )
        .prop_map(|(when, name, filters, validators, (pass, fail, error))| {
            let mut rule = Map::new();
            rule.insert("when".to_owned(), when.into());
            if let Some(name) = name {
                rule.insert("name".to_owned(), name.into());
            }
            if let Some(filters) = filters {
                rule.insert("filter".to_owned(), filters.into());
            }
            rule.insert("validate".to_owned(), validators.into());
            for (outcome, actions) in [("pass", pass), ("fail", fail), ("error", error)] {
                if let Some(actions) = actions {
                    rule.insert(outcome.to_owned(), actions.into());
                }
            }
            Value::Object(rule)
        })
        .boxed()
}

/// A version 2 configuration, as JSON text.
fn configuration() -> BoxedStrategy<String> {
    vec(rule(), 1..=2)
        .prop_map(|rules| {
            serde_json::to_string_pretty(&json!({"version": 2, "mergeable": rules}))
                .expect("a JSON value serializes")
        })
        .boxed()
}

/// A user object as in webhook payloads: one id per login of [`LOGINS`], the
/// author of `pr.payload` keeping the id the fixture gives it.
fn user(login: &str) -> Value {
    let index = LOGINS
        .iter()
        .position(|known| *known == login)
        .expect("a login of the world");
    let id = if index == 0 {
        5_243_508
    } else {
        7_000_000 + index as u64
    };
    json!({"login": login, "id": id, "type": "User"})
}

fn users(logins: &[&str]) -> Value {
    logins.iter().map(|login| user(login)).collect()
}

/// A JSON merge patch of `pr.payload`; empty when nothing changes.
fn payload_patch() -> BoxedStrategy<Value> {
    let weighted_text =
        |values: &'static [&'static str]| option::weighted(OPTIONAL, select(values)).boxed();
    let people = (
        weighted_text(LOGINS),
        option::weighted(OPTIONAL, vec(select(LOGINS), 0..=3)),
        option::weighted(OPTIONAL, vec(select(LOGINS), 0..=3)),
    );
    let content = (
        weighted_text(PR_ACTIONS),
        weighted_text(TEXTS),
        weighted_text(TEXTS),
        option::weighted(OPTIONAL, any::<bool>()),
        option::weighted(OPTIONAL, option::of(select(MILESTONES))),
        weighted_text(TIMESTAMPS),
    );
    let refs = (
        weighted_text(BRANCHES),
        weighted_text(BRANCHES),
        option::weighted(OPTIONAL, any::<bool>()),
    );
    (content, people, refs)
        .prop_map(
            |(
                (action, title, body, draft, milestone, created_at),
                (author, assignees, reviewers),
                (base, head, private),
            )| {
                let mut pull = Map::new();
                let mut set = |key: &str, value: Option<Value>| {
                    if let Some(value) = value {
                        pull.insert(key.to_owned(), value);
                    }
                };
                set("title", title.map(Value::from));
                set("body", body.map(Value::from));
                set("draft", draft.map(Value::from));
                set(
                    "milestone",
                    milestone
                        .map(|title| title.map_or(Value::Null, |title| json!({"title": title}))),
                );
                set("created_at", created_at.map(Value::from));
                set("user", author.map(user));
                set("assignees", assignees.map(|logins| users(&logins)));
                set(
                    "requested_reviewers",
                    reviewers.map(|logins| users(&logins)),
                );
                let mut base_patch = Map::new();
                if let Some(base) = base {
                    base_patch.insert("ref".to_owned(), base.into());
                }
                if let Some(private) = private {
                    base_patch.insert("repo".to_owned(), json!({"private": private}));
                }
                if !base_patch.is_empty() {
                    pull.insert("base".to_owned(), Value::Object(base_patch));
                }
                if let Some(head) = head {
                    pull.insert("head".to_owned(), json!({"ref": head}));
                }
                let mut patch = Map::new();
                if let Some(action) = action {
                    patch.insert("action".to_owned(), action.into());
                }
                if !pull.is_empty() {
                    patch.insert("pull_request".to_owned(), Value::Object(pull));
                }
                Value::Object(patch)
            },
        )
        .boxed()
}

/// A listing response: the fixture's element once per item, or now and then
/// an error status.
fn listing(fixture: &'static str, items: BoxedStrategy<Vec<Value>>) -> BoxedStrategy<Value> {
    proptest::prop_oneof![
        19 => items.prop_map(move |items| json!({"status": 200, "body_fixture": fixture, "body_items": items})),
        1 => select(&[404u16, 500][..]).prop_map(error_response),
    ]
    .boxed()
}

fn error_response(status: u16) -> Value {
    let message = if status == 404 {
        "Not Found"
    } else {
        "Server Error"
    };
    json!({"status": status, "body": {"message": message}})
}

fn stub(method: &str, path: &str, response: Value) -> Value {
    let mut stub = json!({"request": {"method": method, "path": path}});
    stub["responses"] = Value::Array(vec![response]);
    stub
}

fn pull_path() -> String {
    format!("{REPO_PATH}/pulls/{PULL}")
}

fn issue_path() -> String {
    format!("{REPO_PATH}/issues/{PULL}")
}

/// Stubs of the listings the grammar reads, each with generated items.
fn listing_stubs() -> BoxedStrategy<Vec<Value>> {
    let files = vec(
        (
            select(FILENAMES),
            select(FILE_STATUSES),
            0u64..=20,
            0u64..=20,
        ),
        0..=4,
    )
    .prop_map(|files| {
        files
            .into_iter()
            .map(|(filename, status, additions, deletions)| {
                json!({"filename": filename, "status": status, "additions": additions,
                       "deletions": deletions, "changes": additions + deletions})
            })
            .collect()
    });
    let commenters: &'static [&'static str] = &["shine2lay", "userA", "userB", "octocat", BOT];
    let comments =
        vec((select(commenters), select(TEXTS)), 0..=MAX_COMMENTS).prop_map(|comments| {
            comments
                .into_iter()
                .zip(FIRST_COMMENT_ID..)
                .map(
                    |((login, body), id)| json!({"id": id, "user": {"login": login}, "body": body}),
                )
                .collect()
        });
    let labels = vec(select(LABELS), 0..=3).prop_map(|labels| {
        labels
            .into_iter()
            .map(|name| json!({"name": name}))
            .collect()
    });
    let reviews = vec((select(LOGINS), select(REVIEW_STATES)), 0..=4).prop_map(|reviews| {
        reviews
            .into_iter()
            .enumerate()
            .map(|(index, (login, state))| {
                json!({"user": {"login": login}, "state": state,
                       "submitted_at": format!("2023-12-31T00:00:{index:02}Z")})
            })
            .collect()
    });
    let commits = vec((select(COMMIT_MESSAGES), 1usize..=2), 0..=3).prop_map(|commits| {
        commits
            .into_iter()
            .enumerate()
            .map(|(index, (message, parents))| {
                let parents: Vec<Value> = (0..parents)
                    .map(|parent| json!({"sha": format!("{:040x}", index * 2 + parent + 1)}))
                    .collect();
                json!({"commit": {"message": message,
                                  "author": {"date": format!("2023-12-31T00:{index:02}:00Z")}},
                       "parents": parents})
            })
            .collect()
    });
    let collaborators = vec(select(LOGINS), 0..=3).prop_map(|logins| {
        logins
            .into_iter()
            .map(|login| json!({"login": login}))
            .collect()
    });
    (
        listing("pulls.list-files", files.boxed()),
        listing("issues.list-comments", comments.boxed()),
        listing("issues.list-labels-on-issue", labels.boxed()),
        listing("pulls.list-reviews", reviews.boxed()),
        listing("pulls.list-commits", commits.boxed()),
        listing("repos.list-collaborators", collaborators.boxed()),
    )
        .prop_map(
            |(files, comments, labels, reviews, commits, collaborators)| {
                let (pull, issue) = (pull_path(), issue_path());
                vec![
                    stub("GET", &format!("{pull}/files"), files),
                    stub("GET", &format!("{issue}/comments"), comments),
                    stub("GET", &format!("{issue}/labels"), labels),
                    stub("GET", &format!("{pull}/reviews"), reviews),
                    stub("GET", &format!("{pull}/commits"), commits),
                    stub("GET", &format!("{REPO_PATH}/collaborators"), collaborators),
                ]
            },
        )
        .boxed()
}

/// Stubs of the checks of the assign and merge actions, with generated
/// answers: whether each login can be assigned, whether the pull request is
/// merged, and its state.
fn check_stubs() -> BoxedStrategy<Vec<Value>> {
    let no_content_or_not_found = |yes: bool| {
        if yes {
            json!({"status": 204})
        } else {
            error_response(404)
        }
    };
    (
        vec(any::<bool>(), ASSIGNABLE.len()),
        any::<bool>(),
        select(&["open", "closed"][..]),
        select(&["clean", "blocked", "dirty"][..]),
    )
        .prop_map(move |(assignable, merged, state, mergeable_state)| {
            let pull = pull_path();
            let mut stubs: Vec<Value> = ASSIGNABLE
                .iter()
                .zip(assignable)
                .map(|(login, assignable)| {
                    let login = utf8_percent_encode(login, NON_ALPHANUMERIC);
                    stub(
                        "GET",
                        &format!("{REPO_PATH}/assignees/{login}"),
                        no_content_or_not_found(assignable),
                    )
                })
                .collect();
            stubs.push(stub(
                "GET",
                &format!("{pull}/merge"),
                no_content_or_not_found(merged),
            ));
            stubs.push(stub(
                "GET",
                &pull,
                json!({"status": 200, "body_fixture": "pulls.get",
                       "body_patch": {"state": state, "mergeable_state": mergeable_state}}),
            ));
            stubs
        })
        .boxed()
}

/// Stubs of the writes of the actions, all successful.
fn write_stubs() -> Vec<Value> {
    let (pull, issue) = (pull_path(), issue_path());
    let mut stubs = vec![
        stub(
            "PUT",
            &format!("{pull}/merge"),
            fixture_response(200, "pulls.merge"),
        ),
        stub(
            "POST",
            &format!("{pull}/requested_reviewers"),
            fixture_response(201, "pulls.request-reviewers"),
        ),
        stub(
            "POST",
            &format!("{issue}/comments"),
            fixture_response(201, "issues.create-comment"),
        ),
        stub(
            "POST",
            &format!("{issue}/labels"),
            fixture_response(200, "issues.list-labels-on-issue"),
        ),
        stub(
            "PUT",
            &format!("{issue}/labels"),
            fixture_response(200, "issues.list-labels-on-issue"),
        ),
        stub(
            "POST",
            &format!("{issue}/assignees"),
            fixture_response(201, "issues.get"),
        ),
        stub("PATCH", &issue, fixture_response(200, "issues.get")),
    ];
    stubs.extend((FIRST_COMMENT_ID..).take(MAX_COMMENTS).map(|id| {
        stub(
            "DELETE",
            &format!("{REPO_PATH}/issues/comments/{id}"),
            json!({"status": 204}),
        )
    }));
    stubs
}

/// The GitHub stubs of the world: listings with generated items, assignee
/// and merge checks with generated answers, and successful writes.
fn world_stubs() -> BoxedStrategy<Vec<Stub>> {
    (listing_stubs(), check_stubs())
        .prop_map(|(listings, checks)| {
            let stubs = [listings, checks, write_stubs()].concat();
            serde_json::from_value(Value::Array(stubs)).expect("generated stubs fit the schema")
        })
        .boxed()
}

fn fixture_response(status: u16, fixture: &str) -> Value {
    json!({"status": status, "body_fixture": fixture})
}

/// Generates scenarios in the world of the payload fixture `pr.payload`: a
/// mutated pull request delivery, a configuration from the validator,
/// filter and action grammar, and GitHub stubs with varied responses.
pub fn scenario_strategy() -> BoxedStrategy<Scenario> {
    (configuration(), payload_patch(), world_stubs())
        .prop_map(|(config, patch, stubs)| Scenario {
            id: String::new(),
            source: Vec::new(),
            notes: None,
            bugs: Vec::new(),
            undefined: false,
            env: BTreeMap::new(),
            now: None,
            files: vec![
                RepoFile {
                    repo: REPO.to_owned(),
                    path: ".github/mergeable.yml".to_owned(),
                    git_ref: None,
                    content: config,
                },
                RepoFile {
                    repo: "shine2lay/.github".to_owned(),
                    path: ".github/mergeable.settings.yml".to_owned(),
                    git_ref: None,
                    content: SETTINGS.to_owned(),
                },
            ],
            stubs,
            presets: vec!["pr_payload_flow".to_owned()],
            jira: Vec::new(),
            web: Vec::new(),
            events: vec![Delivery {
                event: "pull_request".to_owned(),
                fixture: "pr.payload".to_owned(),
                patch,
            }],
            http: Vec::new(),
            steps: Vec::new(),
            redis: None,
            racy_reads: Vec::new(),
            expected: None,
        })
        .boxed()
}

/// The scenario as a scenario file; top-level keys holding their default are left out.
///
/// # Panics
/// When the scenario cannot be serialized, which a [`Scenario`] always can.
#[must_use]
pub fn render(scenario: &Scenario) -> String {
    let Value::Object(mut fields) = serde_json::to_value(scenario).expect("a scenario serializes")
    else {
        unreachable!("a scenario serializes to an object");
    };
    fields.retain(|_, value| match value {
        Value::Null | Value::Bool(false) => false,
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
        Value::Bool(true) | Value::Number(_) | Value::String(_) => true,
    });
    serde_saphyr::to_string(&Value::Object(fields)).expect("a JSON value serializes as YAML")
}

/// The file of a fuzz case: its name, the first 16 hex digits of the SHA-256
/// of the scenario as rendered, and its text, with `source: [fuzz:<name>]`
/// and `notes` set.
#[must_use]
pub fn case_file(scenario: &Scenario, notes: &str) -> (String, String) {
    let digest = Sha256::digest(render(scenario).as_bytes());
    let name = digest[..8]
        .iter()
        .fold(String::with_capacity(16), |mut name, byte| {
            let _ = write!(name, "{byte:02x}");
            name
        });
    let case = Scenario {
        source: vec![format!("fuzz:{name}")],
        notes: Some(notes.to_owned()),
        ..scenario.clone()
    };
    let text = render(&case);
    (name, text)
}

/// A test runner whose generation depends only on `seed` and `stream`, so
/// that each worker of a fuzz run generates its own reproducible sequence.
#[must_use]
pub fn runner(seed: u64, stream: u64) -> TestRunner {
    let mut bytes = [0u8; 32];
    bytes[..8].copy_from_slice(&seed.to_le_bytes());
    bytes[8..16].copy_from_slice(&stream.to_le_bytes());
    TestRunner::new_with_rng(
        Config::default(),
        TestRng::from_seed(RngAlgorithm::ChaCha, &bytes),
    )
}

/// Shrinks the failing case `tree` holds (it failed with `failure`): tries
/// simpler cases, each run by `fails` (`Some` with the failure when it still
/// fails), at most `max_runs` of them. Returns the simplest failing case found
/// with its failure.
pub fn shrink<T: ValueTree, R>(
    tree: &mut T,
    failure: R,
    max_runs: usize,
    mut fails: impl FnMut(&T::Value) -> Option<R>,
) -> (T::Value, R) {
    let mut simplest = (tree.current(), failure);
    if !tree.simplify() {
        return simplest;
    }
    for _ in 0..max_runs {
        let candidate = tree.current();
        let next = match fails(&candidate) {
            Some(failure) => {
                simplest = (candidate, failure);
                tree.simplify()
            }
            None => tree.complicate(),
        };
        if !next {
            break;
        }
    }
    simplest
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use proptest::prelude::*;
    use proptest::strategy::ValueTree;
    use serde_json::{Value, json};

    use super::*;
    use crate::scenario::parse;

    fn config(scenario: &Scenario) -> Value {
        let file = scenario
            .files
            .iter()
            .find(|file| file.path == ".github/mergeable.yml")
            .expect("a configuration file");
        serde_json::from_str(&file.content).expect("the configuration is JSON")
    }

    fn table<'a>(tables: &'a [(&str, &[Setting])], name: &str) -> Option<&'a [Setting]> {
        tables
            .iter()
            .find(|(entry, _)| *entry == name)
            .map(|(_, settings)| *settings)
    }

    /// Fails unless every key of `object` is one of `settings`, recursively for groups.
    fn assert_keys(object: &Value, settings: &[Setting], skip: &[&str]) {
        let object = object.as_object().expect("an object");
        for (key, value) in object {
            if skip.contains(&key.as_str()) {
                continue;
            }
            let setting = settings
                .iter()
                .find(|setting| setting.key == key)
                .unwrap_or_else(|| panic!("`{key}` is not in the grammar: {object:?}"));
            if let Kind::Group(inner) = setting.kind {
                assert_keys(value, inner, &[]);
            }
        }
        for setting in settings.iter().filter(|setting| setting.required) {
            assert!(
                object.contains_key(setting.key),
                "`{}` missing",
                setting.key
            );
        }
    }

    fn assert_validator(validator: &Value) {
        let name = validator["do"].as_str().expect("`do`");
        if OPERATORS.contains(&name) {
            let inner = validator["validate"].as_array().expect("`validate` list");
            assert_ne!(inner.len(), 0);
            inner.iter().for_each(assert_validator);
        } else {
            let settings = table(VALIDATORS, name).unwrap_or_else(|| panic!("validator {name}"));
            assert_keys(validator, settings, &["do"]);
        }
    }

    fn assert_filter(filter: &Value) {
        let name = filter["do"].as_str().expect("`do`");
        if OPERATORS.contains(&name) {
            let inner = filter["filter"].as_array().expect("`filter` list");
            assert_ne!(inner.len(), 0);
            inner.iter().for_each(assert_filter);
        } else if name == "payload" {
            let (parent, fields) = filter
                .as_object()
                .unwrap()
                .iter()
                .find(|(key, _)| *key != "do")
                .expect("a payload field");
            let (field, check) = fields.as_object().unwrap().iter().next().unwrap();
            assert!(
                PAYLOAD_FIELDS.contains(&(parent.as_str(), field.as_str())),
                "{parent}.{field}"
            );
            assert_keys(check, PAYLOAD_CHECK, &[]);
        } else {
            let settings = table(FILTERS, name).unwrap_or_else(|| panic!("filter {name}"));
            assert_keys(filter, settings, &["do"]);
        }
    }

    fn generate(seed: u64, count: usize) -> Vec<Scenario> {
        let mut runner = runner(seed, 0);
        let strategy = scenario_strategy();
        (0..count)
            .map(|_| strategy.new_tree(&mut runner).unwrap().current())
            .collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 64,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn every_generated_scenario_passes_the_loader(scenario in scenario_strategy()) {
            let text = render(&scenario);
            let reread: Scenario = serde_saphyr::from_str(&text).unwrap();
            prop_assert_eq!(&reread, &scenario, "{}", text);
            let loaded = parse(&text, Path::new("fuzz/case.yml"), "fuzz/case".to_owned());
            prop_assert!(loaded.is_ok(), "{:?}\n{}", loaded.err(), text);
        }

        #[test]
        fn configurations_use_only_the_grammar(scenario in scenario_strategy()) {
            let config = config(&scenario);
            prop_assert_eq!(&config["version"], &json!(2));
            let rules = config["mergeable"].as_array().unwrap();
            prop_assert!(!rules.is_empty());
            for rule in rules {
                prop_assert!(WHENS.contains(&rule["when"].as_str().unwrap()));
                rule["validate"].as_array().unwrap().iter().for_each(assert_validator);
                if let Some(filters) = rule.get("filter") {
                    filters.as_array().unwrap().iter().for_each(assert_filter);
                }
                for outcome in ["pass", "fail", "error"] {
                    for action in rule.get(outcome).and_then(Value::as_array).into_iter().flatten() {
                        let name = action["do"].as_str().unwrap();
                        let settings = table(ACTIONS, name).unwrap_or_else(|| panic!("action {name}"));
                        assert_keys(action, settings, &["do"]);
                    }
                }
            }
        }

        #[test]
        fn listings_fit_one_page_and_mutate_only_the_pull_request_delivery(scenario in scenario_strategy()) {
            prop_assert_eq!(scenario.events.len(), 1);
            prop_assert_eq!(scenario.events[0].event.as_str(), "pull_request");
            prop_assert_eq!(scenario.events[0].fixture.as_str(), "pr.payload");
            for stub in &scenario.stubs {
                for response in &stub.responses {
                    let items = response.body_items.as_ref().map_or(0, Vec::len);
                    prop_assert!(items <= 30, "{} items for {}", items, stub.request.path);
                }
            }
        }
    }

    fn setting(tables: &[(&str, &[Setting])], name: &str, keys: &[&str]) -> Setting {
        let mut settings = table(tables, name).unwrap_or_else(|| panic!("{name}"));
        let mut found = None;
        for key in keys {
            let current = *settings
                .iter()
                .find(|setting| setting.key == *key)
                .unwrap_or_else(|| panic!("{name}.{}", keys.join(".")));
            if let Kind::Group(inner) = current.kind {
                settings = inner;
            }
            found = Some(current);
        }
        found.expect("a key path")
    }

    #[test]
    fn keys_the_reference_reads_only_when_present_are_optional() {
        for (tables, name, keys) in [
            (FILTERS, "repository", &["name", "must_include"][..]),
            (VALIDATORS, "approvals", &["required", "reviewers"]),
            (VALIDATORS, "approvals", &["block", "changes_requested"]),
            (VALIDATORS, "approvals", &["limit", "users"]),
            (VALIDATORS, "approvals", &["exclude", "users"]),
            (VALIDATORS, "changeset", &["files", "added"]),
            (VALIDATORS, "size", &["lines", "total"]),
            (VALIDATORS, "lastComment", &["comment_author", "one_of"]),
            (VALIDATORS, "dependent", &["changed", "files"]),
            (ACTIONS, "checks", &["payload", "title"]),
        ] {
            assert!(
                !setting(tables, name, keys).required,
                "{name}.{}",
                keys.join(".")
            );
        }
    }

    #[test]
    fn every_when_can_match_a_pull_request_delivery() {
        for when in WHENS {
            assert!(
                when.split(", ")
                    .all(|event| event.starts_with("pull_request.")),
                "{when}"
            );
        }
    }

    #[test]
    fn same_seed_generates_the_same_scenarios() {
        assert_eq!(generate(7, 5), generate(7, 5));
        assert_ne!(generate(7, 5), generate(8, 5));
    }

    #[test]
    fn every_login_the_grammar_can_assign_has_an_assignee_check_stub() {
        for scenario in generate(3, 20) {
            for login in ASSIGNABLE {
                let encoded = utf8_percent_encode(login, NON_ALPHANUMERIC).to_string();
                let path = format!("{REPO_PATH}/assignees/{encoded}");
                assert!(
                    scenario.stubs.iter().any(|stub| stub.request.path == path),
                    "{path}"
                );
            }
        }
    }

    fn has_title_validator(scenario: &Scenario) -> bool {
        fn contains(validator: &Value) -> bool {
            validator["do"] == "title"
                || validator["validate"]
                    .as_array()
                    .is_some_and(|inner| inner.iter().any(contains))
        }
        config(scenario)["mergeable"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|rule| rule["validate"].as_array().unwrap())
            .any(contains)
    }

    // A union shrinks to an earlier alternative only when that one, which
    // is generated independently, still fails: an operator may remain
    // around the title validator, holding it alone.
    fn bare_title(validator: &Value) -> bool {
        validator == &json!({"do": "title"})
            || validator["validate"]
                .as_array()
                .is_some_and(|inner| inner.len() == 1 && bare_title(&inner[0]))
                && validator
                    .as_object()
                    .is_some_and(|object| object.len() == 2)
    }

    #[test]
    fn shrinking_reduces_a_failing_case_to_its_cause() {
        let mut runner = runner(11, 0);
        let strategy = scenario_strategy();
        let mut tree = loop {
            let tree = strategy.new_tree(&mut runner).unwrap();
            let current = tree.current();
            if has_title_validator(&current) && current.events[0].patch != json!({}) {
                break tree;
            }
        };
        let (minimal, ()) = shrink(&mut tree, (), 100_000, |candidate| {
            has_title_validator(candidate).then_some(())
        });
        assert!(has_title_validator(&minimal));
        let config = config(&minimal);
        let rules = config["mergeable"].as_array().unwrap();
        assert_eq!(rules.len(), 1, "{config}");
        assert_eq!(rules[0]["when"], WHENS[0], "{config}");
        assert_eq!(rules[0].as_object().unwrap().len(), 2, "{config}");
        let validators = rules[0]["validate"].as_array().unwrap();
        assert!(
            validators.len() == 1 && bare_title(&validators[0]),
            "{config}"
        );
        assert_eq!(minimal.events[0].patch, json!({}));
        for stub in &minimal.stubs {
            for response in &stub.responses {
                if let Some(items) = &response.body_items {
                    assert!(items.is_empty(), "{}", stub.request.path);
                    assert_eq!(response.status, 200, "{}", stub.request.path);
                }
            }
        }
    }

    #[test]
    fn shrinking_keeps_the_original_when_no_simpler_case_fails() {
        let mut runner = runner(5, 0);
        let mut tree = scenario_strategy().new_tree(&mut runner).unwrap();
        let original = tree.current();
        let (kept, report) = shrink(&mut tree, "original", 1000, |_| None::<&str>);
        assert_eq!(kept, original);
        assert_eq!(report, "original");
    }

    #[test]
    fn case_file_is_named_by_content_and_loads() {
        let scenario = generate(1, 1).remove(0);
        let (name, text) = case_file(&scenario, "mismatch report");
        assert_eq!(name.len(), 16);
        assert_eq!(case_file(&scenario, "another report").0, name);
        let loaded = parse(&text, Path::new("fuzz/x.yml"), "fuzz/x".to_owned()).unwrap();
        assert_eq!(loaded.source, [format!("fuzz:{name}")]);
        assert_eq!(loaded.notes.as_deref(), Some("mismatch report"));
        assert!(loaded.expected.is_none());
        assert!(!text.contains("expected"));
    }
}
