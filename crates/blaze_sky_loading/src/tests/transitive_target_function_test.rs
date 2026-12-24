//! TRANSITIVE_TARGET over the aspects of a rule's attributes. Java has no unit test of
//! TransitiveTargetFunction; the traversal subclass's getStrictLabelAspectKeys test is ported in
//! transitive_traversal_function_test.rs.

use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_events::StoredEventHandler;
use blaze_skyframe::SkyKey;

use crate::test_util::evaluate;
use crate::tests::package_loading_test_case::PackageLoadingTestCase;
use crate::transitive_target::{TransitiveTargetKey, TransitiveTargetValue};

/// `//test:foo` is a `my_rule` whose `attr` carries `MyAspect`, and `MyAspect` has a label
/// attribute defaulting to `//foo:bar`; `attr` points at the filegroup `//test:dep`.
fn scratch_aspect_package(t: &PackageLoadingTestCase) {
    t.scratch_file(
        "test/aspect.bzl",
        &[
            "def _aspect_impl(target, ctx):",
            "    return []",
            "",
            "def _rule_impl(ctx):",
            "    return []",
            "",
            "MyAspect = aspect(",
            "    implementation = _aspect_impl,",
            "    attr_aspects = [\"deps\"],",
            "    attrs = {\"_extra_deps\": attr.label(default = Label(\"//foo:bar\"))},",
            ")",
            "my_rule = rule(",
            "    implementation = _rule_impl,",
            "    attrs = {",
            "        \"attr\": attr.label_list(mandatory = True, aspects = [MyAspect]),",
            "    },",
            ")",
        ],
    );
    t.scratch_file(
        "test/BUILD",
        &[
            "load(\"//test:aspect.bzl\", \"my_rule\")",
            "",
            "my_rule(",
            "    name = \"foo\",",
            "    attr = [\":dep\"],",
            ")",
            "",
            "filegroup(name = \"dep\")",
        ],
    );
}

fn transitive_target(t: &PackageLoadingTestCase, label: &str) -> Arc<TransitiveTargetValue> {
    let key = TransitiveTargetKey::of(Label::parse_canonical_unchecked(label));
    let result = evaluate(
        &t.setup.evaluator(),
        vec![SkyKey::new(key.clone())],
        /* keep_going= */ true,
        Arc::new(StoredEventHandler::new()),
    );
    result.get(&key).expect("TRANSITIVE_TARGET value")
}

/// TransitiveBaseTraversalFunction.compute (TransitiveBaseTraversalFunction.java:117-124)
/// requests a second dep group: for each attribute, each of its aspects that some dep of the
/// attribute satisfies (hasDepThatSatisfies, :200, with TransitiveTargetFunction's
/// getAdvertisedProviderSet, TransitiveTargetFunction.java:113) adds the label deps of the
/// aspect's attributes (getStrictLabelAspectKeys, :169). Those deps' sets join the target's.
#[test]
fn blaze_only_transitive_target_includes_aspect_attribute_deps() {
    let t = PackageLoadingTestCase::new();
    scratch_aspect_package(&t);
    t.scratch_file("foo/BUILD", &["filegroup(name = \"bar\")"]);
    let value = transitive_target(&t, "//test:foo");
    assert!(!value.encountered_loading_error());
    let labels: Vec<String> = value
        .get_transitive_targets()
        .to_list()
        .iter()
        .map(|l| l.to_string())
        .collect();
    assert!(labels.contains(&"//test:dep".to_string()), "{labels:?}");
    assert!(labels.contains(&"//foo:bar".to_string()), "{labels:?}");
}

/// The aspect's deps go through processDeps like the attribute deps
/// (TransitiveBaseTraversalFunction.java:127-133): a missing package there makes the transitive
/// loading unsuccessful (TransitiveTargetFunction.java:79-82).
#[test]
fn blaze_only_transitive_target_missing_aspect_attribute_dep_is_a_loading_error() {
    let t = PackageLoadingTestCase::new();
    scratch_aspect_package(&t);
    let value = transitive_target(&t, "//test:foo");
    assert!(value.encountered_loading_error());
}
