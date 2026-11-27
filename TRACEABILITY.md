# Traceability

Each row maps a JS unit test (path relative to `__tests__/unit/`, then `::` and the test name) to the scenario ids that reproduce it through a webhook, or to the reason it cannot be observed from outside.

Scenarios of the options processors `owners`, `teams` and `assignees` live under `validators/approvals/` (`owners_*`, `required_assignees_*`, `limit_*`) and `validators/author/` (`one_of_*team*`), because those processors are only reachable through the `approvals` and `author` validators.

The rows for `scheduler/test.js` and `__tests__/e2e/smoke.test.js` carry their paths relative to the reference root.

Row labels in the second column:

- scenario ids (comma separated): the scenarios that reproduce the test through a webhook;
- `not observable: <reason>`: the result has no external effect;
- `unreachable through the app: <reason>`: no configuration reaches the tested input;
- `deferred: <how> — Task <n>`: observable, but covered by a later task;
- `pending: ...` is not allowed in a commit.

Filter outcomes are observed by status only: a filter with status pass or error lets the rule run (validators run, check run posted), status fail skips it with no check run. Filter descriptions and error texts are never posted (processWorkflow.js:84-95), so scenarios cannot show them; error scenarios therefore wrap the filter in an `and` with a failing sibling (see BUG-011).

| JS test | Scenario ids / not observable |
|---|---|
| validators/options_processor/options.test.js::return correct output if all inputs are valid | validators/options/mixed_rules_pass |
| validators/options_processor/options.test.js::return error if unsupported options are provided | validators/options/unsupported_option, validators/options/missing_module |
| validators/options_processor/options.test.js::return raw output if returnRawOutput is set to true | not observable: returnRawOutput only changes the return type of options.process, which validators (and/or processor, approvals) consume internally; the effect is covered by the and_*, or_* and required_* scenarios |
| validators/options_processor/options/and.test.js::return pass if input begins with the rule | validators/options/and_pass |
| validators/options_processor/options/and.test.js::return fail if input does not begins with the rule | validators/options/and_fail |
| validators/options_processor/options/and.test.js::return error if inputs are not in expected format | validators/options/and_rule_not_array |
| validators/options_processor/options/and.test.js::return error if option is not valid | validators/options/and_option_invalid |
| validators/options_processor/options/and.test.js::return error if sub option is not valid | validators/options/and_sub_option_unsupported |
| validators/options_processor/options/and.test.js::return error if multiple sub option is not valid | validators/options/and_multiple_sub_options_unsupported |
| validators/options_processor/options/begins_with.test.js::return pass if input begins with the rule and matches is an array | validators/options/begins_with_array_match_first, validators/options/begins_with_array_match_second, validators/options/begins_with_array_match_none |
| validators/options_processor/options/begins_with.test.js::return pass if input begins with the rule | validators/options/begins_with_string_pass, validators/options/begins_with_array_input_pass |
| validators/options_processor/options/begins_with.test.js::return fail if input does not begins with the rule | validators/options/begins_with_string_fail |
| validators/options_processor/options/begins_with.test.js::return error if inputs are not in expected format | validators/options/begins_with_match_missing |
| validators/options_processor/options/ends_with.test.js::return pass if input ends with the rule and matches is an array | validators/options/ends_with_array_match_first, validators/options/ends_with_array_match_second, validators/options/ends_with_array_match_none |
| validators/options_processor/options/ends_with.test.js::return pass if input meets the criteria | validators/options/ends_with_string_pass, validators/options/ends_with_array_input_pass, validators/options/ends_with_single_label_pass |
| validators/options_processor/options/ends_with.test.js::return fail if input does not meet the criteria | validators/options/ends_with_string_fail |
| validators/options_processor/options/ends_with.test.js::return error if inputs are not in expected format | validators/options/ends_with_match_missing |
| validators/options_processor/options/max.test.js::max option applied to arrays return pass if input meets the criteria | validators/options/max_array_below |
| validators/options_processor/options/max.test.js::max option applied to arrays return pass if input exactly meets the criteria | validators/options/max_array_exact |
| validators/options_processor/options/max.test.js::max option applied to arrays return fail if input does not meet the criteria | validators/options/max_array_over |
| validators/options_processor/options/max.test.js::max option applied to integers return pass if input meets the criteria | unreachable through the app: no validator passes an integer to max (label, changeset, assignee and approvals pass arrays; title-like validators pass strings; size does not use the option processor); array variants are covered by max_array_* |
| validators/options_processor/options/max.test.js::max option applied to integers return pass if input exactly meets criteria | unreachable through the app: no validator passes an integer to max (label, changeset, assignee and approvals pass arrays; title-like validators pass strings; size does not use the option processor); array variants are covered by max_array_* |
| validators/options_processor/options/max.test.js::max option applied to integers return fail if input does not meet the criteria | unreachable through the app: no validator passes an integer to max (label, changeset, assignee and approvals pass arrays; title-like validators pass strings; size does not use the option processor); array variants are covered by max_array_* |
| validators/options_processor/options/max.test.js::max option configured incorrectly return error if rule config is not in expected format | validators/options/max_count_missing |
| validators/options_processor/options/max.test.js::max option configured incorrectly return error if input is not supported type | validators/options/max_input_type_invalid |
| validators/options_processor/options/min.test.js::return pass if input meets the criteria | validators/options/min_pass |
| validators/options_processor/options/min.test.js::return fail if input does not meet the criteria | validators/options/min_fail |
| validators/options_processor/options/min.test.js::return error if inputs are not in expected format | validators/options/min_count_missing |
| validators/options_processor/options/must_exclude.test.js::return pass if input meets the criteria | validators/options/must_exclude_pass |
| validators/options_processor/options/must_exclude.test.js::return fail if input does not meet the criteria | validators/options/must_exclude_fail |
| validators/options_processor/options/must_exclude.test.js::return error if inputs are not in expected format | validators/options/must_exclude_regex_missing |
| validators/options_processor/options/must_exclude.test.js::check "all" sub option works | validators/options/must_exclude_all_fail, validators/options/must_exclude_all_pass |
| validators/options_processor/options/must_exclude.test.js::that regex_flag works as expected | validators/options/must_exclude_regex_flag_none |
| validators/options_processor/options/must_exclude.test.js::return pass if input array meets the criteria | validators/options/must_exclude_regex_array_pass |
| validators/options_processor/options/must_exclude.test.js::return fail if input array does not meet the criteria | validators/options/must_exclude_regex_array_fail |
| validators/options_processor/options/must_include.test.js::return pass if input meets the criteria | validators/options/must_include_pass |
| validators/options_processor/options/must_include.test.js::return fail if input does not meet the criteria | validators/options/must_include_fail_message |
| validators/options_processor/options/must_include.test.js::return error if inputs are not in expected format | validators/options/must_include_regex_missing |
| validators/options_processor/options/must_include.test.js::check "all" sub option works | validators/options/must_include_all_fail, validators/options/must_include_all_pass |
| validators/options_processor/options/must_include.test.js::that regex_flag works as expected | validators/options/must_include_regex_flag_none |
| validators/options_processor/options/must_include.test.js::return pass if input array meets the criteria | validators/options/must_include_regex_array_pass |
| validators/options_processor/options/must_include.test.js::return fail if input array does not meet the criteria | validators/options/must_include_regex_array_fail_message |
| validators/options_processor/options/no_empty.test.js::return pass if input meets the criteria | validators/options/no_empty_enabled_string_pass, validators/options/no_empty_enabled_array_pass, validators/options/no_empty_disabled_pass |
| validators/options_processor/options/no_empty.test.js::return fail if input does not meet the criteria | validators/options/no_empty_disabled_empty_title, validators/options/no_empty_empty_string_fail, validators/options/no_empty_empty_array_fail, validators/options/no_empty_title_absent_fail |
| validators/options_processor/options/no_empty.test.js::return error if input does not meet the criteria | validators/options/no_empty_title_number_error, validators/options/no_empty_label_number_element |
| validators/options_processor/options/no_empty.test.js::return error if inputs are not in expected format | validators/options/no_empty_enabled_missing |
| validators/options_processor/options/or.test.js::return pass if input passes one of the OR conditions | validators/options/or_pass |
| validators/options_processor/options/or.test.js::return fail if none of the input passes one of the OR conditions | validators/options/or_fail_required |
| validators/options_processor/options/or.test.js::return error if inputs are not in expected format | validators/options/or_rule_not_array |
| validators/options_processor/options/or.test.js::return error if option is not valid | validators/options/or_option_invalid |
| validators/options_processor/options/or.test.js::return error if sub option is not valid | validators/options/or_sub_option_unsupported |
| validators/options_processor/options/required.test.js::return pass if input meets the criteria | validators/options/required_pass |
| validators/options_processor/options/required.test.js::return fail if input does not meet the criteria | validators/options/required_fail |
| validators/options_processor/options/required.test.js::return pass when reviewers list not provided | validators/options/required_no_reviewers_list |
| validators/options_processor/options/required.test.js::case sensitivity | validators/options/required_case_fail |
| validators/options_processor/options/required.test.js::case sensitivity with correct case insensitivity. | validators/options/required_case_description |
| validators/options_processor/options/lib/consolidateResults.test.js::returns pass status if no fail or error status exists | validators/options/consolidate_pass |
| validators/options_processor/options/lib/consolidateResults.test.js::returns fail status if fail status exists but no error status exists | validators/options/consolidate_fail |
| validators/options_processor/options/lib/consolidateResults.test.js::returns error status if error status exists | validators/options/consolidate_error |
| validators/title.test.js::validate returns false | validators/title/include_exclude_wip_fail, validators/title/include_exclude_feat_pass |
| validators/title.test.js::fail gracefully if invalid regex | validators/title/invalid_regex_pass |
| validators/title.test.js::checks that it fail when exclude regex is in title | validators/title/exclude_wip_upper_fail, validators/title/exclude_feat_wip_fail |
| validators/title.test.js::checks that it fail when include regex is in title | validators/title/exclude_feat_wip_fail, validators/title/include_default_message_fail |
| validators/title.test.js::checks that advance setting of must_include works | validators/title/include_message_fail, validators/title/include_message_feat_wip_fail |
| validators/title.test.js::begins_with checks that it fail when begins_with is not in title | validators/title/begins_with_string_fail, validators/title/begins_with_string_pass |
| validators/title.test.js::begins_with with match as arrays | validators/title/begins_with_array_fail, validators/title/begins_with_array_first_pass, validators/title/begins_with_array_second_pass |
| validators/title.test.js::ends_with checks that it fail when ends_with is not in title | validators/title/ends_with_string_fail, validators/title/ends_with_string_pass |
| validators/title.test.js::ends_with with array | validators/title/ends_with_array_fail, validators/title/ends_with_array_first_pass, validators/title/ends_with_array_second_pass |
| validators/description.test.js::isMergeable is true if the PR body is not empty | validators/description/no_empty_pass |
| validators/description.test.js::isMergeable is false if the PR body is empty | validators/description/no_empty_pass, validators/description/no_empty_empty_string_fail, validators/description/no_empty_body_absent_fail |
| validators/description.test.js::description is correct | validators/description/no_empty_empty_string_fail, validators/description/no_empty_pass_listed_with_failing_must_include |
| validators/description.test.js::must_include works | validators/description/must_include_pass, validators/description/must_include_fail_message |
| validators/description.test.js::must_exclude works | validators/description/must_exclude_fail_message, validators/description/must_exclude_pass |
| validators/label.test.js::validate returns correctly | validators/label/exclude_wip_fail, validators/label/exclude_wip_pass |
| validators/label.test.js::fail gracefully if invalid regex | validators/label/invalid_regex_pass |
| validators/label.test.js::mergeable is false if regex found or true if not when there is only one label | validators/label/include_single_label_fail, validators/label/include_single_label_pass |
| validators/label.test.js::mergeable is false if regex found or true if not when there are multiple labels | validators/label/include_456_multiple_fail, validators/label/include_456_multiple_pass |
| validators/label.test.js::description is correct | validators/label/exclude_description_fail, validators/label/must_exclude_pass_listed_with_failing_must_include |
| validators/label.test.js::mergeable is true if must_include is one of the label | validators/label/include_abc_pass, validators/label/include_abc_fail |
| validators/label.test.js::mergeable is false if must_exclude is one of the label | validators/label/exclude_xyz_fail, validators/label/exclude_xyz_pass |
| validators/label.test.js::that it validates ends_with correctly | validators/label/ends_with_fail, validators/label/ends_with_pass |
| validators/label.test.js::complex Logic test | validators/label/complex_release_note_no_pass, validators/label/complex_missing_language_fail, validators/label/complex_missing_release_note_fail, validators/label/complex_yes_and_language_pass, validators/label/complex_special_characters_pass, validators/label/special_characters_listed |
| validators/milestone.test.js::should be false when a different milestone is specified | validators/milestone/different_milestone_fail |
| validators/milestone.test.js::shoud be false when milestone is set in settings but null in PR | validators/milestone/null_milestone_fail |
| validators/milestone.test.js::description should be correct | validators/milestone/null_milestone_fail |
| validators/milestone.test.js::checks that deep validation works if it closes an issue with milestone requirement | validators/milestone/deep_closes_issue_pass |
| validators/milestone.test.js::checks that deep validation return false if it does not closes an issue with milestone requirement | validators/milestone/deep_closes_issue_other_milestone_fail |
| validators/assignee.test.js::that mergeable is false when less than minimum | validators/assignee/min_below_fail |
| validators/assignee.test.js::that mergeable is true when the same as minimum | validators/assignee/min_equal_pass |
| validators/assignee.test.js::that mergeable is true when greater than minimum | validators/assignee/min_above_pass |
| validators/assignee.test.js::that description is dynamic based on minimum | validators/assignee/min5_below_description |
| validators/assignee.test.js::checks that max is working | validators/assignee/max_over_fail, validators/assignee/max_equal_pass |
| validators/assignee.test.js::checks that advance_setting message is working | validators/assignee/max_message_over_fail, validators/assignee/max_message_equal_pass |
| validators/assignee.test.js::that description is correct when mergeable | validators/assignee/min5_pass_listed_with_failing_max |
| validators/headRef.test.js::fail gracefully if invalid regex | validators/headRef/invalid_regex_pass |
| validators/headRef.test.js::checks that it fail when exclude regex is in headRef | validators/headRef/exclude_wip_upper_fail, validators/headRef/exclude_feat_wip_fail |
| validators/headRef.test.js::checks that advance setting of must_include works | validators/headRef/include_message_fail, validators/headRef/include_message_feat_wip_fail |
| validators/baseRef.test.js::fail gracefully if invalid regex | validators/baseRef/invalid_regex_pass |
| validators/baseRef.test.js::checks that it fail when exclude regex is in baseRef | validators/baseRef/exclude_wip_upper_fail, validators/baseRef/exclude_feat_wip_fail |
| validators/baseRef.test.js::checks that it passes when exclude regex is not in baseRef | validators/baseRef/exclude_foo_pass |
| validators/baseRef.test.js::checks that it passes when include regex is in baseRef | validators/baseRef/include_feat_pass |
| validators/baseRef.test.js::checks that advance setting of must_include works | validators/baseRef/include_message_fail, validators/baseRef/include_message_feat_wip_fail |
| validators/baseRef.test.js::processOptions called for non-check-suite non-status events | validators/baseRef/pull_request_no_options |
| validators/baseRef.test.js::validateCheckSuite called for check_suite events | validators/baseRef/check_suite_exclude_foo_pass (the JS test mocks validateCheckSuite; the unmocked check_suite path is observed through the merge action) |
| validators/baseRef.test.js::validateStatus called for status events | validators/baseRef/status_exclude_foo_pass (the JS test mocks validateStatus; the unmocked status path is observed through the merge action) |
| validators/baseRef.test.js::fail when exclude regex is in baseRef of single check_suite pull request | validators/baseRef/check_suite_exclude_wip_single_fail |
| validators/baseRef.test.js::fail when exclude regex is in one baseRef of multiple check_suite pull requests | validators/baseRef/check_suite_exclude_wip_in_one_of_three_fail |
| validators/baseRef.test.js::pass when exclude regex is not in any baseRef of multiple check_suite pull requests | validators/baseRef/check_suite_exclude_wip_in_none_of_three_pass |
| validators/baseRef.test.js::fail when include regex exists and there are no pull requests in check_suite | not observable: no pull request in the check suite, so pass and fail have no external effect (smoke scenario validators/baseRef/check_suite_without_pull_requests_smoke) |
| validators/baseRef.test.js::fail when exclude regex is in baseRef of single pull request related to status | validators/baseRef/status_exclude_wip_single_fail |
| validators/baseRef.test.js::fail when exclude regex is in one baseRef of multiple pull requests related to status | validators/baseRef/status_exclude_wip_in_one_of_three_fail |
| validators/baseRef.test.js::pass when exclude regex is not in any baseRef of multiple pull requests related to status | validators/baseRef/status_exclude_wip_in_none_of_three_pass |
| validators/baseRef.test.js::fail when include regex exists and there are no pull requests related to status | validators/baseRef/status_include_without_pull_requests_fail |
| validators/baseRef.test.js::pass when exclude regex is only in baseRef of a closed pull request related to status | validators/baseRef/status_exclude_wip_closed_pull_request_pass |
| validators/baseRef.test.js::fail with mediaType when exclude regex is in baseRef of single pull request related to status | validators/baseRef/status_media_type_exclude_wip_fail (BUG-014: the mediaType previews the test asserts on are not sent) |
| validators/author.test.js::should fail with unexpected author | validators/author/must_include_other_fail |
| validators/author.test.js::should fail with unexpected one_of author | validators/author/one_of_other_fail |
| validators/author.test.js::should pass with expected author | validators/author/must_include_pass |
| validators/author.test.js::should pass with one_of author | validators/author/one_of_pass |
| validators/author.test.js::should fail with excluded author | validators/author/must_exclude_fail |
| validators/author.test.js::should fail with none_of author | validators/author/none_of_fail |
| validators/author.test.js::should pass with excluded author | validators/author/must_exclude_other_pass |
| validators/author.test.js::should pass with none_of author | validators/author/none_of_other_pass |
| validators/author.test.js::should pass with expected author from correct team | validators/author/team_must_include_member_pass |
| validators/author.test.js::should pass with one_of author from correct team | validators/author/one_of_team_must_include_member_pass |
| validators/author.test.js::should fail with expected author from incorrect team | validators/author/team_must_include_not_member_fail |
| validators/author.test.js::should fail with one_of author from incorrect team | validators/author/one_of_team_must_include_not_member_fail |
| validators/author.test.js::should fail with unexpected author from correct team | validators/author/team_must_include_other_fail |
| validators/author.test.js::should fail with one_of author from correct team | validators/author/one_of_team_must_include_other_fail |
| validators/author.test.js::should pass when the author is a member of the team | validators/author/team_member_pass |
| validators/author.test.js::should pass when the author is one_of the members of the team | validators/author/one_of_team_member_pass |
| validators/author.test.js::should fail when the author is not a member of the team | validators/author/team_pending_membership_fail |
| validators/author.test.js::should fail when the author is not one_of the members of the team | validators/author/one_of_team_other_members_fail |
| validators/author.test.js::should pass when the author is not member of the none_of team | validators/author/none_of_team_not_member_pass |
| validators/author.test.js::should fail when the author is member of the none_of team | validators/author/none_of_team_member_fail |
| validators/author.test.js::should pass when the author is one_of @author | validators/author/one_of_at_author_pass |
| validators/author.test.js::should fail when the author is none_of @author | validators/author/none_of_at_author_fail |
| validators/approvals.test.js::that approvals work with no owners file | validators/approvals/min_no_owners_file_fail |
| validators/approvals.test.js::that mergeable is false when less than minimum | validators/approvals/min_below_fail |
| validators/approvals.test.js::that mergeable is true when the same as minimum | validators/approvals/min_equal_pass |
| validators/approvals.test.js::that mergeable is true when greater than minimum | validators/approvals/min_above_pass |
| validators/approvals.test.js::that description is dynamic based on minimum | validators/approvals/min5_below_description |
| validators/approvals.test.js::that description is null when mergeable | validators/approvals/min5_equal_description |
| validators/approvals.test.js::mergeable is false if required member(s) has not approved | validators/approvals/required_missing_reviewer_fail |
| validators/approvals.test.js::mergeable is false if excluded member(s) has approved | validators/approvals/exclude_users_min_fail |
| validators/approvals.test.js::mergeable passes if required user has approved | validators/approvals/required_pass |
| validators/approvals.test.js::validate correctly when one required user approved but followed up with comments. | validators/approvals/required_comments_after_approval_pass |
| validators/approvals.test.js::validate correctly when one required user approved but followed up with REQUEST_CHANGE or PENDING. | validators/approvals/required_changes_requested_after_approval_two_fail, validators/approvals/required_changes_requested_after_approval_one_fail |
| validators/approvals.test.js::validate correctly with reviews more than 30. | validators/approvals/required_more_than_30_reviews_pass |
| validators/approvals.test.js::pr creator is removed from required reviewer list | validators/approvals/required_creator_removed_fail |
| validators/approvals.test.js::checks that latest review is used | validators/approvals/required_latest_review_used_fail |
| validators/approvals.test.js::mergeable advanceSetting min works | validators/approvals/min_message_fail, validators/approvals/min_message_pass |
| validators/approvals.test.js::mergeable advanceSetting max works | validators/approvals/max_message_fail, validators/approvals/max_message_pass |
| validators/approvals.test.js::that ownersEnabled will check owner file and append it to required list | validators/approvals/required_owners_and_reviewers_fail, validators/approvals/required_owners_no_owner_of_files_fail |
| validators/approvals.test.js::that ownersEnabled will check owner file and is mergeable when approval is given | validators/approvals/required_owners_only_fail, validators/approvals/required_owners_only_approved_pass |
| validators/approvals.test.js::that ownersDisabled will call NOT call owners.process | validators/approvals/required_owners_disabled_no_codeowners_request |
| validators/approvals.test.js::that assignees are not required when assignees is not specified | validators/approvals/required_assignees_unspecified_pass |
| validators/approvals.test.js::that assignees are not required when assignees is false | validators/approvals/required_assignees_false_pass |
| validators/approvals.test.js::that assignees are required when assignees is true | validators/approvals/required_assignees_true_fail, validators/approvals/required_assignees_true_approved_pass |
| validators/approvals.test.js::that assignees appends to the reviewers list correctly | validators/approvals/required_assignees_with_reviewers_fail, validators/approvals/required_assignees_with_reviewers_pass |
| validators/approvals.test.js::that requestedReviewers appends to the reviewers list correctly | validators/approvals/required_requested_reviewers_fail, validators/approvals/required_requested_reviewers_pass |
| validators/approvals.test.js::blocks if changes are requested | validators/approvals/block_changes_requested_fail |
| validators/approvals.test.js::blocks if changes are requested while other options area also passed in | validators/approvals/block_with_required_fail |
| validators/approvals.test.js::returns proper error when team provided is not found | validators/approvals/limit_teams_not_member_fail |
| validators/approvals.test.js::limit.teams option works properly | validators/approvals/limit_teams_other_member_fail |
| validators/approvals.test.js::limit.users option works properly | validators/approvals/limit_users_one_fail, validators/approvals/limit_users_both_pass |
| validators/approvals.test.js::limit.owners option works properly | validators/approvals/limit_owners_fail |
| validators/approvals.test.js::limit option will create an "info" validation | validators/approvals/limit_info_validation_pass |
| validators/options_processor/owners.test.js::that * works | validators/approvals/owners_star_matches_nested_file, validators/approvals/owners_star_matches_other_path |
| validators/options_processor/owners.test.js::that *.js (fileType) works | validators/approvals/owners_file_type_js_matches, validators/approvals/owners_file_type_go_no_match_js_file, validators/approvals/owners_file_type_go_matches_go_file |
| validators/options_processor/owners.test.js::that /docs/ only matches docs directory in root | validators/approvals/owners_root_docs_matches_root_dir, validators/approvals/owners_root_docs_no_match_nested_dir |
| validators/options_processor/owners.test.js::that /docs/ only matches all files in all subdirectory | validators/approvals/owners_root_docs_matches_deep_file, validators/approvals/owners_root_docs_matches_relative_path |
| validators/options_processor/owners.test.js::that /docs/* only matches all files in that directory | validators/approvals/owners_docs_star_matches_direct_file, validators/approvals/owners_docs_star_no_match_subdirectory |
| validators/options_processor/owners.test.js::that **/docs matches all files and directories in docs/ | validators/approvals/owners_any_docs_matches_file, validators/approvals/owners_any_docs_matches_inside_file |
| validators/options_processor/owners.test.js::that /docs/**/apps/ matches the sub directories properly | validators/approvals/owners_docs_any_apps_matches_subdirectory, validators/approvals/owners_docs_any_apps_matches_inside_file |
| validators/options_processor/owners.test.js::that /apps/** matches all the sub directories of app | validators/approvals/owners_apps_any_matches_deep_file, validators/approvals/owners_apps_any_matches_go_file |
| validators/options_processor/owners.test.js::that apps/ matches all instances of app/ | validators/approvals/owners_apps_dir_matches_nested, validators/approvals/owners_apps_dir_matches_other_nested |
| validators/options_processor/owners.test.js::that rules that comes later takes higher priority | validators/approvals/owners_later_rule_wins_docs, validators/approvals/owners_later_rule_wins_other_path |
| validators/options_processor/owners.test.js::teams owners are processed correctly | validators/approvals/owners_team_only_owner |
| validators/options_processor/owners.test.js::non-team member cannot approve the PR | validators/approvals/owners_team_only_limit_non_member_fail |
| validators/options_processor/owners.test.js::teams owners and individuals are processed correctly | validators/approvals/owners_team_and_individual_owner |
| validators/options_processor/teams.test.js::teams members are extracted properly | validators/author/one_of_two_teams_pass |
| validators/options_processor/teams.test.js::throws teamNotFound error if at least one team is not found | validators/author/one_of_team_not_found_other_team_pass, validators/author/one_of_team_not_found_fail |
| validators/options_processor/assignees.test.js::that assignees are correctly retrieved | validators/approvals/required_assignees_true_fail |
| validators/age.test.js::checks that days is validated properly | validators/age/created_at_one_hour_fail, validators/age/created_at_two_days_pass, validators/age/created_at_exactly_one_day_pass, validators/age/created_at_one_minute_short_of_one_day_fail, validators/age/created_at_crossing_midnight_fail |
| validators/age.test.js::that updated_at option is working | validators/age/updated_at_one_hour_fail, validators/age/updated_at_two_days_pass |
| validators/age.test.js::that message option works properly | validators/age/created_at_message_fail |
| validators/stale.test.js::will set the issues and pulls appropriately when both types are specified | validators/stale/both_types_no_type_query_pass |
| validators/stale.test.js::will set the issues and pulls appropriately when no type is set | validators/stale/no_type_or_label_set_pass |
| validators/stale.test.js::metadata queries will set { draft: true, milestones: true, projects: true } correctly | validators/stale/metadata_drafts_true_milestones_true_projects_true_pass |
| validators/stale.test.js::metadata queries will set { draft: false, milestones: true, projects: true } correctly | validators/stale/metadata_drafts_false_milestones_true_projects_true_pass |
| validators/stale.test.js::metadata queries will set { draft: true, milestones: false, projects: true } correctly | validators/stale/metadata_drafts_true_milestones_false_projects_true_pass |
| validators/stale.test.js::metadata queries will set { draft: true, milestones: true, projects: false } correctly | validators/stale/metadata_drafts_true_milestones_true_projects_false_pass |
| validators/stale.test.js::metadata queries will set { draft: false, milestones: false, projects: true } correctly | validators/stale/metadata_drafts_false_milestones_false_projects_true_pass |
| validators/stale.test.js::metadata queries will set { draft: true, milestones: false, projects: false } correctly | validators/stale/metadata_drafts_true_milestones_false_projects_false_pass |
| validators/stale.test.js::metadata queries will set { draft: false, milestones: true, projects: false } correctly | validators/stale/metadata_drafts_false_milestones_true_projects_false_pass |
| validators/stale.test.js::metadata queries will set { draft: false, milestones: false, projects: false } correctly | validators/stale/metadata_drafts_false_milestones_false_projects_false_pass |
| validators/stale.test.js::will set label matches and ignores correctly | validators/stale/label_match_and_ignore_pass |
| validators/stale.test.js::will set label matches correctly | validators/stale/label_match_pass |
| validators/stale.test.js::will set label ignores correctly | validators/stale/label_ignore_pass |
| validators/stale.test.js::will not add any label queries when no label is specified in match settings | validators/stale/no_type_or_label_set_pass |
| validators/stale.test.js::will set the issues and pulls even when unsupported type is set | validators/stale/unsupported_types_ignored_pass |
| validators/stale.test.js::will set the issues and pulls correctly when type is issue only | validators/stale/type_issues_only_pass |
| validators/stale.test.js::will set the issues and pulls correctly when type is pull_request only | validators/stale/type_pull_request_only_pass |
| validators/stale.test.js::time_zone option works correctly | validators/stale/time_zone_option_pass |
| validators/stale.test.js::days_of_week option works correctly | validators/stale/days_of_week_option_pass |
| validators/stale.test.js::hours_between option works correctly | validators/stale/hours_between_option_pass |
| validators/lastComment.test.js::validate returns correctly | validators/lastComment/must_exclude_last_comment_match_fail, validators/lastComment/must_exclude_other_comments_pass |
| validators/lastComment.test.js::validate applies user exclusions correctly | validators/lastComment/none_of_excluded_author_pass, validators/lastComment/none_of_excluded_bot_pass, validators/lastComment/none_of_no_match_pass, validators/lastComment/none_of_other_author_fail |
| validators/lastComment.test.js::validate applies bot exclusions correctly | validators/lastComment/no_bots_true_bot_comment_pass, validators/lastComment/no_bots_true_human_comment_fail, validators/lastComment/no_bots_true_no_match_pass |
| validators/lastComment.test.js::validate applies bot exclusions correctly | validators/lastComment/no_bots_false_excluded_bot_pass, validators/lastComment/no_bots_false_human_comment_fail, validators/lastComment/no_bots_false_no_match_pass, validators/lastComment/no_bots_false_other_bot_fail |
| validators/lastComment.test.js::validate applies @author exclusions correctly | validators/lastComment/none_of_at_author_excluded_pass, validators/lastComment/none_of_at_author_other_commenter_fail |
| validators/lastComment.test.js::validate applies @author inclusions correctly | validators/lastComment/comment_author_kept_across_cached_deliveries_pass, validators/lastComment/one_of_at_author_comment_by_author_fail, validators/lastComment/one_of_at_author_last_comment_by_other_pass (see BUG-009: the JS test asserts fail for the second case only because of the settings mutation) |
| validators/lastComment.test.js::fail gracefully if invalid regex | validators/lastComment/invalid_regex_pass |
| validators/lastComment.test.js::description is correct | validators/lastComment/description_must_exclude_fail, validators/lastComment/description_must_exclude_pass (the pass-case description "lastComment must exclude 'Work in Progress'" is not in the check run of a passing run) |
| validators/lastComment.test.js::mergeable is true if must_include is the last comment | validators/lastComment/must_include_last_comment_pass, validators/lastComment/must_include_not_last_comment_fail |
| validators/lastComment.test.js::mergeable is false if must_exclude is one of the lastComment | validators/lastComment/must_exclude_last_of_three_fail, validators/lastComment/must_exclude_not_last_comment_pass |
| validators/lastComment.test.js::mergeable is true if single comment got edited, disregarding whether its the last comment | validators/lastComment/issue_comment_edited_single_comment_pass |
| validators/lastComment.test.js::complex Logic test | validators/lastComment/complex_excluded_commenter_fail, validators/lastComment/complex_language_only_fail, validators/lastComment/complex_release_note_no_pass, validators/lastComment/complex_release_note_yes_without_language_fail (see BUG-009 for the last case) |
| validators/commit.test.js::validate returns correctly | validators/commit/message_regex_all_commits_match_pass, validators/commit/message_regex_one_commit_fails_fail |
| validators/commit.test.js::oldest_only sub option | validators/commit/oldest_only_oldest_fails_fail, validators/commit/oldest_only_oldest_matches_pass |
| validators/commit.test.js::newest_only sub option | validators/commit/newest_only_newest_fails_fail, validators/commit/newest_only_newest_matches_pass |
| validators/commit.test.js::skip_merge sub option | validators/commit/skip_merge_false_merge_commit_fails_fail, validators/commit/skip_merge_true_merge_commit_skipped_pass |
| validators/commit.test.js::single_commit_only sub option | validators/commit/single_commit_only_one_commit_fails_fail, validators/commit/single_commit_only_two_commits_skipped_pass (the description of the skipped pass case is not in the check run of a passing run) |
| validators/commit.test.js::author_email option should be used | validators/commit/author_email_all_match_pass |
| validators/commit.test.js::author_email option should match the regex | validators/commit/author_email_no_match_fail |
| validators/commit.test.js::committer_email option should be used | validators/commit/committer_email_all_match_pass |
| validators/commit.test.js::committer_email option should match the regex | validators/commit/committer_email_no_match_fail |
| validators/contents.test.js::files pr_diff option works correctly | validators/contents/pr_diff_content_clean_pass, validators/contents/pr_diff_content_matches_exclude_fail, validators/contents/file_path_special_characters_encoded (pins divergence decision 1) |
| validators/contents.test.js::files ignore option works correctly | validators/contents/default_ignore_skips_mergeable_yml_fail, validators/contents/ignore_option_skips_file_pass |
| validators/contents.test.js::fail gracefully if content is not found | validators/contents/content_not_found_fail |
| validators/changeset.test.js::validate returns correctly | validators/changeset/must_exclude_matching_file_fail, validators/changeset/must_exclude_other_file_pass |
| validators/changeset.test.js::supports arrays | validators/changeset/must_include_array_first_pass, validators/changeset/must_include_array_none_fail, validators/changeset/must_include_array_second_pass |
| validators/changeset.test.js::fail gracefully if invalid regex | validators/changeset/invalid_regex_fail |
| validators/changeset.test.js::mergeable is true if must_include is one of the label | validators/changeset/must_include_one_of_files_pass |
| validators/changeset.test.js::mergeable is false if must_exclude is one of the label | validators/changeset/must_exclude_lock_file_fail |
| validators/changeset.test.js::that it validates ends_with correctly | validators/changeset/ends_with_lock_pass |
| validators/changeset.test.js::that it validates must_include with all:true correctly | validators/changeset/must_include_all_md_files_pass, validators/changeset/must_include_all_not_md_file_fail |
| validators/changeset.test.js::that it validates must_exclude with all:true correctly | validators/changeset/must_exclude_all_no_md_files_pass, validators/changeset/must_exclude_all_one_md_file_fail |
| validators/changeset.test.js::correct files are considered based on file status setting | validators/changeset/files_status_filter_pass, validators/changeset/files_status_filter_must_exclude_fail |
| validators/project.test.js::that mergeable is true when PR number is in Project | validators/project/pr_in_project_pass; extra scenario for the supported issues.* event: validators/project/issues_event_internal_error (BUG-023) |
| validators/project.test.js::that mergeable is false when PR number is not in Project | validators/project/pr_not_in_project_fail |
| validators/project.test.js::test description is correct | validators/project/pr_not_in_project_fail |
| validators/project.test.js::test deep validation works | validators/project/closed_issue_in_project_pass |
| validators/dependent.test.js::changed file exists and files found | validators/dependent/changed_file_all_dependents_present_pass, validators/dependent/changed_file_one_dependent_present_pass |
| validators/dependent.test.js::changed file exist and file(s) not found | validators/dependent/changed_file_dependent_missing_fail |
| validators/dependent.test.js::modified does not exist and file(s) not found | validators/dependent/changed_file_dependent_missing_fail |
| validators/dependent.test.js::required sub option works as alias for files | validators/dependent/changed_required_alias_no_change_pass |
| validators/dependent.test.js::error when "file" sub option is missing | validators/dependent/changed_file_option_missing_error |
| validators/dependent.test.js::glob works with changed file option | validators/dependent/changed_glob_nested_with_dependent_pass, validators/dependent/changed_glob_nested_without_dependent_fail, validators/dependent/changed_glob_without_dependent_fail |
| validators/dependent.test.js::that mergeable is true if none of the dependent file is modified | validators/dependent/files_none_modified_pass |
| validators/dependent.test.js::that mergeable is true if all of the dependent file is modified | validators/dependent/files_all_modified_pass |
| validators/dependent.test.js::that mergeable is true if one of the dependent file is added | validators/dependent/files_one_added_one_modified_pass |
| validators/dependent.test.js::that mergeable is false when only one of the dependent file is added | validators/dependent/files_only_one_added_fail |
| validators/dependent.test.js::that mergeable is false when only some of the dependent files are modified | validators/dependent/files_only_some_modified_fail |
| validators/dependent.test.js::test description is correct | validators/dependent/files_default_description_fail |
| validators/dependent.test.js::test that custom message is correct | validators/dependent/files_custom_message_fail |
| validators/size.test.js::errors if both max and total are passed | validators/size/max_and_total_error |
| validators/size.test.js::backwards compatibility test for max and total | validators/size/max_alias_fail |
| validators/size.test.js::errors if invalid configurations is passed | validators/size/lines_missing_error |
| validators/size.test.js::fails when size of changes is above count | validators/size/above_count_fail |
| validators/size.test.js::passes when changes equal to count | validators/size/equal_count_pass |
| validators/size.test.js::partial fails and passing when part of PR is within count | validators/size/partial_fail |
| validators/size.test.js::ignores specified files | validators/size/ignore_file_pass |
| validators/size.test.js::match hidden files | validators/size/hidden_file_fail |
| validators/size.test.js::ignores glob patterns | validators/size/ignore_glob_directories_pass, validators/size/ignore_glob_basename_pattern_pass, validators/size/match_glob_pass |
| validators/size.test.js::handles empty ignore args | validators/size/empty_ignore_fail, validators/size/empty_ignore_pass |
| validators/size.test.js::both single line comments and block comments are ignored | validators/size/ignore_comments_js_non_comment_line_fail, validators/size/ignore_comments_js_comments_only_pass |
| validators/size.test.js::non supported file extension are ignored | validators/size/ignore_comments_unsupported_extension_fail |
| validators/size.test.js::.js file extension works properly | validators/size/ignore_comments_js_single_line_pass, validators/size/ignore_comments_js_block_pass |
| validators/size.test.js::.py file extension works properly | validators/size/ignore_comments_py_header_mismatch_fail, validators/size/ignore_comments_py_comments_only_pass |
| validators/and.test.js::should run subtasks | validators/and/subtask_fails_fail |
| validators/and.test.js::should return output of second task if first fails | validators/and/second_task_passes_first_fails_fail |
| validators/and.test.js::should return output of first task to pass when multiple are given | validators/and/all_tasks_pass |
| validators/and.test.js::Error is returned when validate is missing | validators/and/validate_missing_error |
| validators/and.test.js::Error is returned when validate is not an array | validators/and/validate_not_array_error |
| validators/and.test.js::Error is returned when validate is empty | validators/and/validate_empty_error |
| validators/and.test.js::Error is returned when validate uses unsupported classes | validators/and/unsupported_validator_error |
| validators/and.test.js::Supports nested and validator | validators/and/nested_or_one_fails_fail |
| validators/and.test.js::error if one of the sub validator errored | validators/and/nested_sub_validator_error_error |
| validators/or.test.js::should run subtasks | validators/or/subtask_fails_fail |
| validators/or.test.js::should return output of second task if first fails | validators/or/second_task_passes_first_fails_pass |
| validators/or.test.js::should return output of first task to pass when multiple are given | validators/or/first_task_passes_second_fails_pass |
| validators/or.test.js::Error is returned when validate is missing | validators/or/validate_missing_error |
| validators/or.test.js::Error is returned when validate is not an array | validators/or/validate_not_array_error |
| validators/or.test.js::Error is returned when validate is empty | validators/or/validate_empty_error |
| validators/or.test.js::Error is returned when validate uses unsupported classes | validators/or/unsupported_validator_error |
| validators/or.test.js::Supports nested or validator | validators/or/nested_or_pass |
| validators/or.test.js::error status if one of the sub validator errored | validators/or/nested_sub_validator_error_error |
| validators/not.test.js::Should pass if subtask fails | validators/not/subtask_fails_pass |
| validators/not.test.js::Should fail if subtask passes | validators/not/subtask_passes_fail |
| validators/not.test.js::Error is returned when validate has more than one item | validators/not/two_items_error |
| validators/not.test.js::Error is returned when validate is missing | validators/not/validate_missing_error |
| validators/not.test.js::Error is returned when validate is not an array | validators/not/validate_not_array_error |
| validators/not.test.js::Error is returned when validate is empty | validators/not/validate_empty_error |
| validators/not.test.js::Error is returned when validate uses unsupported classes | validators/not/unsupported_validator_error |
| validators/not.test.js::Error if the sub validator errored | validators/not/nested_sub_validator_error_two_items_error, validators/not/nested_sub_validator_error_error |
| validators/validator.test.js::Returns correctly with one supported event | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped |
| validators/validator.test.js::Returns correctly with more than one supported event | validators/validator/event_exact_list_unsupported_action_closed |
| validators/validator.test.js::Returns correctly with a wildcard in the event name | validators/validator/event_wildcard_action_supported_pass, validators/validator/event_other_object_not_supported_skipped |
| validators/validator.test.js::throw error if the type mismatch | validators/validator/setting_type_mismatch_error, validators/validator/setting_type_valid_pass |
| validators/validator.test.js::throw error if unknown type | validators/validator/unknown_option_error, validators/validator/unknown_option_supported_pass |
| validators/validator.test.js::nested settings work | validators/validator/nested_unknown_option_error, validators/validator/nested_option_supported_pass |
| validators/validator.test.js::multiple settings type work | validators/validator/multiple_types_string_pass, validators/validator/multiple_types_array_pass, validators/validator/multiple_types_number_error |
| validators/options_processor/options/jira.test.js::Return false with wrong ticket with findIssue | validators/jira/find_issue_error_fail |
| validators/options_processor/options/jira.test.js::return error if inputs are not in expected format | validators/jira/regex_missing_error |
| validators/options_processor/options/jira.test.js::return pass if input meets the criteria | validators/jira/ticket_found_pass |
| validators/options_processor/options/jira.test.js::return fail if input doesn't meet the regex criteria | validators/jira/regex_no_match_fail |
| validators/options_processor/options/jira.test.js::return fail if JIRA Ticket ID couldn't be found | validators/jira/ticket_not_found_fail |
| validators/options_processor/options/jira.test.js::return fail if JIRA Ticket ID couldn't be found | validators/jira/ticket_not_found_fail (the second test of this title is identical to the first) |
| filters/and.test.js::should run subtasks | filters/and/subtask_fails_fail |
| filters/and.test.js::should return output of second task if first fails | filters/and/second_task_passes_first_fails_fail |
| filters/and.test.js::should return output of first task to pass when multiple are given | filters/and/all_tasks_pass |
| filters/and.test.js::Error is returned when filter is missing | filters/and/filter_missing_error |
| filters/and.test.js::Error is returned when filter is not an array | filters/and/filter_not_array_error |
| filters/and.test.js::Error is returned when filter is empty | filters/and/filter_empty_error |
| filters/and.test.js::Error is returned when filter uses unsupported classes | filters/and/unsupported_class_error |
| filters/and.test.js::Supports nested and filter | filters/and/nested_or_fail |
| filters/and.test.js::error if one of the sub filter errored | filters/and/sub_filter_error |
| filters/author.test.js::should fail with unexpected author | filters/author/must_include_other_fail |
| filters/author.test.js::should fail with unexpected author one_of author | filters/author/one_of_other_fail |
| filters/author.test.js::should pass with expected author | filters/author/must_include_pass |
| filters/author.test.js::should pass with one_of author | filters/author/one_of_pass |
| filters/author.test.js::should fail with excluded author | filters/author/must_exclude_fail |
| filters/author.test.js::should fail with none_of author | filters/author/none_of_fail |
| filters/author.test.js::should pass with none_of author | filters/author/none_of_other_pass |
| filters/author.test.js::should pass with expected author from correct team | filters/author/team_must_include_member_pass |
| filters/author.test.js::should pass with one_of author from correct team | filters/author/one_of_team_must_include_member_pass |
| filters/author.test.js::should fail with expected author from incorrect team | filters/author/team_must_include_not_member_fail |
| filters/author.test.js::should fail with one_of author from incorrect team | filters/author/one_of_team_must_include_not_member_fail |
| filters/author.test.js::should fail with unexpected author from correct team | filters/author/team_must_include_other_fail |
| filters/author.test.js::should fail with one_of author from correct team | filters/author/one_of_team_must_include_other_fail |
| filters/author.test.js::should pass when the author is a member of the team | filters/author/team_member_pass |
| filters/author.test.js::should pass when the author is one_of the members of the team | filters/author/one_of_team_member_pass |
| filters/author.test.js::should fail when the author is not a member of the team | filters/author/team_pending_membership_fail |
| filters/author.test.js::should fail when the author is not one_of the members of the team | filters/author/one_of_team_other_members_fail |
| filters/author.test.js::should pass when the author is not member of the none_of team | filters/author/none_of_team_not_member_pass |
| filters/author.test.js::should fail when the author is member of the none_of team | filters/author/none_of_team_member_fail |
| filters/author.test.js::should pass when the author is one_of @author | filters/author/one_of_at_author_pass |
| filters/author.test.js::should fail when the author is none_of @author | filters/author/none_of_at_author_fail |
| filters/baseRef.test.js::should fail with unexpected baseRef | filters/baseRef/must_include_other_fail |
| filters/baseRef.test.js::should pass with expected baseRef | filters/baseRef/must_include_pass |
| filters/baseRef.test.js::should fail with excluded baseRef | filters/baseRef/must_exclude_fail |
| filters/baseRef.test.js::should pass with excluded baseRef | filters/baseRef/must_exclude_other_pass |
| filters/filter.test.js::Returns correctly with one supported event | filters/filter/supported_event_issues_opened_filter_runs_nothing_posted, filters/filter/unsupported_event_issues_opened_filter_skipped_fail; the JS test uses a Filter instance listing only issues.opened, which no real filter does (the author filter supports pull_request.* and pull_request_review.*, the payload filter also issues.* and issue_comment.*) |
| filters/filter.test.js::Returns correctly with more than one supported event | filters/filter/supported_event_issues_opened_filter_runs_nothing_posted, filters/filter/supported_event_pull_request_labeled_filter_runs_nothing_posted |
| filters/filter.test.js::Returns correctly with a wildcard in the event name | filters/filter/wildcard_event_pull_request_labeled_author_filter_runs_nothing_posted, filters/filter/wildcard_event_issues_milestoned_author_filter_skipped_fail |
| filters/filter.test.js::throw error if the type mismatch | filters/filter/type_mismatch_error, filters/filter/valid_types_fail |
| filters/filter.test.js::throw error if unknown type | filters/filter/unsupported_option_error, filters/filter/valid_types_fail |
| filters/filter.test.js::nested settings work | filters/filter/nested_unsupported_option_error, filters/filter/nested_valid_options_fail |
| filters/filter.test.js::multiple settings type work | unreachable through the app: no filter declares a list of types for a setting (supportedSettings values are one type name or a nested object); the single-type validation is covered by filters/filter/* |
| filters/not.test.js::Should pass if subtasks fails | filters/not/subtask_fails_pass |
| filters/not.test.js::Should fail if subtasks passes | filters/not/subtask_passes_fail |
| filters/not.test.js::Error is returned when filter has more than one item | filters/not/filter_missing_error, filters/not/two_filters_error |
| filters/not.test.js::Error is returned when filter is missing | filters/not/filter_missing_error |
| filters/not.test.js::Error is returned when filter is not an array | filters/not/filter_not_array_error |
| filters/not.test.js::Error is returned when filter is empty | filters/not/filter_empty_error |
| filters/not.test.js::Error is returned when filter uses unsupported classes | filters/not/unsupported_class_error |
| filters/not.test.js::Error if one of the sub filters errored | filters/not/sub_filter_error |
| filters/or.test.js::should run subtasks | filters/or/subtask_fails_fail |
| filters/or.test.js::should return output of second task if first fails | filters/or/second_task_passes_pass |
| filters/or.test.js::should return output of first task to pass when multiple are given | filters/or/first_task_passes_pass |
| filters/or.test.js::Error is returned when validate is missing | filters/or/filter_missing_error |
| filters/or.test.js::Error is returned when validate is not an array | filters/or/filter_not_array_error |
| filters/or.test.js::Error is returned when validate is empty | filters/or/filter_empty_error |
| filters/or.test.js::Error is returned when validate uses unsupported classes | filters/or/unsupported_class_error |
| filters/or.test.js::Supports nested or validator | filters/or/nested_or_pass |
| filters/or.test.js::error status if one of the sub validator errored | filters/or/sub_filter_error |
| filters/payload.test.js::that checks are done against correct field | filters/payload/review_state_pass, filters/payload/review_state_fail |
| filters/payload.test.js::that proper errors are returned if the field does not exist | filters/payload/field_missing_error |
| filters/payload.test.js::that checks work against objects in an array with must_include | filters/payload/labels_must_include_key_pass, filters/payload/labels_must_include_key_fail |
| filters/payload.test.js::that checks work against objects in an array with must_exclude | filters/payload/labels_must_exclude_key_pass, filters/payload/labels_must_exclude_key_fail |
| filters/payload.test.js::that proper errors are returned if a key is required but not provided in must_include | filters/payload/labels_must_include_key_missing_error |
| filters/payload.test.js::that proper errors are returned if a key is required but not provided in must_exclude | filters/payload/labels_must_exclude_key_missing_error |
| filters/payload.test.js::that boolean checks succeed | filters/payload/boolean_draft_true_pass, filters/payload/boolean_draft_true_match_fail |
| filters/repository.test.js::fail gracefully if invalid regex | filters/repository/invalid_regex_must_exclude_pass |
| filters/repository.test.js::public repo with private filter | filters/repository/public_with_private_filter_fail |
| filters/repository.test.js::public repo with public filter | filters/repository/public_with_public_filter_pass |
| filters/repository.test.js::private repo with public filter | filters/repository/private_with_public_filter_fail |
| filters/repository.test.js::private repo with private filter | filters/repository/private_with_private_filter_pass |
| filters/repository.test.js::must include topic | filters/repository/topics_must_include_pass |
| filters/repository.test.js::fail to must include topic | filters/repository/topics_must_include_fail |
| filters/repository.test.js::must exclude topic | filters/repository/topics_must_exclude_pass |
| filters/repository.test.js::fail to must exclude topic | filters/repository/topics_must_exclude_fail |
| filters/repository.test.js::fail to must include name | filters/repository/name_must_include_fail |
| filters/repository.test.js::must_include name passes | filters/repository/name_must_include_pass |
| filters/repository.test.js::fail to must exclude name | filters/repository/name_must_exclude_fail |
| filters/repository.test.js::must_exclude name passes | filters/repository/name_must_exclude_pass |
| filters/options_processor/options/boolean.test.js::return pass if input is a string that meets the criteria | filters/payload/boolean_string_true_pass, filters/payload/boolean_string_false_pass |
| filters/options_processor/options/boolean.test.js::return pass if input is a boolean that meets the criteria | filters/payload/boolean_draft_true_pass, filters/payload/boolean_draft_false_pass |
| filters/options_processor/options/boolean.test.js::return fail if input does not meet the criteria | filters/payload/boolean_draft_true_match_fail, filters/payload/boolean_false_match_string_true_fail |
| filters/options_processor/options/boolean.test.js::return error if inputs are not in expected format | filters/payload/boolean_array_input_error |
| actions/checks.test.js::that checks is called for undefined events | not observable: a mock context without an event name; every real delivery has one (the pull_request scenario covers the same update) |
| actions/checks.test.js::that checks is called for pull_request events | actions/checks/completed_pull_request_pass |
| actions/checks.test.js::that checks is called for pull_request_review events | actions/checks/completed_pull_request_review_pass |
| actions/checks.test.js::that checks is called for issue_comment events | actions/checks/completed_issue_comment_pass |
| actions/checks.test.js::that run calls create api | actions/checks/run_no_config_file_check_run, actions/checks/unknown_validator_check_run, actions/checks/unknown_filter_check_run, actions/checks/unknown_action_check_run |
| actions/checks.test.js::that checks created when doPostAction is called with proper parameter | actions/checks/default_checks_created_and_completed_pass |
| actions/checks.test.js::that beforeValidate stores the name correctly | actions/checks/named_rule_check_run_name_pass |
| actions/checks.test.js::that `conclusion` and `completed_at` fields are not set when `settings.state` is not `completed` | actions/checks/state_in_progress_no_conclusion_fail |
| actions/checks.test.js::that afterValidate is called with properly and output is correct | actions/checks/payload_title_summary_no_text_pass |
| actions/checks.test.js::that afterValidate is replacing special annotations in payload | actions/checks/special_annotations_replaced_pass, actions/checks/format_date_without_argument_uses_now_pass |
| actions/checks.test.js::that afterValidate is correct when validation fails | actions/checks/fail_payload_text_metadata_fail |
| actions/checks.test.js::that correct name is used afterValidate payload | actions/checks/named_rule_fail_text_check_run_name_fail |
| actions/comment.test.js::check that comment is called for undefined events | not observable: a mock context without an event name; every real delivery has one (the pull_request scenario covers the same comment) |
| actions/comment.test.js::check that comment is called for pull_request events | actions/comment/pull_request_event_creates_comment_pass |
| actions/comment.test.js::check that comment is called for issues events | actions/comment/issues_event_creates_comment_pass |
| actions/comment.test.js::check that comment is called for issue_comment events | actions/comment/issue_comment_event_creates_comment_pass |
| actions/comment.test.js::check that comment is called for schedule events | actions/comment/schedule_event_creates_comment_pass |
| actions/comment.test.js::check that comment created when afterValidate is called with proper parameter | actions/comment/pull_request_event_creates_comment_pass, actions/comment/post_failure_crash |
| actions/comment.test.js::that comment is created three times when result contain three issues found to be acted on | actions/comment/schedule_three_issues_three_comments_pass |
| actions/comment.test.js::check that old comments from Mergeable are deleted if they exists | actions/comment/old_bot_comment_deleted_pass |
| actions/comment.test.js::check that old comments checks toLowerCase of the Bot name | actions/comment/old_bot_comment_lowercase_login_deleted_pass, actions/comment/app_name_env_changes_bot_login_pass |
| actions/comment.test.js::error handling includes removing old error comments and creating new error comment | actions/comment/error_comment_replaces_old_error_comment_fail |
| actions/comment.test.js::remove error comments only remove comments that includes "error"  | actions/comment/success_removes_old_error_comments_pass |
| actions/comment.test.js::check that leave_old_comment option works | actions/comment/leave_old_comment_keeps_bot_comments_pass |
| actions/comment.test.js::remove Error comment fail gracefully if payload does not exists | actions/comment/schedule_event_skips_error_comment_cleanup_pass |
| actions/comment.test.js::special annotations are replaced | actions/comment/special_annotations_replaced_pass |
| actions/action.test.js::Returns correctly with one supported event | actions/action/checks_listed_action_supported_pass, actions/action/comment_pull_request_review_unsupported_pass, validators/validator/event_exact_list_unsupported_action_closed |
| actions/action.test.js::Returns correctly with more than one supported event | actions/action/comment_wildcard_pull_request_labeled_pass, actions/action/comment_pull_request_review_unsupported_pass, validators/validator/event_exact_list_unsupported_action_closed |
| actions/action.test.js::Returns correctly with a wildcard in the event name | actions/action/comment_wildcard_pull_request_labeled_pass, actions/action/comment_pull_request_review_unsupported_pass |
| actions/action.test.js::Returns an item when there is no validation defined | actions/action/schedule_without_validation_crash (BUG-027) |
| actions/action.test.js::Returns correct items when there is validation and the event is schedule | actions/action/schedule_without_schedule_result_crash (BUG-027), actions/comment/schedule_three_issues_three_comments_pass |
| actions/action.test.js::when event is not schedule | actions/action/get_actionables_pull_request_comment_pass |
| actions/action.test.js::Extracts event properties from pull_request correctly | actions/action/event_attributes_pull_request_pass |
| actions/action.test.js::Extracts event properties from issues correctly | actions/action/event_attributes_issues_pass |
| actions/action.test.js::Defaults event properties on schedule event | actions/action/schedule_event_annotations_render_empty_pass |
| actions/lib/searchAndReplaceSpecialAnnotation.test.js::does not affect input if no special annotations are found | actions/annotations/no_annotation_unchanged |
| actions/lib/searchAndReplaceSpecialAnnotation.test.js::special annotation at the beginning of string works properly | actions/annotations/at_start_of_text_replaced |
| actions/lib/searchAndReplaceSpecialAnnotation.test.js::escape character works properly | actions/annotations/escaped_annotation_kept |
| actions/lib/searchAndReplaceSpecialAnnotation.test.js::special annotation at the end of string works properly | actions/annotations/at_end_of_text_replaced |
| actions/lib/searchAndReplaceSpecialAnnotation.test.js::@@annotation is replaced, prepending @ remains | actions/annotations/double_at_prefix_kept |
| actions/lib/searchAndReplaceSpecialAnnotation.test.js::replaces special annotation anywhere in the text | actions/annotations/inside_word_replaced |
| actions/labels.test.js::check that close is called for undefined events | actions/labels/add_appends_to_existing_pass (the JS helper defaults the event to pull_request, so this case is the pull_request one) |
| actions/labels.test.js::check that close is called for pull_request events | actions/labels/add_appends_to_existing_pass |
| actions/labels.test.js::check that close is called for issues events | actions/labels/add_issues_event_pass |
| actions/labels.test.js::check that close is called for issue_comment events | actions/labels/add_issue_comment_event_pass |
| actions/labels.test.js::check that close is called for schedule events | actions/labels/schedule_event_add_pass |
| actions/labels.test.js::check that replace replaces existing labels | actions/labels/replace_replaces_existing_pass |
| actions/labels.test.js::check that add appends to existing labels | actions/labels/add_appends_to_existing_pass |
| actions/labels.test.js::check that delete removes from existing labels | actions/labels/delete_removes_from_existing_pass, actions/labels/special_characters_in_names_pass |
| actions/labels.test.js::check the order of replace, add, delete | actions/labels/replace_add_delete_order_pass |
| actions/labels.test.js::check that settings can be a single value | actions/labels/single_value_settings_pass |
| actions/labels.test.js::check that unknown mode throw errors | actions/labels/mode_unknown_fail |
| actions/labels.test.js::check that labels setting accepts an array | actions/labels/labels_array_mode_add_pass, actions/labels/mode_add_write_failure_crash (BUG-012) |
| actions/labels.test.js::check that labels setting defaults to add mode | actions/labels/labels_default_mode_add_pass |
| actions/labels.test.js::check that set mode works | actions/labels/labels_mode_replace_pass |
| actions/labels.test.js::check that delete mode works | actions/labels/labels_mode_delete_glob_pass |
| actions/labels.test.js::check that issues from scheduler are labelled | actions/labels/schedule_issues_labeled_pass |
| actions/labels.test.js::check that labels from scheduler are deleted | actions/labels/schedule_labels_deleted_pass |
| actions/labels.test.js::check that labels from scheduler are set | actions/labels/schedule_labels_set_pass |
| actions/assign.test.js::check that assign is called for undefined events | actions/assign/empty_assignees_pull_request_pass (the JS helper defaults the event to pull_request, so this case is the pull_request one) |
| actions/assign.test.js::check that assign is called for pull_request events | actions/assign/empty_assignees_pull_request_pass |
| actions/assign.test.js::check that assign is called for issues events | actions/assign/empty_assignees_issues_pass |
| actions/assign.test.js::check that assign is called for issue_comment events | actions/assign/empty_assignees_issue_comment_pass |
| actions/assign.test.js::check that assignees are added when afterValidate is called with proper parameter | actions/assign/assignees_added_pass |
| actions/assign.test.js::check that creator is added when assignee is @author or @sender or @bot | actions/assign/annotations_author_sender_bot_pass |
| actions/assign.test.js::check only authorized users are added as assignee  | actions/assign/only_authorized_assignees_pass, actions/assign/no_authorized_assignees_pass, actions/assign/check_user_special_characters_encoded |
| actions/close.test.js::check that close is called for undefined events | actions/close/pull_request_closed_pass (the JS helper defaults the event to pull_request, so this case is the pull_request one) |
| actions/close.test.js::check that close is called for pull_request events | actions/close/pull_request_closed_pass |
| actions/close.test.js::check that close is called for issues events | actions/close/issues_event_closed_pass |
| actions/close.test.js::check that close is called for issue_comment events | actions/close/issue_comment_event_closed_pass |
| actions/close.test.js::check that close is called for schedule events | actions/close/schedule_event_closed_pass |
| actions/close.test.js::check that issue is closed | actions/close/pull_request_closed_pass, actions/close/write_failure_crash (BUG-012) |
| actions/close.test.js::check that issues from scheduler are closed | actions/close/schedule_three_issues_closed_pass |
| actions/request_review.test.js::check that user is requested a review if user is an collaborator | actions/request_review/collaborator_requested_pass, actions/request_review/request_rejected_swallowed_pass |
| actions/request_review.test.js::check that author is removed from list of reviewer to request | actions/request_review/author_removed_pass |
| actions/request_review.test.js::that requested Reviewers are not requested again | actions/request_review/already_requested_not_requested_again_pass |
| actions/request_review.test.js::that non collaborator is not requested reviews | actions/request_review/non_collaborator_not_requested_pass, actions/request_review/non_collaborator_requested_with_collaborator_pass (BUG-013) |
| actions/request_review.test.js::that requested teams are not requested again | actions/request_review/requested_team_not_requested_again_pass |
| actions/request_review.test.js::that requested team reviewers are added | actions/request_review/team_reviewers_added_pass (BUG-013) |
| actions/merge.test.js::check that merge is called for status events | actions/merge/status_event_pass |
| actions/merge.test.js::check that merge is called for undefined events | actions/merge/pull_request_event_pass (the JS helper defaults the event to pull_request) |
| actions/merge.test.js::check that merge is called for pull_request_review events | actions/merge/pull_request_review_event_pass |
| actions/merge.test.js::check that merge is called for check_suite events | actions/merge/check_suite_event_pass |
| actions/merge.test.js::check that merge is called for issue_comment events | actions/merge/issue_comment_event_pass |
| actions/merge.test.js::check that merge is not called if PR is in a blocked state | actions/merge/blocked_state_not_merged_pass |
| actions/merge.test.js::check that merge is not called if PR is closed | actions/merge/closed_pull_request_not_merged_pass |
| actions/merge.test.js::check that merge is not called if PR has not been merged | actions/merge/already_merged_not_merged_pass |
| actions/merge.test.js::check that merge_method option works correctly | actions/merge/merge_method_squash_pass |
| actions/merge.test.js::check that commit_title and commit_message options work correctly | actions/merge/commit_title_and_message_pass |
| actions/merge.test.js::check that commit_title and commit_message options support templating | actions/merge/commit_title_and_message_templated_pass |
| actions/merge.test.js::check that commit_title and commit_message options support empty string | actions/merge/empty_commit_title_and_message_pass |
| actions/merge.test.js::check that commit_title and commit_message options do not escape html | actions/merge/commit_message_not_html_escaped_pass |
| configuration/configuration.test.js::bad YML | configuration/errors/bad_yml_in_pull_request_config_invalid_configuration; extra scenario for the same case on the default branch: configuration/default_branch_invalid_yaml_error (BUG-022) |
| configuration/configuration.test.js::No YML found | configuration/errors/no_yml_no_config_file_found |
| configuration/configuration.test.js::wrong version | configuration/errors/wrong_version_invalid_configuration |
| configuration/configuration.test.js::missing mergeable node | configuration/errors/missing_mergeable_node_invalid_configuration |
| configuration/configuration.test.js::missing rule sets | configuration/errors/missing_rule_sets_invalid_configuration |
| configuration/configuration.test.js::v2: non array rule set | configuration/errors/v2_non_array_rule_set_invalid_configuration |
| configuration/configuration.test.js::v2: missing/typo in "validate" keyword multiple rule sets | configuration/errors/v2_missing_validate_keyword_invalid_configuration, configuration/errors/v2_typo_in_validate_keyword_invalid_configuration |
| configuration/configuration.test.js::v2: non-array "validate" node | configuration/errors/v2_validate_null_invalid_configuration, configuration/errors/v2_validate_object_invalid_configuration |
| configuration/configuration.test.js::v2: missing/typo in "when" keyword rule sets | configuration/errors/v2_missing_when_keyword_invalid_configuration |
| configuration/configuration.test.js::multiple errors | configuration/errors/multiple_errors_invalid_configuration |
| configuration/configuration.test.js::fetch from main branch if event is not pull_request | configuration/fetch/issues_event_reads_default_branch |
| configuration/configuration.test.js::check config cache | configuration/cache/config_cache_second_delivery_not_fetched_fail, configuration/cache/env_use_config_cache_true_caches_config_fail; with the cache env vars: cache/memory_storage_explicit_second_delivery_not_fetched_fail, cache/unknown_storage_falls_back_to_memory_fail, cache/memory_ttl_not_elapsed_second_delivery_cached_fail, cache/memory_ttl_elapsed_config_refetched_fail, cache/memory_settings_and_config_both_cached_fail, cache/redis_storage_second_delivery_not_fetched_fail, cache/redis_db_ttl_threshold_set_still_caches_fail, cache/redis_requirepass_equal_to_host_works_fail, cache/redis_password_env_ignored_fail (BUG-001) |
| configuration/configuration.test.js::check config cache fetch | configuration/cache/config_cache_second_delivery_not_fetched_fail |
| configuration/configuration.test.js::check config cache invalidated on push events | configuration/cache/config_cache_push_adding_config_refetches_fail (BUG-017), configuration/cache/config_cache_push_without_config_change_keeps_cache_fail |
| configuration/configuration.test.js::check config cache for org invalidated on push events | configuration/cache/config_cache_org_repository_push_drops_all_organization_keys_fail |
| configuration/configuration.test.js::fetch from main branch if the event is PR relevant and file is not modified or added | configuration/fetch/file_not_modified_reads_default_branch_fail |
| configuration/configuration.test.js::fetch from main branch if the event is PR relevant and PR is from a fork | configuration/fetch/fork_pull_request_reads_default_branch_fail |
| configuration/configuration.test.js::fetch from head branch if the event is relevant to PR and file is modified or added | configuration/fetch/file_added_reads_head_branch_without_default_config_fail, configuration/fetch/file_modified_reads_head_branch_fail |
| configuration/configuration.test.js::fetch from head branch if the event is relevant to PR and file is modified or added and cache is enabled | configuration/fetch/file_modified_with_config_cache_reads_head_branch_each_time_fail |
| configuration/configuration.test.js::it loads correctly without version | configuration/v1/flat_config_default_pull_request_validators_fail |
| configuration/configuration.test.js::that constructor loads settings correctly | configuration/v1/flat_config_default_pull_request_validators_fail |
| configuration/configuration.test.js::that defaults are not injected when user defined configuration exists | configuration/v1/flat_config_user_config_without_defaults_pass |
| configuration/configuration.test.js::that instanceWithContext returns the right Configuration | configuration/v1/flat_config_default_pull_request_validators_fail |
| configuration/configuration.test.js::that instanceWithContext returns the right Configuration (pull_requests) | configuration/v1/pull_requests_node_pull_request_and_review_events_pass |
| configuration/configuration.test.js::that instanceWithContext returns the right Configuration (issues) | configuration/v1/issues_node_fail_posts_default_issue_comment_fail, configuration/v1/issues_node_pass_posts_nothing_pass |
| configuration/configuration.test.js::that instanceWithContext loads the configuration for stale correctly when specified for pull_requests and issues separately | configuration/v1/stale_with_pull_requests_validators_pull_request_event_pass; the schedule.repository rule: configuration/v1/stale_pull_requests_and_issues_messages_schedule_error (BUG-026) |
| configuration/configuration.test.js::that instanceWithContext return error if mergeable.yml is not found | configuration/errors/no_yml_no_config_file_found |
| configuration/configuration.test.js::that instanceWithContext return error if mergeable.yml is not found on PRs | configuration/head_branch_config_missing_error (BUG-021) |
| configuration/configuration.test.js::that if pass, fail or error is undefined in v2 config, the config will not break | configuration/v1/stale_in_issues_only_pull_request_event_runs_nothing; the schedule.repository rule: configuration/v1/stale_issues_only_schedule_error (BUG-026) |
| configuration/configuration.test.js::that fetchConfigFile returns the right Configuration depending on USE_CONFIG_FROM_PULL_REQUEST env | configuration/fetch/env_use_config_from_pull_request_false_is_ignored_fail (BUG-016), configuration/fetch/settings_use_config_from_pull_request_false_reads_default_branch_fail |
| configuration/configuration.test.js::that env USE_ORG_AS_DEFAULT_CONFIG correctly use org-wide config | configuration/org_default/env_use_org_as_default_config_true_merges_organization_config_fail, configuration/org_default/org_default_config_merged_with_repository_config_fail, configuration/org_default/org_default_disabled_uses_repository_config_only_fail |
| configuration/transformers/v1Config.test.js::no_empty using simple config  | configuration/v1/description_no_empty_simple_fail |
| configuration/transformers/v1Config.test.js::no_empty using advanced config  | configuration/v1/description_no_empty_advanced_fail |
| configuration/transformers/v1Config.test.js::no-empty using simple config  | configuration/v1/description_no_dash_empty_simple_fail |
| configuration/transformers/v1Config.test.js::no-empty using advanced config  | configuration/v1/description_no_dash_empty_advanced_fail |
| configuration/transformers/v1Config.test.js::No stale configuration | configuration/v1/pull_requests_title_default_checks_pass |
| configuration/transformers/v1Config.test.js::Configuration in pulls only. | configuration/v1/stale_with_pull_requests_validators_pull_request_event_pass; the schedule.repository rule: configuration/v1/stale_pull_requests_only_schedule_error (BUG-026) |
| configuration/transformers/v1Config.test.js::Configuration in issues only | configuration/v1/stale_in_issues_only_pull_request_event_runs_nothing; the schedule.repository rule: configuration/v1/stale_issues_only_schedule_error (BUG-026) |
| configuration/transformers/v1Config.test.js::Configuration in both pull and issues | configuration/v1/stale_with_pull_requests_validators_pull_request_event_pass; the schedule.repository rule: configuration/v1/stale_pull_requests_and_issues_default_message_schedule_error (BUG-026) |
| configuration/transformers/v1Config.test.js::check that proper format is returned, including default pass, fail and error | configuration/v1/pull_requests_title_default_checks_error, configuration/v1/pull_requests_title_default_checks_fail, configuration/v1/pull_requests_title_default_checks_pass |
| configuration/transformers/v1Config.test.js::checks that the content is tranformed correctly | configuration/v1/pull_requests_title_default_checks_fail |
| configuration/transformers/v1Config.test.js::check all the simple config is transformed accurately | configuration/v1/issues_node_fail_posts_default_issue_comment_fail, configuration/v1/simple_config_pull_requests_with_exclude_and_issues_fail |
| configuration/transformers/v1Config.test.js::checks all advanced config is transformed accurately | configuration/v1/advanced_config_pull_requests_and_issues_fail |
| configuration/transformers/v1Config.test.js::check that and/or logic is transformed correctly | configuration/v1/flat_label_and_or_pass |
| configuration/transformers/v2Config.test.js::pass, fail, error defaults will load when pull_request event is specified. | configuration/v2/pull_request_default_checks_error, configuration/v2/pull_request_default_checks_fail, configuration/v2/pull_request_default_checks_pass |
| configuration/transformers/v2Config.test.js::pass, fail, error defaults will load when pull_request event is specified and user specified configs are not overridden. | configuration/v2/user_error_checks_kept_error, configuration/v2/user_fail_checks_kept_fail, configuration/v2/user_pass_checks_kept_pass, configuration/v2/user_pass_checks_kept_with_default_fail_fail |
| configuration/transformers/v2Config.test.js::pass, fail, error defaults will load when pull_request is mixed with other events. | configuration/v2/mixed_issues_and_pull_request_defaults_fail |
| configuration/transformers/v2Config.test.js::pass, fail, error defaults will load when issue_comment event is specified. | configuration/v2/issue_comment_default_checks_fail |
| configuration/transformers/v2Config.test.js::pass, fail, error defaults will load when pull_request_review event is specified. | configuration/v2/pull_request_review_default_checks_fail |
| configuration/transformers/v2Config.test.js::only pass, fail defaults ignore recipes that are not for pull_requests | configuration/v2/issues_rule_has_no_default_outputs_fail |
| configuration/transformers/v2Config.test.js::default checks fill in missing required fields | configuration/v2/checks_defaults_fill_missing_fields_pass, configuration/v2/when_pull_requests_typo_never_matches |
| configuration/transformers/v2Config.test.js::adding default only works for checks | configuration/v2/fail_comment_only_no_default_checks_fail |
| configuration/transformers/v2Config.test.js::defaults are not added to all cases if no checks exists | configuration/v2/fail_comment_only_pass_posts_nothing_pass |
| configuration/transformers/v2Config.test.js::defaults are not added to all cases if at least one checks exists | configuration/v2/fail_checks_adds_default_pass_and_error_fail, configuration/v2/fail_checks_adds_default_pass_and_error_pass |
| settings/settings.test.js::bad YML | settings/bad_yml_settings_ignored_fail |
| settings/settings.test.js::No YML | settings/no_settings_file_uses_defaults_fail |
| settings/settings.test.js::wrong version | settings/wrong_version_settings_ignored_fail |
| settings/settings.test.js::missing mergeable node | settings/missing_mergeable_node_uses_defaults_fail |
| settings/settings.test.js::missing rule sets | settings/missing_rule_sets_uses_defaults_fail |
| settings/settings.test.js::fetch the settings from first repo | settings/organization_settings_first_fail, settings/repository_settings_when_organization_has_none_fail |
| settings/settings.test.js::check settings cache | settings/env_use_settings_cache_second_delivery_not_fetched_fail, cache/memory_settings_and_config_both_cached_fail |
| settings/settings.test.js::check settings cache fetch | settings/env_use_settings_cache_second_delivery_not_fetched_fail |
| settings/settings.test.js::check settings cache invalidated on push events | settings/push_adding_settings_does_not_drop_cached_settings_fail (BUG-018) |
| flex/flex.test.js::when event is in configuration | flex/event_in_configuration_fail |
| flex/flex.test.js::when event is not in configuration | flex/event_not_in_configuration_runs_nothing |
| flex/flex.test.js::when event is in configuration with multiple whens | flex/multiple_whens_review_event_runs_second_when_fail |
| flex/flex.test.js::two whens with same events | flex/two_whens_same_events_run_both_fail |
| flex/flex.test.js::Expect pass action to be triggered on empty validator | flex/empty_validate_pass_action_comment_pass |
| flex/flex.test.js::Expect fail action to not be triggered on empty validator  | flex/empty_validate_fail_action_not_triggered_pass |
| flex/flex.test.js::processPreAction works correctly, two whens with same events but different actions | flex/two_whens_same_events_different_actions_fail |
| flex/flex.test.js::Bad YML | configuration/errors/bad_yml_in_pull_request_config_invalid_configuration |
| flex/flex.test.js::One When | flex/one_when_custom_checks_on_both_outcomes_pass; the registry being filled lazily is internal (not observable) |
| flex/flex.test.js::Comma seperated events | flex/comma_separated_events_pull_request_fail, flex/comma_separated_events_issues_pass (headRef, which only supports pull requests, stands in for the mocked issueOnly validator) |
| flex/flex.test.js::Multiple Whens | flex/multiple_whens_pull_request_then_issues_pass |
| flex/flex.test.js::isEventInContext is working only for correct event | flex/event_in_context_only_matching_when_runs_pass |
| flex/flex.test.js::Error handling | flex/validator_error_runs_error_actions_only_error; a validator promise that rejects (the JS test's mock) is reachable through validators/project/issues_event_internal_error (BUG-023) |
| github/api.test.js::listFiles return correct data if no error | validators/changeset/must_include_array_first_pass, github/api/list_files_pagination_pass |
| github/api.test.js::listFiles that pagination is used | github/api/list_files_pagination_pass |
| github/api.test.js::listFiles that error are re-thrown | github/api/list_files_error_config_check_invalid_configuration, github/api/list_files_error_validator_error |
| github/api.test.js::searchIssuesAndPR return correct data if no error | actions/merge/status_event_pass |
| github/api.test.js::searchIssuesAndPR that error are re-thrown | github/api/search_issues_and_pr_error_rethrown |
| github/api.test.js::getContent return correct data if no error | validators/contents/pr_diff_content_clean_pass |
| github/api.test.js::getContent that 404 are simply returned null | validators/contents/content_not_found_fail, configuration/errors/no_yml_no_config_file_found |
| github/api.test.js::getContent that error are re-thrown | github/api/get_content_error_rethrown |
| github/api.test.js::createChecks return correct data if no error | actions/checks/default_checks_created_and_completed_pass |
| github/api.test.js::createChecks that error are re-thrown | github/api/create_checks_error_rethrown |
| github/api.test.js::updateChecks return correct data if no error | actions/checks/default_checks_created_and_completed_pass |
| github/api.test.js::updateChecks that error are re-thrown | github/api/update_checks_error_rethrown |
| github/api.test.js::listLabelsOnIssue return correct data if no error | validators/label/include_abc_pass, actions/labels/add_appends_to_existing_pass |
| github/api.test.js::listLabelsOnIssue that error are re-thrown | github/api/list_labels_error_rethrown, github/api/list_labels_on_issue_error_in_labels_action |
| github/api.test.js::addLabels return correct data if no error | actions/labels/labels_default_mode_add_pass |
| github/api.test.js::addLabels that error are re-thrown | actions/labels/mode_add_write_failure_crash (BUG-012) |
| github/api.test.js::setLabels return correct data if no error | actions/labels/labels_mode_replace_pass |
| github/api.test.js::setLabels that error are re-thrown | github/api/set_labels_error_rethrown |
| github/api.test.js::addAssignees return correct data if no error | actions/assign/assignees_added_pass |
| github/api.test.js::addAssignees that error are re-thrown | github/api/add_assignees_error_rethrown |
| github/api.test.js::checkUserCanBeAssigned return correct data if no error | actions/assign/only_authorized_assignees_pass |
| github/api.test.js::checkUserCanBeAssigned that 404 are simply returned null | actions/assign/only_authorized_assignees_pass, actions/assign/no_authorized_assignees_pass |
| github/api.test.js::checkUserCanBeAssigned that error are re-thrown | github/api/check_user_can_be_assigned_error_rethrown |
| github/api.test.js::createComment return correct data if no error | actions/comment/pull_request_event_creates_comment_pass |
| github/api.test.js::createComment that error are re-thrown | actions/comment/post_failure_crash (BUG-003) |
| github/api.test.js::listComments return correct data if no error | validators/lastComment/must_include_last_comment_pass, actions/comment/old_bot_comment_deleted_pass |
| github/api.test.js::listComments that pagination is used | github/api/list_comments_pagination_pass |
| github/api.test.js::listComments that error are re-thrown | github/api/list_comments_error_rethrown |
| github/api.test.js::deleteComment return correct data if no error | actions/comment/old_bot_comment_deleted_pass |
| github/api.test.js::deleteComment that error are NOT thrown for 404 | github/api/delete_comment_not_found_swallowed_pass |
| github/api.test.js::deleteComment that error are re-thrown | github/api/delete_comment_error_rethrown |
| github/api.test.js::updateIssues return correct data if no error | actions/close/issues_event_closed_pass |
| github/api.test.js::updateIssues that error are re-thrown | actions/close/write_failure_crash (BUG-012) |
| github/api.test.js::getIssues return correct data if no error | validators/milestone/deep_closes_issue_pass |
| github/api.test.js::getIssues that 404 are simply returned null | github/api/get_issues_not_found_internal_error (BUG-025) |
| github/api.test.js::getIssues that error are re-thrown | github/api/get_issues_error_rethrown |
| github/api.test.js::listMembersInOrg return correct data if no error | validators/author/one_of_team_member_pass |
| github/api.test.js::listMembersInOrg that error are re-thrown | github/api/list_members_in_org_error_rethrown |
| github/api.test.js::getMembershipForUserInOrg return correct data if no error | validators/author/team_member_pass, validators/author/team_must_include_not_member_fail (BUG-007) |
| github/api.test.js::getMembershipForUserInOrg that error are re-thrown | github/api/get_membership_for_user_in_org_error_rethrown |
| github/api.test.js::projectListColumns return correct data if no error | validators/project/pr_in_project_pass |
| github/api.test.js::projectListColumns that error are re-thrown | github/api/project_list_columns_error_rethrown |
| github/api.test.js::projectListForRepo return correct data if no error | validators/project/pr_in_project_pass |
| github/api.test.js::projectListForRepo that error are re-thrown | github/api/project_list_for_repo_error_rethrown |
| github/api.test.js::projectListCards return correct data if no error | validators/project/pr_in_project_pass |
| github/api.test.js::projectListCards that error are re-thrown | github/api/project_list_cards_error_rethrown |
| github/api.test.js::listCollaborators return correct data if no error | actions/request_review/collaborator_requested_pass |
| github/api.test.js::listCollaborators that error are re-thrown | github/api/list_collaborators_error_rethrown |
| github/api.test.js::getAllTopics return correct data if no error | filters/repository/topics_must_include_pass |
| github/api.test.js::getAllTopics that error are re-thrown | github/api/get_all_topics_error_rethrown (BUG-024) |
| github/api.test.js::compareCommits return correct data if no error | validators/approvals/owners_file_type_js_matches |
| github/api.test.js::compareCommits that error are re-thrown | github/api/compare_commits_error_rethrown |
| github/api.test.js::checkIfMerged return correct data if no error | actions/merge/already_merged_not_merged_pass, actions/merge/pull_request_event_pass |
| github/api.test.js::checkIfMerged that error are re-thrown | actions/merge/check_if_merged_error_crash (BUG-015) |
| github/api.test.js::mergePR return correct data if no error | actions/merge/pull_request_event_pass |
| github/api.test.js::mergePR that error are re-thrown | actions/merge/not_mergeable_crash (BUG-015), actions/merge/required_status_check_refused_skipped_pass |
| github/api.test.js::requestReviewers return correct data if no error | actions/request_review/collaborator_requested_pass |
| github/api.test.js::requestReviewers that error are NOT re-thrown | actions/request_review/request_rejected_swallowed_pass |
| github/api.test.js::getPR return correct data if no error | actions/merge/pull_request_event_pass, actions/checks/completed_issue_comment_pass |
| github/api.test.js::getPR that error are re-thrown | github/api/get_pr_error_rethrown |
| github/api.test.js::listPR return correct data if no error | unreachable through the app: pulls.list is called only by the Push interceptor (push.js:32), which never gets that far because the config load fails first (BUG-017; interceptors/push/config_modified_does_not_list_pull_requests_runs_nothing) |
| github/api.test.js::listPR that error are re-thrown | unreachable through the app: pulls.list is called only by the Push interceptor (push.js:32), which never gets that far because the config load fails first (BUG-017; interceptors/push/config_modified_does_not_list_pull_requests_runs_nothing) |
| github/api.test.js::listReviews return correct data if no error | validators/approvals/min_above_pass |
| github/api.test.js::listReviews that pagination is used | validators/approvals/required_more_than_30_reviews_pass |
| github/api.test.js::listReviews that error are re-thrown | github/api/list_reviews_error_rethrown |
| github/api.test.js::listCommits return correct data if no error | validators/commit/message_regex_all_commits_match_pass |
| github/api.test.js::listCommits that pagination is used | github/api/list_commits_pagination_pass |
| github/api.test.js::listCommits that error are NOT re-thrown | github/api/list_commits_error_rethrown |
| interceptors/checkReRun.test.js::context is not modified if pre conditions are not met | interceptors/check_rerun/action_created_ignored_runs_nothing, interceptors/check_rerun/rerequested_without_pull_requests_ignored_runs_nothing, interceptors/check_rerun/rerequested_without_output_ignored_runs_nothing, interceptors/check_rerun/rerequested_reruns_stored_event_and_action_fail |
| interceptors/checkReRun.test.js::#possibleInjection | interceptors/check_rerun/rerequested_id_mismatch_ignored_runs_nothing |
| interceptors/checkReRun.test.js::#process | interceptors/check_rerun/rerequested_unlabeled_action_from_meta_data_fail |
| interceptors/milestoned.test.js::#valid | interceptors/milestoned/milestoned_on_plain_issue_not_intercepted_runs_nothing, interceptors/milestoned/edited_on_pull_request_not_intercepted_runs_nothing, interceptors/milestoned/milestoned_on_pull_request_runs_pull_request_rules_pass, interceptors/milestoned/demilestoned_on_pull_request_runs_pull_request_rules_fail |
| interceptors/milestoned.test.js::#process | interceptors/milestoned/milestoned_on_pull_request_runs_pull_request_rules_pass |
| interceptors/push.test.js::context is not modified if pre conditions are not met | interceptors/push/config_not_touched_runs_nothing, interceptors/push/config_modified_does_not_list_pull_requests_runs_nothing (BUG-017) |
| interceptors/push.test.js::call processWorkflow with modified context | interceptors/push/config_modified_does_not_list_pull_requests_runs_nothing (BUG-017: JS never lists the pull requests, so processWorkflow is not called per pull request); the config cache effect of the push: configuration/cache/config_cache_push_adding_config_refetches_fail |
| interceptors/push.test.js::do nothing if `head_commit` property is null | interceptors/push/head_commit_null_runs_nothing |
| mergeable.test.js::starting in dev mode and flexed correctly | scheduler/interval_development_2000ms_pass; that flex() is called once is not observable: an internal call count of a jest mock |
| mergeable.test.js::starting in production mode and flexed correctly | scheduler/interval_production_hourly_pass, scheduler/node_env_not_exactly_development_hourly_pass; that flex() receives the robot is not observable: an internal call argument of a jest mock |
| metaData.test.js::#deserialize | mergeable/meta_data_with_spaces_is_deserialized_fail, interceptors/check_rerun/rerequested_unlabeled_action_from_meta_data_fail |
| metaData.test.js::#serialize | the serialized meta data is the last line of every check run text: interceptors/check_rerun/rerequested_unlabeled_action_from_meta_data_fail, interceptors/check_rerun/rerequested_reruns_stored_event_and_action_fail |
| metaData.test.js::#exists | not observable: MetaData.exists has no caller in lib/ |
| scheduler/test.js::Schedules intervals for a repository gets a page of repositories | scheduler/installation_created_schedules_repositories_pass, scheduler/installations_paginated_repository_scheduled_once_pass, scheduler/repositories_paginated_each_scheduled_pass, scheduler/first_run_at_startup_disable_delay_true_pass, scheduler/installation_repositories_added_schedules_new_repository_pass |
| __tests__/e2e/smoke.test.js::smoke tests that mergeable run properly for an PR | e2e/smoke_title |
| (no JS test) lib/cache/cache.js provider selection, TTL, Redis connection | cache/* (see the rows of configuration.test.js::check config cache); CACHE_MEMORY_MAX: BUG-030, the app exits at startup, no scenario; the Redis expiry and refresh threshold are server time and not scenario-observable |
| (no JS test) index.js ENABLE_METRICS_ENDPOINT / ENABLE_GITHUB_RATELIMIT_ENDPOINT, lib/utils/githubRateLimitEndpoint.js, lib/mergeable.js statEventReceived, Probot webhook endpoint and /ping | runtime/metrics/*, runtime/ratelimit/*, runtime/webhook/*, runtime/ping/* |
