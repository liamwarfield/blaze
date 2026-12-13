//! Java's `ConfiguredTargetQuerySemanticsTest` (src/test/java/com/google/devtools/build/lib/query2/cquery/ConfiguredTargetQuerySemanticsTest.java):
//! `AbstractQueryTest`, `PostAnalysisQueryTest` and `ConfiguredTargetQueryTest` on a
//! `ConfiguredTargetQueryEnvironment`, `--nokeep_going`.

mod common;

use common::{AbstractQueryTest, Suite};

#[test]
fn test_algebraic_set_operations() {
    common::abstract_query_tests::test_algebraic_set_operations(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_algebraic_set_operations_many_operands() {
    common::abstract_query_tests::test_algebraic_set_operations_many_operands(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_all_paths_operator() {
    common::abstract_query_tests::test_all_paths_operator(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_aspect_on_rule_without_declared_providers() {
    common::abstract_query_tests::test_aspect_on_rule_without_declared_providers(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_attr_on_package_default_visibility() {
    common::abstract_query_tests::test_attr_on_package_default_visibility(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_attr_operator() {
    common::abstract_query_tests::test_attr_operator(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_attr_operator_on_booleans() {
    common::abstract_query_tests::test_attr_operator_on_booleans(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_attr_operator_on_name() {
    common::abstract_query_tests::test_attr_operator_on_name(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_big_expression() {
    common::abstract_query_tests::test_big_expression(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_bounded_deps_streaming() {
    common::abstract_query_tests::test_bounded_deps_streaming(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_bounded_rdeps_streaming() {
    common::abstract_query_tests::test_bounded_rdeps_streaming(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_deep_nested_let() {
    common::run_with_large_stack(|| {
        common::abstract_query_tests::test_deep_nested_let(&mut AbstractQueryTest::new(
            Suite::Cquery,
        ))
    });
}

#[test]
fn test_default_visibility_returned_in_deps() {
    common::abstract_query_tests::test_default_visibility_returned_in_deps(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_default_visibility_returned_in_deps_for_input_files() {
    common::abstract_query_tests::test_default_visibility_returned_in_deps_for_input_files(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_deps() {
    common::abstract_query_tests::test_deps(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_deps_does_not_include_build_files() {
    common::abstract_query_tests::test_deps_does_not_include_build_files(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_executables_query() {
    common::abstract_query_tests::test_executables_query(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_external_repo_all_targets_below() {
    common::abstract_query_tests::test_external_repo_all_targets_below(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_external_repo_all_targets_in_package() {
    common::abstract_query_tests::test_external_repo_all_targets_in_package(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_filter_operator() {
    common::abstract_query_tests::test_filter_operator(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_includes_returned_in_deps() {
    common::abstract_query_tests::test_includes_returned_in_deps(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_kind_operator() {
    common::abstract_query_tests::test_kind_operator(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_label_flag_default_appears_in_deps_query() {
    common::abstract_query_tests::test_label_flag_default_appears_in_deps_query(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_label_setting_default_appears_in_deps_query() {
    common::abstract_query_tests::test_label_setting_default_appears_in_deps_query(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_native_rule_toolchain_deps() {
    common::abstract_query_tests::test_native_rule_toolchain_deps(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_nested_let_expressions() {
    common::abstract_query_tests::test_nested_let_expressions(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_nodep_deps_default_is_true() {
    common::abstract_query_tests::test_nodep_deps_default_is_true(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_null_attr_operator() {
    common::abstract_query_tests::test_null_attr_operator(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_path_operators_with_output_file() {
    common::abstract_query_tests::test_path_operators_with_output_file(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_query_starlark_aspect_with_parameters() {
    common::abstract_query_tests::test_query_starlark_aspect_with_parameters(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_query_starlark_aspects() {
    common::abstract_query_tests::test_query_starlark_aspects(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_query_starlark_aspects_no_implicit_deps() {
    common::abstract_query_tests::test_query_starlark_aspects_no_implicit_deps(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_query_time_loading_of_target_pattern_happy_path() {
    common::abstract_query_tests::test_query_time_loading_of_target_pattern_happy_path(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_rdeps() {
    common::abstract_query_tests::test_rdeps(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_regression1267510() {
    common::abstract_query_tests::test_regression1267510(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_regression1352570() {
    common::abstract_query_tests::test_regression1352570(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_rule_output_ambiguity_isnt_fatal() {
    common::abstract_query_tests::test_rule_output_ambiguity_isnt_fatal(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_scope_of_let_expressions() {
    common::abstract_query_tests::test_scope_of_let_expressions(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_some_operator_count_parameter_not_equal_actual_count() {
    common::abstract_query_tests::test_some_operator_count_parameter_not_equal_actual_count(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_some_operator_nested_some_test() {
    common::abstract_query_tests::test_some_operator_nested_some_test(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_some_operator_no_count_parameter() {
    common::abstract_query_tests::test_some_operator_no_count_parameter(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_some_path_operator() {
    common::abstract_query_tests::test_some_path_operator(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_some_path_operator_ordering() {
    common::abstract_query_tests::test_some_path_operator_ordering(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_starlark_diamond_equality() {
    common::abstract_query_tests::test_starlark_diamond_equality(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_starlark_rule_toolchain_deps() {
    common::abstract_query_tests::test_starlark_rule_toolchain_deps(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_subdir_symlink_cycle() {
    common::abstract_query_tests::test_subdir_symlink_cycle(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_target_literals() {
    common::abstract_query_tests::test_target_literals(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_unconditional_query_exception() {
    common::abstract_query_tests::test_unconditional_query_exception(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_unsuccessful_inner_future_in_nested_let_transform_async_fast_path() {
    common::abstract_query_tests::test_unsuccessful_inner_future_in_nested_let_transform_async_fast_path(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn bounded_deps_with_error() {
    common::post_analysis_query_tests::bounded_deps_with_error(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn label_points_to_multiple_configured_targets() {
    common::post_analysis_query_tests::label_points_to_multiple_configured_targets(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_bad_target_literals() {
    common::post_analysis_query_tests::test_bad_target_literals(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_default_visibility_returned_in_deps_non_empty_dependency_filter() {
    common::post_analysis_query_tests::test_default_visibility_returned_in_deps_non_empty_dependency_filter(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_equality_of_ordered_thread_safe_immutable_set() {
    common::post_analysis_query_tests::test_equality_of_ordered_thread_safe_immutable_set(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_genquery_scope() {
    common::post_analysis_query_tests::test_genquery_scope(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_graph_order_of_wildcards() {
    common::post_analysis_query_tests::test_graph_order_of_wildcards(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_implicit_deps_on_output_file() {
    common::post_analysis_query_tests::test_implicit_deps_on_output_file(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_let() {
    common::post_analysis_query_tests::test_let(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_no_implicit_deps_cc_toolchains() {
    common::post_analysis_query_tests::test_no_implicit_deps_cc_toolchains(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_no_implicit_deps_from_auto_exec_groups_auto_exec_groups_enabled() {
    common::post_analysis_query_tests::test_no_implicit_deps_from_auto_exec_groups_auto_exec_groups_enabled(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_no_implicit_deps_from_custom_exec_groups_auto_exec_groups_enabled() {
    common::post_analysis_query_tests::test_no_implicit_deps_from_custom_exec_groups_auto_exec_groups_enabled(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_no_implicit_deps_on_output_file() {
    common::post_analysis_query_tests::test_no_implicit_deps_on_output_file(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_no_implicit_deps_starlark_toolchains() {
    common::post_analysis_query_tests::test_no_implicit_deps_starlark_toolchains(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_nodep_deps_false() {
    common::post_analysis_query_tests::test_nodep_deps_false(&mut AbstractQueryTest::new(
        Suite::Cquery,
    ));
}

#[test]
fn test_non_idempotent_rule_transition() {
    common::post_analysis_query_tests::test_non_idempotent_rule_transition(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_non_idempotent_rule_transition_transitioned_config_is_also_toplevel() {
    common::post_analysis_query_tests::test_non_idempotent_rule_transition_transitioned_config_is_also_toplevel(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_set() {
    common::post_analysis_query_tests::test_set(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_target_literal_with_missing_targets() {
    common::post_analysis_query_tests::test_target_literal_with_missing_targets(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_visible_with_non_package_group_visibility() {
    common::post_analysis_query_tests::test_visible_with_non_package_group_visibility(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_visible_with_package_group_with_non_package_group_includes() {
    common::post_analysis_query_tests::test_visible_with_package_group_with_non_package_group_includes(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_wildcards_dont_load_unnecessary_packages() {
    common::post_analysis_query_tests::test_wildcards_dont_load_unnecessary_packages(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

// Java: testutil/PostAnalysisQueryTest.java aliasMinus
#[test]
fn alias_minus() {
    common::post_analysis_query_tests::alias_minus(&mut AbstractQueryTest::new(Suite::Cquery));
}

// Java: testutil/PostAnalysisQueryTest.java inconsistentSkyQueryIncremental
#[test]
#[ignore = "waits on BuildViewTestCase holding a DelegatingSyscallCache given to the executor, with a setter (AnalysisTestCase.java:163/:170/:208, PostAnalysisQueryHelper.java:113/:365); blaze_sky_top testing/build_view_test_case.rs has none"]
fn inconsistent_sky_query_incremental() {}

// Java: testutil/PostAnalysisQueryTest.java testBuildfilesFunctionDoesNotWork
#[test]
fn test_buildfiles_function_does_not_work() {
    common::post_analysis_query_tests::test_buildfiles_function_does_not_work(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

// Java: testutil/PostAnalysisQueryTest.java testMultipleTopLevelConfigurations
#[test]
#[ignore = "waits on a native test transition (PostAnalysisQueryTest.java:707 FooPatchRuleTransitionFactory / :733 FooPatchTransition): blaze_analysis config/transitions.rs:1379 create_native is unreachable! for every name but NoConfigTransition and ConfigurationTransition (:369) has no variant for a transition defined outside blaze_analysis; blaze_packages TransitionFactory::Native (transition_factory.rs:60) carries no payload"]
fn test_multiple_top_level_configurations() {}

// Java: testutil/PostAnalysisQueryTest.java testMultipleTopLevelConfigurations_multipleConfigsPrefersTopLevel
#[test]
#[ignore = "waits on a native test transition (PostAnalysisQueryTest.java:707 FooPatchRuleTransitionFactory / :733 FooPatchTransition): blaze_analysis config/transitions.rs:1379 create_native is unreachable! for every name but NoConfigTransition and ConfigurationTransition (:369) has no variant for a transition defined outside blaze_analysis; blaze_packages TransitionFactory::Native (transition_factory.rs:60) carries no payload"]
fn test_multiple_top_level_configurations_multiple_configs_prefers_top_level() {}

// Java: testutil/PostAnalysisQueryTest.java testNoImplicitDeps
#[test]
#[ignore = "waits on a LateBoundDefault.fromConstantForTesting arm (Attribute.java:1641) in blaze_sky_analysis late_bound_defaults.rs:66 resolve"]
fn test_no_implicit_deps() {}

// Java: testutil/PostAnalysisQueryTest.java testNoImplicitDeps_computedDefault
#[test]
fn test_no_implicit_deps_computed_default() {
    common::post_analysis_query_tests::test_no_implicit_deps_computed_default(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

// Java: testutil/PostAnalysisQueryTest.java testNoImplicitDeps_platformDeps
#[test]
fn test_no_implicit_deps_platform_deps() {
    common::post_analysis_query_tests::test_no_implicit_deps_platform_deps(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

// Java: testutil/PostAnalysisQueryTest.java testNoImplicitDeps_toolchains
#[test]
fn test_no_implicit_deps_toolchains() {
    common::post_analysis_query_tests::test_no_implicit_deps_toolchains(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

// Java: testutil/PostAnalysisQueryTest.java testSiblingsFunctionDoesNotWork
#[test]
fn test_siblings_function_does_not_work() {
    common::post_analysis_query_tests::test_siblings_function_does_not_work(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

// Java: testutil/PostAnalysisQueryTest.java testVisibleFunctionDoesNotWork
#[test]
fn test_visible_function_does_not_work() {
    common::post_analysis_query_tests::test_visible_function_does_not_work(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_aspect_deps_appear_in_cquery_deps() {
    common::configured_target_query_semantics_tests::test_aspect_deps_appear_in_cquery_deps(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_aspect_deps_appear_in_cquery_rdeps() {
    common::configured_target_query_semantics_tests::test_aspect_deps_appear_in_cquery_rdeps(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_aspect_on_aspect_deps_appear_in_cquery_deps() {
    common::configured_target_query_semantics_tests::test_aspect_on_aspect_deps_appear_in_cquery_deps(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_config_config_hash() {
    common::configured_target_query_semantics_tests::test_config_config_hash(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_config_expr_argument_failure() {
    common::configured_target_query_semantics_tests::test_config_expr_argument_failure(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_config_function_refines_multiple_matches() {
    common::configured_target_query_semantics_tests::test_config_function_refines_multiple_matches(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_config_null_config() {
    common::configured_target_query_semantics_tests::test_config_null_config(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_configuration_respected() {
    common::configured_target_query_semantics_tests::test_configuration_respected(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_label_expressions_matches_all_configured_targets_with_label() {
    common::configured_target_query_semantics_tests::test_label_expressions_matches_all_configured_targets_with_label(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_materializer_rule_query() {
    common::configured_target_query_semantics_tests::test_materializer_rule_query(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_materializer_rule_real_deps_query() {
    common::configured_target_query_semantics_tests::test_materializer_rule_real_deps_query(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_multiple_top_level_configurations_null_configs() {
    common::configured_target_query_semantics_tests::test_multiple_top_level_configurations_null_configs(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_only_selected_dormant_deps_returned() {
    common::configured_target_query_semantics_tests::test_only_selected_dormant_deps_returned(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_recursive_target_pattern_never_throws_error() {
    common::configured_target_query_semantics_tests::test_recursive_target_pattern_never_throws_error(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_recursive_target_pattern_outside_of_scope_fails_gracefully() {
    common::configured_target_query_semantics_tests::test_recursive_target_pattern_outside_of_scope_fails_gracefully(&mut AbstractQueryTest::new(Suite::Cquery));
}

#[test]
fn test_some_path_dep_in_custom_configuration() {
    common::configured_target_query_semantics_tests::test_some_path_dep_in_custom_configuration(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

#[test]
fn test_toolchain_propagating_aspect_deps_appear_in_cquery_deps() {
    common::configured_target_query_semantics_tests::test_toolchain_propagating_aspect_deps_appear_in_cquery_deps(&mut AbstractQueryTest::new(Suite::Cquery));
}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testAlias_filtering
#[test]
fn test_alias_filtering() {
    common::configured_target_query_semantics_tests::test_alias_filtering(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testAttrRespectsConfiguration
#[test]
fn test_attr_respects_configuration() {
    common::configured_target_query_semantics_tests::test_attr_respects_configuration(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testConfig_configHashPrefix
#[test]
fn test_config_config_hash_prefix() {
    common::configured_target_query_semantics_tests::test_config_config_hash_prefix(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testConfig_configHashUnknownPrefix
#[test]
fn test_config_config_hash_unknown_prefix() {
    common::configured_target_query_semantics_tests::test_config_config_hash_unknown_prefix(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testConfig_target
#[test]
fn test_config_target() {
    common::configured_target_query_semantics_tests::test_config_target(
        &mut AbstractQueryTest::new(Suite::Cquery),
    );
}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testExecTransitionNotFilteredByNoToolDeps
#[test]
fn test_exec_transition_not_filtered_by_no_tool_deps() {
    common::configured_target_query_semantics_tests::test_exec_transition_not_filtered_by_no_tool_deps(&mut AbstractQueryTest::new(Suite::Cquery));
}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testGetPrerequisitesFromAliasReturnsActualPrerequisites
#[test]
fn test_get_prerequisites_from_alias_returns_actual_prerequisites() {
    common::configured_target_query_semantics_tests::test_get_prerequisites_from_alias_returns_actual_prerequisites(&mut AbstractQueryTest::new(Suite::Cquery));
}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testLabelFunction_getCorrectlyConfiguredDeps
#[test]
#[ignore = "waits on a native test transition (PostAnalysisQueryTest.java:681 FooPatchAttrTransitionFactory, :761 FooSplitTransitionFactory): blaze_analysis config/transitions.rs:1379 create_native is unreachable! for every name but NoConfigTransition and ConfigurationTransition (:369) has no variant for a transition defined outside blaze_analysis; blaze_packages TransitionFactory::Native (transition_factory.rs:60) carries no payload"]
fn test_label_function_get_correctly_configured_deps() {}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testLabelFunction_getsCorrectConfigurations
#[test]
#[ignore = "waits on a native test transition (PostAnalysisQueryTest.java:681 FooPatchAttrTransitionFactory, :761 FooSplitTransitionFactory): blaze_analysis config/transitions.rs:1379 create_native is unreachable! for every name but NoConfigTransition and ConfigurationTransition (:369) has no variant for a transition defined outside blaze_analysis; blaze_packages TransitionFactory::Native (transition_factory.rs:60) carries no payload"]
fn test_label_function_gets_correct_configurations() {}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testLabelsFunction_errorsOnBadAttribute
#[test]
#[ignore = "waits on a native test transition (PostAnalysisQueryTest.java:681 FooPatchAttrTransitionFactory, :761 FooSplitTransitionFactory): blaze_analysis config/transitions.rs:1379 create_native is unreachable! for every name but NoConfigTransition and ConfigurationTransition (:369) has no variant for a transition defined outside blaze_analysis; blaze_packages TransitionFactory::Native (transition_factory.rs:60) carries no payload"]
fn test_labels_function_errors_on_bad_attribute() {}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testLabelsFunction_labelListAttribute
#[test]
#[ignore = "waits on a native test transition (PostAnalysisQueryTest.java:681 FooPatchAttrTransitionFactory, :761 FooSplitTransitionFactory): blaze_analysis config/transitions.rs:1379 create_native is unreachable! for every name but NoConfigTransition and ConfigurationTransition (:369) has no variant for a transition defined outside blaze_analysis; blaze_packages TransitionFactory::Native (transition_factory.rs:60) carries no payload"]
fn test_labels_function_label_list_attribute() {}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testLabelsFunction_nonLabelAttribute
#[test]
#[ignore = "waits on a native test transition (PostAnalysisQueryTest.java:681 FooPatchAttrTransitionFactory, :761 FooSplitTransitionFactory): blaze_analysis config/transitions.rs:1379 create_native is unreachable! for every name but NoConfigTransition and ConfigurationTransition (:369) has no variant for a transition defined outside blaze_analysis; blaze_packages TransitionFactory::Native (transition_factory.rs:60) carries no payload"]
fn test_labels_function_non_label_attribute() {}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testLabelsFunction_splitTransitionAttribute
#[test]
#[ignore = "waits on a native test transition (PostAnalysisQueryTest.java:681 FooPatchAttrTransitionFactory, :761 FooSplitTransitionFactory): blaze_analysis config/transitions.rs:1379 create_native is unreachable! for every name but NoConfigTransition and ConfigurationTransition (:369) has no variant for a transition defined outside blaze_analysis; blaze_packages TransitionFactory::Native (transition_factory.rs:60) carries no payload"]
fn test_labels_function_split_transition_attribute() {}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testQueryHandlesDroppingFragments
#[test]
#[ignore = "waits on a native test transition (ConfiguredTargetQuerySemanticsTest.java:645 RemoveTestOptionsTransitionFactory): blaze_analysis config/transitions.rs:1379 create_native is unreachable! for every name but NoConfigTransition and ConfigurationTransition (:369) has no variant for a transition defined outside blaze_analysis; blaze_packages TransitionFactory::Native (transition_factory.rs:60) carries no payload"]
fn test_query_handles_dropping_fragments() {}

// Java: cquery/ConfiguredTargetQuerySemanticsTest.java testTopLevelTransition
#[test]
#[ignore = "waits on a native test transition (PostAnalysisQueryTest.java:707 FooPatchRuleTransitionFactory / :733 FooPatchTransition): blaze_analysis config/transitions.rs:1379 create_native is unreachable! for every name but NoConfigTransition and ConfigurationTransition (:369) has no variant for a transition defined outside blaze_analysis; blaze_packages TransitionFactory::Native (transition_factory.rs:60) carries no payload"]
fn test_top_level_transition() {}
