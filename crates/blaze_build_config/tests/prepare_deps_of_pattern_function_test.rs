//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternFunctionTest.java`
//! (a `BuildViewTestCase`).

use blaze_cmdline::Label;
use blaze_cmdline::target_pattern::TargetPattern;
use blaze_sky_loading::prepare_deps::{
    PrepareDepsOfPatternKey, PrepareDepsOfPatternSkyKeysAndExceptions, prepare_deps_of_pattern_keys,
};
use blaze_sky_loading::transitive_traversal::TransitiveTraversalKey;
use blaze_sky_top::testing::build_view_test_case::BuildViewTestCase;
use blaze_skyframe::{EvaluationResult, SkyKey, WalkableGraph};

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternFunctionTest.java:40 PrepareDepsOfPatternFunctionTest.createPrepDepsKeysMaybe
fn create_prep_deps_keys_maybe(patterns: &[&str]) -> PrepareDepsOfPatternSkyKeysAndExceptions {
    let patterns: Vec<String> = patterns.iter().map(|p| p.to_string()).collect();
    prepare_deps_of_pattern_keys(&patterns, TargetPattern::default_parser())
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternFunctionTest.java:45 PrepareDepsOfPatternFunctionTest.createPrepDepsKey
fn create_prep_deps_key(pattern: &str) -> PrepareDepsOfPatternKey {
    let mut keys_and_exceptions = create_prep_deps_keys_maybe(&[pattern]);
    assert!(keys_and_exceptions.exceptions.is_empty());
    // Iterables.getOnlyElement(keysAndExceptions.getValues()).getSkyKey()
    assert_eq!(
        keys_and_exceptions.values.len(),
        1,
        "IllegalArgumentException"
    );
    keys_and_exceptions.values.remove(0)
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternFunctionTest.java:52 PrepareDepsOfPatternFunctionTest.getEvaluationResult
fn get_evaluation_result(
    t: &mut BuildViewTestCase,
    key: &PrepareDepsOfPatternKey,
) -> EvaluationResult {
    let result = t.evaluate(&[SkyKey::new(key.clone())], /* keep_going= */ false);
    // Preconditions.checkState(!evaluationResult.hasError())
    assert!(!result.has_error(), "IllegalStateException: {result:?}");
    result
}

// Java: src/test/java/com/google/devtools/build/skyframe/WalkableGraphUtils.java:32 WalkableGraphUtils.exists
fn exists(key: &SkyKey, graph: &dyn WalkableGraph) -> bool {
    graph.get_value(key).is_some() || graph.get_exception(key).is_some() || graph.is_cycle(key)
}

fn tt_key(label: &str) -> SkyKey {
    SkyKey::new(TransitiveTraversalKey::key(
        Label::parse_canonical_unchecked(label),
    ))
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternFunctionTest.java:67 PrepareDepsOfPatternFunctionTest.testUnparsablePattern
#[test]
fn test_unparsable_pattern() {
    // Given an string that can't be parsed,
    let unparsable_pattern = "Not a//parsable/.../pattern/..//";

    // When PrepareDepsOfPatternValue.keys is called with that string as an argument,
    let keys_and_exceptions_result = create_prep_deps_keys_maybe(&[unparsable_pattern]);

    // Then it returns a wrapped TargetParsingException.
    assert!(keys_and_exceptions_result.values.is_empty());
    assert_eq!(keys_and_exceptions_result.exceptions.len(), 1);
    assert_eq!(
        keys_and_exceptions_result.exceptions[0].original_pattern,
        unparsable_pattern
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternFunctionTest.java:84 PrepareDepsOfPatternFunctionTest.testSingleTargetPatternEvaluationAndTransitiveLoading
#[test]
fn test_single_target_pattern_evaluation_and_transitive_loading() {
    evaluate_pattern_and_check_transitive_loading("//a", /* adExists= */ false);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternFunctionTest.java:89 PrepareDepsOfPatternFunctionTest.testTargetsBelowDirectoryPatternEvaluationAndTransitiveLoading
#[test]
fn test_targets_below_directory_pattern_evaluation_and_transitive_loading() {
    evaluate_pattern_and_check_transitive_loading("//a/...", /* adExists= */ true);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternFunctionTest.java:93 PrepareDepsOfPatternFunctionTest.evaluatePatternAndCheckTransitiveLoading
fn evaluate_pattern_and_check_transitive_loading(pattern: &str, ad_exists: bool) {
    let mut t = BuildViewTestCase::new();
    // Given a package "a" with a genrule "a" that depends on a target "b.txt" in a created
    // package "b", and a package "c" with a genrule "c", and a package "a/d" with a genrule "d".
    create_packages(&t);

    // When PrepareDepsOfPatternFunction is evaluated for the provided pattern,
    let key = create_prep_deps_key(pattern);
    let evaluation_result = get_evaluation_result(&mut t, &key);
    // (Java: evaluationResult.getWalkableGraph(); the walkable graph is the evaluator, see
    // EvaluationResult's PORT note.)
    let evaluator = t.get_evaluator();
    let graph: &dyn WalkableGraph = &*evaluator;

    // Then the result is not null,
    assert!(
        evaluation_result.get(&key).is_some(),
        "NullPointerException"
    );

    // And the TransitiveTraversalValue for "a:a" is evaluated,
    let aa_key = tt_key("@//a:a");
    assert!(exists(&aa_key, graph));

    // And that TransitiveTraversalValue depends on "b:b.txt".
    let deps_of_aa = graph.get_direct_deps(&aa_key);
    let b_txt_key = tt_key("@//b:b.txt");
    assert!(deps_of_aa.contains(&b_txt_key), "{deps_of_aa:?}");

    // And the TransitiveTraversalValue for "b:b.txt" is evaluated.
    assert!(exists(&b_txt_key, graph));

    // And the TransitiveTraversalValue for "c:c" is NOT evaluated.
    let cc_key = tt_key("@//c:c");
    assert!(!exists(&cc_key, graph));

    // And the TransitiveTraversalValue for "a/d:d" is or is not evaluated depending on the provided
    // expectation.
    let ad_key = tt_key("@//a/d:d");
    assert_eq!(exists(&ad_key, graph), ad_exists);
}

/// Creates a package "a" with a genrule "a" that depends on a target "b.txt" in a created package
/// "b", and a package "c" with a genrule "c", and a package "a/d" with a genrule "d".
// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternFunctionTest.java:134 PrepareDepsOfPatternFunctionTest.createPackages
fn create_packages(t: &BuildViewTestCase) {
    t.scratch.file(
        "a/BUILD",
        &["genrule(name='a', cmd='', srcs=['//b:b.txt'], outs=['a.out'])"],
    );
    t.scratch.file("b/BUILD", &["exports_files(['b.txt'])"]);
    t.scratch.file(
        "c/BUILD",
        &["genrule(name='c', cmd='', srcs=['c.txt'], outs=['c.out'])"],
    );
    t.scratch.file(
        "a/d/BUILD",
        &["genrule(name='d', cmd='', srcs=['d.txt'], outs=['d.out'])"],
    );
}
