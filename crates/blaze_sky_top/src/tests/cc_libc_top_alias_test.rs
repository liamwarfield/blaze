//! Port of `src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibcTopAliasTest.java`: the
//! `cc_libc_top_alias` rule.

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibcTopAliasTest.java:27 CcLibcTopAliasTest

use crate::testing::BuildViewTestCase;

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibcTopAliasTest.java:30 CcLibcTopAliasTest.testCcLibcTopAlias
#[test]
fn test_cc_libc_top_alias() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &["cc_libc_top_alias(name='current_cc_libc_top')"],
    );

    let target = t
        .get_configured_target("//a:current_cc_libc_top")
        .expect("//a:current_cc_libc_top");

    assert_eq!(target.get_label().to_string(), "//a:current_cc_libc_top");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibcTopAliasTest.java:39 CcLibcTopAliasTest.testCcLibcTopAliasWithGrteTopArgument
#[test]
fn test_cc_libc_top_alias_with_grte_top_argument() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &["cc_libc_top_alias(name='current_cc_libc_top')"],
    );
    t.scratch.file(
        "b/BUILD",
        &[r#"filegroup(
    name = "everything",
    srcs = [],
)
"#],
    );
    // LibcTopLabelConverter turns the flag's label into :everything of its package.
    t.use_configuration(&["--grte_top=//b:some_string"]);

    let target = t
        .get_configured_target("//a:current_cc_libc_top")
        .expect("//a:current_cc_libc_top");

    assert_eq!(target.get_label().to_string(), "//b:everything");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibcTopAliasTest.java:58 CcLibcTopAliasTest.aspectOnCcLibcTopAlias
#[test]
fn aspect_on_cc_libc_top_alias() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/defs.bzl",
        &[r#"def _my_aspect_impl(target, ctx):
    return []

my_aspect = aspect(implementation = _my_aspect_impl)

def _apply_aspect_impl(ctx):
    pass

apply_aspect = rule(
    implementation = _apply_aspect_impl,
    attrs = {"on": attr.label(aspects = [my_aspect])},
)
"#],
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load(":defs.bzl", "apply_aspect")

apply_aspect(
    name = "apply_aspect",
    on = ":current_cc_libc_top",
)

cc_libc_top_alias(name = "current_cc_libc_top")
"#],
    );

    assert!(t.get_configured_target("//a:apply_aspect").is_some());
    // getAspect fails unless exactly one such aspect value exists (isNotNull).
    let _aspect = t.get_aspect("//a:defs.bzl%my_aspect");
}
