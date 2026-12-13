//! Java's `SyntheticAttributeHashCalculatorTest`
//! (src/test/java/com/google/devtools/build/lib/query2/query/output/SyntheticAttributeHashCalculatorTest.java).
//!
//! PORT: Java's test extends `PackageLoadingTestCase`; Blaze's `PackageLoadingTestCase` is
//! private to blaze_sky_loading's unit tests, so these tests load packages with the public
//! `BuildViewTestCase` harness, which gives the same `scratch`, `getTarget`, `invalidatePackages`
//! and fail-fast handler.

use std::collections::HashMap;
use std::sync::Arc;

use blaze_packages::target::Rule;
use blaze_protos::blaze_query::Attribute as AttributePb;
use blaze_protos::blaze_query::attribute::Discriminator;
use blaze_query::query::output::synthetic_attribute_hash_calculator::SyntheticAttributeHashCalculator;
use blaze_sky_top::testing::build_view_test_case::BuildViewTestCase;
use blaze_vfs::DigestHashFunction;

/// `(Rule) getTarget(label)`.
fn get_rule(t: &mut BuildViewTestCase, label: &str) -> Arc<Rule> {
    let target = t
        .get_target(label)
        .unwrap_or_else(|e| panic!("getTarget({label}) failed: {e:?}"));
    target
        .as_rule()
        .unwrap_or_else(|| panic!("ClassCastException: {label} is not a Rule"))
        .clone()
}

/// `SyntheticAttributeHashCalculator.compute(rule, serializedAttributes, extraDataForAttrHash,
/// DigestHashFunction.SHA256.getHashFunction(), includeAttributeSourceAspects,
/// includeStarlarkRuleEnv)`.
fn compute(
    rule: &Rule,
    serialized_attributes: &HashMap<String, AttributePb>,
    extra_data_for_attr_hash: &str,
    include_attribute_source_aspects: bool,
    include_starlark_rule_env: bool,
) -> String {
    SyntheticAttributeHashCalculator::compute(
        rule,
        serialized_attributes,
        extra_data_for_attr_hash,
        DigestHashFunction::Sha256,
        include_attribute_source_aspects,
        include_starlark_rule_env,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/query2/query/output/SyntheticAttributeHashCalculatorTest.java:36 SyntheticAttributeHashCalculatorTest.testComputeAttributeChangeChangesHash
#[test]
fn test_compute_attribute_change_changes_hash() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/BUILD",
        &["genrule(name='x', cmd='touch $@', outs=['y'])"],
    );
    let rule_before = get_rule(&mut t, "//pkg:x");
    t.scratch.overwrite_file(
        "pkg/BUILD",
        &["genrule(name='x', cmd='touch $@', outs=['z'])"],
    );
    t.invalidate_packages();
    let rule_after = get_rule(&mut t, "//pkg:x");
    let hash_before = compute(&rule_before, &HashMap::new(), "", false, true);
    let hash_after = compute(&rule_after, &HashMap::new(), "", false, true);
    assert_ne!(hash_before, hash_after);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/query/output/SyntheticAttributeHashCalculatorTest.java:65 SyntheticAttributeHashCalculatorTest.testComputeLocationDoesntChangeHash
#[test]
fn test_compute_location_doesnt_change_hash() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/BUILD",
        &["genrule(name='x', cmd='touch $@', outs=['y'])"],
    );
    let rule_before = get_rule(&mut t, "//pkg:x");
    t.scratch.overwrite_file(
        "pkg/BUILD",
        &[r#"genrule(
    name = "rule_that_moves_x",
    outs = ["whatever"],
    cmd = "touch $@",
)
genrule(
    name = "x",
    outs = ["y"],
    cmd = "touch $@",
)
"#],
    );
    t.invalidate_packages();
    let rule_after = get_rule(&mut t, "//pkg:x");
    let hash_before = compute(&rule_before, &HashMap::new(), "", false, true);
    let hash_after = compute(&rule_after, &HashMap::new(), "", false, true);
    assert_eq!(hash_before, hash_after);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/query/output/SyntheticAttributeHashCalculatorTest.java:108 SyntheticAttributeHashCalculatorTest.testComputeSerializedAttributesUsedOverAvailable
#[test]
fn test_compute_serialized_attributes_used_over_available() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/BUILD",
        &["genrule(name='x', cmd='touch $@', outs=['y'])"],
    );
    let rule = get_rule(&mut t, "//pkg:x");
    let hash_before = compute(&rule, &HashMap::new(), "", false, true);
    // PORT: Java keys the map by the `Attribute` object
    // (`rule.getRuleClassObject().getAttributeProvider().getAttributeByName("cmd")`); Blaze's
    // `compute` keys it by attribute name.
    let mut dummy = AttributePb {
        name: "dummy".to_owned(),
        string_value: Some("hi".to_owned()),
        ..Default::default()
    };
    dummy.set_type(Discriminator::String);
    let serialized_attributes = HashMap::from([("cmd".to_owned(), dummy)]);
    let hash_after = compute(&rule, &serialized_attributes, "", false, true);
    assert_ne!(hash_before, hash_after);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/query/output/SyntheticAttributeHashCalculatorTest.java:143 SyntheticAttributeHashCalculatorTest.testComputeExtraDataChangesHash
#[test]
fn test_compute_extra_data_changes_hash() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/BUILD",
        &["genrule(name='x', cmd='touch $@', outs=['y'])"],
    );
    let rule = get_rule(&mut t, "//pkg:x");
    let hash_before = compute(&rule, &HashMap::new(), "", false, true);
    let hash_after = compute(&rule, &HashMap::new(), "blahblaah", false, true);
    assert_ne!(hash_before, hash_after);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/query/output/SyntheticAttributeHashCalculatorTest.java:169 SyntheticAttributeHashCalculatorTest.testComputePackageErrorStatusChangesHash
#[test]
fn test_compute_package_error_status_changes_hash() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/BUILD",
        &["genrule(name='x', cmd='touch $@', outs=['y'])"],
    );
    let rule_before = get_rule(&mut t, "//pkg:x");

    // Remove fail-fast handler, we're intentionally creating a package with errors.
    t.remove_fail_fast_handler();
    t.scratch.overwrite_file(
        "pkg/BUILD",
        &[r#"genrule(
    name = "x",
    outs = ["z"],
    cmd = "touch $@",
)

genrule(name = "missing_attributes")
"#],
    );
    t.invalidate_packages();
    let rule_after = get_rule(&mut t, "//pkg:x");
    assert!(rule_after.contains_errors());

    let hash_before = compute(&rule_before, &HashMap::new(), "", false, true);
    let hash_after = compute(&rule_after, &HashMap::new(), "", false, true);
    assert_ne!(hash_before, hash_after);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/query/output/SyntheticAttributeHashCalculatorTest.java:211 SyntheticAttributeHashCalculatorTest.testComputeIncludeAttributeSourceAspectsChangesHash
#[test]
fn test_compute_include_attribute_source_aspects_changes_hash() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/defs.bzl",
        &[r#"def _test_aspect_impl(target, ctx):
    return []

test_aspect = aspect(
    implementation = _test_aspect_impl,
    attr_aspects = ["deps"],
    attrs = {
        "_aspect_attr_1": attr.label(default = "//a:c"),
        "_aspect_attr_2": attr.label(default = "//a:d"),
    },
)

def _lib_impl(ctx):
    return

test_lib = rule(
    implementation = _lib_impl,
    attrs = {
        "deps": attr.label_list(aspects = [test_aspect]),
    },
)
"#],
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load("defs.bzl", "test_lib")

test_lib(
    name = "a",
    deps = [":b"],
)

test_lib(name = "b")
"#],
    );
    let rule = get_rule(&mut t, "//a:a");

    let hash_with_attribute_aspects = compute(&rule, &HashMap::new(), "", true, true);
    let hash_without_attribute_aspects = compute(&rule, &HashMap::new(), "", false, true);
    assert_ne!(hash_with_attribute_aspects, hash_without_attribute_aspects);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/query/output/SyntheticAttributeHashCalculatorTest.java:272 SyntheticAttributeHashCalculatorTest.testStarlarkRuleEnvChanges
fn starlark_rule_env_changes(include_starlark_rule_env: bool) {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/defs.bzl",
        &[r#"def _lib_impl(ctx):
    return "old"

test_lib = rule(
    implementation = _lib_impl,
)
"#],
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load("defs.bzl", "test_lib")

test_lib(name = "a")
"#],
    );
    let rule_before = get_rule(&mut t, "//a:a");

    t.scratch.overwrite_file(
        "a/defs.bzl",
        &[r#"def _lib_impl(ctx):
    return "new"

test_lib = rule(
    implementation = _lib_impl,
)
"#],
    );

    t.invalidate_packages();
    let rule_after = get_rule(&mut t, "//a:a");

    let hash_before = compute(
        &rule_before,
        &HashMap::new(),
        "",
        false,
        include_starlark_rule_env,
    );
    let hash_after = compute(
        &rule_after,
        &HashMap::new(),
        "",
        false,
        include_starlark_rule_env,
    );
    if include_starlark_rule_env {
        assert_ne!(hash_before, hash_after);
    } else {
        assert_eq!(hash_before, hash_after);
    }
}

// Java: SyntheticAttributeHashCalculatorTest.testStarlarkRuleEnvChanges with
// `@TestParameter boolean includeStarlarkRuleEnv` = true.
#[test]
fn test_starlark_rule_env_changes_include_starlark_rule_env_true() {
    starlark_rule_env_changes(true);
}

// Java: SyntheticAttributeHashCalculatorTest.testStarlarkRuleEnvChanges with
// `@TestParameter boolean includeStarlarkRuleEnv` = false.
#[test]
fn test_starlark_rule_env_changes_include_starlark_rule_env_false() {
    starlark_rule_env_changes(false);
}
