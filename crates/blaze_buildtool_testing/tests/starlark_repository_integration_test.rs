//! Port of `StarlarkRepositoryIntegrationTest`
//! (src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryIntegrationTest.java):
//! integration tests of Starlark repository rules.
//!
//! Ported so far: the case of `__do_not_use_fail_with_incompatible_use_cc_configure_from_rules_cc`
//! (`StarlarkRepositoryModule.failWithIncompatibleUseCcConfigureFromRulesCc`, blaze_repo_rules),
//! and a Blaze case for the flag set, whose expected output is the oracle's, and the class's
//! other cases.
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

/// A directory beside the workspace, standing for Java's absolute `/<name>` of its in-memory
/// file system, with `files` written in it.
fn outside_dir(t: &BuildIntegrationTestCase, name: &str, files: &[(&str, &str)]) -> String {
    let dir = t.get_workspace().parent().unwrap().join(name);
    for (path, content) in files {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    dir.display().to_string()
}

/// `scratch.overwriteFile("MODULE.bazel", lines)`, after the fixture's `platforms` line.
fn write_module(t: &BuildIntegrationTestCase, lines: &[&str]) {
    let mut all = vec![
        // PORT: the fixture's line, needed by its --platforms=@platforms//host.
        "bazel_dep(name = \"platforms\", version = \"1.0.0\")",
    ];
    all.extend_from_slice(lines);
    t.write("MODULE.bazel", &all);
}

/// `getConfiguredTargetAndData(label)`: the target is analyzed (`--nobuild`).
fn analyze(t: &mut BuildIntegrationTestCase, label: &str) {
    t.add_options(&["--nobuild"]);
    let result = t.build_target(&[label]);
    assert!(
        result.is_success(),
        "analysis of {label} failed: {:?}",
        result.get_exit_code()
    );
}

/// `getAssociatedRule().getAttr("srcs", LABEL_LIST)`: `query 'labels(srcs, <label>)'`.
fn srcs_of(t: &mut BuildIntegrationTestCase, label: &str) -> Vec<String> {
    // The fixture's options that `query` also takes (its build options are not query options):
    // the shared repository cache (the `platforms` module resolves offline from it) and the
    // build language option.
    let expression = format!("labels(srcs, {label})");
    let mut args: Vec<String> = vec!["query".to_owned()];
    args.extend(
        t.get_options()
            .iter()
            .filter(|o| {
                o.starts_with("--repository_cache=")
                    || o.starts_with("--incompatible_autoload_externally=")
                    || *o == "--color=no"
                    || *o == "--curses=no"
            })
            .cloned(),
    );
    // The attribute holds canonical labels; query prints display forms unless asked.
    args.push("--consistent_labels".to_owned());
    args.push(expression.clone());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = t.dispatch(&args).clone();
    assert!(
        result.is_success(),
        "query {expression} failed: {:?}\n{}",
        result.get_exit_code(),
        t.out_err().err_as_latin1()
    );
    t.out_err()
        .out_as_latin1()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// `repo2` for the template tests: `bar.txt` holds the BUILD file's template.
fn set_up_template_repo2(t: &BuildIntegrationTestCase, bar_txt: &str) -> String {
    outside_dir(
        t,
        "repo2",
        &[
            ("bar.txt", bar_txt),
            ("BUILD", ""),
            ("MODULE.bazel", "module(name='repo2')\n"),
        ],
    )
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryIntegrationTest.java:42 StarlarkRepositoryIntegrationTest.testStarlarkLocalRepository
#[test]
fn test_starlark_local_repository() {
    let mut t = BuildIntegrationTestCase::new();
    // A simple test that recreates local_repository with Starlark.
    let repo2 = outside_dir(
        &t,
        "repo2",
        &[
            ("MODULE.bazel", "module(name='repo2')\n"),
            ("bar.txt", ""),
            ("BUILD", "filegroup(name='bar', srcs=['bar.txt'])\n"),
        ],
    );
    t.write(
        "def.bzl",
        &[
            "def _impl(repository_ctx):",
            "    repository_ctx.symlink(repository_ctx.attr.path, \"\")",
            "",
            "repo = repository_rule(",
            "    implementation = _impl,",
            "    local = True,",
            "    attrs = {\"path\": attr.string(mandatory = True)},",
            ")",
        ],
    );
    t.write("BUILD", &[]);
    write_module(
        &t,
        &[
            "repo = use_repo_rule('//:def.bzl', 'repo')",
            &format!("repo(name='foo', path='{repo2}')"),
        ],
    );
    analyze(&mut t, "@@+repo+foo//:bar");
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryIntegrationTest.java:98 StarlarkRepositoryIntegrationTest.testStarlarkSymlinkFileFromRepository
#[test]
fn test_starlark_symlink_file_from_repository() {
    let mut t = BuildIntegrationTestCase::new();
    // This test creates a symbolic link BUILD -> bar.txt.
    let repo2 = outside_dir(
        &t,
        "repo2",
        &[
            ("bar.txt", "filegroup(name='bar', srcs=['foo.txt'])\n"),
            ("BUILD", ""),
            ("MODULE.bazel", "module(name='repo2')\n"),
        ],
    );
    t.write(
        "def.bzl",
        &[
            "def _impl(repository_ctx):",
            "    repository_ctx.symlink(Label(\"@repo2//:bar.txt\"), \"BUILD\")",
            "    repository_ctx.file(\"foo.txt\", \"foo\")",
            "",
            "repo = repository_rule(",
            "    implementation = _impl,",
            "    local = True,",
            ")",
        ],
    );
    t.write("BUILD", &[]);
    write_module(
        &t,
        &[
            "bazel_dep(name = 'repo2')",
            &format!("local_path_override(module_name = 'repo2', path = '{repo2}')"),
            "repo = use_repo_rule('//:def.bzl', 'repo')",
            "repo(name='foo')",
        ],
    );
    analyze(&mut t, "@@+repo+foo//:bar");
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryIntegrationTest.java:127 StarlarkRepositoryIntegrationTest.testStarlarkRepositoryTemplate
#[test]
fn test_starlark_repository_template() {
    let mut t = BuildIntegrationTestCase::new();
    let repo2 = set_up_template_repo2(&t, "filegroup(name='{target}', srcs=['{path}'])\n");
    t.write(
        "def.bzl",
        &[
            "def _impl(repository_ctx):",
            "  repository_ctx.template('BUILD', Label('@repo2//:bar.txt'), \
             {'{target}': 'bar', '{path}': 'foo'})",
            "  repository_ctx.file('foo.txt', 'foo')",
            "",
            "repo = repository_rule(",
            "    implementation=_impl,",
            "    local=True)",
        ],
    );
    t.write("BUILD", &[]);
    write_module(
        &t,
        &[
            "bazel_dep(name = 'repo2')",
            &format!("local_path_override(module_name = 'repo2', path = '{repo2}')"),
            "repo = use_repo_rule('//:def.bzl', 'repo')",
            "repo(name='foo')",
        ],
    );
    analyze(&mut t, "@@+repo+foo//:bar");
    assert_eq!(srcs_of(&mut t, "@@+repo+foo//:bar"), ["@@+repo+foo//:foo"]);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryIntegrationTest.java:157 StarlarkRepositoryIntegrationTest.testStarlarkRepositoryName
#[test]
fn test_starlark_repository_name() {
    let mut t = BuildIntegrationTestCase::new();
    // Variation of the template rule to test the repository_ctx.name field.
    let repo2 = set_up_template_repo2(&t, "filegroup(name='bar', srcs=['{path}'])\n");
    t.write(
        "def.bzl",
        &[
            "def _impl(repository_ctx):",
            "  repository_ctx.template('BUILD', Label('@repo2//:bar.txt'), \
             {'{path}': repository_ctx.name})",
            "  repository_ctx.file('foo.txt', 'foo')",
            "",
            "repo = repository_rule(",
            "    implementation=_impl,",
            "    local=True)",
        ],
    );
    t.write("BUILD", &[]);
    write_module(
        &t,
        &[
            "bazel_dep(name = 'repo2')",
            &format!("local_path_override(module_name = 'repo2', path = '{repo2}')"),
            "repo = use_repo_rule('//:def.bzl', 'repo')",
            "repo(name='foobar')",
        ],
    );
    analyze(&mut t, "@@+repo+foobar//:bar");
    assert_eq!(
        srcs_of(&mut t, "@@+repo+foobar//:bar"),
        ["@@+repo+foobar//:+repo+foobar"]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryIntegrationTest.java:188 StarlarkRepositoryIntegrationTest.testStarlarkRepositoryCannotOverrideBuiltInAttribute
#[test]
fn test_starlark_repository_cannot_override_built_in_attribute() {
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "def.bzl",
        &[
            "def _impl(ctx):",
            "    print(ctx.attr.name)",
            "",
            "repo = repository_rule(",
            "    implementation = _impl,",
            "    attrs = {\"name\": attr.string(mandatory = True)},",
            ")",
        ],
    );
    t.write("BUILD", &[]);
    write_module(
        &t,
        &[
            "repo = use_repo_rule('//:def.bzl', 'repo')",
            "repo(name='foo')",
        ],
    );
    // assertThrows(AssertionError.class, () -> getConfiguredTarget(...)): the error event the
    // fail-fast handler turns into the AssertionError.
    t.add_options(&["--nobuild"]);
    let result = t.build_target(&["@@+repo+foo//:bar"]);
    assert!(
        !result.is_success(),
        "analysis of @@+repo+foo//:bar succeeded"
    );
    t.assert_contains_event(
        "There is already a built-in attribute 'name' which cannot be overridden",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryIntegrationTest.java:215 StarlarkRepositoryIntegrationTest.testCallRepositoryRuleFromBuildFile
#[test]
fn test_call_repository_rule_from_build_file() {
    let mut t = BuildIntegrationTestCase::new();
    // Check that we get a proper error when calling a repository rule from a BUILD file.
    t.write(
        "repo.bzl",
        &[
            "def _impl(ctx):",
            "    pass",
            "",
            "repo = repository_rule(implementation = _impl)",
        ],
    );
    t.write(
        "BUILD",
        &["load('repo.bzl', 'repo')", "repo(name = 'repository_rule')"],
    );
    // reporter.removeHandler(failFastHandler): the outcome of `//:x` is not asserted.
    t.add_options(&["--nobuild"]);
    let _ = t.build_target(&["//:x"]);
    t.assert_contains_event(
        "repo rules can only be called from within module extension impl functions",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryIntegrationTest.java:236 StarlarkRepositoryIntegrationTest.testPackageAndRepositoryNameFunctionsInExternalRepository
#[test]
fn test_package_and_repository_name_functions_in_external_repository() {
    let mut t = BuildIntegrationTestCase::new();
    // @foo repo
    let foo = outside_dir(
        &t,
        "foo",
        &[
            ("MODULE.bazel", "module(name='foo')\n"),
            (
                "p/BUILD",
                "print('repo='+repository_name()+' pkg='+package_name())\n",
            ),
        ],
    );
    // main repo
    write_module(
        &t,
        &[
            "bazel_dep(name='foo')",
            &format!("local_path_override(module_name='foo', path='{foo}')"),
        ],
    );
    analyze(&mut t, "@@foo+//p:BUILD"); // (loadPackage(@foo//p) would suffice)
    t.assert_contains_event("repo=@foo+ pkg=p");
}
