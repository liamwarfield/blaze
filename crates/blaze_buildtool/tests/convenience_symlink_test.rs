//! Port of `src/test/java/com/google/devtools/build/lib/buildtool/ConvenienceSymlinkTest.java`.
//!
//! moved: every case runs in `blaze_buildtool_testing/tests/convenience_symlink_test.rs`, once
//! per `mergedAnalysisExecution` (`<case>_merged_analysis_execution_false` and `_true`): the
//! cases need `BuildIntegrationTestCase`, which lives in blaze_buildtool_testing, above this
//! crate. The cases moved:
//!
//! - `sanity_check_files_have_null_configurations`
//! - `sanity_check_output_directory`
//! - `building_nothing_unsets_symlinks`
//! - `building_only_targets_with_null_configurations_unsets_symlinks`
//! - `building_targets_with_different_output_directories_unsets_symlinks_if_none_are_top_level`
//! - `building_targets_with_different_output_directories_sets_symlinks_if_any_are_top_level`
//! - `building_targets_with_same_configuration_sets_symlinks`
//! - `building_same_configuration_targets_with_different_configuration_deps_sets_symlinks`
//! - `different_configuration_same_output_directory_sets_symlinks`
//! - `null_configuration_with_other_matching_output_dir_sets_symlinks`
//! - `setting_symlinks_replaces_symlinks_already_present`
//! - `setting_symlinks_creates_symlinks_if_not_already_present`
//! - `genfiles_link_omitted_with_incompatible_flag`
//! - `genfiles_link_present_without_incompatible_flag`
//! - `setting_symlinks_does_not_replace_normal_files_already_present`
//! - `setting_symlinks_does_not_replace_directories_already_present`
//! - `setting_symlinks_replaces_symlinks_even_if_not_pointing_inside_exec_root`
//! - `setting_symlinks_creates_directories_if_needed`
//! - `setting_symlinks_does_nothing_when_parent_exists_and_is_not_a_directory`
//! - `setting_symlinks_uses_existing_or_populated_parent_directory_as_normal`
//! - `setting_symlinks_ignores_symlinks_with_different_prefix`
//! - `unsetting_symlinks_removes_configuration_symlinks_if_already_present`
//! - `unsetting_symlinks_succeeds_if_not_already_present`
//! - `unsetting_symlinks_does_not_remove_normal_files_already_present`
//! - `unsetting_symlinks_does_not_remove_directories_already_present`
//! - `unsetting_symlinks_removes_symlinks_even_if_not_pointing_inside_exec_root`
//! - `unsetting_symlinks_ignores_symlinks_with_different_prefix`
//! - `symlink_prefix_special_no_create_value_does_not_create_or_delete_symlinks`
//! - `convenience_symlinks_ignore_leave_symlinks_untouched`
//! - `convenience_symlinks_normal_create_symlinks`
//! - `convenience_symlinks_clean_deletes_and_does_not_create_symlinks`
