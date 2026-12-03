//! Port of `StarlarkRepositoryIntegrationTest`
//! (src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryIntegrationTest.java):
//! integration tests of Starlark repository rules.
//!
//! Ported so far: the case of `__do_not_use_fail_with_incompatible_use_cc_configure_from_rules_cc`
//! (`StarlarkRepositoryModule.failWithIncompatibleUseCcConfigureFromRulesCc`, blaze_repo_rules),
//! and a Blaze case for the flag set, whose expected output is the oracle's. The class's other
//! cases are ignored below, names kept.
//!
//! PORT: the Java class is a `BuildViewTestCase` and analyzes the target
//! (`getConfiguredTargetAndData`); here `BuildIntegrationTestCase` builds it (a filegroup of a
//! source file: nothing to execute). Java's `/repo2` (an absolute path of its in-memory file
//! system) is a directory next to the fixture's workspace.

use blaze_buildtool_testing::BuildIntegrationTestCase;

/// `def.bzl`: a Starlark local_repository that first calls the fail-if-flipped builtin.
const DEF_BZL: &[&str] = &[
    "__do_not_use_fail_with_incompatible_use_cc_configure_from_rules_cc()",
    "",
    "def _impl(repository_ctx):",
    "    repository_ctx.symlink(repository_ctx.attr.path, \"\")",
    "",
    "repo = repository_rule(",
    "    implementation = _impl,",
    "    local = True,",
    "    attrs = {\"path\": attr.string(mandatory = True)},",
    ")",
];

/// The repository `/repo2` and a main repository that defines `@@+repo+foo` from it.
fn set_up_repo2(t: &BuildIntegrationTestCase) {
    // A simple test that recreates local_repository with Starlark.
    let repo2 = t.get_workspace().parent().unwrap().join("repo2");
    std::fs::create_dir_all(&repo2).unwrap();
    std::fs::write(repo2.join("MODULE.bazel"), "module(name='repo2')\n").unwrap();
    std::fs::write(repo2.join("bar.txt"), "").unwrap();
    std::fs::write(
        repo2.join("BUILD"),
        "filegroup(name='bar', srcs=['bar.txt'])\n",
    )
    .unwrap();
    t.write("def.bzl", DEF_BZL);
    t.write("BUILD", &[]);
    t.write(
        "MODULE.bazel",
        &[
            // PORT: the fixture's line, needed by its --platforms=@platforms//host.
            "bazel_dep(name = \"platforms\", version = \"1.0.0\")",
            "repo = use_repo_rule('//:def.bzl', 'repo')",
            &format!("repo(name='foo', path='{}')", repo2.display()),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryIntegrationTest.java:69 StarlarkRepositoryIntegrationTest.testfailWithIncompatibleUseCcConfigureFromRulesCcDoesNothing
#[test]
fn testfail_with_incompatible_use_cc_configure_from_rules_cc_does_nothing() {
    let mut t = BuildIntegrationTestCase::new();
    set_up_repo2(&t);
    let result = t.build_target(&["@@+repo+foo//:bar"]);
    assert!(
        result.is_success(),
        "build @@+repo+foo//:bar failed: {:?}",
        result.get_exit_code()
    );
}

// Not a Java test (Java has none with the flag set): the oracle's behaviour, Bazel 9.3.2 on the
// same files (server-5 ws4, 2026-12-03): `bazel build @@+repo+foo//:bar
// --incompatible_use_cc_configure_from_rules_cc` exits 48 with
//   ERROR: Traceback (most recent call last):
//   	File "<WS>/def.bzl", line 1, column 67, in <toplevel>
//   		__do_not_use_fail_with_incompatible_use_cc_configure_from_rules_cc()
//   Error in __do_not_use_fail_with_incompatible_use_cc_configure_from_rules_cc: Incompatible flag --incompatible_use_cc_configure_from_rules_cc has been flipped. Please use cc_configure and related logic from https://github.com/bazelbuild/rules_cc. See https://github.com/bazelbuild/bazel/issues/10134 for details and migration instructions.
//   ERROR: error loading '//:def.bzl' for repo rules, requested by <WS>/MODULE.bazel:7:5: initialization of module 'def.bzl' failed
#[test]
fn fail_with_incompatible_use_cc_configure_from_rules_cc_fails_with_the_flag() {
    let mut t = BuildIntegrationTestCase::new();
    set_up_repo2(&t);
    t.add_options(&["--incompatible_use_cc_configure_from_rules_cc"]);
    let result = t.build_target(&["@@+repo+foo//:bar"]);
    assert!(!result.is_success(), "build @@+repo+foo//:bar succeeded");
    let def_bzl = t.get_workspace().join("def.bzl");
    let event = t.assert_contains_event(
        "Error in __do_not_use_fail_with_incompatible_use_cc_configure_from_rules_cc: \
         Incompatible flag --incompatible_use_cc_configure_from_rules_cc has been flipped. \
         Please use cc_configure and related logic from https://github.com/bazelbuild/rules_cc. \
         See https://github.com/bazelbuild/bazel/issues/10134 for details and migration \
         instructions.",
    );
    assert!(
        event.get_message().contains(&format!(
            "File \"{}\", line 1, column 67, in <toplevel>",
            def_bzl.display()
        )),
        "{}",
        event.get_message()
    );
    t.assert_contains_event("initialization of module 'def.bzl' failed");
}

macro_rules! not_ported {
    ($($name:ident),* $(,)?) => {
        $(
            #[test]
            #[ignore = "not ported yet: only the cc_configure flag case is"]
            fn $name() {}
        )*
    };
}

// The class's other cases (Java names in snake_case).
not_ported!(
    test_starlark_local_repository,
    test_starlark_symlink_file_from_repository,
    test_starlark_repository_template,
    test_starlark_repository_name,
    test_starlark_repository_cannot_override_built_in_attribute,
    test_call_repository_rule_from_build_file,
    test_package_and_repository_name_functions_in_external_repository,
);
