//! Port of the analysis case of
//! `src/test/java/com/google/devtools/build/lib/analysis/test/InstrumentedFileManifestActionTest.java`
//! (an `AnalysisTestCase`). `testCacheKey` is ported next to the action in blaze_analysis
//! (`test/instrumented_file_manifest_action.rs`).

use crate::testing::AnalysisTestCase;

/// The fixture with Java's `@Before initializeConfiguration`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/test/InstrumentedFileManifestActionTest.java:40 InstrumentedFileManifestActionTest.initializeConfiguration
fn set_up() -> AnalysisTestCase {
    let mut t = AnalysisTestCase::analysis_test_case();
    t.use_configuration(&["--collect_code_coverage"]);
    t
}

/// regression test for b/9607864.
// Java: src/test/java/com/google/devtools/build/lib/analysis/test/InstrumentedFileManifestActionTest.java:47 InstrumentedFileManifestActionTest.testInstrumentedFileManifestConflicts
#[test]
fn test_instrumented_file_manifest_conflicts() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &[
            r#"load("@rules_java//java:defs.bzl", "java_library")"#,
            r#"java_library("#,
            r#"    name = "foo.so","#,
            r#"    srcs = ["Bar.java"],"#,
            r#")"#,
            r#""#,
            r#"java_library("#,
            r#"    name = "foo","#,
            r#"    srcs = ["Foo.java"],"#,
            r#")"#,
        ],
    );

    t.update(&["//foo:foo", "//foo:foo.so"])
        .unwrap_or_else(|e| panic!("{e:?}"));
}
