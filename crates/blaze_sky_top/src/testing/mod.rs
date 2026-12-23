//! The analysis test harness: the Rust equivalent of Java's `BuildViewTestCase` /
//! `AnalysisTestCase` (src/test/java/com/google/devtools/build/lib/analysis/util/) with the
//! Bazel analysis mock (`BazelAnalysisMock`, `MockToolsConfig`, `MockPlatformSupport`, ...).
//!
//! Compiled for this crate's tests and, with the `testing` feature, for other crates' tests.
//! See `build_view_test_case.rs` for the differences from the Java test environment.

pub mod action_tester;
pub mod actions_test_util;
pub mod analysis_mock;
pub mod analysis_test_util;
pub mod arena_release;
pub mod build_view_test_case;
pub mod configuration_test_case;
pub mod cpp;
pub mod dummy_test_fragment;
pub mod fake_registry;
pub mod feature_flag_setter_rule;
pub mod java;
pub mod java_test_util;
pub mod mock_cc_support;
pub mod mock_java_python_support;
pub mod mock_tools_config;
pub mod quiescing_executors_for_testing;
pub mod rule_context_for_testing;
pub mod scratch;
pub mod scratch_attribute_writer;
pub mod test_aspects;
pub mod test_constants;
pub mod test_deps;
pub mod test_rule_class_provider;
pub mod test_starlark_builtin;

pub use configuration_test_case::ConfigurationTestCase;
pub use fake_registry::{FakeRegistry, create_module_key};

pub use build_view_test_case::{
    AnalysisTestCase, BuildViewTestCase, Flag, FlagBuilder, InjectedPrecomputedValue, UpdateError,
    assert_contains_at_least_in_order, assert_contains_exactly, assert_contains_exactly_in_order,
    assert_contains_sublist, assert_contains_sublist_with_message, base_artifact_names,
    base_names_of, exec_paths, get_data_runfiles, get_default_runfiles, get_executable,
    get_files_to_build, get_files_to_run, get_output_group, has_error, pretty_artifact_names,
};
