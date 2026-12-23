//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/TransitiveTraversalFunctionTest.java`.
//!
//! Java calls `compute` on a Mockito `SkyFunction.Environment`. By root's ruling (2026-12-22,
//! with the engine owner's answer) no fake environment is built: each test runs
//! TRANSITIVE_TRAVERSAL through a real evaluator (keep going), where the test's key gets the
//! function with the test's `loadTarget` override, and the dep keys the Java mock answers with
//! exceptions get stub functions that throw those same exceptions. So `getValuesAndExceptions`
//! returns those exceptions, and `valuesMissing()` is false, matching the Java mock.

use std::collections::HashMap;
use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_events::StoredEventHandler;
use blaze_packages::exceptions::NoSuchTargetException;
use blaze_packages::package::Package;
use blaze_packages::target::Target;
use blaze_skyframe::{EvaluationResult, EvaluatorBuilder, SkyFunctionException, SkyKey};

use crate::test_util::evaluate;
use crate::tests::package_loading_test_case::PackageLoadingTestCase;
use crate::transitive_target::TargetAndErrorIfAny;
use crate::transitive_traversal::{
    LoadTarget, TransitiveTraversalKey, TransitiveTraversalValue,
    transitive_traversal_function_with_load_target,
};

/// The Java test's `new TransitiveTraversalFunction() { loadTarget(env, label) { return
/// targetAndErrorIfAny; } }`, evaluated for `label`, with each key of `dep_errors` answered by
/// `NoSuchTargetException(message)`. Returns the value of `label`'s key.
fn compute(
    label: &Label,
    package: Arc<Package>,
    target: Target,
    error_loading_target: Option<NoSuchTargetException>,
    dep_errors: &[(&str, &str)],
) -> Arc<TransitiveTraversalValue> {
    let top = label.clone();
    let dep_errors: HashMap<Label, String> = dep_errors
        .iter()
        .map(|(dep, message)| (Label::parse_canonical_unchecked(dep), message.to_string()))
        .collect();
    let evaluator = EvaluatorBuilder::new()
        .typed_function::<TransitiveTraversalKey, _>(move |key, env| {
            if key.get_label() == &top {
                // Java: src/test/java/com/google/devtools/build/lib/skyframe/TransitiveTraversalFunctionTest.java:64 TransitiveTraversalFunctionTest.loadTarget
                // PORT: `LoadTarget` is a `'static` trait object, so the hook owns its copies.
                let (error_loading_target, target, package) = (
                    error_loading_target.clone(),
                    target.clone(),
                    package.clone(),
                );
                let load_target: &LoadTarget = &move |_, _| {
                    Ok(Ok(Some(TargetAndErrorIfAny {
                        package_loaded_successfully: true,
                        error_loading_target: error_loading_target.clone(),
                        target: target.clone(),
                        package: package.clone(),
                    })))
                };
                return transitive_traversal_function_with_load_target(key, env, load_target);
            }
            match dep_errors.get(key.get_label()) {
                Some(message) => Err(SkyFunctionException::persistent(NoSuchTargetException::new(
                    message.clone(),
                ))
                .into()),
                None => panic!("FAILED: the Java mock does not answer {key:?}"),
            }
        })
        .build();
    let key = TransitiveTraversalKey::key(label.clone());
    let result: EvaluationResult = evaluate(
        &evaluator,
        vec![SkyKey::new(key.clone())],
        /* keep_going= */ true,
        Arc::new(StoredEventHandler::new()),
    );
    result
        .get(&key)
        .unwrap_or_else(|| panic!("FAILED: compute returned no value for {key:?}: {result:?}"))
}

/// `loadPackage(label.getPackageIdentifier())` then `pkg.getTarget(label.getName())`.
fn load_package_and_target(t: &PackageLoadingTestCase, label: &Label) -> (Arc<Package>, Target) {
    let pkg = t
        .get_package(label.get_package_fragment().get_path_string())
        .package;
    let target = pkg
        .get_target(label.get_name())
        .unwrap_or_else(|e| panic!("FAILED: {e:?}"))
        .clone();
    (pkg, target)
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/TransitiveTraversalFunctionTest.java:47 TransitiveTraversalFunctionTest.noRepeatedLabelVisitationForTransitiveTraversalFunction
#[test]
#[ignore = "needs a restart of a blocking function (restartable mode, restart plan stage 5)"]
fn no_repeated_label_visitation_for_transitive_traversal_function() {
    panic!(
        "FAILED: not ported: needs a restart of a blocking function (restartable mode, restart \
         plan stage 5)"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/TransitiveTraversalFunctionTest.java:104 TransitiveTraversalFunctionTest.multipleErrorsForTransitiveTraversalFunction
#[test]
fn multiple_errors_for_transitive_traversal_function() {
    let t = PackageLoadingTestCase::new();
    let label = Label::parse_canonical_unchecked("//foo:foo");
    t.scratch_file(
        "foo/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            &format!(
                "foo_library(name = '{}', deps = [':bar', ':baz'])",
                label.get_name()
            ),
        ],
    );
    let (pkg, target) = load_package_and_target(&t, &label);

    let value = compute(
        &label,
        pkg,
        target,
        /* errorLoadingTarget= */ None,
        &[("//foo:bar", "bad bar"), ("//foo:baz", "bad baz")],
    );
    assert_eq!(value.get_error_message(), Some("bad bar"));
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/TransitiveTraversalFunctionTest.java:147 TransitiveTraversalFunctionTest.selfErrorWins
#[test]
fn self_error_wins() {
    let t = PackageLoadingTestCase::new();
    let label = Label::parse_canonical_unchecked("//foo:foo");
    t.scratch_file(
        "foo/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            &format!(
                "foo_library(name = '{}', deps = [':bar'])",
                label.get_name()
            ),
        ],
    );
    let (pkg, target) = load_package_and_target(&t, &label);

    let value = compute(
        &label,
        pkg,
        target,
        /* errorLoadingTarget= */
        Some(NoSuchTargetException::new("self error is long and last")),
        &[("//foo:bar", "bad bar")],
    );
    assert_eq!(
        value.get_error_message(),
        Some("self error is long and last")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/TransitiveTraversalFunctionTest.java:182 TransitiveTraversalFunctionTest.getStrictLabelAspectKeys
#[test]
fn get_strict_label_aspect_keys() {
    let t = PackageLoadingTestCase::new();
    let label = Label::parse_canonical_unchecked("//test:foo");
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
            "    attr = [\":bad\"],",
            ")",
        ],
    );
    let (pkg, target) = load_package_and_target(&t, &label);

    // Java's lookup result records a missing value through its callback (asserted false); a
    // value computed here means `valuesMissing()` stayed false to the end.
    let value = compute(
        &label,
        pkg,
        target,
        /* errorLoadingTarget= */ None,
        &[("//test:bad", "bad test")],
    );
    assert_eq!(value.get_error_message(), Some("bad test"));
}
