//! Blaze-only tests of the REPOSITORY_MAPPING builtins case and of where the loading functions
//! take the tools repository from, over [`FakeRepos`]. Java's
//! RepositoryMappingFunctionTest.builtinsRepo is ported in blaze_sky_top
//! (`tests::repository_mapping_function_test::builtins_repo`).

use std::sync::Arc;

use blaze_cmdline::repository_name::BUILTINS;
use blaze_packages::native_rules::rule_class_provider::{
    RuleClassProvider, RuleClassProviderBuilder,
};
use blaze_starlark::env::NativeRegistry;

use crate::repos::{RepositoryMappingKey, RepositoryMappingValue};
use crate::skyframe_executor::LoadingFunctionsConfig;
use crate::test_util::{FakeRepos, TestSetup, value_of};

/// A setup over [`FakeRepos`] whose loading functions take the given rule class provider.
fn setup_with_provider(rule_class_provider: RuleClassProvider) -> TestSetup {
    let mut setup = TestSetup::new(FakeRepos::default());
    setup.config = LoadingFunctionsConfig::for_bazel(
        setup.config.directories.clone(),
        Arc::new(FakeRepos::default()),
        Arc::new(NativeRegistry::new()),
        crate::test_util::minimal_starlark_environment(),
        Arc::new(rule_class_provider),
    );
    setup
}

/// A rule class provider without a tools repository (no module called `setToolsRepository`):
/// `@_builtins` gets the default builtins mapping, nothing of `@bazel_tools`.
// No Java test: RepositoryMappingFunction.java:85 (computeInternal, the builtins case without a
// tools repository).
#[test]
fn blaze_only_builtins_mapping_without_tools_repository_is_the_default() {
    let setup = setup_with_provider(RuleClassProviderBuilder::new().build());
    assert_eq!(
        setup.config.tools_repository, None,
        "FAILED: tools repository"
    );
    let evaluator = setup.evaluator();
    let value = value_of(&evaluator, RepositoryMappingKey::key(BUILTINS.clone()));
    assert_eq!(
        *value,
        RepositoryMappingValue::default_value_for_builtins_repo(),
        "FAILED: builtins mapping"
    );
}

/// Bazel's provider sets `@bazel_tools`, and the loading functions take it from the provider.
// No Java test: BazelRuleClassProvider.java:214 (setup: setToolsRepository(BAZEL_TOOLS)).
#[test]
fn blaze_only_tools_repository_comes_from_the_rule_class_provider() {
    let setup = setup_with_provider(RuleClassProvider::create_bazel());
    assert_eq!(
        setup.config.tools_repository,
        Some(blaze_cmdline::repository_name::BAZEL_TOOLS.clone()),
        "FAILED: tools repository"
    );
}
