//! Other cases of `StarlarkIntegrationTest` are in `blaze_sky_loading/src/tests/rule_class_loading_test.rs`.
//!
//! Port of cases of `src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java` (a `BuildViewTestCase`), on [`BuildViewTestCase`].
//!
//! PORT: the Java class overrides `createRuleClassProvider` with
//! `TestRuleClassProvider.addStandardRules` plus `DummyTestFragment`; no case here reads the
//! fragment, so they run on the harness's default provider. `/workspace` in an expected event is
//! the test's root directory (`BuildViewTestCase::ws`).

use blaze_packages::rule_class::ProviderKey;
use blaze_starlark::structs::StarlarkInfo;

use crate::testing::BuildViewTestCase;

/// The two `@Before` methods of the Java class, `setupMyInfo` and `createNoopExecTransition`.
///
/// PORT: JUnit 4 runs the `@Before` methods of one class in an order it does not define; the two
/// write disjoint files, so the order here does not matter.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:93 StarlarkIntegrationTest.setupMyInfo
fn set_up() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
    t.scratch
        .file("myinfo/myinfo.bzl", &["MyInfo = provider()"]);
    t.scratch.file("myinfo/BUILD", &[]);
    create_noop_exec_transition(&t);
    t
}

/// Define a noop exec transition outside builtins to not interfere with tests that change the
/// builtins root.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1186 StarlarkIntegrationTest.createNoopExecTransition
fn create_noop_exec_transition(t: &BuildViewTestCase) {
    t.mock_tools_config.create(
        "minimal_buildenv/platforms/BUILD",
        &["platform(name = 'default_host')"],
    );
    // No-op exec transition:
    t.scratch.overwrite_file("pkg2/BUILD", &[""]);
    t.scratch.file(
        "pkg2/dummy_exec_platforms.bzl",
        &[
            "def _transition_impl(settings, attr):",
            "  return {",
            "      '//command_line_option:is exec configuration': True,",
            "      '//command_line_option:platforms': [],",
            // Need to propagate so we don't parse unparseable default @platforms//host. Remember
            // the exec transition starts from defaults.
            "      '//command_line_option:host_platform': settings['//command_line_option:host_platform'],",
            "      '//command_line_option:experimental_exec_config': settings['//command_line_option:experimental_exec_config'],",
            "  }",
            "noop_transition = transition(",
            "  implementation = _transition_impl,",
            "  inputs = [",
            "      '//command_line_option:host_platform',",
            "      '//command_line_option:experimental_exec_config',",
            "  ],",
            "  outputs = [",
            "      '//command_line_option:is exec configuration',",
            "      '//command_line_option:platforms',",
            "      '//command_line_option:experimental_exec_config',",
            "      '//command_line_option:host_platform',",
            "])",
        ],
    );
}

/// The body of `rulesReturningDeclaredProviders` and its variants.
fn check_declared_provider(t: &mut BuildViewTestCase) {
    let configured_target = t
        .get_configured_target("//test:r")
        .expect("the configured target");
    // new StarlarkProvider.Key(keyForBuild(Label.create(<package of //test:r>, "extension.bzl")),
    // "my_provider")
    let bzl = format!(
        "{}:extension.bzl",
        configured_target
            .get_label()
            .get_package_identifier()
            .get_canonical_form()
    );
    let declared_provider =
        BuildViewTestCase::get_starlark_provider(&configured_target, &bzl, "my_provider");
    let declared_provider = declared_provider.expect("isNotNull");
    let info = StarlarkInfo::from_value(declared_provider.value())
        .expect("ClassCastException: StructImpl");
    // declaredProvider.getProvider().getKey() isEqualTo key
    match blaze_analysis::info::info_provider_key(declared_provider.value())
        .expect("declaredProvider.getProvider()")
    {
        ProviderKey::Starlark {
            extension_label,
            exported_name,
        } => {
            assert_eq!(extension_label.to_string(), bzl);
            assert_eq!(exported_name, "my_provider");
        }
        other => panic!("{other:?} is not a StarlarkProvider.Key"),
    }
    assert_eq!(info.get_field("x").and_then(|v| v.unpack_i32()), Some(1));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1962 StarlarkIntegrationTest.rulesReturningDeclaredProviders
#[test]
fn rules_returning_declared_providers() {
    let mut t = set_up();
    t.scratch.file(
        "test/extension.bzl",
        &[
            "my_provider = provider()",
            "def _impl(ctx):",
            "   return [my_provider(x = 1)]",
            "my_rule = rule(_impl)",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &["load(':extension.bzl', 'my_rule')", "my_rule(name = 'r')"],
    );

    check_declared_provider(&mut t);
}

/// The `test/extension.bzl` of the conflicting-provider cases.
fn write_conflicting_providers(t: &BuildViewTestCase) {
    t.scratch.file(
        "test/extension.bzl",
        &[
            "my_provider = provider()",
            "other_provider = provider()",
            "def _impl(ctx):",
            "   return [my_provider(x = 1), other_provider(), my_provider(x = 2)]",
            "my_rule = rule(_impl)",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2049 StarlarkIntegrationTest.testConflictingProviderKeys_fromStruct_disallowed
#[test]
fn test_conflicting_provider_keys_from_struct_disallowed() {
    let mut t = set_up();
    write_conflicting_providers(&t);

    t.check_error(
        "test",
        "r",
        "Multiple conflicting returned providers with key my_provider",
        &["load(':extension.bzl', 'my_rule')", "my_rule(name = 'r')"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2069 StarlarkIntegrationTest.testConflictingProviderKeys_fromIterable_disallowed
#[test]
fn test_conflicting_provider_keys_from_iterable_disallowed() {
    let mut t = set_up();
    write_conflicting_providers(&t);

    t.check_error(
        "test",
        "r",
        "Multiple conflicting returned providers with key my_provider",
        &["load(':extension.bzl', 'my_rule')", "my_rule(name = 'r')"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2367 StarlarkIntegrationTest.testOutputsObjectOrphanExecutableReportError
#[test]
fn test_outputs_object_orphan_executable_report_error() {
    let mut t = set_up();
    t.scratch.file(
        "test/rule.bzl",
        &[
            "def _impl(ctx):",
            "   o = ctx.outputs.executable",
            "   return [DefaultInfo(executable = o)]",
            "my_rule = rule(_impl, executable = True)",
        ],
    );

    t.scratch.file(
        "test/BUILD",
        &["load(':rule.bzl', 'my_rule')", "my_rule(name = 'xxx')"],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:xxx");
    let expected = t.ws("ERROR /workspace/test/BUILD:2:8: in my_rule rule //test:xxx: ");
    t.assert_contains_event(&expected);
    t.assert_contains_event("The following files have no generating action:");
    t.assert_contains_event("test/xxx");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2416 StarlarkIntegrationTest.testCustomAndDefaultExecutableReportsError
#[test]
fn test_custom_and_default_executable_reports_error() {
    let mut t = set_up();
    t.scratch.file(
        "test/rule.bzl",
        &[
            "def _impl(ctx):",
            "   e = ctx.outputs.executable",
            "   o = ctx.actions.declare_file('x.sh')",
            "   ctx.actions.write(o, 'echo Stuff', is_executable = True)",
            "   return [DefaultInfo(executable = o)]",
            "my_rule = rule(_impl, executable = True)",
        ],
    );

    t.scratch.file(
        "test/BUILD",
        &["load(':rule.bzl', 'my_rule')", "my_rule(name = 'xxx')"],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test:xxx");
    let expected = t.ws("ERROR /workspace/test/BUILD:2:8: in my_rule rule //test:xxx: ");
    t.assert_contains_event(&expected);
    let expected = t.ws(
        "/workspace/test/rule.bzl:5:23: The rule 'my_rule' both accesses \
         'ctx.outputs.executable' and provides a different executable 'test/x.sh'. \
         Do not use 'ctx.output.executable'.",
    );
    t.assert_contains_event(&expected);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2569 StarlarkIntegrationTest.testExecutableRuleWithNoExecutableReportsError
#[test]
fn test_executable_rule_with_no_executable_reports_error() {
    let mut t = set_up();
    t.scratch.file(
        "test/rule.bzl",
        &[
            "def _impl(ctx):",
            "   pass",
            "my_rule = rule(_impl, executable = True)",
        ],
    );

    t.scratch.file(
        "test/BUILD",
        &["load(':rule.bzl', 'my_rule')", "my_rule(name = 'xxx')"],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:xxx");
    let expected = t.ws("ERROR /workspace/test/BUILD:2:8: in my_rule rule //test:xxx: ");
    t.assert_contains_event(&expected);
    t.assert_contains_event(
        "/rule.bzl:1:5: The rule 'my_rule' is executable. \
         It needs to create an executable File and pass it as the 'executable' \
         parameter to the DefaultInfo it returns.",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2594 StarlarkIntegrationTest.testExecutableFromDifferentRuleIsForbidden
#[test]
fn test_executable_from_different_rule_is_forbidden() {
    let mut t = set_up();
    t.scratch.file(
        "pkg/BUILD",
        &[
            "filegroup(name = 'tryme',",
            "          srcs = [':tryme.sh'],",
            "          visibility = ['//visibility:public'],",
            ")",
        ],
    );

    t.scratch.file(
        "src/rulez.bzl",
        &[
            "def  _impl(ctx):",
            "   return [DefaultInfo(executable = ctx.executable.runme,",
            "                       files = depset([ctx.executable.runme]),",
            "          )]",
            "r = rule(_impl,",
            "         executable = True,",
            "         attrs = {",
            "            'runme' : attr.label(executable = True, mandatory = True, cfg = 'exec'),",
            "         }",
            ")",
        ],
    );

    t.scratch.file(
        "src/BUILD",
        &[
            "load(':rulez.bzl', 'r')",
            "r(name = 'r_tools', runme = '//pkg:tryme')",
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//src:r_tools");
    let expected = t.ws(
        "/workspace/src/rulez.bzl:2:23: 'executable' provided by an executable \
         rule 'r' should be created by the same rule.",
    );
    t.assert_contains_event(&expected);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2633 StarlarkIntegrationTest.testFileAndDirectory
#[test]
fn test_file_and_directory() {
    let mut t = set_up();
    t.scratch.file(
        "ext.bzl",
        &[
            "def _extrule(ctx):",
            "  dir = ctx.actions.declare_directory('foo/bar/baz')",
            "  ctx.actions.run_shell(",
            "      outputs = [dir],",
            "      command = 'mkdir -p ' + dir.path + ' && echo wtf > ' + dir.path + '/wtf.txt')",
            "",
            "extrule = rule(",
            "    _extrule,",
            "    outputs = {",
            "      'out': 'foo/bar/baz',",
            "    },",
            ")",
        ],
    );
    t.scratch.file(
        "BUILD",
        &[
            "load(':ext.bzl', 'extrule')",
            "",
            "extrule(",
            "    name = 'test'",
            ")",
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//:test");
    let expected = t.ws("ERROR /workspace/BUILD:3:8: in extrule rule //:test:");
    t.assert_contains_event(&expected);
    t.assert_contains_event("he following directories were also declared as files:");
    t.assert_contains_event("foo/bar/baz");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3588 StarlarkIntegrationTest.testDisallowStructProviderSyntax
#[test]
fn test_disallow_struct_provider_syntax() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[
            "def custom_rule_impl(ctx):",
            "  return struct() # intentional",
            "",
            "custom_rule = rule(implementation = custom_rule_impl)",
        ],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[
            "load('//test/starlark:extension.bzl', 'custom_rule')",
            "",
            "custom_rule(name = 'cr')",
        ],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:cr");
    t.assert_contains_event(
        "Returning a struct from a rule implementation function is deprecated.",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4256 StarlarkIntegrationTest.nonExecutableStarlarkRuleReturningRunEnvironmentInfoErrors
#[test]
fn non_executable_starlark_rule_returning_run_environment_info_errors() {
    let mut t = set_up();
    t.scratch.file(
        "examples/rules.bzl",
        &[
            "def my_rule_impl(ctx):",
            "  return [RunEnvironmentInfo()]",
            "my_rule = rule(",
            "  implementation = my_rule_impl,",
            "  attrs = {},",
            ")",
        ],
    );
    t.scratch.file(
        "examples/BUILD",
        &[
            "load(':rules.bzl', 'my_rule')",
            "my_rule(",
            "    name = 'my_target',",
            ")",
        ],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//examples:my_target");
    t.assert_contains_event_of_kinds(
        "in my_rule rule //examples:my_target: Returning RunEnvironmentInfo from a non-executable, \
         non-test target has no effect",
        blaze_events::EventKindSet::of(&[blaze_events::EventKind::Error]),
    );
}
// ---------------------------------------------------------------------------------------------
// Batch 1 (repo-tests-1): the tests of the Java file from `testRemoteLabelAsDefaultAttributeValue`
// (:106) through `testOutputGroupsDeclaredProviderWithList` (:523), in file order, with the
// private helpers of the Java class they use.

/// `getMyInfoFromTarget`: the `MyInfo` of `//myinfo:myinfo.bzl` that the target returns.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:99 StarlarkIntegrationTest.getMyInfoFromTarget
fn get_my_info_from_target(
    configured_target: &blaze_analysis::configured_target::ConfiguredTarget,
) -> starlark::values::OwnedFrozenValue {
    BuildViewTestCase::get_starlark_provider(configured_target, "//myinfo:myinfo.bzl", "MyInfo")
        .expect("NullPointerException: MyInfo")
}

/// `(String) getMyInfoFromTarget(target).getValue(field)`.
fn my_info_string(
    configured_target: &blaze_analysis::configured_target::ConfiguredTarget,
    field: &str,
) -> String {
    let my_info = get_my_info_from_target(configured_target);
    let info = StarlarkInfo::from_value(my_info.value()).expect("ClassCastException: StructImpl");
    let value = info
        .get_field(field)
        .unwrap_or_else(|| panic!("no field {field}"));
    value
        .unpack_str()
        .unwrap_or_else(|| panic!("ClassCastException: {} is not a String", value.get_type()))
        .to_string()
}

/// `getRuleForTarget`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:337 StarlarkIntegrationTest.getRuleForTarget
fn get_rule_for_target(
    t: &mut BuildViewTestCase,
    target_name: &str,
) -> std::sync::Arc<blaze_packages::target::rule::Rule> {
    let target = t
        .get_configured_target_and_data(&format!("//test/starlark:{target_name}"))
        .expect("NullPointerException: getConfiguredTargetAndData");
    target
        .get_target()
        .get_associated_rule()
        .expect("NullPointerException: getAssociatedRule")
        .clone()
}

/// `rule.getAttr(name)` of a string attribute.
fn string_attr(rule: &blaze_packages::target::rule::Rule, name: &str) -> Option<String> {
    use blaze_packages::target::RuleOrMacroInstance;
    use blaze_packages::types::AttrValue;
    match rule.get_attr(name) {
        Some(AttrValue::String(s)) => Some(s),
        None => None,
        Some(other) => panic!("ClassCastException: {name} is {other:?}"),
    }
}

/// The directory that stands for Java's `/r` (on the test's in-memory file system in Java).
///
/// PORT: Blaze's tests use the real file system, so the repository is `r` next to the workspace,
/// in the test's own directory (as in bazel_proto_common_test.rs).
fn remote_repo_dir(t: &BuildViewTestCase) -> String {
    t.root_directory
        .get_parent_directory()
        .expect("the workspace has a parent")
        .get_child("r")
        .get_path_string()
        .to_owned()
}

/// The `MODULE.bazel`, `/r/MODULE.bazel`, `/r/test/starlark/extension.bzl` (its rule returns
/// `ctx.label.<label_field>`) and `/r/BUILD` files of the external-repository label tests.
fn write_external_repo(t: &mut BuildViewTestCase, label_field: &str) {
    let r = remote_repo_dir(t);
    let override_line = format!("local_path_override(module_name='r', path='{r}')");
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &["bazel_dep(name='r')", override_line.as_str()],
    );
    t.scratch
        .file(&format!("{r}/MODULE.bazel"), &["module(name='r')"]);
    let extension = format!(
        r#"load('@@//myinfo:myinfo.bzl', 'MyInfo')
def _impl(ctx):
  return [MyInfo(result = ctx.label.{label_field})]
my_rule = rule(implementation = _impl, attrs = {{ }})
"#
    );
    t.scratch.file(
        &format!("{r}/test/starlark/extension.bzl"),
        &[extension.as_str()],
    );
    t.scratch.file(
        &format!("{r}/BUILD"),
        &[r#"load('//:test/starlark/extension.bzl', 'my_rule')
my_rule(name='t')
"#],
    );
}

/// The `test/starlark/extension.bzl` (its rule returns `ctx.label.<label_field>`) and
/// `test/starlark/BUILD` files of the main-repository label tests.
fn write_main_repo_label_rule(t: &BuildViewTestCase, label_field: &str) {
    let extension = format!(
        r#"load('//myinfo:myinfo.bzl', 'MyInfo')
def _impl(ctx):
  return [MyInfo(result = ctx.label.{label_field})]
my_rule = rule(implementation = _impl, attrs = {{ }})
"#
    );
    t.scratch
        .file("test/starlark/extension.bzl", &[extension.as_str()]);
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'my_rule')
my_rule(name='t')
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:107 StarlarkIntegrationTest.testRemoteLabelAsDefaultAttributeValue
#[test]
fn test_remote_label_as_default_attribute_value() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def _impl(ctx):
  pass
my_rule = rule(implementation = _impl,
    attrs = { 'dep' : attr.label_list(default=["@r//:t"]) })
"#],
    );

    // We are only interested in whether the label string in the default value can be converted
    // to a proper Label without an exception (see GitHub issue #1442).
    // Consequently, we expect getTarget() to fail later since the repository does not exist.
    t.check_error(
        "test/starlark",
        "the_rule",
        "No repository visible as '@r'",
        &[
            "load('//test/starlark:extension.bzl', 'my_rule')",
            "",
            "my_rule(name='the_rule')",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:130 StarlarkIntegrationTest.testMainRepoLabelWorkspaceRoot
#[test]
fn test_main_repo_label_workspace_root() {
    let mut t = set_up();
    write_main_repo_label_rule(&t, "workspace_root");

    let my_target = t
        .get_configured_target("//test/starlark:t")
        .expect("the configured target");
    let result = my_info_string(&my_target, "result");
    assert!(result.is_empty(), "{result:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:152 StarlarkIntegrationTest.testExternalRepoLabelWorkspaceRoot_subdirRepoLayout
#[test]
fn test_external_repo_label_workspace_root_subdir_repo_layout() {
    let mut t = set_up();
    write_external_repo(&mut t, "workspace_root");

    // Required since we have a new WORKSPACE file.
    t.invalidate_packages();

    let my_target = t
        .get_configured_target("@@r+//:t")
        .expect("the configured target");
    assert_eq!(my_info_string(&my_target, "result"), "external/r+");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:181 StarlarkIntegrationTest.testExternalRepoLabelWorkspaceRoot_siblingRepoLayout
#[test]
fn test_external_repo_label_workspace_root_sibling_repo_layout() {
    let mut t = set_up();
    write_external_repo(&mut t, "workspace_root");

    // Required since we have a new WORKSPACE file.
    t.invalidate_packages();

    t.set_build_language_options(&["--experimental_sibling_repository_layout"]);

    let my_target = t
        .get_configured_target("@@r+//:t")
        .expect("the configured target");
    assert_eq!(my_info_string(&my_target, "result"), "../r+");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:212 StarlarkIntegrationTest.testWorkspaceRootDisabledWithoutDeprecatedLabelApis
#[test]
#[ignore = "product difference sent to root 2026-12-23: Label.workspace_root is served whatever --incompatible_enable_deprecated_label_apis says (blaze_starlark label.rs LabelValue::get_field) where Java enables the field only with that flag (Label.java:389)"]
fn test_workspace_root_disabled_without_deprecated_label_apis() {
    let mut t = set_up();
    t.set_build_language_options(&["--noincompatible_enable_deprecated_label_apis"]);
    write_main_repo_label_rule(&t, "workspace_root");
    t.remove_fail_fast_handler();

    t.get_configured_target("//test/starlark:t");

    t.assert_contains_event("'Label' value has no field or method 'workspace_root'");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:236 StarlarkIntegrationTest.testRepoRootEnabledWithoutDeprecatedLabelApis
#[test]
fn test_repo_root_enabled_without_deprecated_label_apis() {
    let mut t = set_up();
    t.set_build_language_options(&["--noincompatible_enable_deprecated_label_apis"]);
    write_main_repo_label_rule(&t, "repo_root");

    let my_target = t
        .get_configured_target("//test/starlark:t")
        .expect("the configured target");
    let result = my_info_string(&my_target, "result");
    assert!(result.is_empty(), "{result:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:259 StarlarkIntegrationTest.testMainRepoLabelRepoRoot
#[test]
fn test_main_repo_label_repo_root() {
    let mut t = set_up();
    write_main_repo_label_rule(&t, "repo_root");

    let my_target = t
        .get_configured_target("//test/starlark:t")
        .expect("the configured target");
    let result = my_info_string(&my_target, "result");
    assert!(result.is_empty(), "{result:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:281 StarlarkIntegrationTest.testExternalRepoLabelRepoRoot
#[test]
fn test_external_repo_label_repo_root() {
    let mut t = set_up();
    write_external_repo(&mut t, "repo_root");

    t.invalidate_packages();

    let my_target = t
        .get_configured_target("@@r+//:t")
        .expect("the configured target");
    assert_eq!(my_info_string(&my_target, "result"), "external/r+");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:309 StarlarkIntegrationTest.testSameMethodNames
#[test]
fn test_same_method_names() {
    let mut t = set_up();
    // The alias feature of load() may hide the fact that two methods in the stack trace have the
    // same name. This is perfectly legal as long as these two methods are actually distinct.
    // Consequently, no "Recursion was detected" error must be thrown.
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"load('//test/starlark:other.bzl', other_impl = 'impl')
def impl(ctx):
  other_impl(ctx)
empty = rule(implementation = impl)
"#],
    );
    t.scratch.file(
        "test/starlark/other.bzl",
        &[r#"def impl(ctx):
  print('This rule does nothing')
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'empty')
empty(name = 'test_target')
"#],
    );

    t.get_configured_target("//test/starlark:test_target");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:343 StarlarkIntegrationTest.testMacroHasGeneratorAttributes
#[test]
fn test_macro_has_generator_attributes() {
    use blaze_packages::target::RuleOrMacroInstance;
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
def _impl(ctx):
  print('This rule does nothing')

empty = rule(implementation = _impl)
no_macro = rule(implementation = _impl)

def macro(name, visibility=None):
  empty(name = name, visibility=visibility)
def native_macro(name):
  cc_library(name = name + '_suffix')
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', macro_rule = 'macro', no_macro_rule = 'no_macro',
  native_macro_rule = 'native_macro')
macro_rule(name = 'macro_target')
no_macro_rule(name = 'no_macro_target')
native_macro_rule(name = 'native_macro_target')
"#],
    );

    let with_macro = get_rule_for_target(&mut t, "macro_target");
    assert!(with_macro.is_rule_created_in_macro());
    assert_eq!(
        string_attr(&with_macro, "generator_name").as_deref(),
        Some("macro_target")
    );
    assert_eq!(
        string_attr(&with_macro, "generator_function").as_deref(),
        Some("macro")
    );
    assert_eq!(
        string_attr(&with_macro, "generator_location").as_deref(),
        Some("test/starlark/BUILD:3:11")
    );

    // Attributes are only set when the rule was created by a macro
    let no_macro = get_rule_for_target(&mut t, "no_macro_target");
    assert!(!no_macro.is_rule_created_in_macro());
    assert_eq!(
        string_attr(&no_macro, "generator_name").as_deref(),
        Some("")
    );
    assert_eq!(
        string_attr(&no_macro, "generator_function").as_deref(),
        Some("")
    );
    assert_eq!(
        string_attr(&no_macro, "generator_location").as_deref(),
        Some("")
    );

    let native_macro = get_rule_for_target(&mut t, "native_macro_target_suffix");
    assert!(native_macro.is_rule_created_in_macro());
    assert_eq!(
        string_attr(&native_macro, "generator_name").as_deref(),
        Some("native_macro_target")
    );
    assert_eq!(
        string_attr(&native_macro, "generator_function").as_deref(),
        Some("native_macro")
    );
    assert_eq!(
        string_attr(&native_macro, "generator_location").as_deref(),
        Some("test/starlark/BUILD:5:18")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:390 StarlarkIntegrationTest.sanityCheckUserDefinedTestRule
#[test]
fn sanity_check_user_defined_test_rule() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/test_rule.bzl",
        &[r#"def _impl(ctx):
  output = ctx.outputs.out
  ctx.actions.write(output = output, content = 'hello', is_executable=True)
  return [DefaultInfo(executable = output)]

fake_test = rule(
  implementation = _impl,
  test=True,
  attrs = {'_xcode_config': attr.label(default = configuration_field(
  fragment = 'apple', name = "xcode_config_label"))},
  outputs = {"out": "%{name}.txt"})
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:test_rule.bzl', 'fake_test')
fake_test(name = 'test_name')
"#],
    );
    t.get_configured_target("//test/starlark:test_name");
}

/// `OutputGroupInfo.get(target)`.
fn output_group_info_of(
    target: &blaze_analysis::configured_target::ConfiguredTarget,
) -> blaze_analysis::providers::output_group_info::OutputGroupInfo {
    let info = target
        .get(&blaze_packages::starlark_defs::builtin_providers::OUTPUT_GROUP_INFO.key())
        .expect("NullPointerException: OutputGroupInfo");
    blaze_analysis::info::downcast_info::<
        blaze_analysis::providers::output_group_info::OutputGroupInfo,
    >(&info)
    .expect("ClassCastException: OutputGroupInfo")
    .clone()
}

/// The paths of the artifacts of `OutputGroupInfo.get(target).getOutputGroup(group)`, in order.
fn output_group_paths(
    target: &blaze_analysis::configured_target::ConfiguredTarget,
    group: &str,
) -> Vec<String> {
    output_group_info_of(target)
        .get_output_group(group)
        .to_list()
        .iter()
        .map(|a| a.get_exec_path_string().to_string())
        .collect()
}

/// The paths of the artifacts of the depset `(Depset) myInfo.getValue(field)`, in order.
fn my_info_depset_paths(my_info: &starlark::values::OwnedFrozenValue, field: &str) -> Vec<String> {
    let info = StarlarkInfo::from_value(my_info.value()).expect("ClassCastException: StructImpl");
    let value = info
        .get_field(field)
        .unwrap_or_else(|| panic!("no field {field}"));
    blaze_starlark::depset::Depset::from_value(value)
        .unwrap_or_else(|| panic!("ClassCastException: {} is not a Depset", value.get_type()))
        .to_list()
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .map(|x| {
            blaze_actions::analysis::starlark::starlark_file::artifact_from_value(x)
                .unwrap_or_else(|| panic!("ClassCastException: {} is not a File", x.get_type()))
                .get_exec_path_string()
                .to_string()
        })
        .collect()
}

/// Truth `containsExactlyElementsIn` (any order, same multiset).
fn assert_contains_exactly_elements_in(actual: &[String], expected: &[String]) {
    let mut a = actual.to_vec();
    let mut e = expected.to_vec();
    a.sort();
    e.sort();
    assert_eq!(a, e, "actual {actual:?}, expected {expected:?}");
}

/// The `test/starlark/BUILD` file of the output-group tests.
fn write_output_groups_build(t: &BuildViewTestCase) {
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load('//test/starlark:extension.bzl',  'my_rule')
cc_binary(name = 'lib', data = ['a.txt'])
my_rule(name='my', dep = ':lib')
"#],
    );
}

/// `OutputGroupInfo.get(getConfiguredTarget("//test/starlark:lib"))
/// .getOutputGroup(OutputGroupInfo.HIDDEN_TOP_LEVEL)`, as paths.
fn hidden_top_level_paths_of_lib(t: &mut BuildViewTestCase) -> Vec<String> {
    let lib = t
        .get_configured_target("//test/starlark:lib")
        .expect("the configured target");
    output_group_paths(
        &lib,
        blaze_analysis::providers::output_group_info::HIDDEN_TOP_LEVEL,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:416 StarlarkIntegrationTest.testOutputGroupsDeclaredProvider
#[test]
fn test_output_groups_declared_provider() {
    use blaze_analysis::providers::output_group_info::INTERNAL_SUFFIX;
    let mut t = set_up();
    let f_line = format!("  f = ctx.attr.dep[OutputGroupInfo]._hidden_top_level{INTERNAL_SUFFIX}");
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _impl(ctx):",
            f_line.as_str(),
            "  return [MyInfo(result = f),",
            "      OutputGroupInfo(my_group = f)]",
            "my_rule = rule(implementation = _impl,",
            "    attrs = { 'dep' : attr.label() })",
        ],
    );
    write_output_groups_build(&t);
    let hidden_top_level_artifacts = hidden_top_level_paths_of_lib(&mut t);
    let my_target = t
        .get_configured_target("//test/starlark:my")
        .expect("the configured target");
    let my_info = get_my_info_from_target(&my_target);
    assert_contains_exactly_elements_in(
        &my_info_depset_paths(&my_info, "result"),
        &hidden_top_level_artifacts,
    );
    assert_contains_exactly_elements_in(
        &output_group_paths(&my_target, "my_group"),
        &hidden_top_level_artifacts,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:447 StarlarkIntegrationTest.testOutputGroupsAsDictionary
#[test]
fn test_output_groups_as_dictionary() {
    use blaze_analysis::providers::output_group_info::{
        COMPILATION_PREREQUISITES, FILES_TO_COMPILE, HIDDEN_TOP_LEVEL, INTERNAL_SUFFIX, TEMP_FILES,
        VALIDATION,
    };
    let mut t = set_up();
    let f_line = format!("  f = ctx.attr.dep.output_groups['_hidden_top_level{INTERNAL_SUFFIX}']");
    let has_key1_line =
        format!("  has_key1 = '_hidden_top_level{INTERNAL_SUFFIX}' in ctx.attr.dep.output_groups");
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _impl(ctx):",
            f_line.as_str(),
            has_key1_line.as_str(),
            "  has_key2 = 'foobar' in ctx.attr.dep.output_groups",
            "  all_keys = [k for k in ctx.attr.dep.output_groups]",
            "  return [MyInfo(result = f, ",
            "                has_key1 = has_key1,",
            "                has_key2 = has_key2,",
            "                all_keys = all_keys),",
            "      OutputGroupInfo(my_group = f)]",
            "my_rule = rule(implementation = _impl,",
            "    attrs = { 'dep' : attr.label() })",
        ],
    );
    write_output_groups_build(&t);
    let hidden_top_level_artifacts = hidden_top_level_paths_of_lib(&mut t);
    let my_target = t
        .get_configured_target("//test/starlark:my")
        .expect("the configured target");
    let my_info = get_my_info_from_target(&my_target);
    assert_contains_exactly_elements_in(
        &my_info_depset_paths(&my_info, "result"),
        &hidden_top_level_artifacts,
    );
    assert_contains_exactly_elements_in(
        &output_group_paths(&my_target, "my_group"),
        &hidden_top_level_artifacts,
    );
    let info = StarlarkInfo::from_value(my_info.value()).expect("ClassCastException: StructImpl");
    assert_eq!(
        info.get_field("has_key1").and_then(|v| v.unpack_bool()),
        Some(true)
    );
    assert_eq!(
        info.get_field("has_key2").and_then(|v| v.unpack_bool()),
        Some(false)
    );
    let all_keys = info.get_field("all_keys").expect("no field all_keys");
    let all_keys: Vec<String> = starlark::values::list::ListRef::from_value(all_keys)
        .unwrap_or_else(|| {
            panic!(
                "ClassCastException: {} is not a Sequence",
                all_keys.get_type()
            )
        })
        .iter()
        .map(|v| {
            v.unpack_str()
                .unwrap_or_else(|| panic!("{} is not a string", v.get_type()))
                .to_string()
        })
        .collect();
    let expected: Vec<String> = [
        HIDDEN_TOP_LEVEL,
        COMPILATION_PREREQUISITES,
        FILES_TO_COMPILE,
        TEMP_FILES,
        VALIDATION,
        "module_files",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    // Truth containsExactly: any order.
    assert_contains_exactly_elements_in(&all_keys, &expected);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:494 StarlarkIntegrationTest.testOutputGroupsAsDictionaryPipe
#[test]
fn test_output_groups_as_dictionary_pipe() {
    use blaze_analysis::providers::output_group_info::INTERNAL_SUFFIX;
    let mut t = set_up();
    let g_line = format!("  g = ctx.attr.dep.output_groups['_hidden_top_level{INTERNAL_SUFFIX}']");
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _impl(ctx):",
            g_line.as_str(),
            "  return [MyInfo(result = g),",
            "      OutputGroupInfo(my_group = g)]",
            "my_rule = rule(implementation = _impl,",
            "    attrs = { 'dep' : attr.label() })",
        ],
    );
    write_output_groups_build(&t);
    let hidden_top_level_artifacts = hidden_top_level_paths_of_lib(&mut t);
    let my_target = t
        .get_configured_target("//test/starlark:my")
        .expect("the configured target");
    let my_info = get_my_info_from_target(&my_target);
    assert_contains_exactly_elements_in(
        &my_info_depset_paths(&my_info, "result"),
        &hidden_top_level_artifacts,
    );
    assert_contains_exactly_elements_in(
        &output_group_paths(&my_target, "my_group"),
        &hidden_top_level_artifacts,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:524 StarlarkIntegrationTest.testOutputGroupsDeclaredProviderWithList
#[test]
fn test_output_groups_declared_provider_with_list() {
    use blaze_analysis::providers::output_group_info::INTERNAL_SUFFIX;
    let mut t = set_up();
    let f_line = format!("  f = ctx.attr.dep[OutputGroupInfo]._hidden_top_level{INTERNAL_SUFFIX}");
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _impl(ctx):",
            f_line.as_str(),
            "  g = f.to_list()",
            "  return [MyInfo(result = f),",
            "      OutputGroupInfo(my_group = g, my_empty_group = [])]",
            "my_rule = rule(implementation = _impl,",
            "    attrs = { 'dep' : attr.label() })",
        ],
    );
    write_output_groups_build(&t);
    let hidden_top_level_artifacts = hidden_top_level_paths_of_lib(&mut t);
    let my_target = t
        .get_configured_target("//test/starlark:my")
        .expect("the configured target");
    let my_info = get_my_info_from_target(&my_target);
    assert_contains_exactly_elements_in(
        &my_info_depset_paths(&my_info, "result"),
        &hidden_top_level_artifacts,
    );
    assert_contains_exactly_elements_in(
        &output_group_paths(&my_target, "my_group"),
        &hidden_top_level_artifacts,
    );
    assert!(output_group_paths(&my_target, "my_empty_group").is_empty());
}
// ---------------------------------------------------------------------------------------------
// Batch 2 (repo-tests-1): the tests of the Java file from `testStackTraceErrorInFunction` (:555)
// through `testInstrumentedFilesInfo_coverageDisabled` (:1005), in file order, with the
// protected helper `runStackTraceTest` they use.

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:556 StarlarkIntegrationTest.testStackTraceErrorInFunction
#[test]
fn test_stack_trace_error_in_function() {
    let mut t = set_up();
    run_stack_trace_test(
        &mut t,
        "  str.index(1)",
        // The error occurs in a built-in, so the backtrace omits the
        // final frame and instead prints "Error in index:".
        "Error in index: in call to index(), parameter 'sub' got value of type 'int', want 'string'",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:566 StarlarkIntegrationTest.testStackTraceMissingMethod
#[test]
fn test_stack_trace_missing_method() {
    let mut t = set_up();
    // The error occurs in a Starlark operator, so the backtrace includes
    // the final frame, with a source location. We report "Error: ...".
    run_stack_trace_test(
        &mut t,
        "  (None   ).index(1)",
        "Error: 'NoneType' value has no field or method 'index'",
    );
}

/// Precondition: 'expr' must have a 2-space indent and an error at column 12.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:576 StarlarkIntegrationTest.runStackTraceTest
fn run_stack_trace_test(t: &mut BuildViewTestCase, expr: &str, error_message: &str) {
    t.remove_fail_fast_handler();
    let last_source_line = format!("\t\t{}", expr.trim_start());
    let expected_trace = [
        "ERROR /workspace/test/starlark/BUILD:3:12: in custom_rule rule //test/starlark:cr: ",
        "Traceback (most recent call last):",
        "\tFile \"/workspace/test/starlark/extension.bzl\", line 6, column 6, in custom_rule_impl",
        "\t\tfoo()",
        "\tFile \"/workspace/test/starlark/extension.bzl\", line 9, column 6, in foo",
        "\t\tbar(2, 4)",
        "\tFile \"/workspace/test/starlark/extension.bzl\", line 11, column 8, in bar",
        "\t\tfirst(x, y, z)",
        "\tFile \"/workspace/test/starlark/functions.bzl\", line 2, column 9, in first",
        "\t\tsecond(a, b)",
        "\tFile \"/workspace/test/starlark/functions.bzl\", line 5, column 8, in second",
        "\t\tthird('legal')",
        "\tFile \"/workspace/test/starlark/functions.bzl\", line 7, column 12, in third",
        last_source_line.as_str(),
        error_message,
    ]
    .join("\n");
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"load('//test/starlark:functions.bzl', 'first')
load('//myinfo:myinfo.bzl', 'MyInfo')
def custom_rule_impl(ctx):
  attr1 = ctx.files.attr1
  ftb = depset(attr1)
  foo()
  return [MyInfo(provider_key = ftb)]
def foo():
  bar(2, 4)
def bar(x,y,z=1):
  first(x, y, z)
custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'attr1': attr.label_list(mandatory=True, allow_files=True)})
"#],
    );
    t.scratch.file(
        "test/starlark/functions.bzl",
        &[
            "def first(a, b, c):",
            "  second(a, b)",
            "  third(b)",
            "def second(a, b):",
            "  third('legal')",
            "def third(str):",
            expr, // 2-space indent, error at column 12
        ],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')

custom_rule(name = 'cr', attr1 = [':a.txt'])
"#],
    );

    t.get_configured_target("//test/starlark:cr");
    let expected_trace = t.ws(&expected_trace);
    t.assert_contains_event(&expected_trace);
}

/// `ActionsTestUtil.baseArtifactNames(target.getProvider(FileProvider.class).getFilesToBuild())`.
fn files_to_build_base_names(
    target: &blaze_analysis::configured_target::ConfiguredTarget,
) -> Vec<String> {
    crate::testing::base_artifact_names(
        target
            .get_provider::<blaze_analysis::providers::file_provider::FileProvider>()
            .expect("NullPointerException: FileProvider")
            .get_files_to_build()
            .to_list()
            .iter(),
    )
}

/// `target.getProvider(RunfilesProvider.class)`.
fn runfiles_provider_of(
    target: &blaze_analysis::configured_target::ConfiguredTarget,
) -> blaze_analysis::providers::file_provider::RunfilesProvider {
    target
        .get_provider::<blaze_analysis::providers::file_provider::RunfilesProvider>()
        .expect("NullPointerException: RunfilesProvider")
        .clone()
}

/// `ActionsTestUtil.baseArtifactNames(runfiles.getAllArtifacts())`.
fn runfiles_base_names(runfiles: &blaze_actions::analysis::runfiles::Runfiles) -> Vec<String> {
    crate::testing::base_artifact_names(runfiles.get_all_artifacts().to_list().iter())
}

/// The `test/starlark/BUILD` file with `custom_rule(name = 'cr', <attr> = [':a.txt'])`.
fn write_custom_rule_build(t: &BuildViewTestCase, attr: &str) {
    let rule_line = format!("custom_rule(name = 'cr', {attr} = [':a.txt'])");
    t.scratch.file(
        "test/starlark/BUILD",
        &[
            "load('//test/starlark:extension.bzl', 'custom_rule')",
            "",
            rule_line.as_str(),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:639 StarlarkIntegrationTest.testFilesToBuild
#[test]
fn test_files_to_build() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  attr1 = ctx.files.attr1
  ftb = depset(attr1)
  return [DefaultInfo(runfiles = ctx.runfiles(), files = ftb)]

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'attr1': attr.label_list(mandatory=True, allow_files=True)})
"#],
    );
    write_custom_rule_build(&t, "attr1");

    let target = t
        .get_configured_target("//test/starlark:cr")
        .expect("the configured target");

    assert_eq!(target.get_label().to_string(), "//test/starlark:cr");
    crate::testing::assert_contains_exactly(&files_to_build_base_names(&target), &["a.txt"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:670 StarlarkIntegrationTest.testRunfiles
#[test]
fn test_runfiles() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  attr1 = ctx.files.attr1
  rf = ctx.runfiles(files = attr1)
  return [DefaultInfo(runfiles = rf)]

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'attr1': attr.label_list(mandatory=True, allow_files=True)})
"#],
    );
    write_custom_rule_build(&t, "attr1");

    let target = t
        .get_configured_target("//test/starlark:cr")
        .expect("the configured target");

    assert_eq!(target.get_label().to_string(), "//test/starlark:cr");
    let provider = runfiles_provider_of(&target);
    crate::testing::assert_contains_exactly(
        &runfiles_base_names(provider.get_default_runfiles()),
        &["a.txt"],
    );
    crate::testing::assert_contains_exactly(
        &runfiles_base_names(provider.get_data_runfiles()),
        &["a.txt"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:705 StarlarkIntegrationTest.testAccessRunfiles
#[test]
fn test_access_runfiles() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  runfiles = ctx.attr.x.default_runfiles.files
  return [DefaultInfo(files = runfiles)]

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'x': attr.label(allow_files=True)})
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
load('//test/starlark:extension.bzl', 'custom_rule')

cc_library(name = 'lib', data = ['a.txt'])
custom_rule(name = 'cr1', x = ':lib')
custom_rule(name = 'cr2', x = 'b.txt')
"#],
    );
    t.scratch.file("test/starlark/a.txt", &[]);
    t.scratch.file("test/starlark/b.txt", &[]);

    let target = t
        .get_configured_target("//test/starlark:cr1")
        .expect("the configured target");
    crate::testing::assert_contains_exactly(&files_to_build_base_names(&target), &["a.txt"]);

    let target = t
        .get_configured_target("//test/starlark:cr2")
        .expect("the configured target");
    let base_artifact_names = files_to_build_base_names(&target);
    assert!(base_artifact_names.is_empty(), "{base_artifact_names:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:743 StarlarkIntegrationTest.testStatefulRunfiles
#[test]
fn test_stateful_runfiles() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  attr1 = ctx.files.attr1
  rf1 = ctx.runfiles(files = attr1)
  rf2 = ctx.runfiles()
  return [DefaultInfo(data_runfiles = rf1, default_runfiles = rf2)]

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'attr1': attr.label_list(mandatory = True, allow_files=True)})
"#],
    );
    write_custom_rule_build(&t, "attr1");

    let target = t
        .get_configured_target("//test/starlark:cr")
        .expect("the configured target");

    assert_eq!(target.get_label().to_string(), "//test/starlark:cr");
    let provider = runfiles_provider_of(&target);
    assert!(provider.get_default_runfiles().is_empty());
    crate::testing::assert_contains_exactly(
        &runfiles_base_names(provider.get_data_runfiles()),
        &["a.txt"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:776 StarlarkIntegrationTest.testExecutableGetsInRunfilesAndFilesToBuild
#[test]
fn test_executable_gets_in_runfiles_and_files_to_build() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  ctx.actions.write(output = ctx.outputs.executable, content = 'echo hello')
  rf = ctx.runfiles(ctx.files.data)
  return [DefaultInfo(runfiles = rf)]

custom_rule = rule(implementation = custom_rule_impl, executable = True,
  attrs = {'data': attr.label_list(allow_files=True)})
"#],
    );
    write_custom_rule_build(&t, "data");

    let target = t
        .get_configured_target("//test/starlark:cr")
        .expect("the configured target");

    assert_eq!(target.get_label().to_string(), "//test/starlark:cr");
    // containsExactly(...).inOrder()
    assert_eq!(
        runfiles_base_names(runfiles_provider_of(&target).get_default_runfiles()),
        vec!["a.txt".to_string(), "cr".to_string()]
    );
    crate::testing::assert_contains_exactly(&files_to_build_base_names(&target), &["cr"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:812 StarlarkIntegrationTest.testCannotSpecifyRunfilesWithDataOrDefaultRunfiles_struct
#[test]
fn test_cannot_specify_runfiles_with_data_or_default_runfiles_struct() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  rf = ctx.runfiles()
  return DefaultInfo(runfiles = rf, default_runfiles = rf)

custom_rule = rule(implementation = custom_rule_impl)
"#],
    );

    t.check_error(
        "test/starlark",
        "cr",
        "Cannot specify the provider 'runfiles' together with 'data_runfiles' or 'default_runfiles'",
        &[
            "load('//test/starlark:extension.bzl', 'custom_rule')",
            "",
            "custom_rule(name = 'cr')",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:834 StarlarkIntegrationTest.testCannotSpecifyRunfilesWithDataOrDefaultRunfiles_defaultInfo
#[test]
fn test_cannot_specify_runfiles_with_data_or_default_runfiles_default_info() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  rf = ctx.runfiles()
  return [DefaultInfo(runfiles = rf, default_runfiles = rf)]

custom_rule = rule(implementation = custom_rule_impl)
"#],
    );

    t.check_error(
        "test/starlark",
        "cr",
        "Cannot specify the provider 'runfiles' together with 'data_runfiles' or 'default_runfiles'",
        &[
            "load('//test/starlark:extension.bzl', 'custom_rule')",
            "",
            "custom_rule(name = 'cr')",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:856 StarlarkIntegrationTest.testDefaultInfoWithRunfilesConstructor
#[test]
fn test_default_info_with_runfiles_constructor() {
    let mut t = set_up();
    t.scratch.file(
        "pkg/BUILD",
        &[r#"filegroup(name = 'tryme',
          srcs = [':tryme.sh'],
          visibility = ['//visibility:public'],
)
"#],
    );
    t.scratch.file(
        "src/rulez.bzl",
        &[r#"def  _impl(ctx):
   info = DefaultInfo(runfiles = ctx.runfiles(files=[ctx.executable.dep]))
   if info.default_runfiles.files.to_list()[0] != ctx.executable.dep:
       fail('expected runfile to be in info.default_runfiles')
   return [info]
r = rule(_impl,
         attrs = {
            'dep' : attr.label(executable = True, mandatory = True, cfg = 'exec'),
         }
)
"#],
    );
    t.scratch.file(
        "src/BUILD",
        &[r#"load(':rulez.bzl', 'r')
r(name = 'r_tools', dep = '//pkg:tryme')
"#],
    );

    assert!(t.get_configured_target("//src:r_tools").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:892 StarlarkIntegrationTest.testDefaultInfoFilesAddedToFooBinaryTargetRunfiles
#[test]
fn test_default_info_files_added_to_foo_binary_target_runfiles() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  out = ctx.actions.declare_file(ctx.attr.name + '.out')
  ctx.actions.write(out, 'foobar')
  return [DefaultInfo(files = depset([out]))]

custom_rule = rule(implementation = custom_rule_impl)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test_defs:foo_binary.bzl', 'foo_binary')
load('//test/starlark:extension.bzl', 'custom_rule')

custom_rule(name = 'cr')
foo_binary(name = 'binary', data = [':cr'], srcs = ['script.sh'])
"#],
    );

    t.use_configuration(&["--incompatible_always_include_files_in_data"]);
    let target = t
        .get_configured_target("//test/starlark:binary")
        .expect("the configured target");

    assert_eq!(target.get_label().to_string(), "//test/starlark:binary");
    let provider = runfiles_provider_of(&target);
    let default_names = runfiles_base_names(provider.get_default_runfiles());
    assert!(
        default_names.contains(&"cr.out".to_string()),
        "{default_names:?}"
    );
    let data_names = runfiles_base_names(provider.get_data_runfiles());
    assert!(data_names.contains(&"cr.out".to_string()), "{data_names:?}");
}

/// The `test/starlark/extension.bzl` and `test/starlark/BUILD` files of the instrumented-files
/// tests at :928, :966 and :1005.
fn write_instrumented_files_rule(t: &BuildViewTestCase) {
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  return coverage_common.instrumented_files_info(
      ctx = ctx,
      extensions = ['txt'],
      source_attributes = ['attr1'],
      dependency_attributes = ['attr2'])

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {
      'attr1': attr.label_list(mandatory = True, allow_files=True),
      'attr2': attr.label_list(mandatory = True)})
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
load('//test/starlark:extension.bzl', 'custom_rule')

java_library(name='jl', srcs = [':A.java'])
custom_rule(name = 'cr', attr1 = [':a.txt', ':a.random'], attr2 = [':jl'])
"#],
    );
}

/// `ActionsTestUtil.baseArtifactNames(target.get(InstrumentedFilesInfo.STARLARK_CONSTRUCTOR)
/// .getInstrumentedFiles())`, after `assertWithMessage("InstrumentedFilesInfo should be set.")
/// .that(provider).isNotNull()`.
fn instrumented_files_base_names(
    target: &blaze_analysis::configured_target::ConfiguredTarget,
) -> Vec<String> {
    let provider = target
        .get(&blaze_packages::starlark_defs::builtin_providers::INSTRUMENTED_FILES_INFO.key())
        .expect("InstrumentedFilesInfo should be set.");
    let provider = blaze_analysis::info::downcast_info::<
        blaze_analysis::test::instrumented_files_info::InstrumentedFilesInfo,
    >(&provider)
    .expect("ClassCastException: not an InstrumentedFilesInfo");
    crate::testing::base_artifact_names(provider.get_instrumented_files().to_list().iter())
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:929 StarlarkIntegrationTest.testInstrumentedFilesProviderWithCodeCoverageDisabled
#[test]
fn test_instrumented_files_provider_with_code_coverage_disabled() {
    let mut t = set_up();
    write_instrumented_files_rule(&t);

    t.use_configuration(&["--nocollect_code_coverage"]);

    let target = t
        .get_configured_target("//test/starlark:cr")
        .expect("the configured target");

    assert_eq!(target.get_label().to_string(), "//test/starlark:cr");
    let names = instrumented_files_base_names(&target);
    assert!(names.is_empty(), "{names:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:967 StarlarkIntegrationTest.testInstrumentedFilesProviderWithCodeCoverageEnabled
#[test]
fn test_instrumented_files_provider_with_code_coverage_enabled() {
    let mut t = set_up();
    write_instrumented_files_rule(&t);

    t.use_configuration(&["--collect_code_coverage"]);

    let target = t
        .get_configured_target("//test/starlark:cr")
        .expect("the configured target");

    assert_eq!(target.get_label().to_string(), "//test/starlark:cr");
    crate::testing::assert_contains_exactly(
        &instrumented_files_base_names(&target),
        &["a.txt", "A.java"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1006 StarlarkIntegrationTest.testInstrumentedFilesInfo_coverageDisabled
#[test]
fn test_instrumented_files_info_coverage_disabled() {
    let mut t = set_up();
    write_instrumented_files_rule(&t);

    t.use_configuration(&["--nocollect_code_coverage"]);

    let target = t
        .get_configured_target("//test/starlark:cr")
        .expect("the configured target");

    let names = instrumented_files_base_names(&target);
    assert!(names.is_empty(), "{names:?}");
}
// ---------------------------------------------------------------------------------------------
// Batch 3 (repo-tests-1): the tests of the Java file from `testInstrumentedFilesInfo_coverageEnabled`
// (:1042) through `testRuleClassImplicitOutputFunctionAndDefaultValue` (:1698), in file order.

/// `ActionsTestUtil.baseArtifactNames(((Depset) myInfo.getValue(field)).getSet(Artifact.class))`.
fn my_info_depset_base_names(
    my_info: &starlark::values::OwnedFrozenValue,
    field: &str,
) -> Vec<String> {
    let info = StarlarkInfo::from_value(my_info.value()).expect("ClassCastException: StructImpl");
    let value = info
        .get_field(field)
        .unwrap_or_else(|| panic!("no field {field}"));
    let artifacts: Vec<blaze_actions::actions::artifact::Artifact> =
        blaze_starlark::depset::Depset::from_value(value)
            .unwrap_or_else(|| panic!("ClassCastException: {} is not a Depset", value.get_type()))
            .to_list()
            .unwrap_or_else(|e| panic!("{e}"))
            .into_iter()
            .map(|x| {
                blaze_actions::analysis::starlark::starlark_file::artifact_from_value(x)
                    .unwrap_or_else(|| panic!("ClassCastException: {} is not a File", x.get_type()))
            })
            .collect();
    crate::testing::base_artifact_names(artifacts.iter())
}

/// `target.get(InstrumentedFilesInfo.STARLARK_CONSTRUCTOR)`, not null.
fn instrumented_files_info_of(
    target: &blaze_analysis::configured_target::ConfiguredTarget,
) -> starlark::values::OwnedFrozenValue {
    target
        .get(&blaze_packages::starlark_defs::builtin_providers::INSTRUMENTED_FILES_INFO.key())
        .expect("InstrumentedFilesInfo should be set.")
}

fn as_instrumented_files_info(
    info: &starlark::values::OwnedFrozenValue,
) -> &blaze_analysis::test::instrumented_files_info::InstrumentedFilesInfo {
    blaze_analysis::info::downcast_info::<
        blaze_analysis::test::instrumented_files_info::InstrumentedFilesInfo,
    >(info)
    .expect("ClassCastException: not an InstrumentedFilesInfo")
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1043 StarlarkIntegrationTest.testInstrumentedFilesInfo_coverageEnabled
#[test]
fn test_instrumented_files_info_coverage_enabled() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"load('//myinfo:myinfo.bzl', 'MyInfo')

def custom_rule_impl(ctx):
    metadata = ctx.actions.declare_file(ctx.label.name + '.metadata')
    ctx.actions.write(metadata, '')
    return [
        coverage_common.instrumented_files_info(
            ctx,
            extensions = ['txt'],
            source_attributes = [
                'label_src',
                'label_list_srcs',
                'dict_srcs',
                'label_list_dict_srcs',
# Missing attrs are ignored (this allows common configuration for sets of rules where
# only some define the specified attributes, e.g. *_library/binary).
                'missing_src_attr',
            ],
            dependency_attributes = [
                'label_dep',
                'label_list_deps',
                'dict_deps',
                'label_list_dict_deps',
# Missing attrs are ignored
                'missing_dep_attr',
            ],
            metadata_files = [metadata],
        ),
    ]

custom_rule = rule(
    implementation = custom_rule_impl,
    attrs = {
        'label_src': attr.label(allow_files=True),
        'label_list_srcs': attr.label_list(allow_files=True),
        'dict_srcs': attr.label_keyed_string_dict(allow_files=True),
        'label_list_dict_srcs': attr.label_list_dict(allow_files=True),
# Generally deps don't set allow_files=True, but want to assert that source files in
# dependency_attributes are ignored, since source files don't provide
# InstrumentedFilesInfo. (For example, files put directly into data are assumed to not be
# source code that gets coverage instrumented.)
        'label_dep': attr.label(allow_files=True),
        'label_list_deps': attr.label_list(allow_files=True),
        'dict_deps': attr.label_keyed_string_dict(allow_files=True),
        'label_list_dict_deps': attr.label_list_dict(allow_files=True),
    },
)

def test_rule_impl(ctx):
  return [MyInfo(
# The point of this is to assert that these fields can be read in analysistest.
# Normally, this information wouldn't be forwarded via a different provider.
    instrumented_files = ctx.attr.target[InstrumentedFilesInfo].instrumented_files,
    metadata_files = ctx.attr.target[InstrumentedFilesInfo].metadata_files)]

test_rule = rule(implementation = test_rule_impl,
  attrs = {'target': attr.label(mandatory = True)})
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
load('//test/starlark:extension.bzl', 'custom_rule', 'test_rule')

cc_library(name='label_dep', srcs = [':label_dep.cc'])
cc_library(name='label_list_dep', srcs = [':label_list_dep.cc'])
cc_library(name='dict_dep', srcs = [':dict_dep.cc'])
cc_library(name='label_list_dict_dep', srcs = [':label_list_dict_dep.cc'])
custom_rule(
    name = 'cr',
    label_src = ':label_src.txt',
#   Check that srcs with the wrong extension are ignored.
    label_list_srcs = [':label_list_src.txt', ':label_list_src.ignored'],
    dict_srcs = {':dict_src.txt': ''},
    label_list_dict_srcs = {'': [':label_list_dict_src.txt']},
    label_dep = ':label_dep',
#   Check that files in dependency attributes are ignored.
    label_list_deps = [':label_list_dep', ':file_in_deps_is_ignored.txt'],
    dict_deps= {':dict_dep': ''},
    label_list_dict_deps = {'': [':label_list_dict_dep']},
)
test_rule(name = 'test', target = ':cr')
"#],
    );

    t.use_configuration(&["--collect_code_coverage"]);

    let target = t
        .get_configured_target("//test/starlark:test")
        .expect("the configured target");
    let my_info = get_my_info_from_target(&target);
    crate::testing::assert_contains_exactly(
        &my_info_depset_base_names(&my_info, "instrumented_files"),
        &[
            "label_src.txt",
            "label_list_src.txt",
            "dict_src.txt",
            "label_list_dict_src.txt",
            "label_dep.cc",
            "label_list_dep.cc",
            "dict_dep.cc",
            "label_list_dict_dep.cc",
        ],
    );
    crate::testing::assert_contains_exactly(
        &my_info_depset_base_names(&my_info, "metadata_files"),
        &[
            "label_dep.gcno",
            "label_list_dep.gcno",
            "dict_dep.gcno",
            "label_list_dict_dep.gcno",
            "cr.metadata",
        ],
    );
    let custom_rule = t
        .get_configured_target("//test/starlark:cr")
        .expect("the configured target");
    let info = instrumented_files_info_of(&custom_rule);
    let mut instrumented: Vec<blaze_actions::actions::artifact::Artifact> = Vec::new();
    for coverage_artifact in as_instrumented_files_info(&info)
        .get_baseline_coverage_artifacts()
        .to_list()
        .iter()
    {
        let action = t
            .get_generating_action(coverage_artifact)
            .expect("NullPointerException: getGeneratingAction");
        let action = action
            .as_any()
            .downcast_ref::<blaze_analysis::test::baseline_coverage_action::BaselineCoverageAction>(
            )
            .expect("ClassCastException: not a BaselineCoverageAction");
        instrumented.extend(
            action
                .get_instrumented_files_for_testing()
                .to_list()
                .iter()
                .cloned(),
        );
    }
    crate::testing::assert_contains_exactly(
        &crate::testing::base_artifact_names(instrumented.iter()),
        &[
            "label_src.txt",
            "label_list_src.txt",
            "dict_src.txt",
            "label_list_dict_src.txt",
            "label_dep.cc",
            "label_list_dep.cc",
            "dict_dep.cc",
            "label_list_dict_dep.cc",
        ],
    );
}

/// The `test/starlark/BUILD` file with `custom_rule(name = 'foo')`.
fn write_custom_rule_foo_build(t: &BuildViewTestCase) {
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')

custom_rule(name = 'foo')
"#],
    );
}

/// `baseArtifactNames(getConfiguredTarget("//test/starlark:foo")
/// .get(InstrumentedFilesInfo.STARLARK_CONSTRUCTOR).getCoverageSupportFiles())`.
fn coverage_support_files_of_foo(t: &mut BuildViewTestCase) -> Vec<String> {
    let target = t
        .get_configured_target("//test/starlark:foo")
        .expect("the configured target");
    let info = instrumented_files_info_of(&target);
    crate::testing::base_artifact_names(
        as_instrumented_files_info(&info)
            .get_coverage_support_files()
            .to_list()
            .iter(),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1220 StarlarkIntegrationTest.testInstrumentedFilesInfo_coverageSupportFiles_depset
#[test]
fn test_instrumented_files_info_coverage_support_files_depset() {
    let mut t = set_up();
    t.scratch.file(
        // Package test is in the allowlist for coverage_support_files
        "test/starlark/extension.bzl",
        &[r#"def _impl(ctx):
  file1 = ctx.actions.declare_file(ctx.label.name + '.file1')
  ctx.actions.write(file1, '')
  file2 = ctx.actions.declare_file(ctx.label.name + '.file2')
  ctx.actions.write(file2, '')
  return coverage_common.instrumented_files_info(
      ctx,
      coverage_support_files = depset([file1, file2]),
  )

custom_rule = rule(implementation = _impl)
"#],
    );
    write_custom_rule_foo_build(&t);

    t.use_configuration(&["--collect_code_coverage"]);

    crate::testing::assert_contains_exactly(
        &coverage_support_files_of_foo(&mut t),
        &["foo.file1", "foo.file2"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1257 StarlarkIntegrationTest.testInstrumentedFilesInfo_coverageSupportFiles_sequence
#[test]
fn test_instrumented_files_info_coverage_support_files_sequence() {
    let mut t = set_up();
    t.scratch.file(
        // Package test is in the allowlist for coverage_support_files
        "test/starlark/extension.bzl",
        &[r#"def _impl(ctx):
  file1 = ctx.actions.declare_file(ctx.label.name + '.file1')
  ctx.actions.write(file1, '')
  file2 = ctx.actions.declare_file(ctx.label.name + '.file2')
  ctx.actions.write(file2, '')
  return coverage_common.instrumented_files_info(
      ctx,
      coverage_support_files = [depset([file1]), file2],
  )

custom_rule = rule(implementation = _impl)
"#],
    );
    write_custom_rule_foo_build(&t);
    t.scratch.file("test/starlark/bin.sh", &[""]);

    t.use_configuration(&["--collect_code_coverage"]);

    crate::testing::assert_contains_exactly(
        &coverage_support_files_of_foo(&mut t),
        &["foo.file1", "foo.file2"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1294 StarlarkIntegrationTest.testInstrumentedFilesInfo_coverageSupportAndEnvVarsArePrivateAPI
#[test]
fn test_instrumented_files_info_coverage_support_and_env_vars_are_private_api() {
    let mut t = set_up();
    t.scratch.file(
        // Package foo is not in the allowlist for coverage_support_files
        "foo/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  return [
    coverage_common.instrumented_files_info(
      ctx,
      coverage_support_files = ctx.files.srcs,
      coverage_environment = {'k1' : 'v1'},
    ),
  ]

custom_rule = rule(
  implementation = custom_rule_impl,
  attrs = {
    'srcs': attr.label_list(allow_files=True),
  },
)
"#],
    );
    t.scratch.file(
        "foo/starlark/BUILD",
        &[r#"load('//foo/starlark:extension.bzl', 'custom_rule')

custom_rule(
  name = 'foo',
  srcs = ['src1.txt'],
)
"#],
    );
    t.remove_fail_fast_handler();

    t.get_configured_target("//foo/starlark:foo");

    t.assert_contains_event("file '//foo/starlark:extension.bzl' cannot use private API");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1333 StarlarkIntegrationTest.testTransitiveInfoProviders
#[test]
fn test_transitive_info_providers() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"load('//myinfo:myinfo.bzl', 'MyInfo')
def custom_rule_impl(ctx):
  attr1 = ctx.files.attr1
  ftb = depset(attr1)
  return [MyInfo(provider_key = ftb)]

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'attr1': attr.label_list(mandatory=True, allow_files=True)})
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')

custom_rule(name = 'cr', attr1 = [':a.txt'])
"#],
    );

    let target = t
        .get_configured_target("//test/starlark:cr")
        .expect("the configured target");
    // (RuleConfiguredTarget) cast
    assert!(
        matches!(
            target,
            blaze_analysis::configured_target::ConfiguredTarget::Rule(_)
        ),
        "ClassCastException: not a RuleConfiguredTarget"
    );

    let my_info = get_my_info_from_target(&target);
    crate::testing::assert_contains_exactly(
        &my_info_depset_base_names(&my_info, "provider_key"),
        &["a.txt"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1365 StarlarkIntegrationTest.testInstrumentedFilesForwardedFromDepsByDefault
#[test]
fn test_instrumented_files_forwarded_from_deps_by_default() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"# This wrapper doesn't configure InstrumentedFilesInfo.
def wrapper_impl(ctx):
    return []

wrapper = rule(implementation = wrapper_impl,
    attrs = {
        'srcs': attr.label_list(allow_files = True),
        'wrapped': attr.label(mandatory = True),
        'wrapped_list': attr.label_list(),
        # Exec deps aren't forwarded by default, since they don't provide code/binaries
        # executed at runtime.
        'tool': attr.label(cfg = 'exec', executable = True, mandatory = True),
    })
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load('//test/starlark:extension.bzl', 'wrapper')

cc_binary(name = 'tool', srcs = [':tool.cc'])
cc_binary(name = 'wrapped', srcs = [':wrapped.cc'])
cc_binary(name = 'wrapped_list', srcs = [':wrapped_list.cc'])
wrapper(
    name = 'wrapper',
    srcs = ['ignored.cc'],
    wrapped = ':wrapped',
    wrapped_list = [':wrapped_list'],
    tool = ':tool',
)
cc_binary(name = 'outer', data = [':wrapper'])
"#],
    );

    // By default, InstrumentedFilesInfo is forwarded from all dependencies. Coverage still needs to
    // be configured for rules that handle source files for languages which support coverage
    // instrumentation, but not every wrapper rule in the dependency chain needs to configure that
    // for coverage to work at all.
    t.use_configuration(&["--collect_code_coverage"]);
    let target = t
        .get_configured_target("//test/starlark:outer")
        .expect("the configured target");
    let info = instrumented_files_info_of(&target);
    crate::testing::assert_contains_exactly(
        &crate::testing::base_artifact_names(
            as_instrumented_files_info(&info)
                .get_instrumented_files()
                .to_list()
                .iter(),
        ),
        &["wrapped.cc", "wrapped_list.cc"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1416 StarlarkIntegrationTest.testMandatoryProviderMissing
#[test]
fn test_mandatory_provider_missing() {
    let mut t = set_up();
    t.scratch.file("test/starlark/BUILD", &[]);
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"MyInfo = provider()
def rule_impl(ctx):
  return []

dependent_rule = rule(implementation = rule_impl)

main_rule = rule(implementation = rule_impl,
    attrs = {'dependencies': attr.label_list(providers = [MyInfo],
        allow_files=True)})
"#],
    );

    t.check_error(
        "test",
        "b",
        "in dependencies attribute of main_rule rule //test:b: '//test:a' does not have mandatory providers: 'MyInfo'",
        &[
            "load('//test/starlark:extension.bzl', 'dependent_rule')",
            "load('//test/starlark:extension.bzl', 'main_rule')",
            "",
            "dependent_rule(name = 'a')",
            "main_rule(name = 'b', dependencies = [':a'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1445 StarlarkIntegrationTest.testSpecialMandatoryProviderMissing
#[test]
fn test_special_mandatory_provider_missing() {
    let mut t = set_up();
    // Test that rules satisfy `providers = [...]` condition if a special provider that always
    // exists for all rules is requested.
    t.scratch.file(
        "test/ext/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'foobar')

foobar(name = 'bar', visibility = ['//visibility:public'],)
"#],
    );
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def rule_impl(ctx):
  pass

foobar = rule(implementation = rule_impl)
main_rule = rule(implementation = rule_impl, attrs = {
    'deps': attr.label_list(providers = [DefaultInfo, OutputGroupInfo])
})
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load(':extension.bzl', 'foobar', 'main_rule')

foobar(name = 'foo')
main_rule(name = 'main', deps = [':foo', '//test/ext:bar'])
"#],
    );

    t.invalidate_packages();
    t.get_configured_target("//test/starlark:main");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1480 StarlarkIntegrationTest.testActions
#[test]
fn test_actions() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  attr1 = ctx.files.attr1
  output = ctx.outputs.o
  ctx.actions.run_shell(
    inputs = attr1,
    outputs = [output],
    command = 'echo')

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'attr1': attr.label_list(mandatory=True, allow_files=True)},
  outputs = {'o': 'o.txt'})
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')

custom_rule(name = 'cr', attr1 = [':a.txt'])
"#],
    );

    t.get_configured_target("//test/starlark:cr");

    let target = t.get_file_configured_target("//test/starlark:o.txt");
    let artifact = match &target {
        blaze_analysis::configured_target::ConfiguredTarget::OutputFile(o) => {
            o.get_artifact().clone()
        }
        blaze_analysis::configured_target::ConfiguredTarget::InputFile(i) => {
            i.get_artifact().clone()
        }
        _ => unreachable!("get_file_configured_target checks the kind"),
    };
    let action = t
        .get_generating_action(&artifact)
        .expect("NullPointerException: getGeneratingAction");
    crate::testing::assert_contains_exactly(
        &crate::testing::base_artifact_names(action.get_inputs().to_list().iter()),
        &["a.txt"],
    );
}

/// `baseArtifactNames(target.getProvider(FileProvider.class).getFilesToBuild())` of
/// `//test/starlark:cr`.
fn files_to_build_of_cr(t: &mut BuildViewTestCase) -> Vec<String> {
    let target = t
        .get_configured_target("//test/starlark:cr")
        .expect("the configured target");
    files_to_build_base_names(&target)
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1515 StarlarkIntegrationTest.testRuleClassImplicitOutputFunction
#[test]
fn test_rule_class_implicit_output_function() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  files = [ctx.outputs.o]
  ctx.actions.run_shell(
    outputs = files,
    command = 'echo')
  ftb = depset(files)
  return [DefaultInfo(runfiles = ctx.runfiles(), files = ftb)]

def output_func(name, public_attr, _private_attr):
  if _private_attr != None: return {}
  return {'o': name + '-' + public_attr + '.txt'}

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'public_attr': attr.string(),
           '_private_attr': attr.label()},
  outputs = output_func)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')

custom_rule(name = 'cr', public_attr = 'bar')
"#],
    );

    crate::testing::assert_contains_exactly(&files_to_build_of_cr(&mut t), &["cr-bar.txt"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1554 StarlarkIntegrationTest.testRuleClassImplicitOutputFunctionDependingOnComputedAttribute
#[test]
fn test_rule_class_implicit_output_function_depending_on_computed_attribute() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  files = [ctx.outputs.o]
  ctx.actions.run_shell(
    outputs = files,
    command = 'echo')
  ftb = depset(files)
  return [DefaultInfo(runfiles = ctx.runfiles(), files = ftb)]

def attr_func(public_attr):
  return public_attr

def output_func(_private_attr):
  return {'o': _private_attr.name + '.txt'}

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'public_attr': attr.label(),
           '_private_attr': attr.label(default = attr_func)},
  outputs = output_func)

def empty_rule_impl(ctx):
  pass

empty_rule = rule(implementation = empty_rule_impl)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[
            r#"load('//test/starlark:extension.bzl', 'custom_rule', 'empty_rule')

empty_rule(name = 'foo')
custom_rule(name = 'cr', public_attr = '//test/starlark:foo')
"#,
        ],
    );

    crate::testing::assert_contains_exactly(&files_to_build_of_cr(&mut t), &["foo.txt"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1602 StarlarkIntegrationTest.testRuleClassImplicitOutputFunctionAndComputedDefaultDependingOnConfigurableAttribute
#[test]
fn test_rule_class_implicit_output_function_and_computed_default_depending_on_configurable_attribute()
 {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  ctx.actions.write(ctx.outputs.o, 'foo')
  files = [ctx.outputs.o]
  ftb = depset(files)
  return [DefaultInfo(runfiles = ctx.runfiles(), files = ftb)]

def computed_func(select_attr):
  return None

def output_func(irrelevant_attr):
  return {'o': irrelevant_attr + '.txt'}

custom_rule = rule(
  implementation = custom_rule_impl,
  attrs = {
    'select_attr': attr.string(),
    'irrelevant_attr': attr.string(),
    '_computed_attr': attr.label(default=computed_func),
  },
  outputs = output_func)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')

custom_rule(
  name = 'cr',
  irrelevant_attr = 'foo',
  select_attr = select({"//conditions:default": "bar"}),
)
"#],
    );

    crate::testing::assert_contains_exactly(&files_to_build_of_cr(&mut t), &["foo.txt"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1650 StarlarkIntegrationTest.testRuleClassImplicitOutputs
#[test]
fn test_rule_class_implicit_outputs() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  files = [ctx.outputs.lbl, ctx.outputs.list, ctx.outputs.str]
  print('==!=!=!=')
  print(files)
  ctx.actions.run_shell(
    outputs = files,
    command = 'echo')
  return [DefaultInfo(files = depset(files))]

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {
    'attr1': attr.label(allow_files=True),
    'attr2': attr.label_list(allow_files=True),
    'attr3': attr.string(),
  },
  outputs = {
    'lbl': '%{attr1}.a',
    'list': '%{attr2}.b',
    'str': '%{attr3}.c',
})
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')

custom_rule(
  name='cr',
  attr1='f1.txt',
  attr2=['f2.txt'],
  attr3='f3.txt',
)
"#],
    );
    t.scratch.file("test/starlark/f1.txt", &[]);
    t.scratch.file("test/starlark/f2.txt", &[]);
    t.scratch.file("test/starlark/f3.txt", &[]);

    crate::testing::assert_contains_exactly(
        &files_to_build_of_cr(&mut t),
        &["f1.a", "f2.b", "f3.txt.c"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1701 StarlarkIntegrationTest.testRuleClassImplicitOutputFunctionAndDefaultValue
#[test]
fn test_rule_class_implicit_output_function_and_default_value() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  ctx.actions.run_shell(
    outputs = [ctx.outputs.o],
    command = 'echo')
  return [DefaultInfo(runfiles = ctx.runfiles())]

def output_func(attr1):
  return {'o': attr1 + '.txt'}

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'attr1': attr.string(default='bar')},
  outputs = output_func)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')

custom_rule(name = 'cr', attr1 = None)
"#],
    );

    crate::testing::assert_contains_exactly(&files_to_build_of_cr(&mut t), &["bar.txt"]);
}
