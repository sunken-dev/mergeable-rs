# Traceability

Each row maps a JS unit test (path relative to `__tests__/unit/`, then `::` and the test name) to the scenario ids that reproduce it through a webhook, or to the reason it cannot be observed from outside.

| JS test | Scenario ids / not observable |
|---|---|
| validators/options_processor/options.test.js::return correct output if all inputs are valid | validators/options/mixed_rules_pass |
| validators/options_processor/options.test.js::return error if unsupported options are provided | validators/options/unsupported_option; pending: missing_module (normalizer extension) |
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
