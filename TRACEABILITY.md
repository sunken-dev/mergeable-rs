# Traceability

Each row maps a JS unit test (path relative to `__tests__/unit/`, then `::` and the test name) to the scenario ids that reproduce it through a webhook, or to the reason it cannot be observed from outside.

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
| validators/baseRef.test.js::validateCheckSuite called for check_suite events | deferred: observable via merge action — Task 12 |
| validators/baseRef.test.js::validateStatus called for status events | deferred: observable via merge action — Task 12 |
| validators/baseRef.test.js::fail when exclude regex is in baseRef of single check_suite pull request | deferred: observable via merge action — Task 12 |
| validators/baseRef.test.js::fail when exclude regex is in one baseRef of multiple check_suite pull requests | deferred: observable via merge action — Task 12 |
| validators/baseRef.test.js::pass when exclude regex is not in any baseRef of multiple check_suite pull requests | deferred: observable via merge action — Task 12 |
| validators/baseRef.test.js::fail when include regex exists and there are no pull requests in check_suite | deferred: observable via merge action — Task 12 |
| validators/baseRef.test.js::fail when exclude regex is in baseRef of single pull request related to status | deferred: observable via merge action — Task 12 |
| validators/baseRef.test.js::fail when exclude regex is in one baseRef of multiple pull requests related to status | deferred: observable via merge action — Task 12 |
| validators/baseRef.test.js::pass when exclude regex is not in any baseRef of multiple pull requests related to status | deferred: observable via merge action — Task 12 |
| validators/baseRef.test.js::fail when include regex exists and there are no pull requests related to status | deferred: observable via merge action — Task 12 |
| validators/baseRef.test.js::pass when exclude regex is only in baseRef of a closed pull request related to status | deferred: observable via merge action — Task 12 |
| validators/baseRef.test.js::fail with mediaType when exclude regex is in baseRef of single pull request related to status | deferred: observable via merge action — Task 12 |
