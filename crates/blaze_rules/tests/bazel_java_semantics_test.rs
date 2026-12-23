//! Port of `src/test/java/com/google/devtools/build/lib/bazel/rules/java/BazelJavaSemanticsTest.java`.

use blaze_rules::java::java_semantics::{BAZEL_JAVA_SEMANTICS, JavaSemantics};
use blaze_vfs::PathFragment;

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/java/BazelJavaSemanticsTest.java:30 BazelJavaSemanticsTest.testFindingResources
#[test]
fn test_finding_resources() {
    let semantics = &BAZEL_JAVA_SEMANTICS;
    assert_eq!(
        semantics.get_default_java_resource_path(&PathFragment::create("x/y/src/main/resources")),
        PathFragment::empty_fragment()
    );
    assert_eq!(
        semantics
            .get_default_java_resource_path(&PathFragment::create("x/y/src/main/resources/foo")),
        PathFragment::create("foo")
    );
    assert_eq!(
        semantics.get_default_java_resource_path(&PathFragment::create(
            "java/x/y/src/main/resources/foo"
        )),
        PathFragment::create("foo")
    );
    assert_eq!(
        semantics.get_default_java_resource_path(&PathFragment::create("java/foo/java/bar")),
        PathFragment::create("foo/java/bar")
    );
    assert_eq!(
        semantics.get_default_java_resource_path(&PathFragment::create("javatests/foo/java/bar")),
        PathFragment::create("foo/java/bar")
    );
}
