//! Ports of `src/test/java/com/google/devtools/build/lib/util/ClassNameTest.java`.
//!
//! The Rust function takes the class's binary name (Java `Class.getName()`); the tests pass the
//! names Java's `ClassNameTest.class` and `ClassNameTest.InnerClass.class` have.

use blaze_analysis::required_fragments_util::get_simple_name_with_outer;

/// `ClassNameTest.class.getName()`.
const CLASS_NAME_TEST: &str = "com.google.devtools.build.lib.util.ClassNameTest";
/// `ClassNameTest.InnerClass.class.getName()`.
const INNER_CLASS: &str = "com.google.devtools.build.lib.util.ClassNameTest$InnerClass";

// Java: src/test/java/com/google/devtools/build/lib/util/ClassNameTest.java:26 ClassNameTest.outerClassName
#[test]
fn outer_class_name() {
    assert_eq!(get_simple_name_with_outer(CLASS_NAME_TEST), "ClassNameTest");
}

// Java: src/test/java/com/google/devtools/build/lib/util/ClassNameTest.java:33 ClassNameTest.innerClassName
#[test]
fn inner_class_name() {
    assert_eq!(
        get_simple_name_with_outer(INNER_CLASS),
        "ClassNameTest$InnerClass"
    );
}
