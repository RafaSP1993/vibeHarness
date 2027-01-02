# Threats and Their Tests

One row for each threat of the [threat model](../architecture/threat-model.md). The test `every_threat_is_covered` fails if a threat is missing here or a test does not exist.

`scripts/attack-app.mjs` attacks the installed app from its main window, as injected code would do. CI runs it with each installer. `scripts/chat-app.mjs` does the same with the conversations of the demo, and kills it in the middle of a reply. `scripts/daily-app.mjs` checks there the daily use, with a restored copy and a conversation that goes through every provider. It also tries each attack on a page without protections, because an attack that never works would prove nothing.

| Threat | Tests | Still to do, and its milestone |
|---|---|---|
| S1 | `scripts/attack-app.mjs`, `scripts/inspect-app.mjs`, `every_command_belongs_to_one_window`, `each_window_has_exactly_its_commands`, `the_policy_is_the_reviewed_one`, `only_the_app_can_be_opened`, `a_profile_is_never_used_twice` | |
| S2 | `shows markup and false messages as they are`, `labels_never_clear`, `origin_and_labels_cannot_be_sent`, `shows who wrote each message from its origin`, `scripts/chat-app.mjs` | |
| S3 | `an_unknown_certificate_is_refused`, `a_key_only_goes_to_its_host`, `the_key_only_goes_to_its_provider`, `no_key_goes_to_the_local_server`, `a_model_in_the_cloud_is_refused` | |
| S4 | `copies_started_together_leave_only_one`, `other_errors_are_reported` | Commands in the sandbox cannot reach the pipe: 7 |
| S5 | `no_key_goes_to_the_local_server` | The rest is accepted |
| T1 | `private_data_asks_before_leaving`, `labels_and_origin_are_saved_with_each_part`, `labels_pass_to_the_reply` | Untrusted content in tool results: 7 |
| T2 | | Memory: 8 |
| T3 | `only_the_user_and_the_harness_give_instructions`, `instructions_have_versions`, `a_change_of_instructions_is_in_the_audit`, `a_forged_instruction_is_not_read`, `a_quote_is_never_an_instruction` | Suggestions of the model, if there are any |
| T4 | `paths_cannot_leave_the_root`, `links_cannot_leave_the_root`, `a_link_to_a_file_is_refused`, `writing_does_not_change_a_hard_link`, `network_folders_are_refused`, `windows_names_are_refused` | |
| T5 | | CI checks the dependencies in each pull request (`supply-chain` and `ui` jobs) |
| T6 | `the_installer_has_no_test_features` | Signed updates, if there are any: after 10 |
| T7 | `an_altered_record_is_refused`, `a_record_can_only_be_a_reply`, `a_record_that_is_not_ours_is_not_sent`, `an_invalid_record_does_not_block_the_conversation` | |
| R1 | `every_step_is_in_the_audit_log`, `refused_steps_are_in_the_audit_log`, `a_key_does_not_change_without_a_record` | |
| R2 | `each_entry_seals_the_previous_one`, `a_changed_entry_is_found`, `entries_cannot_be_changed_or_deleted`, `a_changed_audit_log_is_reported` | |
| I1 | `private_data_never_leaves_without_asking`, `only_web_addresses_can_be_opened`, `blocked_addresses_do_not_leave` | Tools that use the network: 7 |
| I2 | `scripts/attack-app.mjs`, `shows an image as its description and address`, `shows where a link really goes and asks the core to open it`, `after_a_no_there_is_a_pause`, `a_yes_without_time_to_read_asks_again` | |
| I3 | `a_secret_is_never_printed`, `no_answer_contains_a_key`, `hides the key and forgets it after saving`, `a_panic_logs_its_place_but_not_its_text`, `debug_leaves_out_the_arguments` | |
| I4 | `internal_addresses_are_refused`, `disguised_addresses_are_refused`, `the_checked_ip_is_the_one_used`, `one_internal_ip_refuses_the_name`, `redirects_are_not_followed`, `a_tool_still_cannot_reach_this_computer` | |
| I5 | `domains_are_saved_for_each_project`, `each_project_sees_only_its_own`, `conversations_of_another_project_are_not_listed`, `never_finds_another_project` | |
| I6 | `a_provider_that_is_not_allowed_gets_nothing`, `a_provider_that_is_not_allowed_has_no_call`, `taking_it_out_between_two_retries_stops_them`, `each_project_has_its_own_list`, `a_restored_copy_allows_nothing_more`, `the_fallback_must_be_allowed`, `the_fallback_obeys_the_project`, `a_refusal_never_changes_the_provider`, `scripts/daily-app.mjs` | |
| I7 | | Context: 5 |
| I8 | `the_texts_are_always_the_same` | |
| I9 | `a_restored_copy_allows_nothing_more` | |
| I10 | `a_model_in_the_cloud_is_refused`, `a_reply_from_the_cloud_is_cut` | |
| D1 | `a_loop_is_stopped`, `a_turn_cannot_pass_its_cost`, `a_limit_without_a_value_does_not_disappear`, `calls_at_the_same_time_cannot_pass_the_limit`, `a_reservation_survives_a_crash` | Limits of the factory: 9 |
| D2 | `a_large_answer_is_cut`, `shows text as it is beyond the limits` | Files: 6 |
| D3 | `a_silent_answer_ends`, `a_slow_answer_ends`, `the_fallback_answers_after_the_retries`, `five_failures_skip_the_retries_for_a_minute` | |
| D4 | `without_a_fallback_nothing_changes`, `the_fallback_obeys_the_limits`, `the_fallback_is_used_once`, `says which model answered in the place of another` | |
| E1 | `a_tool_without_permission_is_refused`, `a_tool_that_asks_always_asks` | |
| E2 | | Sandbox: 7 |
| E3 | `scripts/attack-app.mjs`, `an_approval_works_once`, `two_uses_at_the_same_time_give_one_success`, `a_changed_action_is_refused`, `decide_needs_the_hash_that_was_shown`, `old_requests_expire`, `shows hidden characters as codes`, `does not approve by accident with the keyboard` | |
| E4 | | Factory: 9 |
| E5 | `scripts/attack-app.mjs`, `shows HTML as it was written` | Commands: 7 |
| E6 | | Changes in the working folder: 7 |
