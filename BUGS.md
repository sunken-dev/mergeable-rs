# Bug ledger

JS bugs found in mergeable 2.17.3 (reference commit `6f552642173530981daf7bd8a0ba8483c6f0f882`). Until the parity tag they are preserved, never fixed (design G2); after the tag they are fixed and the status updated (design G4).

Entry format: one `##` section per bug, `## BUG-NNN: <title>`, with the fields `Kind` (behaviour | doc-mismatch | security | operational), `Found in` (file:line in the reference), `Scenario(s)`, `Behaviour (JS 2.17.3)`, `Expected per docs`, `Status` (preserved (phase 2) | fixed in <commit>).

## BUG-001: Redis password is read from CACHE_REDIS_HOST

- Kind: security
- Found in: reference/mergeable/lib/cache/cache.js:10
- Scenario(s): none yet (Task 14 covers cache with Redis)
- Behaviour (JS 2.17.3): with `CACHE_STORAGE=redis`, the `cache-manager-ioredis` store is created with `password: process.env.CACHE_REDIS_HOST`. `CACHE_REDIS_PASSWORD` is never read. The Redis host name is sent as the AUTH password, and a real Redis password cannot be configured.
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

## BUG-003: comment action does not await its comment writes

- Kind: behaviour
- Found in: reference/mergeable/lib/actions/comment.js:65-76 (the `commentables.map` callback has a block body without `return`); consequence in reference/mergeable/lib/flex/lib/processWorkflow.js:136-159
- Scenario(s): actions/comment/post_failure_crash (the docker test in harness/src/run.rs, comment crash, also reproduces it)
- Behaviour (JS 2.17.3): `afterValidate` passes `Promise.all` an array of `undefined`, so the promises from `updateItemWithComment` are neither returned nor awaited. If a write fails (for example the comment POST answers HTTP 500), the rejection is unhandled and ends the Node 20 process. Because `Promise.all(promises)` in processWorkflow.js:136 never sees the rejection, its catch handler does not run, and the "Error Occurred while executing an Action" comment (processWorkflow.js:141) is never posted for this failure. Work of the delivery that is still pending when the process exits is not done. Because `errorOccurred` stays false, `removeErrorComments` (processWorkflow.js:162) still starts its GET …/comments, which races with the exit (divergence decision 3, racy reads). Divergence handling for the process exit: gatekeeper decision 2.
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

## BUG-012: labels (mode) and close do not await their writes

- Kind: behaviour
- Found in: reference/mergeable/lib/actions/labels.js:68-76 (the `items.map` callback has a block body without `return`, `mode` and `labels` settings), reference/mergeable/lib/actions/close.js:20-27 (same pattern)
- Scenario(s): the writes themselves are recorded in actions/labels/labels_array_mode_add_pass, actions/labels/labels_mode_replace_pass, actions/labels/labels_mode_delete_glob_pass, actions/close/pull_request_closed_pass; actions/labels/mode_add_write_failure_crash, actions/close/write_failure_crash (a 500 on the write)
- Behaviour (JS 2.17.3): both actions pass `Promise.all` an array of `undefined`; the promises of `addLabels`, `setLabels`, `deleteLabels` and `updateIssues` are neither returned nor awaited. A failing write (HTTP 500 in the two crash scenarios, verified by five consistent recordings (decision 3)) is an unhandled rejection that ends the Node 20 process, as for BUG-003; the action-error comment is never posted. The workflow's removeErrorComments read of the comments races the exit (declared as racy_reads, 0 to 1). The `add`, `replace` and `delete` settings of labels return their promise and are not affected.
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

## BUG-015: merge action does not await its merge chain, so any merge request failure ends the process

- Kind: operational
- Found in: reference/mergeable/lib/actions/merge.js:69-81 (the `relatedPullRequests.map` callback has a block body without `return`, so `mergePR` is neither returned nor awaited); reference/mergeable/lib/github/api.js:377-398 (`mergePR` swallows only a 405/409 whose message contains "required status check", logs other 405/409 and rethrows everything), api.js:401-417 (`checkIfMerged` returns false on 404 and rethrows other errors), api.js:419-429 (`getPR` returns the promise without `await`, so its catch never runs)
- Scenario(s): actions/merge/not_mergeable_crash (PUT merge answers 405 "Pull Request is not mergeable"), actions/merge/check_if_merged_error_crash (GET pulls/49/merge answers 500); actions/merge/required_status_check_refused_skipped_pass shows the one swallowed refusal
- Behaviour (JS 2.17.3): `afterValidate` passes `Promise.all` an array of `undefined`, so a rejection from `checkIfMerged`, `getPR` or `mergePR` is an unhandled rejection and ends the Node 20 process (as BUG-003 and BUG-012); no error comment is posted and the processWorkflow catch never runs. Ordinary refusals such as "Pull Request is not mergeable" (405) or a merge conflict (409) therefore take the whole app down, except a refusal that mentions a required status check. Status events do not support the comment action, so no removeErrorComments read follows the crash.
- Expected per docs: `docs/changelog.rst:110` (an action failure is reported with an error comment); `docs/actions/merge.rst` does not describe failure handling.
- Status: preserved (phase 2)
