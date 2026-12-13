//! Port of `SyntheticAttributeHashCalculatorTest` (a `PackageLoadingTestCase`; the class under
//! test is blaze_query's `query::output::synthetic_attribute_hash_calculator`, a dev-dependency
//! of this crate's tests).
//!
//! Java: src/test/java/com/google/devtools/build/lib/query2/query/output/
//! SyntheticAttributeHashCalculatorTest.java.

use std::collections::HashMap;
use std::sync::Arc;

use blaze_packages::target::Rule;
use blaze_protos::blaze_query::Attribute as AttributePb;
use blaze_protos::blaze_query::attribute::Discriminator;
use blaze_query::query::output::synthetic_attribute_hash_calculator::SyntheticAttributeHashCalculator;
use blaze_vfs::DigestHashFunction;

use crate::tests::package_loading_test_case::PackageLoadingTestCase;

/// Java `(Rule) getTarget("//<pkg>:<name>")` after `invalidatePackages()` (each load is a fresh
/// evaluation); the package may contain errors.
fn get_rule(t: &PackageLoadingTestCase, pkg: &str, name: &str) -> Arc<Rule> {
    t.get_package(pkg).rule(name).clone()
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

// Java: SyntheticAttributeHashCalculatorTest.testComputeAttributeChangeChangesHash
#[test]
fn test_compute_attribute_change_changes_hash() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/BUILD",
        &["genrule(name='x', cmd='touch $@', outs=['y'])"],
    );
    let rule_before = get_rule(&t, "pkg", "x");

    t.scratch_file(
        "pkg/BUILD",
        &["genrule(name='x', cmd='touch $@', outs=['z'])"],
    );
    let rule_after = get_rule(&t, "pkg", "x");

    let hash_before = compute(&rule_before, &HashMap::new(), "", false, true);
    let hash_after = compute(&rule_after, &HashMap::new(), "", false, true);

    assert_ne!(hash_before, hash_after);
}

// Java: SyntheticAttributeHashCalculatorTest.testComputeLocationDoesntChangeHash
#[test]
fn test_compute_location_doesnt_change_hash() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/BUILD",
        &["genrule(name='x', cmd='touch $@', outs=['y'])"],
    );
    let rule_before = get_rule(&t, "pkg", "x");

    t.scratch_file(
        "pkg/BUILD",
        &[
            "genrule(",
            "    name = \"rule_that_moves_x\",",
            "    outs = [\"whatever\"],",
            "    cmd = \"touch $@\",",
            ")",
            "",
            "genrule(",
            "    name = \"x\",",
            "    outs = [\"y\"],",
            "    cmd = \"touch $@\",",
            ")",
        ],
    );
    let rule_after = get_rule(&t, "pkg", "x");

    let hash_before = compute(&rule_before, &HashMap::new(), "", false, true);
    let hash_after = compute(&rule_after, &HashMap::new(), "", false, true);

    assert_eq!(hash_before, hash_after);
}

// Java: SyntheticAttributeHashCalculatorTest.testComputeSerializedAttributesUsedOverAvailable
#[test]
fn test_compute_serialized_attributes_used_over_available() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/BUILD",
        &["genrule(name='x', cmd='touch $@', outs=['y'])"],
    );
    let rule = get_rule(&t, "pkg", "x");

    let hash_before = compute(&rule, &HashMap::new(), "", false, true);

    // Java keys the map by the rule class's `cmd` Attribute; Blaze's compute keys it by name.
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

// Java: SyntheticAttributeHashCalculatorTest.testComputeExtraDataChangesHash
#[test]
fn test_compute_extra_data_changes_hash() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/BUILD",
        &["genrule(name='x', cmd='touch $@', outs=['y'])"],
    );
    let rule = get_rule(&t, "pkg", "x");

    let hash_before = compute(&rule, &HashMap::new(), "", false, true);
    let hash_after = compute(&rule, &HashMap::new(), "blahblaah", false, true);

    assert_ne!(hash_before, hash_after);
}

// Java: SyntheticAttributeHashCalculatorTest.testComputePackageErrorStatusChangesHash
#[test]
fn test_compute_package_error_status_changes_hash() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/BUILD",
        &["genrule(name='x', cmd='touch $@', outs=['y'])"],
    );
    let rule_before = get_rule(&t, "pkg", "x");

    // Remove fail-fast handler, we're intentionally creating a package with errors.
    t.scratch_file(
        "pkg/BUILD",
        &[
            "genrule(",
            "    name = \"x\",",
            "    outs = [\"z\"],",
            "    cmd = \"touch $@\",",
            ")",
            "",
            "genrule(name = \"missing_attributes\")",
        ],
    );
    let rule_after = get_rule(&t, "pkg", "x");
    assert!(rule_after.contains_errors());

    let hash_before = compute(&rule_before, &HashMap::new(), "", false, true);
    let hash_after = compute(&rule_after, &HashMap::new(), "", false, true);

    assert_ne!(hash_before, hash_after);
}

// Java: SyntheticAttributeHashCalculatorTest.testComputeIncludeAttributeSourceAspectsChangesHash
#[test]
fn test_compute_include_attribute_source_aspects_changes_hash() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "a/defs.bzl",
        &[
            "def _test_aspect_impl(target, ctx):",
            "    return []",
            "",
            "test_aspect = aspect(",
            "    implementation = _test_aspect_impl,",
            "    attr_aspects = [\"deps\"],",
            "    attrs = {",
            "        \"_aspect_attr_1\": attr.label(default = \"//a:c\"),",
            "        \"_aspect_attr_2\": attr.label(default = \"//a:d\"),",
            "    },",
            ")",
            "",
            "def _lib_impl(ctx):",
            "    return",
            "",
            "test_lib = rule(",
            "    implementation = _lib_impl,",
            "    attrs = {",
            "        \"deps\": attr.label_list(aspects = [test_aspect]),",
            "    },",
            ")",
        ],
    );
    t.scratch_file(
        "a/BUILD",
        &[
            "load(\"defs.bzl\", \"test_lib\")",
            "",
            "test_lib(",
            "    name = \"a\",",
            "    deps = [\":b\"],",
            ")",
            "",
            "test_lib(name = \"b\")",
        ],
    );
    let rule = get_rule(&t, "a", "a");

    let hash_with_attribute_aspects = compute(&rule, &HashMap::new(), "", true, true);
    let hash_without_attribute_aspects = compute(&rule, &HashMap::new(), "", false, true);
    assert_ne!(hash_with_attribute_aspects, hash_without_attribute_aspects);
}

// Java: SyntheticAttributeHashCalculatorTest.testStarlarkRuleEnvChanges (both values of the
// `@TestParameter boolean includeStarlarkRuleEnv`)
#[test]
fn test_starlark_rule_env_changes() {
    for include_starlark_rule_env in [false, true] {
        let t = PackageLoadingTestCase::new();
        t.scratch_file(
            "a/defs.bzl",
            &[
                "def _lib_impl(ctx):",
                "    return \"old\"",
                "",
                "test_lib = rule(",
                "    implementation = _lib_impl,",
                ")",
            ],
        );
        t.scratch_file(
            "a/BUILD",
            &[
                "load(\"defs.bzl\", \"test_lib\")",
                "",
                "test_lib(name = \"a\")",
            ],
        );
        let rule_before = get_rule(&t, "a", "a");

        t.scratch_file(
            "a/defs.bzl",
            &[
                "def _lib_impl(ctx):",
                "    return \"new\"",
                "",
                "test_lib = rule(",
                "    implementation = _lib_impl,",
                ")",
            ],
        );
        let rule_after = get_rule(&t, "a", "a");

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
}
