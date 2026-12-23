//! Port of the JUnit test `ConfigurationFragmentPolicyTest`. The Rust policy names a fragment
//! class by its Java simple name and passes its `@StarlarkBuiltin` name beside it.

use std::collections::HashSet;

use blaze_packages::rule_class::configuration_fragment_policy::{
    ConfigurationFragmentPolicy, ConfigurationFragmentPolicyBuilder, MissingFragmentPolicy,
};

// Java: src/test/java/com/google/devtools/build/lib/packages/ConfigurationFragmentPolicyTest.java:34 ConfigurationFragmentPolicyTest.TestFragment
const TEST_FRAGMENT: (&str, Option<&str>) = ("TestFragment", Some("test_fragment"));
// Java: src/test/java/com/google/devtools/build/lib/packages/ConfigurationFragmentPolicyTest.java:37 ConfigurationFragmentPolicyTest.OtherFragment
const OTHER_FRAGMENT: (&str, Option<&str>) = ("OtherFragment", Some("other_fragment"));
// Java: src/test/java/com/google/devtools/build/lib/packages/ConfigurationFragmentPolicyTest.java:40 ConfigurationFragmentPolicyTest.UnknownFragment
const UNKNOWN_FRAGMENT: (&str, Option<&str>) = ("UnknownFragment", Some("unknown_fragment"));
// Java: src/test/java/com/google/devtools/build/lib/packages/ConfigurationFragmentPolicyTest.java:42 ConfigurationFragmentPolicyTest.FragmentA
const FRAGMENT_A: &str = "FragmentA";
// Java: src/test/java/com/google/devtools/build/lib/packages/ConfigurationFragmentPolicyTest.java:44 ConfigurationFragmentPolicyTest.FragmentB
const FRAGMENT_B: &str = "FragmentB";
// Java: src/test/java/com/google/devtools/build/lib/packages/ConfigurationFragmentPolicyTest.java:46 ConfigurationFragmentPolicyTest.FragmentC
const FRAGMENT_C: &str = "FragmentC";

fn is_legal(policy: &ConfigurationFragmentPolicy, fragment: (&str, Option<&str>)) -> bool {
    policy.is_legal_configuration_fragment(fragment.0, fragment.1)
}

fn required(policy: &ConfigurationFragmentPolicy) -> HashSet<&str> {
    policy
        .get_required_configuration_fragments()
        .iter()
        .map(String::as_str)
        .collect()
}

// Java: src/test/java/com/google/devtools/build/lib/packages/ConfigurationFragmentPolicyTest.java:49 ConfigurationFragmentPolicyTest.testMissingFragmentPolicy
#[test]
fn test_missing_fragment_policy() {
    let policy = ConfigurationFragmentPolicyBuilder::new()
        .set_missing_fragment_policy(FRAGMENT_A, MissingFragmentPolicy::Ignore)
        .build();

    assert_eq!(
        policy.get_missing_fragment_policy(FRAGMENT_A),
        MissingFragmentPolicy::Ignore
    );

    let other_policy = ConfigurationFragmentPolicyBuilder::new()
        .set_missing_fragment_policy(FRAGMENT_B, MissingFragmentPolicy::CreateFailActions)
        .build();

    assert_eq!(
        other_policy.get_missing_fragment_policy(FRAGMENT_B),
        MissingFragmentPolicy::CreateFailActions
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/ConfigurationFragmentPolicyTest.java:68 ConfigurationFragmentPolicyTest.testRequiresConfigurationFragments_addsToRequiredSet
#[test]
fn test_requires_configuration_fragments_adds_to_required_set() {
    let policy = ConfigurationFragmentPolicyBuilder::new()
        .requires_configuration_fragments(&[FRAGMENT_A, FRAGMENT_B])
        .requires_configuration_fragments(&[FRAGMENT_B, FRAGMENT_C])
        .build();

    assert_eq!(
        required(&policy),
        HashSet::from([FRAGMENT_A, FRAGMENT_B, FRAGMENT_C])
    );
    assert_eq!(policy.get_required_configuration_fragments().len(), 3);
}

// Java: src/test/java/com/google/devtools/build/lib/packages/ConfigurationFragmentPolicyTest.java:82 ConfigurationFragmentPolicyTest.testRequiresConfigurationFragments_mapSetsLegalityByStarlarkModuleName_noRequires
#[test]
fn test_requires_configuration_fragments_map_sets_legality_by_starlark_module_name_no_requires() {
    let policy = ConfigurationFragmentPolicyBuilder::new()
        .requires_configuration_fragments_by_starlark_builtin_name(&["test_fragment".to_owned()])
        .build();

    assert!(policy.get_required_configuration_fragments().is_empty());

    assert!(is_legal(&policy, TEST_FRAGMENT));
    assert!(is_legal(&policy, TEST_FRAGMENT));

    assert!(!is_legal(&policy, OTHER_FRAGMENT));

    assert!(!is_legal(&policy, UNKNOWN_FRAGMENT));
    assert!(!is_legal(&policy, UNKNOWN_FRAGMENT));
}

// Java: src/test/java/com/google/devtools/build/lib/packages/ConfigurationFragmentPolicyTest.java:100 ConfigurationFragmentPolicyTest.testIncludeConfigurationFragmentsFrom_mergesWithExistingFragmentSet
#[test]
fn test_include_configuration_fragments_from_merges_with_existing_fragment_set() {
    let base_policy = ConfigurationFragmentPolicyBuilder::new()
        .requires_configuration_fragments_by_starlark_builtin_name(&["test_fragment".to_owned()])
        .requires_configuration_fragments(&[FRAGMENT_A, FRAGMENT_B])
        .build();
    let added_policy = ConfigurationFragmentPolicyBuilder::new()
        .requires_configuration_fragments_by_starlark_builtin_name(&["other_fragment".to_owned()])
        .requires_configuration_fragments(&[FRAGMENT_C])
        .build();
    let combined_policy = ConfigurationFragmentPolicyBuilder::new()
        .include_configuration_fragments_from(&base_policy)
        .include_configuration_fragments_from(&added_policy)
        .build();

    assert_eq!(
        required(&combined_policy),
        HashSet::from([FRAGMENT_A, FRAGMENT_B, FRAGMENT_C])
    );
    assert_eq!(
        combined_policy.get_required_configuration_fragments().len(),
        3
    );
    assert!(is_legal(&combined_policy, TEST_FRAGMENT));
    assert!(is_legal(&combined_policy, OTHER_FRAGMENT));
}
