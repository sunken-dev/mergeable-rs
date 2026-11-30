# Validator documentation coverage

Maps the pages of `reference/mergeable/docs/validators/*.rst` (18 pages) to scenarios. Row format: `<page>#<section/option/example> | <scenario ids> | <note>`. Scenarios under `docs/validators/<page>/` are written for this map: the example scenarios use the page's YAML verbatim (indentation of the block aside) unless the note says otherwise; the others exercise one documented option that no other scenario covers. All other ids are scenarios that exist for the JS unit tests (see TRACEABILITY.md). Where the recorded JS behaviour differs from the page, the golden keeps the JS behaviour and the row names the BUGS.md entry (kind doc-mismatch, BUG-033 to BUG-036, BUG-038 to BUG-042; BUG-037 is a behaviour entry found on the way).

The page `approval.rst` documents the validator `approvals`. All scenario ids are relative to `harness/scenarios/`.

age#example | docs/validators/age/example, docs/validators/age/example_without_slash_comment | verbatim example (BUG-033: the "// ..." text makes the validator name unloadable) and the example without that text
age#created_at.days | validators/age/created_at_crossing_midnight_fail, validators/age/created_at_exactly_one_day_pass, validators/age/created_at_message_fail, validators/age/created_at_one_hour_fail, validators/age/created_at_one_minute_short_of_one_day_fail, validators/age/created_at_two_days_pass | boundaries: exactly one day, one minute short, midnight crossing
age#created_at.message | validators/age/created_at_message_fail, docs/validators/age/example_without_slash_comment | 
age#updated_at.days | validators/age/updated_at_one_hour_fail, validators/age/updated_at_two_days_pass | 
age#updated_at.message | docs/validators/age/example_without_slash_comment | custom message shown for the failing updated_at
age#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*, issue_comment.*. Static comparison with supportedEvents in lib/validators/age.js: matches. Only the generic supportedEvents mechanism is exercised at run time
approval#example | docs/validators/approval/example | verbatim; BUG-039 (required.message is not shown)
approval#min.count | validators/approvals/min_above_pass, validators/approvals/min_below_fail, validators/approvals/min_equal_pass, validators/approvals/min5_below_description, validators/approvals/min5_equal_description | 
approval#min.message | validators/approvals/min_message_fail, validators/approvals/min_message_pass | 
approval#required.reviewers | validators/approvals/required_pass, validators/approvals/required_missing_reviewer_fail, validators/approvals/required_latest_review_used_fail, validators/approvals/required_more_than_30_reviews_pass, validators/approvals/required_changes_requested_after_approval_one_fail, validators/approvals/required_comments_after_approval_pass | 
approval#required.owners | validators/approvals/min_no_owners_file_fail, validators/approvals/owners_any_docs_matches_file, validators/approvals/owners_any_docs_matches_inside_file, validators/approvals/owners_apps_any_matches_deep_file, validators/approvals/owners_apps_any_matches_go_file, validators/approvals/owners_apps_dir_matches_nested, validators/approvals/owners_apps_dir_matches_other_nested, validators/approvals/owners_docs_any_apps_matches_inside_file, validators/approvals/owners_docs_any_apps_matches_subdirectory, validators/approvals/owners_docs_star_matches_direct_file, validators/approvals/owners_docs_star_no_match_subdirectory, validators/approvals/owners_file_type_go_matches_go_file, validators/approvals/owners_file_type_go_no_match_js_file, validators/approvals/owners_file_type_js_matches, validators/approvals/owners_later_rule_wins_docs, validators/approvals/owners_later_rule_wins_other_path, validators/approvals/owners_root_docs_matches_deep_file, validators/approvals/owners_root_docs_matches_relative_path, validators/approvals/owners_root_docs_matches_root_dir, validators/approvals/owners_root_docs_no_match_nested_dir, validators/approvals/owners_star_matches_nested_file, validators/approvals/owners_star_matches_other_path, validators/approvals/owners_team_and_individual_owner, validators/approvals/owners_team_only_limit_non_member_fail, validators/approvals/owners_team_only_owner, validators/approvals/required_owners_and_reviewers_fail, validators/approvals/required_owners_disabled_no_codeowners_request, validators/approvals/required_owners_no_owner_of_files_fail, validators/approvals/required_owners_only_approved_pass, validators/approvals/required_owners_only_fail | CODEOWNERS pattern forms, later rule wins, team and individual owners; a missing owners file is min_no_owners_file_fail
approval#required.assignees | validators/approvals/required_assignees_false_pass, validators/approvals/required_assignees_true_approved_pass, validators/approvals/required_assignees_true_fail, validators/approvals/required_assignees_unspecified_pass, validators/approvals/required_assignees_with_reviewers_fail, validators/approvals/required_assignees_with_reviewers_pass | 
approval#required.requested_reviewers | validators/approvals/required_requested_reviewers_fail, validators/approvals/required_requested_reviewers_pass | 
approval#required.message | docs/validators/approval/required_message_fail | BUG-039: the message is not used
approval#block.changes_requested | validators/approvals/block_changes_requested_fail, validators/approvals/block_with_required_fail | 
approval#block.message | docs/validators/approval/block_message_fail | 
approval#limit.teams | validators/approvals/limit_teams_not_member_fail, validators/approvals/limit_teams_other_member_fail | 
approval#limit.users | validators/approvals/limit_users_both_pass, validators/approvals/limit_users_one_fail | 
approval#limit.owners | validators/approvals/limit_owners_fail, validators/approvals/owners_team_only_limit_non_member_fail, validators/approvals/owners_team_only_owner | 
approval#limit-union-note | docs/validators/approval/example, validators/approvals/limit_info_validation_pass | union of limit.teams, limit.users and limit.owners: the example counts user2 (listed in users) although user2 is not in the team
approval#exclude.users | validators/approvals/exclude_users_min_fail, docs/validators/approval/example | 
approval#note-owners-file-permission | validators/approvals/min_no_owners_file_fail | the "Resource not accessible by integration" case is a GitHub error for the owners file; the harness covers the missing-file result, not GitHub permission texts
approval#note-owners-teams | validators/approvals/owners_team_only_owner, validators/approvals/owners_team_and_individual_owner | BUG-008: team owners are not expanded to members
approval#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*. Static comparison with supportedEvents in lib/validators/approvals.js: matches. Only the generic supportedEvents mechanism is exercised at run time
assignee#example | docs/validators/assignee/example | 
assignee#max.count | validators/assignee/max_equal_pass, validators/assignee/max_over_fail | 
assignee#max.message | validators/assignee/max_message_equal_pass, validators/assignee/max_message_over_fail | 
assignee#min.count | validators/assignee/min_above_pass, validators/assignee/min_below_fail, validators/assignee/min_equal_pass, validators/assignee/min5_below_description, validators/assignee/min5_pass_listed_with_failing_max | 
assignee#min.message | validators/assignee/min5_below_description | the description of a failing min
assignee#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*, issues.*, issue_comment.*. Static comparison with supportedEvents in lib/validators/assignee.js: matches. Only the generic supportedEvents mechanism is exercised at run time
author#example | docs/validators/author/example | verbatim; the team and one_of lists use org/team-slug
author#and-or | docs/validators/author/and_or | 
author#nested-and-or | docs/validators/author/nested_and_or | 
author#must_include | validators/author/must_include_other_fail, validators/author/must_include_pass | 
author#must_exclude | validators/author/must_exclude_fail, validators/author/must_exclude_other_pass | 
author#team | validators/author/team_member_pass, validators/author/team_must_include_member_pass, validators/author/team_must_include_not_member_fail, validators/author/team_must_include_other_fail, validators/author/team_pending_membership_fail | BUG-007 covers a failing team option
author#one_of | validators/author/one_of_at_author_pass, validators/author/one_of_other_fail, validators/author/one_of_pass, validators/author/one_of_team_member_pass, validators/author/one_of_team_must_include_member_pass, validators/author/one_of_team_must_include_not_member_fail, validators/author/one_of_team_must_include_other_fail, validators/author/one_of_team_not_found_fail, validators/author/one_of_team_not_found_other_team_pass, validators/author/one_of_team_other_members_fail, validators/author/one_of_two_teams_pass | includes @author and @org/team-slug entries
author#none_of | validators/author/none_of_at_author_fail, validators/author/none_of_fail, validators/author/none_of_other_pass, validators/author/none_of_team_member_fail, validators/author/none_of_team_not_member_pass | 
author#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*, issues.*, issue_comment.*. Static comparison with supportedEvents in lib/validators/author.js: matches. Only the generic supportedEvents mechanism is exercised at run time
baseRef#example | docs/validators/baseRef/example, docs/validators/baseRef/example_without_media_type | verbatim example (BUG-034: previews 'array' is rejected) and the example without mediaType
baseRef#simple-example | docs/validators/baseRef/simple_example | 
baseRef#groot-preview-example | docs/validators/baseRef/groot_example, validators/baseRef/status_media_type_exclude_wip_fail | BUG-014: the preview never reaches GitHub
baseRef#must_include | validators/baseRef/include_feat_pass, validators/baseRef/include_message_fail, validators/baseRef/include_message_feat_wip_fail, validators/baseRef/status_include_without_pull_requests_fail | 
baseRef#must_exclude | validators/baseRef/check_suite_exclude_foo_pass, validators/baseRef/check_suite_exclude_wip_in_none_of_three_pass, validators/baseRef/check_suite_exclude_wip_in_one_of_three_fail, validators/baseRef/check_suite_exclude_wip_single_fail, validators/baseRef/exclude_feat_wip_fail, validators/baseRef/exclude_foo_pass, validators/baseRef/exclude_wip_upper_fail, validators/baseRef/status_exclude_foo_pass, validators/baseRef/status_exclude_wip_closed_pull_request_pass, validators/baseRef/status_exclude_wip_in_none_of_three_pass, validators/baseRef/status_exclude_wip_in_one_of_three_fail, validators/baseRef/status_exclude_wip_single_fail | 
baseRef#regex_flag | docs/validators/baseRef/regex_flag_none_case_sensitive_fail, docs/validators/baseRef/example | 
baseRef#message | validators/baseRef/include_message_fail, validators/baseRef/include_message_feat_wip_fail | 
baseRef#mediaType | docs/validators/baseRef/groot_example, validators/baseRef/status_media_type_exclude_wip_fail | 
baseRef#supported-events | validators/baseRef/check_suite_exclude_foo_pass, validators/baseRef/check_suite_exclude_wip_in_none_of_three_pass, validators/baseRef/check_suite_exclude_wip_in_one_of_three_fail, validators/baseRef/check_suite_exclude_wip_single_fail, validators/baseRef/check_suite_without_pull_requests_smoke, validators/baseRef/status_exclude_foo_pass, validators/baseRef/status_exclude_wip_closed_pull_request_pass, validators/baseRef/status_exclude_wip_in_none_of_three_pass, validators/baseRef/status_exclude_wip_in_one_of_three_fail, validators/baseRef/status_exclude_wip_single_fail, validators/baseRef/status_include_without_pull_requests_fail, validators/baseRef/status_media_type_exclude_wip_fail, validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request, check_suite and status events. Only the generic supportedEvents mechanism is exercised at run time. Static comparison with supportedEvents in lib/validators/baseRef.js: matches (pull_request.*, pull_request_review.*, check_suite.*, status.*)
changeset#example | docs/validators/changeset/example | verbatim; removed file counted through files.removed
changeset#and-or | docs/validators/changeset/and_or | 
changeset#nested-and-or | docs/validators/changeset/nested_and_or | 
changeset#no_empty | docs/validators/changeset/no_empty_without_files_fail, docs/validators/changeset/no_empty_with_files_pass, validators/options/no_empty_disabled_empty_title, validators/options/no_empty_disabled_pass, validators/options/no_empty_empty_array_fail, validators/options/no_empty_empty_string_fail, validators/options/no_empty_enabled_array_pass, validators/options/no_empty_enabled_missing, validators/options/no_empty_enabled_string_pass, validators/options/no_empty_label_number_element, validators/options/no_empty_title_absent_fail, validators/options/no_empty_title_number_error | 
changeset#must_include | validators/changeset/must_include_all_md_files_pass, validators/changeset/must_include_all_not_md_file_fail, validators/changeset/must_include_array_first_pass, validators/changeset/must_include_array_none_fail, validators/changeset/must_include_array_second_pass, validators/changeset/must_include_one_of_files_pass | 
changeset#must_exclude | validators/changeset/must_exclude_all_no_md_files_pass, validators/changeset/must_exclude_all_one_md_file_fail, validators/changeset/must_exclude_lock_file_fail, validators/changeset/must_exclude_matching_file_fail, validators/changeset/must_exclude_other_file_pass | 
changeset#begins_with | docs/validators/changeset/begins_with_pass, docs/validators/changeset/begins_with_fail | 
changeset#ends_with | validators/changeset/ends_with_lock_pass | 
changeset#min | docs/validators/changeset/min_fail, validators/options/min_fail, validators/options/min_pass | 
changeset#max | docs/validators/changeset/max_fail, validators/options/max_array_below, validators/options/max_array_exact, validators/options/max_array_over | 
changeset#files | validators/changeset/files_status_filter_must_exclude_fail, validators/changeset/files_status_filter_pass, docs/validators/changeset/files_removed_only_pass, docs/validators/changeset/example | BUG-009: the files option disappears from the Settings line
changeset#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*. Static comparison with supportedEvents in lib/validators/changeset.js: matches. Only the generic supportedEvents mechanism is exercised at run time
commit#example | docs/validators/commit/example | verbatim; BUG-038: the jira option is never evaluated
commit#message.regex | validators/commit/message_regex_all_commits_match_pass, validators/commit/message_regex_one_commit_fails_fail | 
commit#message.message | docs/validators/commit/message_custom_message_fail, validators/commit/message_regex_one_commit_fails_fail | 
commit#message.skip_merge | validators/commit/skip_merge_false_merge_commit_fails_fail, validators/commit/skip_merge_true_merge_commit_skipped_pass | 
commit#message.oldest_only | validators/commit/oldest_only_oldest_fails_fail, validators/commit/oldest_only_oldest_matches_pass | 
commit#message.newest_only | validators/commit/newest_only_newest_fails_fail, validators/commit/newest_only_newest_matches_pass | 
commit#message.single_commit_only | validators/commit/single_commit_only_one_commit_fails_fail, validators/commit/single_commit_only_two_commits_skipped_pass | 
commit#message.message_type | validators/commit/author_email_all_match_pass, validators/commit/author_email_no_match_fail, validators/commit/committer_email_all_match_pass, validators/commit/committer_email_no_match_fail | 
commit#jira | docs/validators/commit/jira_option_ignored_pass, docs/validators/commit/example | BUG-038
commit#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*. Static comparison with supportedEvents in lib/validators/commit.js: matches. Only the generic supportedEvents mechanism is exercised at run time
contents#example | docs/validators/contents/example | 
contents#files.pr_diff | validators/contents/pr_diff_content_clean_pass, validators/contents/pr_diff_content_matches_exclude_fail | 
contents#files.ignore | validators/contents/ignore_option_skips_file_pass, validators/contents/default_ignore_skips_mergeable_yml_fail | 
contents#must_include | docs/validators/contents/must_include_pass, docs/validators/contents/must_include_fail | 
contents#must_exclude | validators/contents/pr_diff_content_clean_pass, validators/contents/pr_diff_content_matches_exclude_fail | 
contents#begins_with | docs/validators/contents/begins_with_pass, docs/validators/contents/begins_with_fail | 
contents#ends_with | docs/validators/contents/ends_with_pass, docs/validators/contents/ends_with_fail | 
contents#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*. Static comparison with supportedEvents in lib/validators/contents.js: matches. Only the generic supportedEvents mechanism is exercised at run time
dependent#files | validators/dependent/files_all_modified_pass, validators/dependent/files_custom_message_fail, validators/dependent/files_default_description_fail, validators/dependent/files_none_modified_pass, validators/dependent/files_one_added_one_modified_pass, validators/dependent/files_only_one_added_fail, validators/dependent/files_only_some_modified_fail | 
dependent#files.message | validators/dependent/files_custom_message_fail, validators/dependent/files_default_description_fail, docs/validators/dependent/example | 
dependent#example | docs/validators/dependent/example | 
dependent#changed-option | docs/validators/dependent/changed_example, docs/validators/dependent/changed_example_fixed_indentation, validators/dependent/changed_file_all_dependents_present_pass, validators/dependent/changed_file_dependent_missing_fail, validators/dependent/changed_file_one_dependent_present_pass, validators/dependent/changed_file_option_missing_error, validators/dependent/changed_glob_nested_with_dependent_pass, validators/dependent/changed_glob_nested_without_dependent_fail, validators/dependent/changed_glob_without_dependent_fail, validators/dependent/changed_required_alias_no_change_pass | BUG-035: the example is invalid YAML
dependent#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*. Static comparison with supportedEvents in lib/validators/dependent.js: matches. Only the generic supportedEvents mechanism is exercised at run time
description#example | docs/validators/description/example | verbatim, with Jira
description#and-or | docs/validators/description/and_or | 
description#nested-and-or | docs/validators/description/nested_and_or | 
description#no_empty | validators/description/no_empty_body_absent_fail, validators/description/no_empty_empty_string_fail, validators/description/no_empty_pass, validators/description/no_empty_pass_listed_with_failing_must_include | 
description#must_include | validators/description/must_include_fail_message, validators/description/must_include_pass | 
description#must_exclude | validators/description/must_exclude_fail_message, validators/description/must_exclude_pass | 
description#regex_flag | docs/validators/description/regex_flag_none_case_sensitive_fail | 
description#begins_with | docs/validators/description/begins_with_pass, docs/validators/description/begins_with_fail | 
description#ends_with | docs/validators/description/ends_with_pass, docs/validators/description/ends_with_fail | BUG-037 describes how ends_with compares
description#jira | docs/validators/description/example, docs/validators/description/jira_ticket_not_found_fail, validators/jira/find_issue_error_fail, validators/jira/host_with_port_unreachable_fail, validators/jira/regex_missing_error, validators/jira/regex_no_match_fail, validators/jira/ticket_found_pass, validators/jira/ticket_not_found_fail | 
description#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*, issues.*, issue_comment.*. Static comparison with supportedEvents in lib/validators/description.js: matches. Only the generic supportedEvents mechanism is exercised at run time
headRef#example | docs/validators/headRef/example | verbatim, with Jira
headRef#simple-example | docs/validators/headRef/simple_example | 
headRef#must_include | validators/headRef/include_message_fail, validators/headRef/include_message_feat_wip_fail | 
headRef#must_exclude | validators/headRef/exclude_feat_wip_fail, validators/headRef/exclude_wip_upper_fail | 
headRef#regex_flag | docs/validators/headRef/regex_flag_none_case_sensitive_fail | 
headRef#jira | docs/validators/headRef/example, docs/validators/headRef/jira_ticket_not_found_fail | 
headRef#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*. Static comparison with supportedEvents in lib/validators/headRef.js: matches. Only the generic supportedEvents mechanism is exercised at run time
label#example | docs/validators/label/example | verbatim, with Jira
label#and-or | docs/validators/label/and_or | 
label#nested-and-or | docs/validators/label/nested_and_or | 
label#no_empty | validators/options/no_empty_disabled_empty_title, validators/options/no_empty_disabled_pass, validators/options/no_empty_empty_array_fail, validators/options/no_empty_empty_string_fail, validators/options/no_empty_enabled_array_pass, validators/options/no_empty_enabled_missing, validators/options/no_empty_enabled_string_pass, validators/options/no_empty_label_number_element | generic option-processor scenarios (validators/options/*), which run the option on title, label or milestone inputs
label#must_include | validators/label/complex_missing_language_fail, validators/label/complex_missing_release_note_fail, validators/label/complex_release_note_no_pass, validators/label/complex_special_characters_pass, validators/label/complex_yes_and_language_pass, validators/label/include_456_multiple_fail, validators/label/include_456_multiple_pass, validators/label/include_abc_fail, validators/label/include_abc_pass, validators/label/include_single_label_fail, validators/label/include_single_label_pass | 
label#must_exclude | validators/label/exclude_description_fail, validators/label/exclude_wip_fail, validators/label/exclude_wip_pass, validators/label/exclude_xyz_fail, validators/label/exclude_xyz_pass | 
label#regex_flag | validators/options/must_exclude_regex_flag_none, validators/options/must_include_regex_flag_none | generic option-processor scenarios (validators/options/*), which run the option on title, label or milestone inputs
label#begins_with | validators/options/begins_with_array_input_pass, validators/options/begins_with_array_match_first, validators/options/begins_with_array_match_none, validators/options/begins_with_array_match_second, validators/options/begins_with_match_missing, validators/options/begins_with_string_fail, validators/options/begins_with_string_pass | generic option-processor scenarios (validators/options/*), which run the option on title, label or milestone inputs
label#ends_with | validators/label/ends_with_fail, validators/label/ends_with_pass | 
label#jira | docs/validators/label/example, docs/validators/label/jira_ticket_not_found_fail | 
label#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*, issues.*, issue_comment.*. Static comparison with supportedEvents in lib/validators/label.js: matches. Only the generic supportedEvents mechanism is exercised at run time
lastComment#example | docs/validators/lastComment/example | verbatim; its @author is both in one_of and in none_of
lastComment#simple-example | docs/validators/lastComment/simple_example | 
lastComment#complex-example | docs/validators/lastComment/complex_example | 
lastComment#must_include | validators/lastComment/must_include_last_comment_pass, validators/lastComment/must_include_not_last_comment_fail | 
lastComment#must_exclude | validators/lastComment/description_must_exclude_fail, validators/lastComment/description_must_exclude_pass, validators/lastComment/must_exclude_last_comment_match_fail, validators/lastComment/must_exclude_last_of_three_fail, validators/lastComment/must_exclude_not_last_comment_pass, validators/lastComment/must_exclude_other_comments_pass | 
lastComment#regex_flag | docs/validators/lastComment/regex_flag_none_case_sensitive_fail, docs/validators/lastComment/regex_flag_default_ignores_case_pass | 
lastComment#comment_author.one_of | validators/lastComment/one_of_at_author_comment_by_author_fail, validators/lastComment/one_of_at_author_last_comment_by_other_pass | 
lastComment#comment_author.none_of | validators/lastComment/none_of_at_author_excluded_pass, validators/lastComment/none_of_at_author_other_commenter_fail, validators/lastComment/none_of_excluded_author_pass, validators/lastComment/none_of_excluded_bot_pass, validators/lastComment/none_of_no_match_pass, validators/lastComment/none_of_other_author_fail | BUG-009: the option disappears from the Settings line
lastComment#comment_author.no_bots | validators/lastComment/no_bots_false_excluded_bot_pass, validators/lastComment/no_bots_false_human_comment_fail, validators/lastComment/no_bots_false_no_match_pass, validators/lastComment/no_bots_false_other_bot_fail, validators/lastComment/no_bots_true_bot_comment_pass, validators/lastComment/no_bots_true_human_comment_fail, validators/lastComment/no_bots_true_no_match_pass | 
lastComment#edited-comment | validators/lastComment/issue_comment_edited_single_comment_pass | an edited comment is validated on its own
lastComment#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass, docs/validators/lastComment/issue_comment_deleted_skipped, validators/lastComment/issue_comment_edited_single_comment_pass | pull_request.*, pull_request_review.*, issues.*, issue_comment.*. Static comparison with supportedEvents in lib/validators/lastComment.js: differs, the code has issue_comment.created and issue_comment.edited instead of issue_comment.* (BUG-041)
milestone#example | docs/validators/milestone/example | verbatim, with Jira; BUG-037 (ends_with)
milestone#and-or | docs/validators/milestone/and_or | 
milestone#nested-and-or | docs/validators/milestone/nested_and_or | 
milestone#no_empty | docs/validators/milestone/no_empty_without_milestone_fail, validators/milestone/null_milestone_fail | 
milestone#must_include | validators/milestone/different_milestone_fail, validators/milestone/deep_closes_issue_pass | 
milestone#must_exclude | docs/validators/milestone/example | 
milestone#regex_flag | docs/validators/milestone/regex_flag_none_case_sensitive_fail | 
milestone#begins_with | docs/validators/milestone/begins_with_pass, docs/validators/milestone/example | 
milestone#ends_with | docs/validators/milestone/ends_with_pass, docs/validators/milestone/example | BUG-037
milestone#jira | docs/validators/milestone/example, docs/validators/milestone/jira_ticket_not_found_fail | 
milestone#note-closing-keyword | validators/milestone/deep_closes_issue_other_milestone_fail, validators/milestone/deep_closes_issue_pass | 
milestone#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*, issues.*. Static comparison with supportedEvents in lib/validators/milestone.js: matches. Only the generic supportedEvents mechanism is exercised at run time
project#example | docs/validators/project/example | 
project#must_include | validators/project/pr_in_project_pass, validators/project/pr_not_in_project_fail | 
project#must_include.message | docs/validators/project/must_include_message_fail | BUG-040
project#note-closing-keyword | validators/project/closed_issue_in_project_pass | 
project#supported-events-issues | validators/project/issues_event_internal_error | BUG-023
project#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*, issues.*. Static comparison with supportedEvents in lib/validators/project.js: matches. Only the generic supportedEvents mechanism is exercised at run time
size#example | docs/validators/size/example | 
size#lines.total | validators/size/above_count_fail, validators/size/equal_count_pass, validators/size/partial_fail | 
size#lines.additions-deletions | validators/size/above_count_fail, docs/validators/size/example | 
size#max-alias | docs/validators/size/max_alias_example, validators/size/max_alias_fail, validators/size/max_and_total_error | 
size#match-and-ignore | docs/validators/size/match_ignore_example, validators/size/empty_ignore_fail, validators/size/empty_ignore_pass, validators/size/ignore_file_pass, validators/size/ignore_glob_basename_pattern_pass, validators/size/ignore_glob_directories_pass, validators/size/match_glob_pass | in the example the match entry src equals no file path, so the 600 lines of src/big.js are not counted and the validator passes; BUG-042
size#ignore_comments | validators/size/ignore_comments_diff_url_not_found_pass, validators/size/ignore_comments_js_block_pass, validators/size/ignore_comments_js_comments_only_pass, validators/size/ignore_comments_js_non_comment_line_fail, validators/size/ignore_comments_js_single_line_pass, validators/size/ignore_comments_py_comments_only_pass, validators/size/ignore_comments_py_header_mismatch_fail, validators/size/ignore_comments_unsupported_extension_fail | BUG-002 (diff_url without authentication); only .js and .py are supported (ignore_comments_unsupported_extension_fail)
size#deleted-files-excluded | validators/size/above_count_fail | the removed file in that scenario has 500 deletions and is not counted
size#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*. Static comparison with supportedEvents in lib/validators/size.js: matches. Only the generic supportedEvents mechanism is exercised at run time
stale#example | docs/validators/stale/example, docs/validators/stale/example_type_as_array | BUG-036: type as written is not a list
stale#days | validators/stale/both_types_no_type_query_pass, validators/stale/no_type_or_label_set_pass, validators/stale/type_issues_only_pass, validators/stale/type_pull_request_only_pass | 
stale#type | validators/stale/both_types_no_type_query_pass, validators/stale/type_issues_only_pass, validators/stale/type_pull_request_only_pass, validators/stale/unsupported_types_ignored_pass | 
stale#ignore_drafts-milestones-projects | validators/stale/metadata_drafts_false_milestones_false_projects_false_pass, validators/stale/metadata_drafts_false_milestones_false_projects_true_pass, validators/stale/metadata_drafts_false_milestones_true_projects_false_pass, validators/stale/metadata_drafts_false_milestones_true_projects_true_pass, validators/stale/metadata_drafts_true_milestones_false_projects_false_pass, validators/stale/metadata_drafts_true_milestones_false_projects_true_pass, validators/stale/metadata_drafts_true_milestones_true_projects_false_pass, validators/stale/metadata_drafts_true_milestones_true_projects_true_pass | 
stale#label.match-ignore | validators/stale/label_ignore_pass, validators/stale/label_match_and_ignore_pass, validators/stale/label_match_pass | 
stale#time_constraint | validators/stale/days_of_week_option_pass, validators/stale/hours_between_option_pass, validators/stale/time_zone_option_pass | the example combines all three with time zone America/Los_Angeles
stale#schedule-event | validators/stale/both_types_no_type_query_pass, validators/stale/days_of_week_option_pass, validators/stale/hours_between_option_pass, validators/stale/label_ignore_pass, validators/stale/label_match_and_ignore_pass, validators/stale/label_match_pass | runs only on schedule.repository; more in scheduler/*. Static comparison with supportedEvents in lib/validators/stale.js: matches (schedule.repository)
title#example | docs/validators/title/example | verbatim, with Jira
title#and-or | docs/validators/title/and_or | 
title#nested-and-or | docs/validators/title/nested_and_or | 
title#no_empty | validators/options/no_empty_disabled_empty_title, validators/options/no_empty_disabled_pass, validators/options/no_empty_enabled_array_pass, validators/options/no_empty_enabled_missing, validators/options/no_empty_enabled_string_pass, validators/options/no_empty_title_absent_fail, validators/options/no_empty_title_number_error | generic option-processor scenarios (validators/options/*), which run the option on title, label or milestone inputs
title#must_include | validators/title/include_default_message_fail, validators/title/include_exclude_feat_pass, validators/title/include_exclude_wip_fail, validators/title/include_message_fail, validators/title/include_message_feat_wip_fail | 
title#must_exclude | validators/title/exclude_feat_wip_fail, validators/title/exclude_wip_upper_fail | 
title#regex_flag | docs/validators/title/regex_flag_none_case_sensitive_fail, docs/validators/title/regex_flag_default_ignores_case_pass | 
title#begins_with | validators/title/begins_with_array_fail, validators/title/begins_with_array_first_pass, validators/title/begins_with_array_second_pass, validators/title/begins_with_string_fail, validators/title/begins_with_string_pass | 
title#ends_with | validators/title/ends_with_array_fail, validators/title/ends_with_array_first_pass, validators/title/ends_with_array_second_pass, validators/title/ends_with_string_fail, validators/title/ends_with_string_pass, docs/validators/title/ends_with_repeated_text, docs/validators/title/ends_with_match_longer_than_title | BUG-037
title#jira | docs/validators/title/example, validators/jira/find_issue_error_fail, validators/jira/host_with_port_unreachable_fail, validators/jira/regex_missing_error, validators/jira/regex_no_match_fail, validators/jira/ticket_found_pass, validators/jira/ticket_not_found_fail | 
title#supported-events | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass | pull_request.*, pull_request_review.*, issues.*, issue_comment.*. Static comparison with supportedEvents in lib/validators/title.js: matches. Only the generic supportedEvents mechanism is exercised at run time

# Option and operator documentation coverage

Maps the pages of `reference/mergeable/docs/options/*.rst` (10 pages) and `reference/mergeable/docs/operators/*.rst` (3 pages) to scenarios; same row format and rules as above. Scenarios under `docs/options/<page>/` and `docs/operators/<page>/` are written for this map. The option pages show fragments, so the example scenarios wrap the fragment verbatim in the smallest complete configuration (a rule on `pull_request.edited` with the validator or filter named by the fragment); the operator examples are verbatim blocks of a rule. The `supported-validators` rows are static comparisons with the `supportedSettings` of the classes in `lib/validators` and `lib/filters`, backed by the scenarios named. Where the recorded JS behaviour differs from the page, the golden keeps the JS behaviour and the row names the BUGS.md entry (kind doc-mismatch, BUG-043 to BUG-051).

begins_with#example | docs/options/begins_with/example_fail | verbatim; the milestone title does not begin with the match, the configured message is shown
begins_with#match | validators/options/begins_with_array_input_pass, validators/options/begins_with_array_match_first, validators/options/begins_with_array_match_none, validators/options/begins_with_array_match_second, validators/options/begins_with_match_missing, validators/options/begins_with_string_fail, validators/options/begins_with_string_pass | string and array match; a missing match is an error
begins_with#message | docs/options/begins_with/example_fail, validators/options/begins_with_string_fail | custom message; default `<input> must begins with "<match>"` as documented (the JS wording is also ungrammatical)
begins_with#supported-validators | validators/title/begins_with_string_pass, docs/validators/changeset/begins_with_pass, docs/validators/contents/begins_with_pass, docs/validators/description/begins_with_pass, docs/validators/milestone/begins_with_pass | static comparison: changeset, contents, description, label, milestone, title support the option; the page writes `content` for the validator `contents` (BUG-051)
ends_with#example | docs/options/ends_with/example_fail | verbatim; the milestone title does not end with the match, the configured message is shown
ends_with#match | validators/options/ends_with_array_input_pass, validators/options/ends_with_array_match_first, validators/options/ends_with_array_match_none, validators/options/ends_with_array_match_second, validators/options/ends_with_match_missing, validators/options/ends_with_single_label_pass, validators/options/ends_with_string_fail, validators/options/ends_with_string_pass | string and array match; a missing match is an error; BUG-037 (first occurrence is compared)
ends_with#message | docs/options/ends_with/example_fail, validators/options/ends_with_string_fail | custom message; BUG-050 (the default is `<input> must end with "<match>"`, the page writes "must ends with")
ends_with#supported-validators | validators/title/ends_with_string_pass, docs/validators/contents/ends_with_pass, docs/validators/description/ends_with_pass, docs/validators/milestone/ends_with_pass | static comparison as for begins_with (BUG-051: `content`)
boolean#example | docs/options/boolean/example | verbatim inside a filter (the page shows the payload filter); draft is false, so the filter passes and the validator runs
boolean#match | filters/payload/boolean_array_input_error, filters/payload/boolean_draft_false_pass, filters/payload/boolean_draft_true_match_fail, filters/payload/boolean_draft_true_pass, filters/payload/boolean_false_match_string_true_fail, filters/payload/boolean_string_false_pass, filters/payload/boolean_string_true_pass | JS test boolean.test.js; true, false, string values and an array input
boolean#message | filters/payload/boolean_draft_true_match_fail | not observable: a failed filter produces no check run, so neither the configured nor the default message is posted
boolean#supported-filters | filters/payload/boolean_draft_false_pass | static comparison: the boolean option is a payload filter option (lib/filters/options_processor/options/boolean.js); validators do not support it
jira#note-self-hosted | not observable | not observable: the page says the option works in the self-hosted version only; the JS code has no such switch
jira#env-JIRA_USERNAME-PASSWORD | validators/jira/ticket_found_pass, docs/options/jira/example_fixed_indentation | the Basic authorization header of the recorded Jira request carries the credentials
jira#env-JIRA_HOST | validators/jira/host_with_port_unreachable_fail | the harness sets JIRA_HOST=relay for every scenario; BUG-010 (no port in the host)
jira#env-JIRA_PROTOCOL | validators/jira/ticket_found_pass | partial, not covered: not observable with the harness's plain-HTTP Jira fake (default https); the harness sets http
jira#env-JIRA_VERSION | validators/jira/ticket_found_pass, docs/options/jira/version_3_pass | default 2 and an override to 3 in the request path
jira#env-JIRA_STRICT_SSL | not observable | partial, not covered: not observable with the harness's plain-HTTP Jira fake (strictSSL); BUG-020
jira#example | docs/options/jira/example, docs/options/jira/example_fixed_indentation | verbatim example (BUG-047: invalid YAML, cancelled "Invalid Configuration") and the example with fixed indentation
jira#regex | validators/jira/regex_no_match_fail, validators/jira/regex_missing_error, validators/jira/ticket_found_pass, validators/jira/ticket_not_found_fail, validators/jira/find_issue_error_fail | 
jira#message | docs/options/jira/example_fixed_indentation, validators/jira/regex_no_match_fail | custom message; BUG-048 (the default message is not the documented one)
jira#regex_flag | docs/options/jira/example_fixed_indentation, validators/jira/ticket_found_pass | `none` in the example, default `i` in ticket_found_pass
jira#supported-validators | docs/validators/headRef/jira_ticket_not_found_fail, docs/validators/description/jira_ticket_not_found_fail, docs/validators/label/jira_ticket_not_found_fail, docs/validators/milestone/jira_ticket_not_found_fail, docs/validators/title/example, docs/validators/commit/jira_option_ignored_pass | static comparison: commit, description, headRef, label, milestone and title declare `jira`; commit never evaluates it (BUG-038)
max#example | docs/options/max/example_fail | verbatim; three assignees, the configured message is shown
max#count | validators/options/max_array_below, validators/options/max_array_exact, validators/options/max_array_over, validators/options/max_count_missing, validators/options/max_input_type_invalid | arrays below, at and over the count; a missing count and an invalid input type are errors
max#message | docs/options/max/example_fail, validators/options/max_array_over | custom message; default `<input> count is more than "<count>"` as documented
max#supported-validators | docs/options/max/example_fail, docs/validators/changeset/max_fail, validators/options/max_array_over | static comparison: approvals, assignee, changeset and label declare max, as listed
min#example | docs/options/min/example_fail, docs/options/min/example_exact_count_pass | verbatim with one assignee (fails with the configured message) and with two (passes: BUG-043, the comment says "more than 2")
min#count | validators/options/min_count_missing, validators/options/min_fail, validators/options/min_pass | 
min#message | docs/options/min/example_fail, validators/options/min_fail | custom message; default `<input> count is less than "<count>"` as documented
min#supported-validators | docs/options/min/example_fail, docs/validators/changeset/min_fail, docs/options/min/size_unsupported | static comparison: approvals, assignee, changeset, label declare min; the page also lists size, which rejects it (BUG-044)
must_exclude#example-single | docs/options/must_exclude/example_single_fail, docs/validators/headRef/simple_example | verbatim; head branch feature/login matches the excluded regex
must_exclude#example-array | docs/options/must_exclude/example_array_fail, validators/options/must_exclude_regex_array_fail, validators/options/must_exclude_regex_array_pass | verbatim; test3 matches the third regex of the array
must_exclude#regex | validators/options/must_exclude_all_fail, validators/options/must_exclude_all_pass, validators/options/must_exclude_fail, validators/options/must_exclude_pass, validators/options/must_exclude_regex_array_fail, validators/options/must_exclude_regex_array_pass, validators/options/must_exclude_regex_flag_none, validators/options/must_exclude_regex_missing | 
must_exclude#message | docs/options/must_exclude/example_single_fail, validators/title/exclude_feat_wip_fail | custom message; BUG-050 (the default is `<input> does not exclude "<regex>"`, the page writes "does not include")
must_exclude#regex_flag | validators/options/must_exclude_regex_flag_none, docs/validators/title/regex_flag_none_case_sensitive_fail | default `i`, `none` disables it
must_exclude#supported-validators | validators/title/exclude_feat_wip_fail, docs/validators/headRef/simple_example, validators/options/must_exclude_fail | static comparison: author, baseRef, headRef, changeset, contents, description, label, lastComment, milestone and title declare must_exclude (the page writes `content`, BUG-051)
must_include#example-single | docs/options/must_include/example_single_fail, docs/validators/headRef/simple_example | verbatim; test3 does not match
must_include#example-array | docs/options/must_include/example_array_pass, validators/options/must_include_regex_array_fail_message, validators/options/must_include_regex_array_pass | verbatim; the head branch hotfix-2 matches the second regex
must_include#regex | validators/options/must_include_all_fail, validators/options/must_include_all_pass, validators/options/must_include_fail_message, validators/options/must_include_pass, validators/options/must_include_regex_array_fail_message, validators/options/must_include_regex_array_pass, validators/options/must_include_regex_flag_none, validators/options/must_include_regex_missing | 
must_include#message | docs/options/must_include/example_single_fail, validators/title/include_default_message_fail | custom message; default `<input> does not include "<regex>"` as documented
must_include#regex_flag | validators/options/must_include_regex_flag_none, docs/validators/title/regex_flag_none_case_sensitive_fail, docs/validators/title/regex_flag_default_ignores_case_pass | 
must_include#supported-validators | validators/title/include_default_message_fail, docs/validators/headRef/simple_example, validators/project/pr_in_project_pass, docs/validators/contents/must_include_pass, docs/options/must_include/commit_unsupported | static comparison: author, baseRef, headRef, changeset, contents, description, label, lastComment, milestone, project and title declare must_include; the page also lists commit, which rejects it (BUG-044)
no_empty#example | docs/options/no_empty/example, docs/options/no_empty/enabled_true_empty_description_fail | verbatim (disabled, empty description passes) and with `enabled: true` (custom message shown)
no_empty#enabled | validators/options/no_empty_disabled_empty_title, validators/options/no_empty_disabled_pass, validators/options/no_empty_empty_array_fail, validators/options/no_empty_empty_string_fail, validators/options/no_empty_enabled_array_pass, validators/options/no_empty_enabled_missing, validators/options/no_empty_enabled_string_pass, validators/options/no_empty_label_number_element, validators/options/no_empty_title_absent_fail, validators/options/no_empty_title_number_error | 
no_empty#message | docs/options/no_empty/enabled_true_empty_description_fail, validators/options/no_empty_empty_string_fail | custom message; default `The <input> can't be empty` as documented
no_empty#supported-validators | validators/options/no_empty_empty_array_fail, docs/validators/changeset/no_empty_without_files_fail, docs/validators/milestone/no_empty_without_milestone_fail, validators/options/no_empty_label_number_element | static comparison: changeset, description, label, milestone and title declare no_empty, as listed
required#example | docs/options/required/example | verbatim; user1 approved, user2 required but absent; BUG-039 (message not used)
required#reviewers | validators/approvals/required_latest_review_used_fail, validators/approvals/required_missing_reviewer_fail, validators/approvals/required_more_than_30_reviews_pass, validators/approvals/required_pass | 
required#owners | validators/approvals/owners_team_only_owner, validators/approvals/required_owners_and_reviewers_fail, validators/approvals/required_owners_disabled_no_codeowners_request, validators/approvals/required_owners_no_owner_of_files_fail, validators/approvals/required_owners_only_approved_pass, validators/approvals/required_owners_only_fail | 
required#assignees | validators/approvals/required_assignees_false_pass, validators/approvals/required_assignees_true_approved_pass, validators/approvals/required_assignees_true_fail, validators/approvals/required_assignees_unspecified_pass, validators/approvals/required_assignees_with_reviewers_fail, validators/approvals/required_assignees_with_reviewers_pass | 
required#requested_reviewers | validators/approvals/required_requested_reviewers_fail, validators/approvals/required_requested_reviewers_pass | 
required#message | docs/options/required/example, docs/validators/approval/required_message_fail | BUG-039 (message not used); BUG-049 (the default message is `approvals: <names> required`, not the documented one)
required#supported-validators | validators/options/required_pass, validators/approvals/required_pass | static comparison: only approvals declares required, as listed
and#example | docs/operators/and/example, docs/operators/and/example_options_as_objects, docs/operators/and/example_string_validator_options | verbatim example (BUG-045: string option values are rejected, cancelled "Invalid Filters") and the same example with option objects; the string_validator_options variant (filter in object form, validators verbatim) ends in an internal error
and#nested | docs/operators/and/nested_example, docs/operators/and/nested_example_options_as_objects | verbatim nested example (BUG-045) and the same example with option objects
and#validate | validators/and/all_tasks_pass, validators/and/nested_or_one_fails_fail, validators/and/nested_sub_validator_error_error, validators/and/second_task_passes_first_fails_fail, validators/and/subtask_fails_fail, validators/and/unsupported_validator_error, validators/and/validate_empty_error, validators/and/validate_missing_error, validators/and/validate_not_array_error | validator behaviour of the operator
and#filter | filters/and/all_tasks_pass, filters/and/filter_empty_error, filters/and/filter_missing_error, filters/and/filter_not_array_error, filters/and/nested_or_fail, filters/and/second_task_passes_first_fails_fail, filters/and/sub_filter_error, filters/and/subtask_fails_fail, filters/and/unsupported_class_error | filter behaviour of the operator
or#example | docs/operators/or/example, docs/operators/or/example_options_as_objects | verbatim example (BUG-045: string option values are rejected, cancelled "Invalid Filters") and the same example with option objects
or#nested | docs/operators/or/nested_example, docs/operators/or/nested_example_options_as_objects | verbatim nested example (BUG-045) and the same example with option objects
or#validate | validators/or/first_task_passes_second_fails_pass, validators/or/nested_or_pass, validators/or/nested_sub_validator_error_error, validators/or/second_task_passes_first_fails_pass, validators/or/subtask_fails_fail, validators/or/unsupported_validator_error, validators/or/validate_empty_error, validators/or/validate_missing_error, validators/or/validate_not_array_error | validator behaviour of the operator
or#filter | filters/or/filter_empty_error, filters/or/filter_missing_error, filters/or/filter_not_array_error, filters/or/first_task_passes_pass, filters/or/nested_or_pass, filters/or/second_task_passes_pass, filters/or/sub_filter_error, filters/or/subtask_fails_fail, filters/or/unsupported_class_error | filter behaviour of the operator
not#example | docs/operators/not/example, docs/operators/not/example_options_as_objects | verbatim example (BUG-045: string option values are rejected, cancelled "Invalid Filters"); the object-option variant shows BUG-046 (two items)
not#nested | docs/operators/not/nested_example, docs/operators/not/nested_example_options_as_objects | verbatim nested example (BUG-045); the object-option variant shows BUG-046
not#validate | validators/not/nested_sub_validator_error_error, validators/not/nested_sub_validator_error_two_items_error, validators/not/subtask_fails_pass, validators/not/subtask_passes_fail, validators/not/two_items_error, validators/not/unsupported_validator_error, validators/not/validate_empty_error, validators/not/validate_missing_error, validators/not/validate_not_array_error | validator behaviour of the operator
not#filter | filters/not/filter_empty_error, filters/not/filter_missing_error, filters/not/filter_not_array_error, filters/not/sub_filter_error, filters/not/subtask_fails_pass, filters/not/subtask_passes_fail, filters/not/two_filters_error, filters/not/unsupported_class_error | filter behaviour of the operator

# Action and filter documentation coverage

Maps the pages of `reference/mergeable/docs/actions/*.rst` (7 pages) and `reference/mergeable/docs/filters/*.rst` (4 pages) to scenarios; same row format and rules as above. Scenarios under `docs/actions/<page>/` and `docs/filters/<page>/` are written for this map. The action examples run verbatim as the pass, fail or error action of a rule on `pull_request.edited` with a title validator that passes, fails or errors; the filter examples run verbatim as the filter of such a rule (a failing filter skips the rule, so the scenario shows no check run). Delivery patches only set the author, base branch, labels or sender the example needs. A scenario whose note says "the example with ..." changes the named values and keeps the rest verbatim. The `supported-events` rows are static comparisons of the page lists with `supportedEvents` of the classes in `lib/actions` and `lib/filters` (all eleven match, compared by script), backed by the scenarios named. The doc/JS disagreements found are BUG-052 to BUG-054 (kind doc-mismatch); the `checks#note-rerun` row is BUG-017, already recorded as a behaviour entry.

assign#example | docs/actions/assign/example, actions/assign/assignees_added_pass | verbatim; shine2lay is the author and is not checked, jusx is checked (GET assignees) and the three names are added with one POST
assign#assignees | docs/actions/assign/example, actions/assign/only_authorized_assignees_pass, actions/assign/no_authorized_assignees_pass, actions/assign/check_user_special_characters_encoded | users that cannot be assigned are dropped (not documented)
assign#annotations | actions/assign/annotations_author_sender_bot_pass, docs/actions/assign/example | @author, @sender and @bot
assign#array-only | docs/actions/assign/string_assignees | a string value ends in the action-error comment (runtime text masked), as the page says only an array is accepted
assign#supported-events | actions/assign/empty_assignees_pull_request_pass, actions/assign/empty_assignees_issues_pass, actions/assign/empty_assignees_issue_comment_pass | pull_request.*, issues.*, issue_comment.*. Static comparison with supportedEvents in lib/actions/assign.js: matches
checks#example-pass | docs/actions/checks/example_pass, actions/checks/payload_title_summary_no_text_pass | verbatim pass example; the conclusion is success
checks#example-fail | docs/actions/checks/example_fail, actions/checks/fail_payload_text_metadata_fail | verbatim fail example with a failing title validator; conclusion failure, the template output shows the validator details and the metadata comment
checks#example-error | docs/actions/checks/example_error | verbatim error example with an erroring validator; conclusion action_required. BUG-054 (the double-quoted text folds the template into a single line)
checks#status | docs/actions/checks/example_pass, docs/actions/checks/example_fail, docs/actions/checks/example_error, docs/actions/checks/status_neutral | success, failure, action_required and neutral are recorded (the value becomes the conclusion). Partial, not covered: cancelled and timed_out take the same pass-through code path
checks#payload | actions/checks/payload_title_summary_no_text_pass, actions/checks/fail_payload_text_metadata_fail, actions/checks/special_annotations_replaced_pass, actions/checks/format_date_without_argument_uses_now_pass, actions/checks/named_rule_check_run_name_pass, actions/checks/named_rule_fail_text_check_run_name_fail, actions/checks/state_in_progress_no_conclusion_fail | title, summary and text with template helpers; `state` is an option the page does not document
checks#note-default-logic | actions/checks/default_checks_created_and_completed_pass, flex/two_whens_same_events_different_actions_fail, flex/empty_validate_pass_action_comment_pass, flex/one_when_custom_checks_on_both_outcomes_pass, docs/actions/checks/pass_only_error_gets_default_checks | rule 1: no action at all gives the default checks; rule 2: only other actions give no check run; rule 3: checks in one outcome gives every outcome the default checks (the error case with checks only in pass)
checks#note-required-fields | docs/actions/checks/payload_text_only_defaults, actions/checks/payload_title_summary_no_text_pass | a payload with only text and no status gets the default title, summary and status success
checks#note-rerun | interceptors/push/config_modified_does_not_list_pull_requests_runs_nothing, configuration/cache/config_cache_push_adding_config_refetches_fail | BUG-017: the Push interceptor fails, so the re-run on a config change never happens (the behaviour entry already covers the page statement; no second entry)
checks#supported-events | actions/action/checks_listed_action_supported_pass, actions/checks/completed_pull_request_pass, actions/checks/completed_pull_request_review_pass, actions/checks/completed_issue_comment_pass, docs/actions/checks/pull_request_closed_unsupported | 25 listed events. Static comparison with supportedEvents in lib/actions/checks.js: matches. pull_request.closed creates no check run, as the page says
close#example | actions/close/pull_request_closed_pass | the config of this scenario holds `- do: close` verbatim
close#supported-events | actions/close/pull_request_closed_pass, actions/close/issues_event_closed_pass, actions/close/issue_comment_event_closed_pass, actions/close/schedule_event_closed_pass, actions/close/schedule_three_issues_closed_pass | schedule.repository, pull_request.*, issues.*, issue_comment.*. Static comparison with supportedEvents in lib/actions/close.js: matches
comment#example | docs/actions/comment/example, actions/comment/pull_request_event_creates_comment_pass | verbatim; BUG-052 (the "# ..." remarks are posted and the `>` scalar folds the list into one line)
comment#annotations | docs/actions/comment/example, actions/comment/special_annotations_replaced_pass, actions/annotations/at_start_of_text_replaced, actions/annotations/at_end_of_text_replaced, actions/annotations/inside_word_replaced, actions/annotations/double_at_prefix_kept, actions/annotations/escaped_annotation_kept, actions/annotations/no_annotation_unchanged | @author, @sender, @bot, @repository, @action and the template variables {{formatDate}}, {{formatDate created_at}}, {{title}}, {{body}}
comment#leave_old_comment | docs/actions/comment/example, actions/comment/leave_old_comment_keeps_bot_comments_pass, actions/comment/old_bot_comment_deleted_pass, actions/comment/old_bot_comment_lowercase_login_deleted_pass | true leaves old comments; the default deletes them
comment#supported-events | actions/comment/pull_request_event_creates_comment_pass, actions/comment/issues_event_creates_comment_pass, actions/comment/issue_comment_event_creates_comment_pass, actions/comment/schedule_event_creates_comment_pass, actions/action/comment_pull_request_review_unsupported_pass | schedule.repository, pull_request.*, issues.*, issue_comment.*. Static comparison with supportedEvents in lib/actions/comment.js: matches
labels#add | docs/actions/labels/add_example, actions/labels/add_appends_to_existing_pass | verbatim; existing labels are kept
labels#delete | docs/actions/labels/delete_example, actions/labels/delete_removes_from_existing_pass, actions/labels/special_characters_in_names_pass | verbatim
labels#replace | docs/actions/labels/replace_example, actions/labels/replace_replaces_existing_pass | verbatim
labels#combination | docs/actions/labels/combination_example, actions/labels/replace_add_delete_order_pass, actions/labels/single_value_settings_pass | verbatim; the PUT body is the page result. replace, add, delete order regardless of the order in the file
labels#warning-multiple-actions | docs/actions/labels/two_label_actions_run_sequentially | partial: the two actions run one after the other, each with its own GET and PUT; the static GET stub cannot show whether the second action sees the first's label, so the warning is only partly covered
labels#labels-mode-add | docs/actions/labels/mode_add_example, actions/labels/labels_default_mode_add_pass, actions/labels/labels_array_mode_add_pass, docs/actions/labels/labels_string_with_mode_add | verbatim; default mode add. The page says only arrays are accepted: a string is forwarded unchanged (labels: Triage in the body), not rejected: BUG-053. The outcome against real GitHub (likely 422, which in the mode form would hit the BUG-012 unawaited-write crash) is not shown because the fake accepts the request
labels#labels-mode-replace | docs/actions/labels/mode_replace_example, actions/labels/labels_mode_replace_pass | verbatim
labels#labels-mode-delete | docs/actions/labels/mode_delete_glob_example, actions/labels/labels_mode_delete_glob_pass | verbatim; glob patterns (minimatch)
labels#mode-unknown | actions/labels/mode_unknown_fail | not documented: an unknown mode is an error
labels#supported-events | actions/labels/add_appends_to_existing_pass, actions/labels/add_issues_event_pass, actions/labels/add_issue_comment_event_pass, actions/labels/schedule_event_add_pass, actions/labels/schedule_issues_labeled_pass | schedule.repository, pull_request.*, issues.*, issue_comment.*. Static comparison with supportedEvents in lib/actions/labels.js: matches
merge#example | docs/actions/merge/example, actions/merge/commit_title_and_message_templated_pass, actions/merge/commit_message_not_html_escaped_pass | verbatim; commit_title and commit_message are rendered from the fetched pull request, triple braces do not escape html
merge#merge_method | actions/merge/pull_request_event_pass, actions/merge/merge_method_squash_pass, docs/actions/merge/merge_method_rebase | default merge, squash, rebase
merge#commit_title-commit_message | docs/actions/merge/example, actions/merge/commit_title_and_message_pass, actions/merge/empty_commit_title_and_message_pass | 
merge#supported-events | actions/merge/pull_request_event_pass, actions/merge/pull_request_review_event_pass, actions/merge/status_event_pass, actions/merge/check_suite_event_pass, actions/merge/issue_comment_event_pass | pull_request.*, pull_request_review.*, status.*, check_suite.*, issue_comment.*. Static comparison with supportedEvents in lib/actions/merge.js: matches
request_review#example | docs/actions/request_review/example, actions/request_review/collaborator_requested_pass | verbatim; both reviewers are collaborators and the team is requested
request_review#reviewers | actions/request_review/collaborator_requested_pass, actions/request_review/non_collaborator_not_requested_pass, actions/request_review/non_collaborator_requested_with_collaborator_pass, actions/request_review/author_removed_pass, actions/request_review/already_requested_not_requested_again_pass | BUG-013 for the non-collaborator case
request_review#teams | actions/request_review/team_reviewers_added_pass, actions/request_review/requested_team_not_requested_again_pass, docs/actions/request_review/example | team names without the organization
request_review#supported-events | actions/request_review/collaborator_requested_pass | pull_request.*. Static comparison with supportedEvents in lib/actions/request_review.js: matches. Only the generic supportedEvents mechanism is exercised for unsupported events (actions/action/comment_pull_request_review_unsupported_pass)
author#example | docs/filters/author/example | verbatim; every option of the block is evaluated for author user-1
author#must_include | filters/author/must_include_pass, filters/author/must_include_other_fail | 
author#must_exclude | filters/author/must_exclude_fail | 
author#message | not observable | not observable: a failed filter produces no check run, so neither message is posted
author#team | filters/author/team_member_pass, filters/author/team_pending_membership_fail, filters/author/team_must_include_member_pass, filters/author/team_must_include_not_member_fail, filters/author/team_must_include_other_fail | 
author#one_of | filters/author/one_of_pass, filters/author/one_of_other_fail, filters/author/one_of_at_author_pass, filters/author/one_of_team_member_pass, filters/author/one_of_team_other_members_fail, filters/author/one_of_team_must_include_member_pass, filters/author/one_of_team_must_include_not_member_fail, filters/author/one_of_team_must_include_other_fail | 
author#none_of | filters/author/none_of_fail, filters/author/none_of_other_pass, filters/author/none_of_at_author_fail, filters/author/none_of_team_member_fail, filters/author/none_of_team_not_member_pass | 
author#and-or | docs/filters/author/and_or_example, docs/filters/author/and_or_example_excluded_author_fail | verbatim; the second scenario fails the and entry
author#nested | docs/filters/author/nested_example, docs/filters/author/nested_example_no_match_fail | verbatim
author#supported-events | filters/filter/unsupported_event_issues_opened_filter_skipped_fail, filters/filter/wildcard_event_issues_milestoned_author_filter_skipped_fail, filters/filter/wildcard_event_pull_request_labeled_author_filter_runs_nothing_posted, filters/author/must_include_pass | pull_request.*, pull_request_review.*. Static comparison with supportedEvents in lib/filters/author.js: matches; on issues events the filter is skipped
baseRef#example | docs/filters/baseRef/example, filters/baseRef/must_include_pass, filters/baseRef/must_include_other_fail | verbatim; base branch some-ref
baseRef#message | not observable | not observable: a failed filter produces no check run
baseRef#must_exclude | filters/baseRef/must_exclude_fail, filters/baseRef/must_exclude_other_pass | 
baseRef#and-or | docs/filters/baseRef/and_or_example | verbatim
baseRef#nested | docs/filters/baseRef/nested_example, docs/filters/baseRef/nested_example_no_match_fail | verbatim
baseRef#supported-events | filters/baseRef/must_include_pass | pull_request.*, pull_request_review.*. Static comparison with supportedEvents in lib/filters/baseRef.js: matches
payload#example-review-state | docs/filters/payload/example_review_state, filters/payload/review_state_pass, filters/payload/review_state_fail | verbatim, pull_request_review.submitted with changes_requested
payload#example-draft | docs/filters/payload/example_not_draft, filters/payload/boolean_draft_false_pass | verbatim
payload#example-label | docs/filters/payload/example_label_foo, filters/payload/labels_must_include_key_pass, filters/payload/labels_must_include_key_fail | verbatim; the label array is checked through its name key
payload#example-sender | docs/filters/payload/example_sender_team, docs/filters/payload/example_sender_is_author_fail | verbatim; team member passes, the author as sender fails none_of @author
payload#options-boolean | filters/payload/boolean_draft_false_pass, filters/payload/boolean_draft_true_pass, filters/payload/boolean_draft_true_match_fail, filters/payload/boolean_string_true_pass, filters/payload/boolean_string_false_pass, filters/payload/boolean_false_match_string_true_fail, filters/payload/boolean_array_input_error | 
payload#options-must_include | docs/filters/payload/options_all_variants_pass, filters/payload/labels_must_include_key_pass, filters/payload/labels_must_include_key_fail, filters/payload/labels_must_include_key_missing_error | regex, key; the template block of the page is run with concrete values
payload#options-must_exclude | docs/filters/payload/options_all_variants_pass, filters/payload/labels_must_exclude_key_pass, filters/payload/labels_must_exclude_key_fail, filters/payload/labels_must_exclude_key_missing_error | 
payload#options-regex_flag | docs/filters/payload/regex_flag_default_ignores_case_pass, docs/filters/payload/regex_flag_none_case_sensitive_fail, docs/filters/payload/options_all_variants_pass | default i, none for case sensitive
payload#options-one_of | docs/filters/payload/example_sender_team, docs/filters/payload/one_of_annotation_author_pass, docs/filters/payload/options_all_variants_pass | case-insensitive, annotations
payload#options-none_of | docs/filters/payload/example_sender_team, docs/filters/payload/example_sender_is_author_fail, docs/filters/payload/options_all_variants_pass | annotations @author and @bot
payload#missing-field | filters/payload/field_missing_error | not documented: a missing field is an error
payload#supported-events | filters/filter/supported_event_issues_opened_filter_runs_nothing_posted, filters/filter/supported_event_pull_request_labeled_filter_runs_nothing_posted, filters/payload/review_state_pass | pull_request.*, pull_request_review.*, issues.*, issue_comment.*. Static comparison with supportedEvents in lib/filters/payload.js: matches
repository#example | docs/filters/repository/example, docs/filters/repository/example_matching_values_pass | verbatim (the repository name does not match my-repo-name, the filter fails) and the example with values the repository satisfies
repository#visibility | filters/repository/public_with_public_filter_pass, filters/repository/public_with_private_filter_fail, filters/repository/private_with_private_filter_pass, filters/repository/private_with_public_filter_fail | 
repository#name | filters/repository/name_must_include_pass, filters/repository/name_must_include_fail, filters/repository/name_must_exclude_pass, filters/repository/name_must_exclude_fail | 
repository#topics | filters/repository/topics_must_include_pass, filters/repository/topics_must_include_fail, filters/repository/topics_must_exclude_pass, filters/repository/topics_must_exclude_fail, filters/repository/invalid_regex_must_exclude_pass | 
repository#message | not observable | not observable: a failed filter produces no check run
repository#and-or | docs/filters/repository/and_or_example, docs/filters/repository/and_or_example_missing_topic_fail | verbatim
repository#nested | docs/filters/repository/nested_example | verbatim
repository#supported-events | filters/repository/public_with_public_filter_pass | pull_request.*, pull_request_review.*. Static comparison with supportedEvents in lib/filters/repository.js: matches

# Root documentation coverage

Maps the ten root pages `reference/mergeable/docs/*.rst` (annotations, changelog, configurable, configuration, contributing, deployment, index, recipes, support, usage) to scenarios; same row format and rules as above. Together with the validator, option, operator, action and filter groups this covers all 52 pages. Scenarios under `docs/recipes/` and `docs/configuration/` use the YAML of the page verbatim (the recipe or example text is copied from the page by script, only the indentation of the block differs); a note says where a scenario changes a value because the page text is not usable as it stands. `docs/configurable/` and `docs/changelog/` hold the scenarios for documented variables and changelog statements no other scenario covers. A row marked `not behavioural` describes no behaviour of the app (links, packaging, deployment steps, history of the project). The `WEBHOOK_PROXY_URL` rows follow the user decision of 2026-11-27: the port has no built-in webhook proxy, the JS production image never contacts one either (see `harness/js-sut/README.md`), and runtime/webhook/webhook_proxy_url_inert_pass pins that the variable is inert. Doc/JS disagreements found here are BUG-055 to BUG-059 (kind doc-mismatch); BUG-060 is a behaviour entry found on the way; BUG-036 and BUG-017 were recorded earlier and are named where the rows meet them.

All scenario ids are relative to `harness/scenarios/`.


## annotations.rst

annotations#bypass-prefix | actions/annotations/escaped_annotation_kept, actions/annotations/double_at_prefix_kept | `\@author` stays the literal text `@author`
annotations#@author | actions/assign/annotations_author_sender_bot_pass, actions/comment/special_annotations_replaced_pass, actions/checks/special_annotations_replaced_pass, docs/actions/comment/example, actions/annotations/at_start_of_text_replaced, actions/annotations/at_end_of_text_replaced, actions/annotations/inside_word_replaced | 
annotations#@sender | actions/assign/annotations_author_sender_bot_pass, actions/comment/special_annotations_replaced_pass, actions/checks/special_annotations_replaced_pass, docs/filters/payload/example_sender_is_author_fail | also inside list options of the payload filter
annotations#@bot | actions/assign/annotations_author_sender_bot_pass, actions/comment/special_annotations_replaced_pass, actions/comment/app_name_env_changes_bot_login_pass, docs/configurable/app_name_env_check_run_name | `@bot` is `Mergeable[bot]`, or `<APP_NAME>[bot]` when APP_NAME is set
annotations#@repository | actions/comment/special_annotations_replaced_pass, actions/checks/special_annotations_replaced_pass, actions/action/event_attributes_pull_request_pass, actions/action/event_attributes_issues_pass | 
annotations#@action | actions/comment/special_annotations_replaced_pass, actions/checks/special_annotations_replaced_pass, actions/action/event_attributes_pull_request_pass, actions/action/schedule_event_annotations_render_empty_pass | on a schedule event the annotations render empty
annotations#actions-supported | actions/assign/annotations_author_sender_bot_pass, actions/comment/special_annotations_replaced_pass, actions/checks/special_annotations_replaced_pass | assign, comment and checks as listed. The annotations are also replaced inside the list options of filters and validators (lib/validators/options_processor/listProcessor.js): filters/author/one_of_at_author_pass, validators/lastComment/none_of_at_author_excluded_pass
annotations#hint-issue-link | not behavioural | a link to the issue tracker

## changelog.rst

Each row covers the entries named in its note (118 entries in total, each in exactly one row).

changelog#2024-07-10-issue_comment-validators | configuration/v2/issue_comment_default_checks_fail, validators/validator/event_wildcard_action_supported_pass, docs/recipes/react_on_comment_to_merge_fixed_apostrophe_merges | entries: July 10, 2024. Static check by script: lib/validators/{age,assignee,author,description,label,title}.js each list issue_comment in supportedEvents; see the supported-events rows of the validator pages
changelog#packaging-and-ci | not behavioural | entries: June 25 2024; June 10, 2024; June 10, 2024; Mar 11, 2024; February 3, 2023; September 27, 2021; March 31, 2021; February 12, 2021; January 15, 2021; January 13, 2021; January 12, 2021; January 4, 2021; December 17, 2020; December 11, 2020. docker/buildpack images, helm chart, prometheus templates, GitHub workflows, dependency and Node upgrades (entries of 2020-12-11, 2020-12-17, 2021-01-04, 2021-01-12, 2021-01-13, 2021-01-15, 2021-02-12, 2021-03-31, 2021-09-27, 2023-02-03 chore, 2024-03-11, 2024-06-10 twice, 2024-06-25); no behaviour of a delivery
changelog#2024-06-20-one_of-none_of | filters/author/one_of_at_author_pass, filters/author/one_of_other_fail, filters/author/one_of_pass, validators/author/none_of_at_author_fail, validators/author/none_of_fail, validators/author/none_of_other_pass, validators/lastComment/none_of_at_author_excluded_pass | entries: June 20, 2024. also filters/payload (docs/filters/payload/one_of_annotation_author_pass)
changelog#annotations | actions/annotations/escaped_annotation_kept, actions/comment/special_annotations_replaced_pass, actions/checks/format_date_without_argument_uses_now_pass, actions/assign/annotations_author_sender_bot_pass | entries: June 20, 2024; Feb 27, 2024; July 12, 2020; May 23, 2020. see annotations.rst rows
changelog#2024-06-20-issue-comments-no-checks | configuration/v2/issues_rule_has_no_default_outputs_fail, actions/checks/completed_issue_comment_pass | entries: June 20, 2024. checks for issue_comment events are created for pull requests (configuration/v2/issue_comment_default_checks_fail); issues rules get no default outputs
changelog#2024-06-20-lastComment-all-comments | validators/lastComment/must_exclude_last_comment_match_fail, validators/lastComment/must_exclude_last_of_three_fail, validators/lastComment/must_exclude_not_last_comment_pass, validators/lastComment/must_exclude_other_comments_pass, actions/comment/old_bot_comment_deleted_pass | entries: June 20, 2024.
changelog#2024-06-12-issue_comment-actions | actions/close/issue_comment_event_closed_pass, actions/labels/add_issue_comment_event_pass, actions/merge/issue_comment_event_pass, actions/comment/issue_comment_event_creates_comment_pass | entries: June 12, 2024.
changelog#2024-04-29-assign-author | actions/assign/annotations_author_sender_bot_pass, docs/actions/assign/example | entries: April 29, 2024. @author is an authorized assignee
changelog#author-filter-team-option | filters/author/team_member_pass, filters/author/team_must_include_member_pass, filters/author/team_must_include_not_member_fail, validators/author/team_member_pass, validators/author/team_must_include_member_pass, validators/author/team_must_include_not_member_fail | entries: May 12, 2023; February 3, 2023. team loading for the author filter and validator
changelog#labels-action | docs/actions/labels/add_example, docs/actions/labels/replace_example, docs/actions/labels/delete_example, actions/labels/replace_add_delete_order_pass | entries: May 11, 2023; August 10, 2021; September 24, 2020. request payloads and the add, replace and delete modes
changelog#2023-04-25-author-validator | docs/validators/author/example, validators/author/one_of_at_author_pass, validators/author/one_of_other_fail | entries: April 25, 2023.
changelog#changeset-status-filter | validators/changeset/files_status_filter_pass, validators/changeset/files_status_filter_must_exclude_fail | entries: March 13, 2023; July 12, 2021. status names added, modified and removed
changelog#2023-03-07-checks-supported-events | actions/checks/completed_issue_comment_pass, actions/checks/completed_pull_request_review_pass, docs/actions/checks/pull_request_closed_unsupported | entries: March 7, 2023.
changelog#2023-03-01-commit-user-information | validators/commit/author_email_all_match_pass, validators/commit/committer_email_all_match_pass, validators/commit/author_email_no_match_fail | entries: March 1, 2023.
changelog#2023-02-03-not-operator | docs/operators/not/example, docs/operators/not/example_options_as_objects, validators/not/nested_sub_validator_error_error, validators/not/nested_sub_validator_error_two_items_error, filters/not/filter_empty_error, filters/not/filter_missing_error | entries: February 3, 2023.
changelog#2022-09-28-lastComment-validator | docs/validators/lastComment/example, docs/validators/lastComment/complex_example | entries: September 28, 2022.
changelog#no_empty-and-description-fallbacks | validators/description/no_empty_body_absent_fail, validators/description/no_empty_empty_string_fail, docs/recipes/no_empty_description_fail | entries: August 26, 2022; August 25, 2022. a missing description counts as empty
changelog#2022-08-20-request_review-events | actions/request_review/already_requested_not_requested_again_pass, actions/request_review/author_removed_pass, actions/request_review/collaborator_requested_pass, docs/actions/request_review/example | entries: August 20, 2022. see actions/request_review rows (supported-events)
changelog#2022-08-02-newest_only | validators/commit/newest_only_newest_fails_fail, validators/commit/newest_only_newest_matches_pass | entries: August 2, 2022.
changelog#2022-04-07-deployment-labels-from-values | actions/labels/single_value_settings_pass, actions/labels/special_characters_in_names_pass, docs/actions/labels/mode_add_example | entries: April 7, 2022. INFERENCE: lib/actions/labels.js has no template step; the entry is covered through the labels scenarios (label names as given)
changelog#obsolete-comments-removal | actions/comment/old_bot_comment_deleted_pass, actions/comment/leave_old_comment_keeps_bot_comments_pass, actions/comment/success_removes_old_error_comments_pass, actions/comment/error_comment_replaces_old_error_comment_fail | entries: March 22, 2022; May 14, 2020. old bot comments are deleted by default, leave_old_comment keeps them
changelog#must_include-all-and-regex-array | validators/options/must_include_all_fail, validators/options/must_include_all_pass, validators/options/must_exclude_regex_array_fail, validators/options/must_include_regex_array_fail_message, validators/changeset/must_include_all_not_md_file_fail | entries: February 8, 2022; August 6, 2021. BUG-004 (message of the all variant)
changelog#2022-02-06-merge-commit-title-and-message | actions/merge/commit_title_and_message_pass, actions/merge/commit_title_and_message_templated_pass, docs/actions/merge/example | entries: February 6, 2022.
changelog#baseRef-validator | validators/baseRef/status_exclude_foo_pass, validators/baseRef/status_exclude_wip_closed_pull_request_pass, validators/baseRef/check_suite_exclude_foo_pass, validators/baseRef/check_suite_exclude_wip_in_none_of_three_pass, docs/validators/baseRef/example, docs/validators/baseRef/example_without_media_type | entries: December 12, 2021; November 25, 2021; October 8, 2020. status and check_suite events
changelog#2021-11-12-baseRef-filter | filters/baseRef/must_exclude_fail, filters/baseRef/must_exclude_other_pass, filters/baseRef/must_include_other_fail, docs/filters/baseRef/and_or_example | entries: November 12, 2021.
changelog#2021-10-19-approval-exclude-users | validators/approvals/exclude_users_min_fail | entries: October 19, 2021.
changelog#2021-10-12-payload-filter-boolean | docs/options/boolean/example, docs/recipes/only_run_if_not_draft_runs, docs/recipes/only_run_if_not_draft_draft_skipped | entries: October 12, 2021.
changelog#payload-filter | docs/filters/payload/example_label_foo, docs/filters/payload/example_not_draft, docs/filters/payload/example_review_state, docs/filters/payload/example_sender_is_author_fail, docs/filters/payload/example_label_foo | entries: September 25, 2021; June 26, 2021. objects in arrays (labels)
changelog#router-and-check-run-output | runtime/ping/ping_returns_pong, docs/recipes/work_in_progress_fail | entries: September 20, 2021; December 18, 2020. INFERENCE: the getRouter guard (lib/mergeable.js) matters only for hosts that give Probot no router; the harness covers the /ping route. The check run title of a failure lists the failing validators (2020-12-18 entry)
changelog#2021-08-26-topics-await | filters/repository/topics_must_exclude_fail, filters/repository/topics_must_exclude_pass, filters/repository/topics_must_include_fail | entries: August 26, 2021. topics of the repository filter
changelog#2021-08-06-request_review-teams | actions/request_review/team_reviewers_added_pass, actions/request_review/requested_team_not_requested_again_pass | entries: August 6, 2021.
changelog#stale-validator-options | validators/stale/metadata_drafts_false_milestones_false_projects_false_pass, validators/stale/metadata_drafts_false_milestones_false_projects_true_pass, validators/stale/metadata_drafts_false_milestones_true_projects_false_pass, validators/stale/label_match_and_ignore_pass, validators/stale/days_of_week_option_pass, validators/stale/hours_between_option_pass, validators/stale/time_zone_option_pass, docs/recipes/check_stale_pr_and_issues_type_list | entries: July 19, 2021; September 16, 2020; September 16, 2020; May 29, 2020. BUG-036 for the page example
changelog#approvals-owners-teams-limit | validators/approvals/owners_team_only_owner, validators/approvals/limit_owners_fail, validators/approvals/limit_teams_not_member_fail, validators/approvals/limit_info_validation_pass | entries: March 30, 2021; July 28, 2020; May 12, 2020; February 22, 2021. BUG-008 (team owners are not expanded)
changelog#2021-03-25-rate-limit-metrics | runtime/ratelimit/disabled_by_default_not_found, runtime/ratelimit/enabled_1_not_enabled, runtime/ratelimit/enabled_capital_true_not_enabled, runtime/metrics/disabled_by_default_not_found, runtime/metrics/enabled_1_not_enabled, runtime/metrics/enabled_capital_true_not_enabled | entries: March 25, 2021.
changelog#2021-02-25-approval-limit-users | validators/approvals/limit_users_both_pass, validators/approvals/limit_users_one_fail | entries: February 25, 2021.
changelog#2021-02-25-minor-bugs | not behavioural | entries: February 25, 2021. no behaviour is named
changelog#cache-env-and-global-cache | configuration/cache/env_use_config_cache_true_caches_config_fail, cache/memory_storage_explicit_second_delivery_not_fetched_fail, docs/changelog/mergeable_enable_config_cache_env_ignored | entries: February 25, 2021; February 10, 2021; October 20, 2020. BUG-059: the variable named by the 2020-10-20 entry (MERGEABLE_ENABLE_CONFIG_CACHE) is not read; USE_CONFIG_CACHE is
changelog#2021-02-22-age-validator | docs/validators/age/example, docs/validators/age/example_without_slash_comment, validators/age/created_at_one_hour_fail | entries: February 22, 2021.
changelog#2021-02-21-repository-filter-name | docs/filters/repository/and_or_example, docs/filters/repository/and_or_example_missing_topic_fail | entries: February 21, 2021.
changelog#scheduler | scheduler/interval_env_variable_seconds_pass, actions/labels/schedule_event_add_pass, actions/close/schedule_event_closed_pass, actions/comment/schedule_event_creates_comment_pass | entries: February 18, 2021; September 22, 2020; September 17, 2020; September 17, 2020. scheduler support, interval variable, schedule.repository for labels, close and comment
changelog#filters | filters/and/all_tasks_pass, filters/and/filter_empty_error, filters/or/filter_empty_error, filters/or/filter_missing_error, docs/filters/author/and_or_example, filters/filter/nested_unsupported_option_error, filters/filter/nested_valid_options_fail | entries: February 10, 2021; February 10, 2021; January 28, 2021. filter validators, and/or, author filter
changelog#2021-01-28-global-settings | settings/organization_settings_first_fail, settings/repository_settings_when_organization_has_none_fail, settings/no_settings_file_uses_defaults_fail | entries: January 28, 2021.
changelog#2021-01-21-request_review-author | actions/request_review/author_removed_pass | entries: January 21, 2021.
changelog#2021-01-20-deep-validation | validators/milestone/deep_closes_issue_pass, github/api/get_issues_not_found_internal_error | entries: January 20, 2021.
changelog#jira-and-async-options | docs/options/jira/example, docs/options/jira/example_fixed_indentation, validators/jira/find_issue_error_fail, validators/jira/host_with_port_unreachable_fail, validators/jira/regex_missing_error | entries: January 19, 2021; January 19, 2021.
changelog#2021-01-19-org-wide-configuration | configuration/org_default/env_use_org_as_default_config_true_merges_organization_config_fail, configuration/org_default/org_default_config_merged_with_repository_config_fail, configuration/org_default/org_default_disabled_uses_repository_config_only_fail | entries: January 19, 2021.
changelog#merge-action-refusals | actions/merge/required_status_check_refused_skipped_pass, actions/merge/blocked_state_not_merged_pass, actions/merge/not_mergeable_crash | entries: January 17, 2021; October 6, 2020; October 2, 2020; August 17, 2020. required status checks and blocked state skip the merge; a merge failure that is not caused by them is a crash scenario (the error string of the 2020-08-17 entry is in its golden)
changelog#validator-events-and-settings | validators/validator/event_exact_list_unsupported_action_closed, validators/validator/event_other_object_not_supported_skipped, validators/validator/event_wildcard_action_supported_pass, validators/validator/setting_type_mismatch_error, validators/validator/unknown_option_error | entries: January 14, 2021; January 14, 2021; May 29, 2020. supported events, unsupported settings
changelog#2021-01-14-pending-checks | actions/checks/state_in_progress_no_conclusion_fail | entries: January 14, 2021.
changelog#2021-01-08-comma-on-last-list-element | validators/options/must_include_all_pass | entries: January 8, 2021. INFERENCE: the list outputs of the validators (lib/validators/dependent.js, options/must_include.js) join with ", " and no recorded scenario shows a trailing comma
changelog#pagination-fixes | github/api/list_comments_pagination_pass, github/api/list_commits_pagination_pass, github/api/list_files_pagination_pass, scheduler/installations_paginated_repository_scheduled_once_pass, scheduler/repositories_paginated_each_scheduled_pass, validators/approvals/required_more_than_30_reviews_pass | entries: January 5, 2021; December 17, 2020. team slug, org member and listing pagination
changelog#2020-12-14-branch-validator | docs/validators/headRef/example, docs/validators/headRef/jira_ticket_not_found_fail, docs/validators/baseRef/example | entries: December 14, 2020.
changelog#config-path | configuration/config_path/env_config_path_reads_custom_file_fail, configuration/config_path/env_config_path_special_characters_encoded_fail, configuration/config_path/settings_config_path_pr_modified_custom_file_not_read_from_head_fail, configuration/config_path/settings_config_path_reads_custom_file_fail | entries: December 11, 2020; May 5, 2020.
changelog#merge-action | docs/actions/merge/example, docs/actions/merge/merge_method_rebase, docs/recipes/auto_merge_pass, actions/merge/pull_request_event_pass | entries: October 15, 2020; May 30, 2020.
changelog#2020-10-08-forks-config | configuration/fetch/fork_pull_request_reads_default_branch_fail | entries: October 8, 2020.
changelog#2020-10-06-size-hidden-files | validators/size/hidden_file_fail | entries: October 6, 2020.
changelog#2020-10-06-blank-validators | flex/empty_validate_pass_action_comment_pass, docs/recipes/greet_new_contributor_pass | entries: October 6, 2020.
changelog#doc-typos-and-history | not behavioural | entries: October 5, 2020; October 4, 2020; February 24, 2022; April 22, 2020. typos, indentation of the docs and the start of the changelog
changelog#size-validator | docs/validators/size/match_ignore_example, validators/size/match_glob_pass, validators/size/above_count_fail, validators/size/ignore_comments_js_block_pass | entries: September 16, 2020; August 24, 2020; June 30, 2020. files listed in the check run text, match and ignore_comment
changelog#2020-07-01-config-change-triggers-all-prs | interceptors/push/config_modified_does_not_list_pull_requests_runs_nothing | entries: July 1, 2020. BUG-017: the Push interceptor fails on every delivery, so the pull requests are not re-run
changelog#2020-06-17-contents-validator | docs/validators/contents/begins_with_fail, docs/validators/contents/begins_with_pass, validators/contents/content_not_found_fail, validators/contents/default_ignore_skips_mergeable_yml_fail | entries: June 17, 2020. BUG-051 (the pages name it content)
changelog#2020-06-16-action-error-comment | docs/actions/assign/string_assignees, github/api/add_assignees_error_rethrown, actions/comment/error_comment_replaces_old_error_comment_fail | entries: June 16, 2020. BUG-003 (comment write failures are not reported)
changelog#2020-06-05-checks-defaults | configuration/v2/checks_defaults_fill_missing_fields_pass, docs/actions/checks/payload_text_only_defaults | entries: June 5, 2020.
changelog#2020-05-06-named-recipes | actions/checks/named_rule_check_run_name_pass, flex/two_whens_same_events_run_both_fail, docs/recipes/approval_and_title_checks_pass | entries: May 6, 2020. one check run per recipe

## configurable.rst

configurable#APP_NAME | docs/configurable/app_name_env_check_run_name, actions/comment/app_name_env_changes_bot_login_pass | BUG-058: the check run name is not changed, only the bot login
configurable#MERGEABLE_VERSION | docs/configurable/mergeable_version_env_ignored | BUG-057: the variable is never read
configurable#MERGEABLE_SCHEDULER | scheduler/scheduler_env_not_true_is_off_pass, scheduler/first_run_at_startup_disable_delay_true_pass, scheduler/installation_created_schedules_repositories_pass | default off; only the exact value true turns it on
configurable#MERGEABLE_SCHEDULER_INTERVAL | scheduler/interval_env_variable_seconds_pass, scheduler/interval_production_hourly_pass, scheduler/interval_development_2000ms_pass | seconds; default 3600
configurable#CONFIG_PATH | configuration/config_path/env_config_path_reads_custom_file_fail, configuration/config_path/env_config_path_special_characters_encoded_fail, configuration/config_path/settings_config_path_pr_modified_custom_file_not_read_from_head_fail, configuration/config_path/settings_config_path_reads_custom_file_fail | default mergeable.yml under .github/
configurable#USE_CONFIG_CACHE | configuration/cache/env_use_config_cache_true_caches_config_fail, configuration/cache/config_cache_second_delivery_not_fetched_fail, cache/memory_settings_and_config_both_cached_fail | default false

## configuration.rst

configuration#basics-recipe-array | flex/multiple_whens_pull_request_then_issues_pass, flex/two_whens_same_events_run_both_fail, configuration/errors/v2_non_array_rule_set_invalid_configuration | an array of independent recipes
configuration#when | flex/comma_separated_events_pull_request_fail, flex/comma_separated_events_issues_pass, flex/event_in_configuration_fail, flex/event_not_in_configuration_runs_nothing, configuration/errors/v2_missing_when_keyword_invalid_configuration | 
configuration#name | actions/checks/named_rule_check_run_name_pass, actions/checks/named_rule_fail_text_check_run_name_fail, docs/recipes/approval_and_title_checks_pass | 
configuration#filter | filters/filter/nested_unsupported_option_error, filters/filter/nested_valid_options_fail, filters/filter/rejecting_filter_cancels_check_run_error, docs/recipes/only_run_if_not_draft_draft_skipped, docs/recipes/only_run_if_not_draft_runs | a failing filter skips the rule
configuration#validate | configuration/errors/v2_missing_validate_keyword_invalid_configuration, configuration/errors/v2_validate_null_invalid_configuration, configuration/errors/v2_validate_object_invalid_configuration, flex/empty_validate_pass_action_comment_pass | 
configuration#pass | flex/one_when_custom_checks_on_both_outcomes_pass, configuration/v2/user_pass_checks_kept_pass, flex/empty_validate_pass_action_comment_pass | 
configuration#fail | configuration/v2/user_fail_checks_kept_fail, configuration/v2/fail_comment_only_no_default_checks_fail, flex/two_whens_same_events_different_actions_fail | 
configuration#error | configuration/v2/user_error_checks_kept_error, flex/validator_error_runs_error_actions_only_error | 
configuration#each-recipe-separate-check | flex/two_whens_same_events_run_both_fail, actions/checks/named_rule_check_run_name_pass, docs/recipes/approval_and_title_checks_pass, docs/recipes/approval_and_title_checks_fail | one check run per recipe; a recipe whose pass/fail lists name actions but no checks action gets no check run (configuration/v2/fail_comment_only_no_default_checks_fail, docs/recipes/azure_work_item_ids_pass)
configuration#full-example | docs/configuration/full_recipe_template | verbatim; the page text is a template with {{...}} placeholders, not a usable configuration: it is not valid YAML and the delivery gets an invalid configuration check run. No BUGS.md entry: the placeholders are meant to be replaced
configuration#default-actions-note | configuration/v2/pull_request_default_checks_pass, configuration/v2/pull_request_default_checks_fail, configuration/v2/pull_request_default_checks_error, configuration/v2/issue_comment_default_checks_fail, configuration/v2/issues_rule_has_no_default_outputs_fail, configuration/v2/mixed_issues_and_pull_request_defaults_fail | default checks for pull_request, pull_request_review and issue_comment events; none for issues
configuration#filters-list | docs/filters/author/example, docs/filters/repository/and_or_example, docs/filters/payload/example_label_foo | index of the filter pages (author, repository, payload; the page group also has baseRef and the operators and, or, not): see the filter rows above
configuration#filters-note-events | filters/filter/nested_unsupported_option_error | the supported events of each filter: see the supported-events rows of the filter pages
configuration#hint-issue-links | not behavioural | links to the issue tracker
configuration#validators-list | docs/validators/title/example, docs/validators/size/example | index of the 18 validator pages (rows in the validator group of this file)
configuration#options-list | docs/options/must_include/commit_unsupported | index of the 10 option pages (rows in the option group)
configuration#operators-list | docs/operators/and/example, docs/operators/or/example, docs/operators/not/example | index of and, or, not
configuration#actions-list | docs/actions/comment/example, docs/actions/merge/example | index of the 7 action pages (rows in the action group)
configuration#reusable-configuration | docs/configuration/reusable_anchors_pull_request_verbatim, docs/configuration/reusable_anchors_issues_verbatim, docs/configuration/reusable_anchors_label_validator_pull_request, docs/configuration/reusable_anchors_label_validator_issues | the example verbatim, plus the example with the validator name label; BUG-055 (the example names a validator that does not exist and the whole configuration is rejected)
configuration#organisation-wide-defaults-path | configuration/org_default/env_use_org_as_default_config_true_merges_organization_config_fail, configuration/org_default/org_default_config_merged_with_repository_config_fail, configuration/org_default/org_default_disabled_uses_repository_config_only_fail, settings/organization_settings_first_fail | the organisation repository .github, file .github/mergeable.yml
configuration#order-1-pull-request-file | configuration/fetch/file_modified_reads_head_branch_fail, configuration/fetch/file_added_reads_head_branch_without_default_config_fail | a mergeable.yml in the pull request is read when the pull request is from the same repository
configuration#order-1-fork | configuration/fetch/fork_pull_request_reads_default_branch_fail | not loaded for pull requests from forks
configuration#order-2-repository | configuration/fetch/file_not_modified_reads_default_branch_fail, configuration/fetch/issues_event_reads_default_branch | 
configuration#note-base-branch-config-change | interceptors/push/config_modified_does_not_list_pull_requests_runs_nothing, configuration/cache/config_cache_push_adding_config_refetches_fail | BUG-017: a push that changes the config does not re-run the pull requests
configuration#why-weird-default-path | not behavioural | explains the path .github/.github/mergeable.yml (Probot behaviour); the path itself is covered by configuration#organisation-wide-defaults-path
configuration#order-3-organisation | docs/configuration/organisation_default_used_without_setting, configuration/org_default/org_default_config_merged_with_repository_config_fail, configuration/org_default/org_default_disabled_uses_repository_config_only_fail, configuration/org_default/env_use_org_as_default_config_true_merges_organization_config_fail | without a config file in the repository the organisation file is used (Probot fallback). With use_org_as_default_config true the rule sets of the organisation file are added to those of the repository (the page does not mention the setting)
configuration#organisation-default-setting-flip | docs/configuration/organisation_default_with_env_runs_twice | not documented: BUG-060: with USE_ORG_AS_DEFAULT_CONFIG=true and no repository file the organisation rule runs twice (not documented)

## contributing.rst

contributing#invitation | not behavioural | asks for ideas, bug fixes and pull requests
contributing#note-deploying | not behavioural | a cross-reference to deployment.rst

## deployment.rst

deployment#create-a-github-app | not behavioural | instructions for registering a GitHub App (links)
deployment#settings-app-name-webhook-url | not behavioural | GitHub App registration form values (app name, webhook URL, webhook secret as entered at GitHub)
deployment#settings-webhook-secret | runtime/webhook/unsigned_delivery_rejected, runtime/webhook/wrong_signature_rejected, runtime/webhook/signed_ping_accepted, runtime/webhook/signature_without_scheme_rejected, runtime/webhook/duplicate_signature_header | the secret signs the deliveries; unsigned or wrongly signed deliveries are rejected
deployment#repository-permissions | not behavioural | permissions granted at GitHub (Checks, Issues, Metadata, Pull requests, Commit statuses, single file, Contents, Projects); their effect is the access of the installation token, which the harness grants to every request. The contents/merge write need is exercised only as requests: actions/merge/pull_request_event_pass
deployment#organization-permissions | not behavioural | Members read: the team and member listings (filters/author/team_member_pass, validators/approvals/limit_teams_other_member_fail) are made with the installation token; the permission itself is a GitHub setting
deployment#subscribed-events | configuration/v2/issue_comment_default_checks_fail, flex/comma_separated_events_issues_pass, flex/comma_separated_events_pull_request_fail, validators/baseRef/status_exclude_foo_pass, validators/baseRef/check_suite_exclude_foo_pass, actions/merge/check_suite_event_pass, actions/merge/pull_request_review_event_pass, runtime/webhook/unknown_event_accepted | issue comment, issues, pull request, pull request review and status are listed on the page; the app also handles check_suite and push (see the check_suite and interceptors/push scenarios). An event with no handler is accepted
deployment#private-key | not behavioural | GitHub App private key creation; the harness signs app JWTs with its own key (scheduler scenarios)
deployment#running-locally-steps-1-2 | not behavioural | clone the repository and install smee-client
deployment#running-locally-step-3-smee-webhook-proxy | runtime/webhook/webhook_proxy_url_inert_pass | no built-in proxy; WEBHOOK_PROXY_URL unsupported in the port, use an external webhook proxy (user decision 2026-11-27). The JS production image has no smee-client, so WEBHOOK_PROXY_URL is inert there too (no proxy request; also the docker test webhook_proxy_is_inert_without_the_dev_only_smee_client, harness/js-sut/README.md)
deployment#running-locally-step-4-env-template | runtime/webhook/webhook_proxy_url_inert_pass | WEBHOOK_PROXY_URL: no built-in proxy; WEBHOOK_PROXY_URL unsupported in the port, use an external webhook proxy (user decision 2026-11-27); the other variables of .env.template are covered by the configurable rows and the scenarios of settings/, cache/, scheduler/ and runtime/
deployment#running-locally-steps-5-7 | not behavioural | npm run dev, installing the app on a repository, a test pull request: a manual smoke test (the docs/recipes scenarios replace it)
deployment#note-config-path | configuration/config_path/env_config_path_reads_custom_file_fail, configuration/config_path/env_config_path_special_characters_encoded_fail, configuration/config_path/settings_config_path_pr_modified_custom_file_not_read_from_head_fail | CONFIG_PATH selects another file name under .github/
deployment#possible-issue-missing-signature | runtime/webhook/unsigned_delivery_rejected, runtime/webhook/wrong_signature_rejected | 400 for a delivery without a valid X-Hub-Signature
deployment#possible-issue-integration-not-found | not behavioural | GHE_HOST: the harness sets GHE_HOST for every run (the fake GitHub is reached as a GitHub Enterprise host), so every scenario exercises the variable; the Probot error text is not reproduced
deployment#note-configurable-variables | not behavioural | a cross-reference to configurable.rst

## index.rst

index#overview | not behavioural | project tagline
index#toctree | not behavioural | the table of contents of the ten root pages

## recipes.rst

recipes#work-in-progress | docs/recipes/work_in_progress_fail, docs/recipes/work_in_progress_pass | verbatim
recipes#no-empty-description | docs/recipes/no_empty_description_fail, docs/recipes/no_empty_description_pass | verbatim
recipes#dependent-files | docs/recipes/dependent_files_fail, docs/recipes/dependent_files_pass | verbatim; the `files` alias is covered by docs/validators/dependent/example
recipes#must-include-milestone | docs/recipes/must_include_milestone_fail, docs/recipes/must_include_milestone_pass, validators/milestone/deep_closes_issue_pass, validators/milestone/deep_closes_issue_other_milestone_fail | verbatim; the closing-an-issue sentence of the page is covered by the deep_closes_issue scenarios
recipes#small-pr-size | docs/recipes/small_pr_size_pass, docs/recipes/small_pr_size_fail | verbatim; ignored files are not counted
recipes#comment-if-guidelines-not-met | docs/recipes/comment_if_guidelines_fail, docs/recipes/comment_if_guidelines_pass | verbatim, issues.opened
recipes#check-stale-pr-and-issues | docs/recipes/check_stale_pr_and_issues_type_not_a_list, docs/recipes/check_stale_pr_and_issues_type_list | verbatim (type is not a list: nothing happens, BUG-036) and with a list
recipes#greet-a-new-contributor | docs/recipes/greet_new_contributor_pass | verbatim
recipes#react-on-a-comment-to-merge-pull-requests | docs/recipes/react_on_comment_to_merge_verbatim, docs/recipes/react_on_comment_to_merge_fixed_apostrophe_merges, docs/recipes/react_on_comment_to_merge_fixed_apostrophe_unchecked_item_fails | BUG-056: the verbatim recipe is not valid YAML; the two variants double the apostrophe
recipes#auto-merge-pull-requests-once-all-checks-pass | docs/recipes/auto_merge_pass, actions/merge/status_event_pass, actions/merge/check_suite_event_pass, actions/merge/pull_request_review_event_pass | verbatim on pull_request; the other events of the when line have scenarios of the merge action
recipes#approval-check--title-check-if-certain-files-are-changed | docs/recipes/approval_and_title_checks_pass, docs/recipes/approval_and_title_checks_fail | verbatim, two rules and two check runs
recipes#only-run-rules-if-pr-is-not-a-draft | docs/recipes/only_run_if_not_draft_runs, docs/recipes/only_run_if_not_draft_draft_skipped | verbatim
recipes#allow-commits-only-if-they-contain-a-issue-id | docs/recipes/azure_work_item_ids_pass, docs/recipes/azure_work_item_ids_fail | verbatim; the rule has no checks action, so no check run is created (the page text under the heading repeats the draft recipe sentence)
recipes#note-annotations-link | not behavioural | a cross-reference to annotations.rst

## support.rst

support#gitter-and-issues | not behavioural | links to the chat room and the issue tracker

## usage.rst

usage#install-the-app | not behavioural | a link to the GitHub App page
usage#create-recipes | docs/recipes/work_in_progress_fail, docs/configuration/reusable_anchors_label_validator_pull_request | recipes in .github/mergeable.yml of the repository
usage#default-organisation-configuration | docs/configuration/organisation_default_used_without_setting, configuration/org_default/org_default_config_merged_with_repository_config_fail | 
usage#own-server-note | not behavioural | a cross-reference to deployment.rst

## Page index

All 52 `reference/mergeable/docs/**/*.rst` pages with the number of rows above that carry the page name as prefix (checked by script: no page has zero rows).

actions/assign.rst | 5 | 
actions/checks.rst | 9 | 
actions/close.rst | 2 | 
actions/comment.rst | 4 | 
actions/labels.rst | 10 | 
actions/merge.rst | 4 | 
actions/request_review.rst | 4 | 
annotations.rst | 8 | 
changelog.rst | 64 | 
configurable.rst | 6 | 
configuration.rst | 27 | 
contributing.rst | 2 | 
deployment.rst | 15 | 
filters/author.rst | 19 | rows of the filter and the validator page share the prefix
filters/baseRef.rst | 15 | rows of the filter and the validator page share the prefix
filters/payload.rst | 12 | 
filters/repository.rst | 8 | 
index.rst | 2 | 
operators/and.rst | 4 | 
operators/not.rst | 4 | 
operators/or.rst | 4 | 
options/begins_with.rst | 4 | 
options/boolean.rst | 4 | 
options/ends_with.rst | 4 | 
options/jira.rst | 11 | 
options/max.rst | 4 | 
options/min.rst | 4 | 
options/must_exclude.rst | 6 | 
options/must_include.rst | 6 | 
options/no_empty.rst | 4 | 
options/required.rst | 7 | 
recipes.rst | 14 | 
support.rst | 1 | 
usage.rst | 4 | 
validators/age.rst | 6 | 
validators/approval.rst | 18 | 
validators/assignee.rst | 6 | 
validators/author.rst | 19 | rows of the filter and the validator page share the prefix
validators/baseRef.rst | 15 | rows of the filter and the validator page share the prefix
validators/changeset.rst | 12 | 
validators/commit.rst | 10 | 
validators/contents.rst | 8 | 
validators/dependent.rst | 5 | 
validators/description.rst | 11 | 
validators/headRef.rst | 7 | 
validators/label.rst | 11 | 
validators/lastComment.rst | 11 | 
validators/milestone.rst | 12 | 
validators/project.rst | 6 | 
validators/size.rst | 8 | 
validators/stale.rst | 7 | 
validators/title.rst | 11 | 
