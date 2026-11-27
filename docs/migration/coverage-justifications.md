# JS coverage justifications

`cargo xtask coverage` records every scenario against the JS reference under V8 coverage and fails when a line or branch of `index.js`, `lib/**` or `scheduler/index.js` is uncovered and not listed here, or when an entry below points at something that is covered (stale).

## Entry format

Every entry is one list item (a line starting with `- `); everything else in this file is prose. Paths are relative to the reference root (`lib/...`). After the item marker the forms are:

```text
file:line — reason
file:first-last — reason
file:line (branch) — reason
```

`file:line`: the line is never executed.

`file:first-last`: a block of lines. Lines without code in the range are fine; a covered line in the range makes the entry stale.

`file:line (branch)`: a branch arm that is never taken, at the line where the arm starts. Line and branch entries are independent: a line entry does not excuse a branch and vice versa.

The dash is an em dash. The reason says why no scenario can reach it (dead code, unreachable guard, ...); an empty reason is rejected.

## Scope of the measurement

V8 writes coverage when the SUT process ends normally or by an unhandled-rejection exit (crash scenarios, `<sut-exited>`); the preload's SIGTERM handler covers the rest. Only a failing run (a scenario that errors before the SUT stops) contributes no coverage. The set of files must equal `index.js`, `scheduler/index.js` and every `lib/**/*.js` of the reference checkout; a report with more or fewer files fails the gate.

## Entries

- lib/validators/approvals.js:153-156 — TeamNotFoundError branch of required.owners: Owner.process never throws it (the membership lookup turns a 404 into "not a member", getMembershipForUserInOrg in lib/github/api.js:258), and the branch's return value is destructured as a reviewer list by the caller, so it is dead code
- lib/validators/approvals.js:152 (branch) — the `err instanceof TeamNotFoundError` arm of the same catch: the catch is reached (another error from Owner.process), but never with a TeamNotFoundError, for the reason above
- scheduler/index.js:21 (branch) — the `options || {}` fallback: lib/mergeable.js always passes `{ interval }`, so the scheduler is never created without options
- scheduler/index.js:61 (branch) — the random first-run delay `options.interval * Math.random()` (DISABLE_DELAY unset or empty): the delay is a real-time `setTimeout` of a random length up to one interval (setTimeout is not faked, see harness/js-sut/preload.cjs), so a recorded scenario would have a non-deterministic order of runs against ticks; the recorder refuses non-deterministic scenarios. The arm is one line (`delay` is 0 or the product), and the semantics of the variable (any non-empty value disables the delay) are pinned by scheduler/disable_delay_false_disables_delay_pass
- scheduler/index.js:91 (branch) — `options.filter` for installations: no caller passes a `filter` option (lib/mergeable.js passes only `interval`)
- scheduler/index.js:108 (branch) — `options.filter` for repositories: no caller passes a `filter` option
- scheduler/index.js:117-120 — `stop`: the scheduler returns it, but lib/mergeable.js discards the return value of `createScheduler`, so nothing calls it
- lib/utils/githubRateLimitEndpoint.js:6-7 — the empty-installationId guard: Express never matches the route `/github-ratelimit/:installationId` with an empty segment (runtime/ratelimit/enabled_true_missing_installation_id_not_found answers 404), so `req.params.installationId` is never ''
- lib/utils/githubRateLimitEndpoint.js:13-14 — the catch of `probot.auth`: it only builds an Octokit whose installation token is minted lazily on the first request, so it does not throw here; a failing token request surfaces in `rateLimit.get` (runtime/ratelimit/enabled_true_token_error_returns_installation_error)
- lib/actions/action.js:14-15 — the base `beforeValidate`: every registered action (assign, checks, close, comment, labels, merge, request_review) overrides it, so the throwing default never runs
- lib/actions/action.js:18-19 — the base `afterValidate`: every registered action overrides it, as above
- lib/actions/checks.js:16-17 — the check_suite arm of createChecks: line 15 tests `context.payload.check_suite`, and GitHub sends a top-level check_suite object only in the payloads of check_suite events. createChecks never runs for a check_suite event: check_suite is not in the checks action's supportedEvents, so beforeValidate never runs for it; processWorkflow.js calls `run` only for supported events (line 23) or after a filter promise rejected (line 58), and on check_suite the only filters created are and, or and not (createPromises.js skips filters whose supportedEvents do not match), which turn every failure into a result (filters/lib/logicalConnectiveValidatorProcessor.js), so no filter promise rejects
- lib/actions/checks.js:15 (branch) — the `context.payload.check_suite` arm of the same createChecks, for the reason of the 16-17 entry
- lib/actions/handlebars/populateTemplate.js:24-25 — the catch around `new Date(str)` in the formatDate helper: the Date constructor does not throw for a string (an unparsable one gives an Invalid Date)
- lib/actions/handlebars/populateTemplate.js:23 (branch) — the arm of that catch, same reason
- lib/configuration/configuration.js:191-192 — `Configuration.getCache`: nothing calls it (the settings module uses its own getCache, lib/settings/settings.js:86 and 134)
- lib/filters/filter.js:18-19 — the base `filter`: every registered filter (and, author, baseRef, not, or, payload, repository) overrides it
- lib/filters/filter.js:23-24 — the missing-supportedSettings guard: every registered filter sets supportedSettings in its constructor (and, not, or and payload to `{}`, which is truthy)
- lib/filters/filter.js:22 (branch) — the throwing arm of that guard, same reason
- lib/filters/options_processor/options.js:40 — the unsupported-option error: only the and, not and or filters set supportedOptions, and they never call this processor (they use filters/lib/logicalConnectiveValidatorProcessor.js); the filters that do (author, baseRef and payload through Filter.processOptions, repository through topics.js and name.js) pass an undefined supportedOptions
- lib/filters/options_processor/options.js:39 (branch) — the true arm of the same check, same reason
- lib/flex/lib/processWorkflow.js:123 (branch) — the `err.toString()` arm for a validator rejection without a stack: both arms of `(err.stack ? err.stack : err.toString())` only change JS runtime or library text inside mergeable's own "Internal error!" frame (lines 115-127); design §5.4 replaces that text by a placeholder in goldens and Rust writes its own message there, so the arms are not distinguishable in a golden (gatekeeper, phase-1 exit ruling A). Evidence that the arm is also unreached: lib/validators throws only `Error`, `new Error(...)`, UnSupportedSettingError or TeamNotFoundError (both extend Error, lib/errors) or rethrows a caught error; of the libraries it loads, lodash, minimatch and moment-timezone run synchronously, p-iteration 1.1.8 passes the callback's error through unchanged, node-fetch 2.6.7's FetchError and AbortError extend Error, jira-client 6.23.0's `doRequest` throws `new Error(...)` (lib/jira.js:355) and request-promise's errors extend Error, and the GitHub client rejects with Error subclasses. ASSUMPTION (unverified): transitive and untested rejection paths of these libraries reject with Error values as well
- lib/github/api.js:62-63 — the catch of addAssignees: the octokit call is returned without await, and Probot's octokit runs every request inside `Promise.resolve().then` (node_modules/before-after-hook/lib/register.js), so a failed request is a rejection that passes the try (github/api/add_assignees_error_rethrown) and the call never throws synchronously
- lib/github/api.js:61 (branch) — the catch arm of addAssignees, same reason
- lib/github/api.js:234-235 — the catch of updateIssues: the returned, not awaited, octokit promise rejects past the try, as for addAssignees (actions/close/write_failure_crash)
- lib/github/api.js:233 (branch) — the catch arm of updateIssues, same reason
- lib/github/api.js:427-428 — the catch of getPR: the returned, not awaited, octokit promise rejects past the try, as for addAssignees (github/api/get_pr_error_rethrown)
- lib/github/api.js:426 (branch) — the catch arm of getPR, same reason
- lib/github/api.js:448-459 — listPR: its only caller is lib/interceptors/push.js:32, which never runs (see the push.js entry)
- lib/interceptors/interceptor.js:22-23 — the base `process`: the three registered interceptors (checkReRun, milestoned, push; lib/interceptors/index.js) override it
- lib/interceptors/push.js:29-43 — re-running the checks of the open pull requests: interceptors run (flex.js:16) before context.globalSettings is set (flex.js:19), so Configuration.instanceWithContext fails on `globalSettings.use_config_from_pull_request` (configuration.js:123), returns a configuration with errors and the interceptor returns at line 27 (BUG-017, interceptors/push/config_modified_does_not_list_pull_requests_runs_nothing)
- lib/interceptors/push.js:29 (branch) — the no-errors arm after `config.hasErrors()`, same reason
- lib/logger.js:14-15 — Logger.create before init: index.js:21 initializes the logger when the app is loaded, and no module creates a logger at load time, so every create call finds it initialized
- lib/logger.js:13 (branch) — the throwing arm of the same check, same reason
- lib/logger.js:22-23 — a second Logger.init: index.js:21 is the only caller and runs once per process
- lib/logger.js:21 (branch) — the throwing arm of the same check, same reason
- lib/metaData.js:26-27 — MetaData.exists: nothing calls it (checks.js uses serialize, interceptors/checkReRun.js deserialize)
- lib/mergeable.js:28 — the repositories of a bare `installation` event: getEvent (lib/context.js:16) returns `installation.<action>` whenever the payload has an action, and GitHub sends an action with every installation event, so `event === 'installation'` (line 27) is never true with real payloads (mergeable/installation_created_without_scheduler_no_requests)
- lib/mergeable.js:27 (branch) — the arm of that check, same reason
- lib/mergeable.js:30-32 — the repositories of a bare `installation_repositories` event: getEvent (lib/context.js:16) returns `installation_repositories.<action>`, and GitHub sends an action with every such event, so `event === 'installation_repositories'` (line 29) is never true with real payloads (mergeable/installation_repositories_added_without_scheduler_no_requests)
- lib/mergeable.js:29 (branch) — the arm of that check, same reason
- lib/settings/settings.js:17 (branch) — the `!this.settings.mergeable` operand: `this.settings` is still undefined when the constructor reaches line 17, so `!this.settings` is always true and the second operand is never evaluated
- lib/settings/settings.js:37-42 — the missing-mergeable error: the constructor gets either undefined (line 142, returns at line 14) or the result of fetchSettingsFile, which replaces settings without a truthy `mergeable` by the defaults (lines 116-121)
- lib/settings/settings.js:36 (branch) — the arm of that check, same reason
- lib/settings/settings.js:45-49 — the null-mergeable error, for the reason of the 37-42 entry
- lib/settings/settings.js:44 (branch) — the arm of that check, same reason
- lib/settings/settings.js:61-62 — resetCache after its first check: lib/context.js sets eventName, not event, so `context.event !== 'push'` (line 60) is always true and the method returns there (BUG-018)
- lib/settings/settings.js:64-67 — the rest of resetCache, for the reason of the 61-62 entry
- lib/settings/settings.js:70-76 — the rest of resetCache, for the reason of the 61-62 entry
- lib/settings/settings.js:61 (branch) — a branch arm of resetCache after its first check, for the reason of the 61-62 entry
- lib/settings/settings.js:63 (branch) — the arms of the head_commit check of resetCache, for the reason of the 61-62 entry
- lib/settings/settings.js:68-69 (branch) — the SETTINGS_PATH and path-check arms of resetCache, for the reason of the 61-62 entry
- lib/utils/githubRateLimitEndpoint.js:8 — the `return` of the empty-installationId guard, unreachable for the reason of the 6-7 entry
- lib/utils/githubRateLimitEndpoint.js:5 (branch) — the arm of the empty-installationId guard, for the reason of the 6-7 entry
- lib/utils/githubRateLimitEndpoint.js:15 — the `return` of the catch of `probot.auth`, unreachable for the reason of the 13-14 entry
- lib/utils/githubRateLimitEndpoint.js:12 (branch) — the catch arm of `probot.auth`, for the reason of the 13-14 entry
- lib/validators/stale.js:58 (branch) — the `[typeSetting]` fallback: `type` must be an array (stale supportedSettings, checked by Validator.validateSettings) and defaults to one, so `types` is always an array
- lib/validators/validator.js:38-39 — the base `validate`: every registered validator overrides it
- lib/validators/validator.js:43-44 — the missing-supportedSettings guard: every registered validator sets supportedSettings in its constructor
- lib/validators/validator.js:42 (branch) — the throwing arm of that guard, same reason
- lib/validators/options_processor/gitPattern.js:127 (branch) — arrayify's wrapping arm: parse is only called by parseGitPatten with the array returned by String.split
- lib/validators/options_processor/gitPattern.js:43-44 — dropping a leading slash of the changed file path: GitHub sends repo-relative file names, which never start with '/' (Task 10.3 review decision, docs/migration/review-log.md:120), so no realistic payload reaches it
- lib/validators/options_processor/gitPattern.js:42 (branch) — the arm of that check, same reason
- lib/validators/options_processor/owners.js:60-63 — the arms after the e-mail check: EMAIL_REGEX is a string (owners.js:99), so `EMAIL_REGEX.test(owner)` throws a TypeError for every owner without a leading @ (validators/approvals/owners_email_owner_internal_error)
- lib/validators/options_processor/owners.js:59 (branch) — the arms of that check, same reason
- lib/validators/options_processor/teams.js:10 (branch) — the empty-teams return of extractTeamMembers: its only caller (listProcessor.js:26) passes a one-element list
- lib/validators/options_processor/options/begins_with.js:35-36 — the input type error: every validator passes a string (author, baseRef, contents, description, headRef, lastComment, milestone, title) or an array (approvals, assignee, changeset, label) to its options, and the payload filter, which passes any payload value, does not offer begins_with
- lib/validators/options_processor/options/begins_with.js:34 (branch) — the arm of that check, same reason
- lib/validators/options_processor/options/ends_with.js:35-36 — the input type error, for the reason of the begins_with.js:35-36 entry
- lib/validators/options_processor/options/ends_with.js:34 (branch) — the arm of that check, same reason
- lib/validators/options_processor/options/jira.js:38-39 — the catch of checkTicketStatus: it throws only when `new JiraApi` throws (line 69), and the jira-client constructor only assigns fields (node_modules/jira-client/lib/jira.js)
- lib/validators/options_processor/options/jira.js:37 (branch) — the arm of that catch, same reason
- lib/validators/options_processor/options/jira.js:69-70 — the catch around `new JiraApi`: the constructor does not throw, as above
- lib/validators/options_processor/options/jira.js:68 (branch) — the arm of that catch, same reason
- lib/validators/options_processor/options/max.js:22 — the integer input: every validator passes a string or an array to its options (see the begins_with.js:35-36 entry), so `Number.isInteger(input)` is never true
- lib/validators/options_processor/options/max.js:21 (branch) — the arm of that check, same reason
