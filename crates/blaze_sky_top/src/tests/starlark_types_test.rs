//! The rest of `StarlarkTypesTest` is in `blaze_sky_loading/src/tests/starlark_types_test.rs`.
//!
//! Port of the one case of `src/test/java/com/google/devtools/build/lib/starlark/StarlarkTypesTest.java` that needs Bzlmod (a
//! `local_path_override`), on [`BuildViewTestCase`].

use crate::testing::BuildViewTestCase;

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkTypesTest.java:100 StarlarkTypesTest.starlarkTypesAllowedPath_externalPath_allowsTypeAnnotations
#[test]
fn starlark_types_allowed_path_external_path_allows_type_annotations() {
    let mut t = BuildViewTestCase::new();
    t.set_build_language_options(&[
        "--experimental_starlark_type_syntax",
        "--experimental_starlark_types_allowed_paths=@@r+//test",
    ]);
    // PORT: Java's `/r` is on the test's in-memory file system; Blaze's tests use the real one,
    // so the repository is `r` next to the workspace, in the test's own directory.
    let r = t
        .root_directory
        .get_parent_directory()
        .expect("the workspace has a parent")
        .get_child("r")
        .get_path_string()
        .to_owned();
    let override_line = format!("local_path_override(module_name='r', path='{r}')");
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &["bazel_dep(name='r')", override_line.as_str()],
    );
    t.scratch
        .file(&format!("{r}/MODULE.bazel"), &["module(name='r')"]);
    t.scratch
        .file(&format!("{r}/test/foo.bzl"), &["def f(a: int):", "  pass"]);
    t.scratch
        .file(&format!("{r}/test/BUILD"), &["load(':foo.bzl', 'f')"]);

    // Required since we have a new MODULE.bazel file.
    // invalidatePackages(true)
    t.invalidate_packages();
    t.get_target("@@r+//test:BUILD")
        .unwrap_or_else(|e| panic!("NoSuchThingException: {e}"));

    t.assert_no_events();
}
