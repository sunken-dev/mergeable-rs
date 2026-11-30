# Bug ledger

JS bugs found in mergeable 2.17.3 (reference commit `6f552642173530981daf7bd8a0ba8483c6f0f882`). Until the parity tag they are preserved, never fixed (design G2); after the tag they are fixed and the status updated (design G4).

Entry format: one `##` section per bug, `## BUG-NNN: <title>`, with the fields `Kind` (behaviour | doc-mismatch | security | operational), `Found in` (file:line in the reference), `Scenario(s)`, `Behaviour (JS 2.17.3)`, `Expected per docs`, `Status` (preserved (phase 2) | fixed in <commit>).

## BUG-001: Redis password is read from CACHE_REDIS_HOST

- Kind: security
- Found in: reference/mergeable/lib/cache/cache.js:10
- Scenario(s): cache/redis_requirepass_equal_to_host_works_fail (a Redis with requirepass equal to the host value authenticates), cache/redis_password_env_ignored_fail (CACHE_REDIS_PASSWORD is ignored: WRONGPASS), cache/redis_storage_second_delivery_not_fetched_fail (works despite the bogus AUTH because the server has no password)
- Behaviour (JS 2.17.3): with `CACHE_STORAGE=redis`, the `cache-manager-ioredis` store is created with `password: process.env.CACHE_REDIS_HOST`. `CACHE_REDIS_PASSWORD` is never read. The Redis host name is sent as the AUTH password, and a real Redis password cannot be configured. The Redis error (WRONGPASS) surfaces in the "Github API Error occurred while fetching the config file ... Error from api:" item of the check run because the cache error goes through the config fetch's catch.
- Expected per docs: `.env.template:47` documents `CACHE_REDIS_PASSWORD` as the Redis password setting.
- Status: preserved (phase 2)

## BUG-002: size validator fetches diff_url without authentication and passes when it gets no diff

- Kind: operational
- Found in: reference/mergeable/lib/validators/size.js:178 (called from size.js:71)
- Scenario(s): validators/size/ignore_comments_diff_url_not_found_pass (the response); the web_requests of every validators/size/ignore_comments_* scenario record the request without an authorization header
- Behaviour (JS 2.17.3): with `lines.ignore_comments` set, `calculateChangesWithoutComments` calls `fetch(url)` (node-fetch) on the payload's `diff_url` with no Authorization header (the recorded request carries only `accept: */*`), no status check, and parses `response.text()` as a diff. The installation token is not used, unlike the `listFiles` call at size.js:68. When the response is not a diff, for example an HTTP 404 page, the text has no `diff --git` section, so the validator counts no changed file and returns pass (check run conclusion success, "1 validations were run") without any error or log: the size limit is silently not enforced. The scenario answers 404 with an HTML body, which is what the reports below describe for private repositories; the harness cannot reproduce GitHub's access control itself.
- Expected per docs: `docs/validators/size.rst` describes `ignore_comments` as not counting comments toward the line count; it says nothing about authentication, private repositories or a diff that cannot be fetched.
- Private-repository implication (INFERENCE, not documented by GitHub): GitHub's REST documentation lists the diff media type (`application/vnd.github.diff`) for pull requests but does not document the access rules of the web `.diff` URL. Community reports (for example github.com/orgs/community/discussions/25400 and github.com/PyGithub/PyGithub/issues/2768) say the web `.diff` URL of a private repository answers 404, also with an API token, and that the pull request API with the diff media type works. If that holds for the deployment's GitHub host, `ignore_comments` never enforces the limit for private repositories there.
- Status: preserved (phase 2)

## BUG-003: comment action does not await its comment chain, so any failing request in it ends the process

- Kind: behaviour
- Found in: reference/mergeable/lib/actions/comment.js:65-76 (the `commentables.map` callback has a block body without `return`), comment.js:5-11 (the chain: list the comments, delete the old Mergeable comments, post); consequence in reference/mergeable/lib/flex/lib/processWorkflow.js:138-162
- Scenario(s): actions/comment/post_failure_crash (the docker test in harness/src/run.rs, comment crash, also reproduces it), actions/comment/schedule_list_comments_failure_crash (the comments read answers HTTP 500 in a scheduled run). The failing comments read on a pull_request event is pinned by composition (gatekeeper, phase-1 exit ruling B): schedule_list_comments_failure_crash runs the same failing statement (the paginated listComments request at api.js:183, called from comment.js:14 and comment.js:7), and post_failure_crash shows what a pull_request event adds (no action-error comment, the removeErrorComments read racing the exit). That form itself is not recordable: its crash has no failing write, so the racing read cannot be declared (decision 3 amendment). Unrecordable fuzz cases for phase 2 to re-run: diff-fuzz seed 20261127, cases 0.37, 1.1, 3.65 and 3.84
- Behaviour (JS 2.17.3): `afterValidate` passes `Promise.all` an array of `undefined`, so the promises from `updateItemWithComment` are neither returned nor awaited. If any request of that chain fails (the comment POST answering HTTP 500, or the GET of the issue's comments that precedes it), the rejection is unhandled and ends the Node 20 process. Because `Promise.all(promises)` in processWorkflow.js:138 never sees the rejection, its catch handler does not run, and the "Error Occurred while executing an Action" comment (processWorkflow.js:141) is never posted for this failure. Work of the delivery that is still pending when the process exits is not done. Because `errorOccurred` stays false, `removeErrorComments` (processWorkflow.js:162) still starts its GET …/comments, which races with the exit (divergence decision 3, racy reads); on a schedule event it returns before any request (comment.js:50). Divergence handling for the process exit: gatekeeper decision 2.
- Expected per docs: `docs/changelog.rst:110` ("Create an error comment if errors have occurred during execution of actions #312"): an action failure is reported with an error comment.
- Status: preserved (phase 2)

## BUG-004: all-variant validation messages lack a space after "all"

- Kind: behaviour
- Found in: reference/mergeable/lib/validators/options_processor/options/must_include.js:19-20 and must_exclude.js (same template, DEFAULT_SUCCESS_MESSAGE and the default failure description)
- Scenario(s): validators/options/must_include_all_fail, validators/options/must_exclude_all_fail, validators/changeset/must_include_all_not_md_file_fail, validators/changeset/must_exclude_all_one_md_file_fail
- Behaviour (JS 2.17.3): with `all: true` the message template is `${validatorContext.name} ${filter.all ? 'all' : ''}does not include "..."`, so the word "all" is glued to the next word: `changeset alldoes not include "test"`, and the pass message reads `changeset allmust include 'test'`. Without `all` the output is correct (the empty string leaves one space).
- Expected per docs: `docs/options/must_include.rst` gives the default message as "[INPUT NAME] does not include [REGEX]"; the `all` sub-option is not documented there and the unit tests (`must_include.test.js`, `must_exclude.test.js`, `check "all" sub option works`) only assert status.
- Status: preserved (phase 2)

## BUG-005: `team` is a default supported option but has no implementation

- Kind: behaviour
- Found in: reference/mergeable/lib/validators/validator.js:22 (`'team'` in DEFAULT_SUPPORTED_OPTIONS); no `team.js` under reference/mergeable/lib/validators/options_processor/options/ (`one_of.js` and `none_of.js`, listed next to it, exist)
- Scenario(s): validators/options/missing_module
- Behaviour (JS 2.17.3): a `team` option nested in `and`/`or` passes the supported-options check in options.js:40, then `require('./options/${key}')` at options.js:43 throws; the failure surfaces as an error result whose description is Node's module-not-found message including the require stack.
- Expected per docs: none found for a `team` option in docs/options; the name is listed as supported, so an unsupported-option message would be expected.
- Status: preserved (phase 2)

## BUG-006: no_empty accepts arrays with non-string elements

- Kind: behaviour
- Found in: reference/mergeable/lib/validators/options_processor/options/no_empty.js:30-31 (the array branch checks only `length`; the type error is thrown at line 33 only for non-string, non-array, non-null inputs)
- Scenario(s): validators/options/no_empty_label_number_element
- Behaviour (JS 2.17.3): an input array such as `[1]` yields pass. The unit test (no_empty.test.js:47-53) expects the 'Input type invalid, expected string or Array as input' error for `[1]`, but its assertions are inside a try/catch that also accepts a returned result, so it passes either way.
- Expected per docs: the error message and the unit test's intent say non-string values are invalid input.
- Status: preserved (phase 2)

## BUG-007: failing `team` option of the author validator ends in an error comment instead of a completed check run

- Kind: behaviour
- Found in: reference/mergeable/lib/validators/options_processor/teams.js:52 (`processTeamOption` passes its first argument, the event context, to `consolidateResult` where the validator context with a `name` is expected), called from reference/mergeable/lib/validators/author.js:35
- Scenario(s): validators/author/team_must_include_not_member_fail, validators/author/team_pending_membership_fail
- Behaviour (JS 2.17.3): when the author is not an active member of the `team` (membership answers 404, or state `pending`), the validator returns a result whose `name` is undefined. Rendering the check run output then fails with `TypeError: Cannot read properties of undefined (reading 'toUpperCase')` (handlebars helper `toUpperCase`, lib/actions/handlebars/populateTemplate.js:12). The check run created with status in_progress is never completed, and the comment "Error Occurred while executing an Action" with that error is posted. A passing `team` option works. The unit tests (author.test.js, `should fail ... team`) assert only `status: 'fail'` on the validator result, so they do not see it.
- Expected per docs: `docs/validators/author.rst:13` ("verify that the author is in the team"); a failing check is expected to be reported as a failed check run like every other failing author option.
- Status: preserved (phase 2)

## BUG-008: team owners in CODEOWNERS are not expanded to their members

- Kind: behaviour
- Found in: reference/mergeable/lib/validators/options_processor/owners.js:33-39 (`Teams.extractTeamMemberships(context, teams, requiredIndividuals)` is given only the individual owners as users)
- Scenario(s): validators/approvals/owners_team_only_owner, validators/approvals/owners_team_and_individual_owner, validators/approvals/owners_team_only_limit_non_member_fail
- Behaviour (JS 2.17.3): an owner written as `@org/team` is only used to filter the individual owners: the result holds the individual owners that are members of that team. No request lists the team's members. A file owned by a team alone yields no owner at all, so `required.owners` requires nobody and `limit.owners` counts no approval. The unit tests (owners.test.js, `teams owners are processed correctly`, `teams owners and individuals are processed correctly`) mock `extractTeamMemberships` to return members and therefore expect them as owners.
- Expected per docs: `docs/validators/approval.rst:34` ("owners file now support teams as well, make sure to use @organization/team-slug format") and the changelog entry of March 30, 2021 ("fix: codeowners team").
- Status: preserved (phase 2)

## BUG-009: lastComment, contents and changeset delete options from the settings object they validate

- Kind: behaviour
- Found in: reference/mergeable/lib/validators/lastComment.js:49 (`delete validationSettings.comment_author`), contents.js:51 (`delete parseOption.files`, where `parseOption` is `validationSettings`), changeset.js:58 (`delete validationSettings.files`)
- Scenario(s): validators/lastComment/complex_language_only_fail, validators/lastComment/complex_release_note_yes_without_language_fail, validators/lastComment/no_bots_false_human_comment_fail, validators/lastComment/no_bots_false_other_bot_fail, validators/lastComment/no_bots_true_human_comment_fail, validators/lastComment/none_of_at_author_other_commenter_fail, validators/lastComment/none_of_other_author_fail, validators/lastComment/one_of_at_author_comment_by_author_fail, validators/lastComment/comment_author_kept_across_cached_deliveries_pass, validators/lastComment/one_of_at_author_last_comment_by_other_pass, validators/lastComment/complex_excluded_commenter_fail, validators/contents/content_not_found_fail, validators/contents/default_ignore_skips_mergeable_yml_fail, validators/contents/pr_diff_content_matches_exclude_fail, validators/changeset/files_status_filter_must_exclude_fail
- Behaviour (JS 2.17.3): each validator removes the `comment_author` or `files` option from the settings object it was given before the check run output is rendered. The "Settings" line of a failing validation therefore lacks the configured `comment_author` or `files` option. A cached configuration is not affected (the second delivery of validators/lastComment/comment_author_kept_across_cached_deliveries_pass still applies `comment_author`). The lastComment unit tests reuse one settings object across several `processValidate` calls, so every call after the first runs without `comment_author`: the case `validate applies @author inclusions correctly` (comment by another user, expected `fail`) and the last case of `complex Logic test` (expected description without "release note: yes") assert results that only hold because the option is gone. With the option in effect the webhook outcome is `pass` for the first and a different description for the second (scenarios one_of_at_author_last_comment_by_other_pass and complex_excluded_commenter_fail).
- Expected per docs: `docs/validators/lastComment.rst` (`comment_author`: "when the option is present, ONLY comments from users in this list will be considered"); the docs do not mention the check run's "Settings" line; that it should show the settings as configured (as it does for every other option) is inferred, not documented.
- Status: preserved (phase 2)

## BUG-010: JIRA_HOST cannot carry a port

- Kind: operational
- Found in: reference/mergeable/lib/validators/options_processor/options/jira.js:53-59 (`host: process.env.JIRA_HOST`, no `port` passed to jira-client)
- Scenario(s): validators/jira/host_with_port_unreachable_fail
- Behaviour (JS 2.17.3): jira-client builds its URL with `url.format({protocol, hostname: this.host, port: this.port, ...})` and `port` is always null. A `JIRA_HOST` such as `relay:80` is treated as a hostname containing a colon and formatted as `http://[relay:80]/rest/api/2/issue/...`, which no server answers. Observed in the Node 20 image: `url.format` returns `http://[relay:8081]/rest/api/2/issue/A-1` for hostname `relay:8081`. The request never reaches the Jira fake (no jira_requests recorded), the `jira` option reports the ticket as not found and the validation fails with the default message. Jira on a non-default port is therefore not usable.
- Expected per docs: `docs/options/jira.rst` documents `JIRA_HOST` as "Host to authenticate with JIRA" and `JIRA_PROTOCOL`, with no port setting; a self-hosted Jira on a custom port would be expected to be configurable.
- Status: preserved (phase 2)

## BUG-011: a filter that returns status error neither skips the rule nor is reported

- Kind: behaviour
- Found in: reference/mergeable/lib/flex/lib/processWorkflow.js:84-95 (only `filter.status === 'fail'` sets `skip`)
- Scenario(s): filters/and/unsupported_class_error (pinned example); the same behaviour is shown by filters/not/filter_missing_error, filters/not/filter_not_array_error, filters/not/two_filters_error, filters/not/sub_filter_error, filters/not/unsupported_class_error, filters/not/filter_empty_error, filters/payload/labels_must_include_key_missing_error, filters/payload/field_missing_error, filters/payload/labels_must_exclude_key_missing_error, filters/payload/boolean_array_input_error, filters/and/filter_missing_error, filters/and/filter_not_array_error, filters/and/sub_filter_error, filters/and/unsupported_class_error, filters/and/filter_empty_error, filters/filter/type_mismatch_error, filters/filter/unsupported_option_error, filters/filter/nested_unsupported_option_error, filters/or/filter_missing_error, filters/or/filter_not_array_error, filters/or/sub_filter_error, filters/or/unsupported_class_error, filters/or/filter_empty_error
- Behaviour (JS 2.17.3): a filter that errors (a nested filter class that does not exist, a missing or malformed `filter` option of and/or/not, unsupported or mistyped filter settings, a payload field that does not exist, a missing `key`) returns status `error`. processWorkflow skips the rule only for `fail`, so the rule runs as if the filter had passed: the validators run and the check run is posted. The filter's description and error text are never posted; they exist only in the result object (and in logs for the usage line). The scenarios prove the status through an and filter whose sibling fails: only the error status lets the rule run.
- Expected per docs: `docs/configuration.rst:25` ("specify a series of optional filters to be checked and only runs validators if they are passing") and `:87` ("Filters are checks that mergeable will process in order to determine if validator will be executed"): a filter that is not passing, including one that errored, should keep the validators from running, or the error should be reported. That an errored filter should be reported is inferred, not documented.
- Status: preserved (phase 2)

## BUG-012: labels (mode) and close do not await their write chains, so any error in them ends the process

- Kind: behaviour
- Found in: reference/mergeable/lib/actions/labels.js:69-79 (the `items.map` callback has a block body without `return`, `mode` and `labels` settings), labels.js:5-18 (`deleteLabels` passes the `labels` setting to `matchesPatterns`, which calls `some` on it), reference/mergeable/lib/actions/close.js:20-27 (same pattern)
- Scenario(s): the writes themselves are recorded in actions/labels/labels_array_mode_add_pass, actions/labels/labels_mode_replace_pass, actions/labels/labels_mode_delete_glob_pass, actions/close/pull_request_closed_pass; actions/labels/mode_add_write_failure_crash, actions/close/write_failure_crash (a 500 on the write); actions/labels/schedule_mode_delete_without_labels_crash (mode delete without `labels` in a scheduled run). The TypeError on a pull_request event is pinned by composition (gatekeeper, phase-1 exit ruling B): schedule_mode_delete_without_labels_crash runs the same throwing statement (`patterns.some` at labels.js:6, called from labels.js:16), and mode_add_write_failure_crash and close/write_failure_crash show what a pull_request event adds (no action-error comment, the removeErrorComments read racing the exit). That form itself is not recordable: its crash has no failing write, so the racing read cannot be declared (decision 3 amendment). Unrecordable fuzz case for phase 2 to re-run: diff-fuzz seed 20261127, case 2.176
- Behaviour (JS 2.17.3): both actions pass `Promise.all` an array of `undefined`; the promises of `addLabels`, `setLabels`, `deleteLabels` and `updateIssues` are neither returned nor awaited. A failing write (HTTP 500 in the two crash scenarios, verified by five consistent recordings (decision 3)) is an unhandled rejection that ends the Node 20 process, as for BUG-003; the action-error comment is never posted. The same holds for an error thrown inside the unawaited promise: with `mode: delete` and no `labels` setting, `deleteLabels` reads the issue's labels and, when the issue has at least one label, throws a TypeError (`matchesPatterns` runs inside `currentLabels.filter`, labels.js:16, and `patterns` is undefined) before its PUT, and the process exits; with no labels on the issue nothing throws. The workflow's removeErrorComments read of the comments races the exit (declared as racy_reads, 0 to 1); on a schedule event it sends no request (comment.js:50). The `add`, `replace` and `delete` settings of labels return their promise and are not affected.
- Expected per docs: `docs/changelog.rst:110` ("Create an error comment if errors have occurred during execution of actions #312"): an action failure is reported with an error comment.
- Status: preserved (phase 2)

## BUG-013: request_review requests reviewers that are not collaborators

- Kind: behaviour
- Found in: reference/mergeable/lib/actions/request_review.js:26-45 (`collaboratorsToRequest` only decides whether to request; `reviewerToRequest` is what is sent)
- Scenario(s): actions/request_review/non_collaborator_requested_with_collaborator_pass, actions/request_review/team_reviewers_added_pass
- Behaviour (JS 2.17.3): the collaborators are fetched and intersected with the wanted reviewers, but the review request carries every wanted reviewer that is not yet requested. With `reviewers: [shineTest, otherreviewer]` and only shineTest a collaborator, both are requested; with a team to request and no collaborator among the reviewers, the non-collaborator reviewer is requested too. A non-collaborator is dropped only when nothing else is to be requested (unit test `that non collaborator is not requested reviews`).
- Expected per docs: `docs/actions/request_review.rst` only says "request specific reviews from specific reviewers, teams, or both"; that non-collaborators must not be requested is inferred from the code's own filter and the unit test, not documented.
- Status: preserved (phase 2)

## BUG-014: baseRef `mediaType.previews` never reaches GitHub

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/validators/baseRef.js:56-67 (the previews go to `context.octokit.request` for `GET /repos/{owner}/{repo}/commits/{commit_sha}/pulls`); the dependency `@octokit/endpoint` 9.0.4 (dist-node/index.js:322-330) only turns `mediaType.previews` into an accept header for URLs ending in `/graphql`
- Scenario(s): validators/baseRef/status_media_type_exclude_wip_fail
- Behaviour (JS 2.17.3): with `mediaType: {previews: [groot]}` the request for the pull requests of a commit still carries `accept: application/vnd.github.v3+json`; no `groot-preview` media type is sent. The unit test (`fail with mediaType when exclude regex is in baseRef of single pull request related to status`) only checks that the option is passed on to `octokit.request`, which the wire does not show.
- Expected per docs: `docs/validators/baseRef.rst:15` ("Required by status.* events to enable the groot preview on some Github Enterprise servers"): the preview should be enabled for the request.
- Status: preserved (phase 2)

## BUG-015: merge action does not await its merge chain, so any failure in it ends the process

- Kind: operational
- Found in: reference/mergeable/lib/actions/merge.js:7-25 (`mergePR` renders `commit_title`/`commit_message` with `handlebars.compile`, which parses lazily: an invalid template throws at its first call, inside the chain); reference/mergeable/lib/actions/merge.js:69-81 (the `relatedPullRequests.map` callback has a block body without `return`, so `mergePR` is neither returned nor awaited); reference/mergeable/lib/github/api.js:377-398 (`mergePR` swallows only a 405/409 whose message contains "required status check", logs other 405/409 and rethrows everything), api.js:401-417 (`checkIfMerged` returns false on 404 and rethrows other errors), api.js:419-429 (`getPR` returns the promise without `await`, so its catch never runs)
- Scenario(s): actions/merge/not_mergeable_crash (PUT merge answers 405 "Pull Request is not mergeable"), actions/merge/check_if_merged_error_crash (GET pulls/49/merge answers 500), actions/merge/invalid_commit_title_template_crash (commit_title `{{unclosed`), actions/merge/commit_title_helper_error_crash (commit_title `{{toUpperCase validationStatus}}`); actions/merge/required_status_check_refused_skipped_pass shows the one swallowed refusal
- Behaviour (JS 2.17.3): `afterValidate` passes `Promise.all` an array of `undefined`, so any failure in the merge chain (a rejection from `checkIfMerged`, `getPR` or `mergePR`, or an error thrown while a `commit_title`/`commit_message` template is first rendered after GET pulls/{n} and before any PUT: the parse error of an invalid template, or a helper that throws, such as `toUpperCase` (lib/actions/handlebars/populateTemplate.js:11-13) on a field the pull request does not have) is an unhandled rejection and ends the Node 20 process (as BUG-003 and BUG-012); no error comment is posted and the processWorkflow catch never runs. Ordinary refusals such as "Pull Request is not mergeable" (405) or a merge conflict (409) therefore take the whole app down, except a refusal that mentions a required status check. Status events do not support the comment action, so no removeErrorComments read follows the crash.
- Expected per docs: `docs/changelog.rst:110` (an action failure is reported with an error comment); `docs/actions/merge.rst` does not describe failure handling.
- Status: preserved (phase 2)

## BUG-016: USE_CONFIG_FROM_PULL_REQUEST can never switch the pull request config off

- Kind: behaviour
- Found in: reference/mergeable/lib/settings/lib/consts.js:2
- Scenario(s): configuration/fetch/env_use_config_from_pull_request_false_is_ignored_fail
- Behaviour (JS 2.17.3): the default of the `use_config_from_pull_request` setting is `(process.env.USE_CONFIG_FROM_PULL_REQUEST === 'true') || true`, which is always `true`. With `USE_CONFIG_FROM_PULL_REQUEST=false` and no settings file, a pull request that modifies `.github/mergeable.yml` is still checked with the config at its head sha (the recorded run requests the file list and the contents with `ref=<head sha>`). Only the `use_config_from_pull_request: false` setting in a settings file turns the feature off (configuration/fetch/settings_use_config_from_pull_request_false_reads_default_branch_fail). The sibling defaults `USE_CONFIG_CACHE` and `USE_ORG_AS_DEFAULT_CONFIG` (`|| false`) do follow their variables (configuration/cache/env_use_config_cache_true_caches_config_fail, configuration/org_default/env_use_org_as_default_config_true_merges_organization_config_fail).
- Expected per docs: the variable is not documented (`docs/configurable.rst` lists `USE_CONFIG_CACHE` only, `.env.template:27` `USE_ORG_AS_DEFAULT_CONFIG`); its name and the two sibling defaults show the intent that `false` disables the feature.
- Status: preserved (phase 2)

## BUG-017: the Push interceptor fails on every delivery, so a push never re-runs the checks of open pull requests

- Kind: behaviour
- Found in: reference/mergeable/lib/interceptors/push.js:25 (`Configuration.instanceWithContext(context)`), reference/mergeable/lib/configuration/configuration.js:119-123 (`context.globalSettings.use_config_from_pull_request`), reference/mergeable/lib/flex/flex.js:16-19 (interceptors run before `context.globalSettings` is set)
- Scenario(s): interceptors/push/config_modified_does_not_list_pull_requests_runs_nothing, configuration/cache/config_cache_push_adding_config_refetches_fail (the `GET /pulls` stub of the Push interceptor stays unused: no request lists the pull requests of the branch)
- Behaviour (JS 2.17.3): the interceptor loads the config before the settings are fetched, so `fetchConfigFile` reads a property of `undefined` and throws. `instanceWithContext` catches it and returns a config with a GitHub API error; `logAndProcessConfigErrors` ignores events that are not supported by the checks action (`push`), so the failure is silent. A push that adds or modifies the config file therefore never lists the pull requests of the branch and never re-runs their checks. The main flow still processes the push delivery (it drops and reloads the cached config), which is why the config cache is refreshed. INFERENCE from the recorded requests (the TypeError itself is not visible on the wire).
- Expected per docs: `docs/configuration.rst:241-243` ("If config file is changed in base branch, all the PR against the base branch will be re ran using the changed config file"; the app listens for `push`).
- Status: preserved (phase 2)

## BUG-018: the settings cache is never invalidated by a push

- Kind: behaviour
- Found in: reference/mergeable/lib/settings/settings.js:60 (`context.event !== 'push'`; the Mergeable context only has `eventName`, reference/mergeable/lib/context.js:9)
- Scenario(s): settings/push_adding_settings_does_not_drop_cached_settings_fail
- Behaviour (JS 2.17.3): `Settings.resetCache` compares `context.event`, which is always `undefined`, so it returns before it looks at the pushed files. With `USE_SETTINGS_CACHE=true`, a push that adds `.github/mergeable.settings.yml` does not drop the cached settings: the recorded deliveries after the push request no settings file and keep the old settings. The unit test passes only because it sets `context.event` itself. (`Configuration.resetCache` uses `eventName` and works: configuration/cache/config_cache_push_adding_config_refetches_fail.)
- Expected per docs: `USE_SETTINGS_CACHE` and the settings files are not documented; the intent of the invalidation code (the same shape as `Configuration.resetCache`) is that a changed settings file is picked up after a push.
- Status: preserved (phase 2)

## BUG-019: pull request config detection ignores config_path and CONFIG_PATH

- Kind: behaviour
- Found in: reference/mergeable/lib/configuration/configuration.js:141 (`modifiedFiles.includes(Configuration.FILE_NAME)`, FILE_NAME is the fixed `.github/mergeable.yml`; line 159 uses the configurable name)
- Scenario(s): configuration/config_path/settings_config_path_pr_modified_custom_file_not_read_from_head_fail
- Behaviour (JS 2.17.3): with `config_path: custom.yml` a pull request that modifies `.github/custom.yml` is not recognised as changing the config: the config is read from the default branch (no request with `ref=<head sha>`). A pull request modifying `.github/mergeable.yml` would be read at the head sha under the fixed name, whatever the configured file is. The Push interceptor (push.js:22) honours `CONFIG_PATH` but not the `config_path` setting.
- Expected per docs: `docs/configurable.rst:9` ("CONFIG_PATH : The file path of the configuration for the bot"): the configured file is the bot's configuration.
- Status: preserved (phase 2)

## BUG-020: JIRA_STRICT_SSL cannot disable strict SSL (inferred, not observable)

- Kind: behaviour
- Found in: reference/mergeable/lib/validators/options_processor/options/jira.js:59
- Scenario(s): none; the harness cannot observe it (all Jira traffic is plain HTTP to a local fake, and `strictSSL` only governs TLS certificate verification)
- Behaviour (JS 2.17.3): `strictSSL: process.env.JIRA_STRICT_SSL || true` passes the raw string to jira-client. Any non-empty value, including `false`, is truthy, and an empty value falls back to `true`: strict SSL is always on. INFERENCE from the code only; not verified against jira-client.
- Expected per docs: `docs/options/jira.rst:37-40` (JIRA_STRICT_SSL, "Force SSL while establishing connection", default yes): setting it to a false value should relax the check.
- Status: preserved (phase 2)

## BUG-021: a pull request that modifies the config but has no file at its head sha reports a TypeError

- Kind: behaviour
- Found in: reference/mergeable/lib/configuration/configuration.js:142-148 (`GithubAPI.getContent` returns `null` on 404, `yaml.safeLoad(null)` returns `null`), reference/mergeable/lib/configuration/configuration.js:10-19 (the constructor reads `this.settings.version` of `null`), reference/mergeable/lib/configuration/configuration.js:191-196 (`instanceWithContext` turns any other error into the GitHub API error text)
- Scenario(s): configuration/head_branch_config_missing_error (the TypeError text of the check-run summary is masked by the normalizer)
- Behaviour (JS 2.17.3): when the file list of a pull request names `.github/mergeable.yml` as added or modified but the contents request at the head sha answers 404, the check run is cancelled with title "Invalid Configuration" and the summary "Github API Error occurred while fetching the config file at .github/mergeable.yml \n Error from api: TypeError: Cannot read properties of null (reading 'version')". The JS unit test (`that instanceWithContext return error if mergeable.yml is not found on PRs`) expects a GitHub API error; the message the user sees is an internal TypeError.
- Expected per docs: `docs/configuration.rst:232-240` describes only which file is used; the error text is not documented.
- Status: preserved (phase 2)

## BUG-022: invalid YAML in the default-branch config is reported as a GitHub API error, not as invalid YAML

- Kind: behaviour
- Found in: reference/mergeable/lib/configuration/configuration.js:176-200 (`instanceWithContext` tests `error instanceof yaml.YAMLException`); the default-branch config is parsed by Probot's config plugin (`@probot/octokit-plugin-config`), which throws a plain `Error`
- Scenario(s): configuration/default_branch_invalid_yaml_error (the Probot plugin text of the summary is masked by the normalizer); configuration/errors/bad_yml_in_pull_request_config_invalid_configuration shows the only path that yields "Invalid YML format > "
- Behaviour (JS 2.17.3): with an unparsable `.github/mergeable.yml` on the default branch the check run is cancelled with "Github API Error occurred while fetching the config file ... Error from api: Error: [@probot/octokit-plugin-config] Configuration could not be parsed from <contents URL> (invalid YAML)". The `BAD_YML` branch ("Invalid YML format > <js-yaml message>") is reachable only through a config modified by the pull request itself. The JS unit test (`bad YML`) mocks a `YAMLException` from the Probot call and therefore never sees this.
- Expected per docs: no documentation of the error texts.
- Status: preserved (phase 2)

## BUG-023: project validator on an issues event ends in the internal-error comment

- Kind: behaviour
- Found in: reference/mergeable/lib/validators/project.js:61 (`pr.head.repo.issues_url`), while project.js:10-13 lists `issues.*` as a supported event
- Scenario(s): validators/project/issues_event_internal_error; the issues half of configuration/v1/advanced_config_pull_requests_and_issues_fail leaves the validator out because of it
- Behaviour (JS 2.17.3): for an `issues` delivery `getPayload` returns the issue, which has no `head`, so `extractIssueIdsFromCards` throws a TypeError. The rule's error action posts the default issues error comment with the validator "INTERNAL ERROR" and a fenced stack trace (V8 text, masked by the js_stack rule). The validator never produces a pass or fail for issues.
- Expected per docs: `docs/validators/project.rst:17` lists `issues.*` among the supported events.
- Status: preserved (phase 2)

## BUG-024: the Invalid Filters check run name carries the "Mergeable: " prefix twice

- Kind: behaviour
- Found in: reference/mergeable/lib/flex/lib/processWorkflow.js:55 (`name: createCheckName(rule.name)`), reference/mergeable/lib/actions/checks.js:10 (`params.name = createCheckName(params.name)` in `createChecks`, called by `Checks.run`), reference/mergeable/lib/actions/lib/createCheckName.js
- Scenario(s): filters/filter/rejecting_filter_cancels_check_run_error, github/api/get_all_topics_error_rethrown
- Behaviour (JS 2.17.3): when a filter promise rejects, processWorkflow posts the cancelled "Invalid Filters" check run through `Checks.run`, which applies `createCheckName` to a name that already went through it. A rule named "Author gate" gets the check name "Mergeable: Mergeable: Author gate"; a rule without a name gets "Mergeable: Mergeable". Every other check run uses one prefix ("Mergeable: <rule name>" or "Mergeable"). INFERENCE (not verified on GitHub): the doubled name makes this run a separate check, not the rule's check.
- Expected per docs: `docs/configuration.rst:44` (`name: check name A`): the rule's `name` is the name of its check run; a doubled prefix is not described. Every other check run of a named rule has the single prefix (for example actions/checks scenarios).
- Status: preserved (phase 2)

## BUG-025: a 404 for an issue closed by the pull request ends in an internal-error check run

- Kind: behaviour
- Found in: reference/mergeable/lib/github/api.js:219 (`getIssues` returns undefined on 404), reference/mergeable/lib/validators/options_processor/deepValidation.js:23-25 (`issue.data[property]` on that result), called from reference/mergeable/lib/validators/milestone.js:54
- Scenario(s): github/api/get_issues_not_found_internal_error
- Behaviour (JS 2.17.3): when the milestone validator's deep validation reads an issue the pull request closes (`closes #1`) and GitHub answers 404 (deleted, or a number in another repository), `getIssues` swallows the 404 and returns undefined; `checkIfIssueHaveProperty` then reads `.data` of undefined and throws a TypeError. The check run ends with the validator "INTERNAL ERROR" (V8 text, masked) instead of a failed milestone check. Other errors are rethrown (github/api/get_issues_error_rethrown).
- Expected per docs: `docs/validators/milestone.rst` describes deep validation of closed issues; a missing issue is not described, and the intent of swallowing the 404 is to skip it.
- Status: preserved (phase 2)

## BUG-026: the stale node of a v1 configuration never runs

- Kind: behaviour
- Found in: reference/mergeable/lib/configuration/transformers/v1Config.js:62-75 (`processStale` writes `type: type`, the string `issues` or `pull_request`), reference/mergeable/lib/validators/stale.js:25 (`type: 'array'`), reference/mergeable/lib/validators/validator.js:84-99 (`validateSettings`)
- Scenario(s): configuration/v1/stale_pull_requests_only_schedule_error, configuration/v1/stale_issues_only_schedule_error, configuration/v1/stale_pull_requests_and_issues_default_message_schedule_error, configuration/v1/stale_pull_requests_and_issues_messages_schedule_error
- Behaviour (JS 2.17.3): a v1 configuration with `issues.stale` or `pull_requests.stale` is transformed into a `schedule.repository` rule whose stale validator has `type` set to a string. The stale validator declares `type` as an array, so `validateSettings` rejects the setting and the validator returns an error result. The transformed rule has a pass action only, so nothing reacts to the error: the scheduled run reads the configuration and stops. It never searches and never posts the stale message. The v2 form (`type: [issues]`) works (validators/stale/type_issues_only_pass). The JS unit tests (`Configuration in pulls only.`, `Configuration in issues only`, `Configuration in both pull and issues`) only assert the transformed `type` string and never run the validator.
- Expected per docs: the v1 stale node is not documented in the reference docs; the transformer and its tests show the intent (a stale rule per type that comments the message).
- Status: preserved (phase 2)

## BUG-027: a scheduled rule without a schedule result ends the process when an action targets it

- Kind: behaviour
- Found in: reference/mergeable/lib/actions/action.js:57-68 (`getActionables` falls back to `getPayload(context)`, which is `context.payload.schedule`, undefined, when the first validation suite has no `schedule`), reference/mergeable/lib/actions/comment.js:38 (`handleError` reads `.number` of undefined), reference/mergeable/lib/flex/lib/processWorkflow.js:158 (`handleError` is neither awaited nor caught)
- Scenario(s): actions/action/schedule_without_validation_crash, actions/action/schedule_without_schedule_result_crash
- Behaviour (JS 2.17.3): a stale validator that fails its time constraint (or any `schedule.repository` rule without validators or whose validator returns no `schedule` result) leaves `getActionables` with the single undefined payload. A comment, labels or close action then throws a TypeError on `issue.number` (recorded for comment and from reading the code for labels and close); processWorkflow's catch calls `comment.handleError`, which throws again outside any handler, and the unhandled rejection ends the Node 20 process (exit code 1). The JS unit tests (`Returns an item when there is no validation defined`, `Returns correct items when there is validation and the event is schedule`) assert exactly that one-element list. A pass action behind a stale validator that fails its time constraint is never reached; the crash needs a fail action (or empty validators with a pass action), for example `fail: [{do: comment}]`.
- Expected per docs: `docs/validators/stale.rst` and `docs/recipes.rst` describe stale actions on the found items only; a failing time constraint is not described as stopping the app.
- Status: preserved (phase 2)

## BUG-028: any non-empty DISABLE_DELAY disables the scheduler's first-run delay, "false" included

- Kind: behaviour
- Found in: reference/mergeable/scheduler/index.js:16 (`delay: !process.env.DISABLE_DELAY`)
- Scenario(s): scheduler/disable_delay_false_disables_delay_pass (value `true`, the intended one: every other scheduler scenario)
- Behaviour (JS 2.17.3): environment variables are strings, so `DISABLE_DELAY=false` (or `0`) is truthy and the delay is switched off exactly as with `true`: the first schedule.repository run of each repository happens at once instead of after a random delay of up to one interval. Only an unset or empty variable keeps the delay. The scenario shows the first run at startup with DISABLE_DELAY=false.
- Expected per docs: DISABLE_DELAY is not documented in the reference docs; other boolean variables of the app compare against the string `true` (`ENABLE_METRICS_ENDPOINT`, `MERGEABLE_SCHEDULER`).
- Status: preserved (phase 2)

## BUG-029: IGNORED_ACCOUNTS is applied at startup and on installation_repositories.added but not on installation.created

- Kind: behaviour
- Found in: reference/mergeable/scheduler/index.js:44-48 (`setupInstallation` skips ignored accounts) against reference/mergeable/scheduler/index.js:25-31 (the `installation.created` handler calls `eachRepository` and `schedule` directly)
- Scenario(s): scheduler/ignored_accounts_not_applied_to_installation_created_pass (the skipped case: scheduler/ignored_accounts_skip_installation_pass)
- Behaviour (JS 2.17.3): with `IGNORED_ACCOUNTS=octocat` the installation of that account is skipped at startup (no repository listing), but a later `installation.created` delivery for the same account lists its repositories and schedules them, so their stale runs happen.
- Expected per docs: `IGNORED_ACCOUNTS` is not documented (not in reference/mergeable/docs or .env.template); the check in `setupInstallation` shows the intent that no run happens for an ignored account.
- Status: preserved (phase 2)

## BUG-030: a non-empty CACHE_MEMORY_MAX value makes the app exit at startup

- Kind: behaviour
- Found in: reference/mergeable/lib/cache/cache.js:20 and :25
- Scenario(s): none (the SUT exits during start, which the recorder cannot record); observed with `CACHE_MEMORY_MAX=1` in the JS SUT container
- Behaviour (JS 2.17.3): the memory store is created with `max: process.env.CACHE_MEMORY_MAX`, a string. cache-manager hands it to lru-cache, which throws `TypeError: max must be a non-negative number` at `new LRUCache` while `lib/configuration/configuration.js` is loaded, so the process exits before it serves a webhook. The documented limit of objects in the cache (`.env.template:33`) therefore cannot be set to a number; only leaving it unset works. INFERENCE (not run): the same holds for the default and `memory` branches alike, as both pass the string. The startup exit is not recordable (a process exit before /ping is a harness error). Until the parity tag the Rust port must start normally with a numeric CACHE_MEMORY_MAX and never copy the process exit (divergence decision 2 reasoning); to be noted in the differences chapter.
- Expected per docs: `.env.template:32` documents `CACHE_MEMORY_MAX` as the number of objects kept in the cache before older ones are garbage collected.
- Status: preserved (phase 2)

## BUG-031: rate-limit gauges become NaN when a response has no x-ratelimit headers

- Kind: operational
- Found in: reference/mergeable/lib/mergeable.js:54-64 (`statEventReceived`)
- Scenario(s): runtime/metrics/rate_limit_headers_absent_gauges_nan (with headers: runtime/metrics/rate_limit_headers_set_gauges_by_installation)
- Behaviour (JS 2.17.3): the `request` hook sets `github_ratelimit_remaining_total` and `github_ratelimit_limit_total` to `Number(response.headers['x-ratelimit-remaining'])` / `...-limit` after every successful response. A response without these headers (for example GHES with rate limiting disabled) sets the gauges to `Number(undefined)`, NaN, and the last response wins. prom-client 13.2.0 prints NaN as `Nan` (lib/util.js:5), so `/metrics` shows `github_ratelimit_remaining_total{installationId="176535"} Nan`. The port keeps the NaN value; its encoder (tikv `prometheus`) prints it as `NaN`, which the `metrics_exposition` rule reads as the same value (ruling 2a-R4, decision 10).
- Expected per docs: none; the gauges are documented only by their help text ("The total amount of Rate Limit requests remaining"), which a NaN does not satisfy.
- Status: not reproduced: formatting per 2a-R4 and decision 10

## BUG-032: the rate-limit endpoint answers HTTP 200 with a JSON string on every error

- Kind: operational
- Found in: reference/mergeable/lib/utils/githubRateLimitEndpoint.js:5-8, :12-15 and :19-21
- Scenario(s): runtime/ratelimit/enabled_true_endpoint_error_returns_installation_error, runtime/ratelimit/enabled_true_token_error_returns_installation_error
- Behaviour (JS 2.17.3): every failure is reported with `res.json(<string>)`, so the status is 200 and the body a JSON string. The `.catch` at line 19-21 labels any failure of `octokit.rateLimit.get()` as `installation error: <message>`, including a failed GET /rate_limit and, because probot.auth mints the installation token lazily, a failed installation token request. The two earlier branches (`missing parameter`, `invalid parameter`) cannot be reached (see docs/migration/coverage-justifications.md).
- Expected per docs: none (the endpoint is not documented); an error status would be the usual contract.
- Status: preserved (phase 2)

## BUG-033: the age doc example's "// validate based on the age of PR" turns into part of the validator name

- Kind: doc-mismatch
- Found in: reference/mergeable/docs/validators/age.rst:4 (the example); the validator is loaded by name in reference/mergeable/lib/register.js (`registerValidators` at :16-24, wrapped by `registerAll` at :53-57)
- Scenario(s): docs/validators/age/example (the example verbatim), docs/validators/age/example_without_slash_comment (the same example without the "// ..." text)
- Behaviour (JS 2.17.3): YAML has no `//` comment, so the example's first line gives `do: "age // validate based on the age of PR"`. Loading a validator of that name fails, and the pull request gets a check run with conclusion cancelled, title "Invalid Filters or Validators or Actions" and the summary "Error: Validators have thrown ..." (masked runtime text, design 5.4). The same example without the "// ..." text runs the age validator.
- Expected per docs: `docs/validators/age.rst` presents the example as a working configuration.
- Status: preserved (phase 2)

## BUG-034: the baseRef doc example's `mediaType.previews: 'array'` is rejected by the baseRef settings check

- Kind: doc-mismatch
- Found in: reference/mergeable/docs/validators/baseRef.rst:13-14 (the example); the check is the settings type check in reference/mergeable/lib/validators/validator.js (`validateSettings`) against reference/mergeable/lib/validators/baseRef.js
- Scenario(s): docs/validators/baseRef/example (the example verbatim), docs/validators/baseRef/example_without_media_type (the example without `mediaType`), docs/validators/baseRef/groot_example (the groot example from the same page, which works)
- Behaviour (JS 2.17.3): the example writes the type name (`previews: 'array'`) where a list is expected. The validator reports an error: `UnSupportedSettingError: validator/baseRef: mediaType.previews is expected to be of type: array`, and the check run concludes action_required. Without the `mediaType` block, the same example passes. See also BUG-014 (a valid `mediaType.previews` never reaches GitHub).
- Expected per docs: `docs/validators/baseRef.rst` presents the example (`previews: 'array'`, "Optional") as valid configuration.
- Status: preserved (phase 2)

## BUG-035: the dependent doc example for `changed` is invalid YAML

- Kind: doc-mismatch
- Found in: reference/mergeable/docs/validators/dependent.rst:15-20 (the example indents `changed:` below `do: dependent` by more than the key `do`)
- Scenario(s): docs/validators/dependent/changed_example (the example verbatim), docs/validators/dependent/changed_example_fixed_indentation (the example with `changed` and `message` as keys of the validator)
- Behaviour (JS 2.17.3): the indentation makes the YAML invalid. The pull request gets a check run with conclusion cancelled, title "Invalid Configuration" and the summary that reports the config as a GitHub API error (the mislabelling of BUG-022). The corrected example runs the validator: package.json is part of the pull request, package-lock.json and yarn.lock are not, so it fails with the custom message.
- Expected per docs: `docs/validators/dependent.rst` presents the example as a working configuration.
- Status: preserved (phase 2)

## BUG-036: the stale doc example's `type: pull_request, issues` is not a list and the validator does not search

- Kind: doc-mismatch
- Found in: reference/mergeable/docs/validators/stale.rst:6 (the example); reference/mergeable/lib/validators/stale.js:25-37 (`type: 'array'` in the supported settings)
- Scenario(s): docs/validators/stale/example (the example verbatim), docs/validators/stale/example_type_as_array (the example with `type: [pull_request, issues]`), docs/recipes/check_stale_pr_and_issues_type_not_a_list (the recipe "Check Stale PR and Issues" has the same text), docs/recipes/check_stale_pr_and_issues_type_list (the recipe with a list)
- Behaviour (JS 2.17.3): INFERENCE (a scheduled run has no check run, an `error` action on it ends the process (BUG-027), and in a pull_request rule the validator is skipped as an unsupported event before its settings are checked, so the rejection itself cannot be made visible; the same check is visible for another validator in validators/validator/setting_type_mismatch_error): with the example verbatim, the scheduled run makes no search request and no comment, while the version with the list makes the search request and comments on both stale items. The reason is inferred from the settings type check, which expects an array for `type`.
- Expected per docs: `docs/validators/stale.rst` writes `type: pull_request, issues` and describes it as "what items to search for".
- Status: preserved (phase 2)

## BUG-037: ends_with compares the first occurrence of the match with the end of the input

- Kind: behaviour
- Found in: reference/mergeable/lib/validators/options_processor/options/ends_with.js:44-50 (`input.indexOf(item) === (input.length - item.length)`)
- Scenario(s): docs/validators/title/ends_with_repeated_text, docs/validators/title/ends_with_match_longer_than_title, docs/validators/milestone/example (the doc example, whose title begins and ends with the match)
- Behaviour (JS 2.17.3): `ends_with` passes only when the first occurrence of the match sits at the end of the input, so an input that ends with the match but contains it earlier fails (title "A String and A String" with match "A String": fail). It passes an input that is exactly one character shorter than the match and does not end with it (title "A Strin" with match "A String": `indexOf` is -1 and so is the length difference: pass). The same comparison is used for array inputs (labels) per element.
- Expected per docs: the validator pages describe `ends_with` as validating that the value ends with the given string(s).
- Status: preserved (phase 2)

## BUG-038: the commit validator never evaluates its documented `jira` option

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/validators/commit.js:21-38 (`jira` is a supported setting) and :40-48 (`validate` only reads `message`; :41 throws when `message` is missing); reference/mergeable/docs/validators/commit.rst:12-15
- Scenario(s): docs/validators/commit/example (the doc example verbatim), docs/validators/commit/jira_option_ignored_pass
- Behaviour (JS 2.17.3): the `jira` block passes the settings check, but no code uses it: the commits are validated against `message.regex` only and the app makes no Jira request (no jira_requests in either scenario). In docs/validators/commit/jira_option_ignored_pass the first commit message carries the key ABC-123 and Jira would answer 404, yet jira_requests stays empty and the validation passes. A `commit` validator with a `jira` block and no `message` block ends in the internal-error output (commit.js:41: "Failed to run the 'commit' validator because 'message' option is not found"; recorded once in a scratch scenario, not kept).
- Expected per docs: `docs/validators/commit.rst` lists `jira` ("The Jira ticket does not exist") next to `message` as a check of the commit validator.
- Status: preserved (phase 2)

## BUG-039: the approvals `required.message` is accepted but never used

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/validators/approvals.js:30-36 (`required.message` is a supported setting) and :87-96 (when reviewers are required, the `required` settings are rebuilt from the collected lists without `message`)
- Scenario(s): docs/validators/approval/required_message_fail, docs/validators/approval/example (its failing "shineTest(Assignee) required" item)
- Behaviour (JS 2.17.3): with `required: {reviewers: [user1], message: 'Custom message...'}` and no review, the failing item reads "approvals: user1 required"; the configured message does not appear. `min.message` and `block.message` are applied (validators/approvals/min_message_fail, docs/validators/approval/block_message_fail).
- Expected per docs: `docs/validators/approval.rst` shows `message: 'Custom message...'` under `required`.
- Status: preserved (phase 2)

## BUG-040: the project validator ignores the `message` of `must_include`

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/validators/project.js:30-31 (the description is taken from a top-level `message`, not from `must_include.message`)
- Scenario(s): docs/validators/project/must_include_message_fail
- Behaviour (JS 2.17.3): with `must_include: {regex: 'zzz', message: 'Custom message...'}` the failing item reads `Must be in the "zzz" project.`; the configured message is not shown.
- Expected per docs: `docs/validators/project.rst` shows `message: 'Custom message...'` under `must_include`.
- Status: preserved (phase 2)

## BUG-041: lastComment does not run on issue_comment.deleted although the page lists issue_comment.*

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/validators/lastComment.js:9-15 (`supportedEvents` lists `issue_comment.created` and `issue_comment.edited`, with a comment that deleted comments are deliberately not validated); reference/mergeable/docs/validators/lastComment.rst (Supported Events: `issue_comment.*`)
- Scenario(s): docs/validators/lastComment/issue_comment_deleted_skipped
- Behaviour (JS 2.17.3): for an issue_comment.deleted delivery to a rule `when: issue_comment.deleted` with a lastComment validator, the validator is skipped: the check run reports "0 validations were run" and concludes success; the validator does not fetch the comments (the only comments request is the usual one after the check run).
- Expected per docs: `issue_comment.*` includes the deleted action.
- Status: preserved (phase 2)

## BUG-042: size `match: ['src']` matches only a file named src, not the directory the page implies

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/validators/size.js :65 and :257-259 (`minimatch(filename, pattern, { dot: true })` on the full file path; minimatch ^3.0.4 per package.json); reference/mergeable/docs/validators/size.rst (example `match: ['src']`, "include certain files from the total size")
- Scenario(s): docs/validators/size/match_ignore_example
- Behaviour (JS 2.17.3): minimatch 3 matches the pattern `src` only against the path `src`, so no file of the directory is selected. In the scenario src/big.js (600 lines, limit 500) is not counted and the validator passes. A pattern such as `src/**` would select the directory.
- Expected per docs: the example reads as limiting the size count to files under src; the page says glob patterns select "either the path to a specific file or whole patterns" and gives no directory rule.
- Status: preserved (phase 2)

## BUG-043: the min example comment says "more than 2" but min accepts exactly the count

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/validators/options_processor/options/min.js:20 (`isMergeable = !(input.length < count)`); reference/mergeable/docs/options/min.rst (example comment `count: 2 # There should be more than 2 assignees`)
- Scenario(s): docs/options/min/example_exact_count_pass
- Behaviour (JS 2.17.3): with `min: {count: 2}` and exactly two assignees the validator passes; one assignee fails (docs/options/min/example_fail) with the configured message.
- Expected per docs: the example comment reads as "more than 2"; the description ("isn't less than given integer") and the default message ("count is less than") match the JS behaviour.
- Status: preserved (phase 2)

## BUG-044: the Supported Validators lists of min and must_include name validators that reject the option

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/validators/size.js:34 (supportedSettings has `lines.max/total/additions/deletions`, no `min`); reference/mergeable/lib/validators/commit.js:21 (supportedSettings has `jira` and `message`, no `must_include`); reference/mergeable/docs/options/min.rst and must_include.rst ("Supported Validators")
- Scenario(s): docs/options/min/size_unsupported, docs/options/must_include/commit_unsupported
- Behaviour (JS 2.17.3): `size` with `min` and `commit` with `must_include` end in an UnSupportedSettingError result ("validator/size: min option is not supported", "validator/commit: must_include option is not supported"); the check run concludes action_required.
- Expected per docs: min.rst lists `size`; must_include.rst lists `commit`.
- Status: preserved (phase 2)

## BUG-045: the and/or/not doc examples use string option values that the options do not accept

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/filters/author.js:11-20 (`must_include` is an object with `regex`; a string fails the settings type check and throws in the options processor); reference/mergeable/docs/operators/and.rst, or.rst, not.rst (`must_include: 'user-1'`, `begins_with: '[WIP]'`, `must_include: 'Ready to Merge'`)
- Scenario(s): docs/operators/and/example_string_validator_options (filter in object form, validators verbatim: internal error), docs/operators/and/example, docs/operators/and/nested_example, docs/operators/or/example, docs/operators/or/nested_example, docs/operators/not/example, docs/operators/not/nested_example (verbatim examples: the check run is cancelled with title "Invalid Filters"); docs/operators/*/example_options_as_objects and nested_example_options_as_objects (the same examples with option objects: they run)
- Behaviour (JS 2.17.3): the validator side is evidenced by docs/operators/and/example_string_validator_options: with the author filter in object form and the validators as written, the check run ends in the "Internal error!" item (error text masked); the string option values are the only deviation from the option shape of the validators. The verbatim examples never reach the validators. The string `must_include` under the author filter makes the filter reject, processWorkflow posts a cancelled check run "Invalid Filters" (summary masked, design 5.4) and skips the rule.
- Expected per docs: the pages present the examples as working filter and validate configurations.
- Status: preserved (phase 2)

## BUG-046: the not doc examples list two sub-items but not accepts exactly one

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/validators/lib/logicalConnectiveValidatorProcessor.js and reference/mergeable/lib/filters/lib/logicalConnectiveValidatorProcessor.js (`count !== 1` error "does not have exactly one element"); reference/mergeable/docs/operators/not.rst (both `not` blocks list two items)
- Scenario(s): docs/operators/not/example_options_as_objects, docs/operators/not/nested_example_options_as_objects
- Behaviour (JS 2.17.3): a `not` validator with two items returns status error ("Failed to validate because the 'validate' option does not have exactly one element, but 2"; in the nested example as "Option 1: Not: ..."); a `not` filter with two items errors too and, by BUG-011, does not skip the rule.
- Expected per docs: the page shows `not` with two items as a valid configuration and says nothing of a single-item limit.
- Status: preserved (phase 2)

## BUG-047: the jira doc example is invalid YAML

- Kind: doc-mismatch
- Found in: reference/mergeable/docs/options/jira.rst (`jira:` indented four spaces below `- do: headRef`)
- Scenario(s): docs/options/jira/example (verbatim), docs/options/jira/example_fixed_indentation
- Behaviour (JS 2.17.3): the verbatim configuration cannot be parsed; the check run is cancelled with "Invalid Configuration" (the config plugin's error text is masked). With the indentation fixed the option works and, for a Jira 404, shows the configured message.
- Expected per docs: a working `jira` option configuration (same kind of defect as BUG-035).
- Status: preserved (phase 2)

## BUG-048: the jira default message differs from the page

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/validators/options_processor/options/jira.js:18 (`The JIRA TICKET is not valid`); reference/mergeable/docs/options/jira.rst (default message "[INPUT NAME] does not include [REGEX]")
- Scenario(s): validators/jira/regex_no_match_fail, validators/jira/ticket_not_found_fail
- Behaviour (JS 2.17.3): without `message` the failing item reads `The JIRA TICKET is not valid`.
- Expected per docs: "[INPUT NAME] does not include [REGEX]".
- Status: preserved (phase 2)

## BUG-049: the required default message differs from the page

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/validators/options_processor/options/required.js:38 (`${validatorContext.name}: ${requiredReviewers}required`); reference/mergeable/docs/options/required.rst (default message "[INPUT NAME] does not include [REGEX]", copied from must_include)
- Scenario(s): validators/approvals/required_missing_reviewer_fail, docs/options/required/example
- Behaviour (JS 2.17.3): without a reached `message` the failing item reads `approvals: <names> required`, for example `approvals: user2 ,shineTest(Assignee) required` in docs/options/required/example (the configured message is not used, BUG-039).
- Expected per docs: "[INPUT NAME] does not include [REGEX]".
- Status: preserved (phase 2)

## BUG-050: the ends_with and must_exclude default messages differ from their pages

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/validators/options_processor/options/ends_with.js:16 (`must end with`); reference/mergeable/lib/validators/options_processor/options/must_exclude.js:19 (`does not exclude`); reference/mergeable/docs/options/ends_with.rst (default "must ends with") and must_exclude.rst (default "does not include", copied from must_include)
- Scenario(s): validators/options/ends_with_string_fail, validators/options/must_exclude_fail, validators/title/exclude_feat_wip_fail
- Behaviour (JS 2.17.3): without `message` the failing items read `title must end with "test"` and `label does not exclude "test"`.
- Expected per docs: "[INPUT NAME] must ends with [MATCH]" and "[INPUT NAME] does not include [REGEX]".
- Status: preserved (phase 2)

## BUG-051: the option pages name the validator `content`, the validator is `contents`

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/validators/contents.js (`super('contents')`); reference/mergeable/docs/options/begins_with.rst, ends_with.rst, must_exclude.rst, must_include.rst ("Supported Validators" lists `content`)
- Scenario(s): none (static comparison of the page lists with the validator names; `do: content` is not exercised)
- Behaviour (JS 2.17.3): the validator is registered as `contents`.
- Expected per docs: the lists name `content`.
- Status: preserved (phase 2)

## BUG-052: the comment doc example posts its "# ..." remarks and folds the annotation list into one line

- Kind: doc-mismatch
- Found in: reference/mergeable/docs/actions/comment.rst (the example block); reference/mergeable/lib/actions/comment.js:71 (the rendered body is posted as given)
- Scenario(s): docs/actions/comment/example
- Behaviour (JS 2.17.3): the `body` of the example is a YAML folded scalar (`>`). The lines "- @author", "- @sender" and so on have the same indentation as the text before them, so YAML folds them into one line, and the trailing "# today's date and time" style remarks are part of the scalar, not YAML comments. The posted comment is one line: `Your very long comment can go here. Annotations are replaced: - shine2lay - shine2lay - Mergeable[bot] - shine2lay/MergeableTest - edited - Jan 1, 2024, 12:00 AM # today's date and time - May 4, 2019, 7:46 PM # PR/issue creation date and time - [WIP] Test3 # PR/issue title - wwwsk # PR/issue description`. Every annotation is replaced as documented.
- Expected per docs: the example presents the annotations as a list, and the "# ..." text reads as an explanation of each entry, not as comment content.
- Status: preserved (phase 2)

## BUG-053: labels given as a string is forwarded unchanged although the page says only arrays are accepted

- Kind: doc-mismatch
- Found in: reference/mergeable/lib/actions/labels.js (`actions[settings.mode || 'add'](context, issue.number, settings.labels, this)`, no type check); reference/mergeable/docs/actions/labels.rst ("Only arrays are accepted")
- Scenario(s): docs/actions/labels/labels_string_with_mode_add
- Behaviour (JS 2.17.3): `labels: 'Triage'` is sent as is (request body `labels: Triage`), not rejected. The outcome against real GitHub (likely a 422, which in the mode form would hit the unawaited-write crash of BUG-012) is not shown, because the fake accepts the request.
- Expected per docs: "Only arrays are accepted".
- Status: preserved (phase 2)

## BUG-054: the checks error doc example folds its multi-line text template into one line

- Kind: doc-mismatch
- Found in: reference/mergeable/docs/actions/checks.rst (the error example, `text: "{{#each validationSuites}} ...` over several lines)
- Scenario(s): docs/actions/checks/example_error
- Behaviour (JS 2.17.3): the double-quoted multi-line YAML scalar folds line breaks into spaces, so the check run text is one line, not the per-validator list the template layout suggests. Same kind as BUG-052.
- Expected per docs: the template layout implies one line per item.
- Status: preserved (phase 2)

## BUG-055: the reusable-configuration doc example uses the validator `labels`, which does not exist, and the whole configuration is rejected

- Kind: doc-mismatch
- Found in: reference/mergeable/docs/configuration.rst:206 (the "Reusable Configuration" example, `- do: labels`); the validator is registered as `label` (reference/mergeable/lib/validators/label.js)
- Scenario(s): docs/configuration/reusable_anchors_pull_request_verbatim, docs/configuration/reusable_anchors_issues_verbatim (the example verbatim), docs/configuration/reusable_anchors_label_validator_pull_request, docs/configuration/reusable_anchors_label_validator_issues (the example with `label`)
- Behaviour (JS 2.17.3): the unknown validator name makes the configuration invalid as a whole, not only its first rule. A pull_request delivery gets a check run (conclusion cancelled, title "Invalid Filters or Validators or Actions") and no action runs; an issues delivery, whose second rule would post the `*default_fail_comment` comment, gets no reaction at all (the configuration error of an event the checks action does not support is not reported). With `label` the anchors work: the merged alias and the assign action run for the pull request, and the alias posts the comment for the issue.
- Expected per docs: the example is offered as working reusable configuration; it names the validator `labels`.
- Status: preserved (phase 2)

## BUG-056: the comment-to-merge recipe is not valid YAML

- Kind: doc-mismatch
- Found in: reference/mergeable/docs/recipes.rst:175 ("React on a comment to merge pull requests", `message: 'Comment contains unchecked items, can't merge yet.'`)
- Scenario(s): docs/recipes/react_on_comment_to_merge_verbatim (the recipe verbatim), docs/recipes/react_on_comment_to_merge_fixed_apostrophe_merges and docs/recipes/react_on_comment_to_merge_fixed_apostrophe_unchecked_item_fails (the recipe with the apostrophe doubled)
- Behaviour (JS 2.17.3): the apostrophe ends the single-quoted YAML scalar, so the configuration cannot be parsed. The delivery gets a check run with conclusion cancelled and title "Invalid Configuration" and the pull request is never merged. With the apostrophe doubled (`can''t`) the recipe works: the member of the team who is not the author merges with the comment "merge", and a comment that starts with an unchecked item does not.
- Expected per docs: the recipe is presented as working configuration.
- Status: preserved (phase 2)

## BUG-057: MERGEABLE_VERSION is documented but never read

- Kind: doc-mismatch
- Found in: reference/mergeable/docs/configurable.rst:6; no code in the reference reads `MERGEABLE_VERSION` (the only match of the name in the repository is the page)
- Scenario(s): docs/configurable/mergeable_version_env_ignored
- Behaviour (JS 2.17.3): with `MERGEABLE_VERSION=v1` the run is identical to a run without the variable; only the flex engine exists.
- Expected per docs: "Specify the version of mergeable to be used. Default (also latest): 'flex'".
- Status: preserved (phase 2)

## BUG-058: APP_NAME does not name the check runs

- Kind: doc-mismatch
- Found in: reference/mergeable/docs/configurable.rst:5; reference/mergeable/lib/actions/lib/createCheckName.js (the name is the literal `Mergeable`, with the rule name appended); `APP_NAME` is read only by lib/actions/comment.js:16 and lib/actions/lib/searchAndReplaceSpecialAnnotation.js:4
- Scenario(s): docs/configurable/app_name_env_check_run_name
- Behaviour (JS 2.17.3): with `APP_NAME=MyApp` the check run is created and completed with the name `Mergeable`. The variable changes only the bot login used by the comment action (the comments to delete) and by the `@bot` annotation (`MyApp[bot]`).
- Expected per docs: "when checks are created, the app name will be utilized".
- Status: preserved (phase 2)

## BUG-059: the config cache variable named by the changelog is not read

- Kind: doc-mismatch
- Found in: reference/mergeable/docs/changelog.rst:86 ("Add a config cache which can be enabled via MERGEABLE_ENABLE_CONFIG_CACHE env var"); the variable is read nowhere, the cache default comes from `USE_CONFIG_CACHE` (reference/mergeable/lib/settings/lib/consts.js:3)
- Scenario(s): docs/changelog/mergeable_enable_config_cache_env_ignored
- Behaviour (JS 2.17.3): with `MERGEABLE_ENABLE_CONFIG_CACHE=true` the second delivery fetches the configuration again; the cache is off.
- Expected per docs: the changelog entry names MERGEABLE_ENABLE_CONFIG_CACHE as the switch (configurable.rst names USE_CONFIG_CACHE).
- Status: preserved (phase 2)

## BUG-060: with use_org_as_default_config and no repository config the organisation rules run twice

- Kind: behaviour
- Found in: reference/mergeable/lib/configuration/configuration.js:166-178 (the organisation file is passed as the default of `context.probotContext.config(configPath, orgConfig)`, which already falls back to the organisation `.github` repository when the repository has no file)
- Scenario(s): docs/configuration/organisation_default_with_env_runs_twice (docs/configuration/organisation_default_used_without_setting is the run without the setting: one check run)
- Behaviour (JS 2.17.3): INFERENCE from the recorded requests (the merge happens inside Probot): with `USE_ORG_AS_DEFAULT_CONFIG=true` (or the setting) and a repository without `.github/mergeable.yml`, the organisation file is both the fallback file and the default that is merged in, so its single rule is executed twice and two check runs are created.
- Expected per docs: configuration.rst describes the organisation file as the default used when the repository has none; it does not describe duplicate rules.
- Status: preserved (phase 2)

## BUG-061: the same configuration file resolves scalars differently on the default branch and in a pull request

- Kind: behaviour
- Found in: reference/mergeable/lib/configuration/configuration.js:149 (pull request head config, `yaml.safeLoad` of the reference's js-yaml 3.14.1; also :175 organisation config and lib/settings/settings.js:113) versus :178 (`context.probotContext.config`, which reads the default-branch config through @probot/octokit-plugin-config 2.0.1 `dist-node/index.js` `getConfigFile`, `load` of its own js-yaml 4.1.0)
- Scenario(s): configuration/yaml_dialect/pull_request_head_config_resolves_yaml11_scalars_fail and configuration/yaml_dialect/default_branch_config_resolves_yaml12_scalars_fail (same file, regexes `0755` and `1:30` unquoted); corpora harness/corpora/yaml (js-yaml 3) and harness/corpora/yaml-probot (js-yaml 4) list every difference found, 8 cases: `0755`, `0o755`, `0789`, sexagesimal `1:30` and `1:30.5`, tab indentation (accepted by js-yaml 3, an error in js-yaml 4), a `__proto__` key, and `!!binary` (a Buffer in js-yaml 3, a plain Uint8Array in js-yaml 4; their JSON.stringify differs)
- Behaviour (JS 2.17.3): when a pull request modifies `.github/mergeable.yml`, the regexes become the numbers 493 (YAML 1.1 octal) and 90 (sexagesimal): the check run says `title does not include "493, 90"` with Settings `{"must_include":{"regex":[493,90]}}`. When the same file is read from the default branch they are 755 and the string "1:30": `title does not include "755, 1:30"`, Settings `{"must_include":{"regex":[755,"1:30"]}}`. A configuration can therefore validate differently in the pull request that changes it than after it is merged.
- Expected per docs: docs/configuration.rst describes one configuration format; it does not say that the file is parsed with different YAML dialects depending on where it is read from.
- Status: preserved (phase 2)

## BUG-062: an owner without @ in CODEOWNERS makes the approvals validator fail with an internal error

- Kind: behaviour
- Found in: reference/mergeable/lib/validators/options_processor/owners.js:59 (`EMAIL_REGEX.test(owner)`), with EMAIL_REGEX defined as a string at owners.js:99
- Scenario(s): validators/approvals/owners_email_owner_internal_error
- Behaviour (JS 2.17.3): with `required: owners: true`, an owner of a matching CODEOWNERS rule that does not start with @ (an e-mail address or a bare user name) reaches `EMAIL_REGEX.test(owner)`. A string has no `test` method, so a TypeError is thrown and the check run reports the "Internal error!" validator error instead of a result.
- Expected per docs: docs/validators/approval.rst:12 says that with `owners: true` the file .github/CODEOWNERS is read and its owners are made required reviewers; it does not restrict owners to @ names, and owners.js itself has an e-mail branch (EMAIL_REGEX) meant to accept them.
- Status: preserved (phase 2)

## BUG-063: a signed webhook payload that is a number, a string or true ends the process

- Kind: behaviour
- Found in: node_modules/@octokit/webhooks 12.1.2 (Probot 13.0.2's dependency in the reference lockfile): `dist-node/index.js` `receiverHandle`, whose `"action" in event.payload` throws a TypeError for a primitive payload; the middleware's catch block at `dist-node/index.js:629` reads `err.message` of `Array.from(error)[0]`, which is `undefined` for a TypeError, so the catch block throws and the rejection is unhandled
- Scenario(s): runtime/webhook/non_object_payload_number_crash (body `1`), runtime/webhook/non_object_payload_string_crash (`"x"`), runtime/webhook/non_object_payload_true_crash (`true`), all `undefined: true` (design §5.4, decision 8 item 7)
- Behaviour (JS 2.17.3): a correctly signed delivery whose JSON body is a number other than 0, a non-empty string or `true` gets no answer: Node 20 ends the process on the unhandled rejection (`TypeError: Cannot read properties of undefined (reading 'message')`), with no outbound request. `null`, `false`, `0` and `""` answer 500 "Event payload not passed" instead (measured in mergeable-js-sut:6f55264).
- Expected per docs: the deployment docs describe the webhook endpoint only for GitHub's deliveries, whose payloads are objects; nothing says a delivery can stop the app.
- Status: preserved (phase 2); the port answers 500 `{"error":"Error: An Unspecified error occurred"}` and dispatches nothing (decision 2 C3)

## BUG-064: the webhook endpoint reads any body size into memory before it checks the signature

- Kind: security
- Found in: node_modules/@octokit/webhooks 12.1.2 `dist-src/middleware/node/get-payload.js` (collects every chunk, no limit), mounted by Probot 13.0.2 `lib/server/server.js` without a body parser or size limit; the signature is checked only on the whole body (`verify-and-receive.js`)
- Scenario(s): runtime/webhook/oversized_body (a 26 MiB delivery is read and accepted)
- Behaviour (JS 2.17.3): any client that can reach the webhook path, without knowing the secret, can send a body of any size with the required headers; the whole body is buffered (and decoded to a string) before the signature is checked, so large or many concurrent bodies can exhaust the process's memory. The port does the same (`axum::body::to_bytes` without a limit) until the tag.
- Expected per docs: GitHub caps webhook payloads at 25 MB; the deployment docs set no limit and do not mention the exposure.
- Status: preserved (phase 2); a size limit is a phase-3 fix for both the endpoint and the docs

## BUG-065: a request target without a url.parse pathname ends the process when the metrics endpoint is on

- Kind: behaviour
- Found in: node_modules/express-prometheus-middleware 1.2.0 `src/normalizers.js` `normalizePath` (`url.parse(originalUrl)`, then `urlParser.replacePathValues(pathname, placeholder)`), node_modules/url-value-parser 2.2.0 `src/UrlValueParser.js` `getPathChunks` (`path.split('/')` on a null pathname), called from the `ResponseTime` callback of `src/index.js` in response-time 2.3.2's `onHeaders`
- Scenario(s): runtime/metrics/null_pathname_target_crash (`GET //user@host`, `undefined: true`, design §5.4, decision 10 check (c))
- Behaviour (JS 2.17.3): with `ENABLE_METRICS_ENDPOINT=true`, any request that reaches mergeable's router and whose target `normalizePath` throws on ends the Node process (exit 1) before any byte of the 404 is written, with no outbound request. The class, as pinned in `route_labels_match_normalize_path`: a `//user@host` target whose authority leaves no path (`//a@b`, `//a@b?x`; `url.parse` sets `pathname` to null and `getPathChunks` throws `TypeError: Cannot read properties of null (reading 'split')`), a `//auth@host` target whose auth part `decodeURIComponent` cannot decode (`//a%zz@b/c`, `URIError: URI malformed` from `url.parse`), and a `//auth@host` target whose hostname is not a whole `[...]` IPv6 literal but holds `[` or `]` (`//a@[x/c`, `//a@b]/c`, `//a@[::1]x/c`; `url.parse` throws `ERR_INVALID_URL` on its `forbiddenHostChars`). Measured over HTTP, the bracket targets never reach `normalizePath`: the webhook middleware's `new URL` rejects the same hosts first and answers 422 ("Request URL could not be parsed"), and the process keeps running. Any client that can reach the app can stop it this way.
- Expected per docs: the docs mention the metrics endpoint only in the changelog ("Add rate limit related metrics/endpoint", #526); nothing says a request can stop the app.
- Status: preserved (phase 2) as undefined behaviour; the port answers finalhandler's 404 page and counts nothing (decision 2 C3, `null_pathname_targets_get_the_404_page_uncounted`)
