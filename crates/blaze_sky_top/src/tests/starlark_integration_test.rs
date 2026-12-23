//! Other cases of `StarlarkIntegrationTest` are in `blaze_sky_loading/src/tests/rule_class_loading_test.rs`.
//!
//! Port of cases of `src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java` (a `BuildViewTestCase`), on [`BuildViewTestCase`].
//!
//! PORT: `/workspace` in an expected event is the test's root directory
//! (`BuildViewTestCase::ws`).

use blaze_packages::rule_class::ProviderKey;
use blaze_starlark::structs::StarlarkInfo;

use crate::testing::BuildViewTestCase;

/// `createRuleClassProvider()` and the two `@Before` methods of the Java class, `setupMyInfo` and
/// `createNoopExecTransition`.
///
/// PORT: JUnit 4 runs the `@Before` methods of one class in an order it does not define; the two
/// write disjoint files, so the order here does not matter.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:93 StarlarkIntegrationTest.setupMyInfo
fn set_up() -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    t.use_shared_rule_class_provider(create_rule_class_provider());
    t.scratch
        .file("myinfo/myinfo.bzl", &["MyInfo = provider()"]);
    t.scratch.file("myinfo/BUILD", &[]);
    create_noop_exec_transition(&t);
    t
}

/// The Java class's `createRuleClassProvider()`.
///
/// PORT: built once per process and shared, as `TestRuleClassProvider.get_rule_class_provider`
/// is; Java builds it per test only because its fixtures are per-test objects, and the provider
/// has no per-test input.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:85 StarlarkIntegrationTest.createRuleClassProvider
fn create_rule_class_provider() -> std::sync::Arc<crate::rule_class_providers::RuleClassProviders> {
    static RULE_CLASS_PROVIDER: std::sync::OnceLock<
        std::sync::Arc<crate::rule_class_providers::RuleClassProviders>,
    > = std::sync::OnceLock::new();
    RULE_CLASS_PROVIDER
        .get_or_init(|| {
            let mut builder =
                crate::testing::test_rule_class_provider::ConfiguredRuleClassProviderBuilder::new();
            crate::testing::test_rule_class_provider::TestRuleClassProvider::add_standard_rules(
                &mut builder,
            );
            builder.add_configuration_fragment(
                &crate::testing::dummy_test_fragment::DUMMY_TEST_FRAGMENT,
            );
            std::sync::Arc::new(builder.build())
        })
        .clone()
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
// ---------------------------------------------------------------------------------------------
// Batch 4 (repo-tests-1): the tests of the Java file from `testPrintProviderCollection` (:1736)
// through `testFunctionGeneratingRules` (:2218), in file order, without those ported above
// (`rulesReturningDeclaredProviders`, the two `testConflictingProviderKeys_*`).

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1736 StarlarkIntegrationTest.testPrintProviderCollection
#[test]
fn test_print_provider_collection() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"FooInfo = provider()
BarInfo = provider()

def _top_level_rule_impl(ctx):
  print('My Dep Providers:', ctx.attr.my_dep)

def _dep_rule_impl(ctx):
  providers = [
      FooInfo(),
      BarInfo(),
  ]
  return providers

top_level_rule = rule(
    implementation=_top_level_rule_impl,
    attrs={'my_dep':attr.label()}
)

dep_rule = rule(
    implementation=_dep_rule_impl,
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[
            r#"load('//test/starlark:rules.bzl', 'top_level_rule', 'dep_rule')

top_level_rule(name = 'tl', my_dep=':d')

dep_rule(name = 'd')
"#,
        ],
    );

    t.get_configured_target("//test/starlark:tl");
    t.assert_contains_event(
        "My Dep Providers: <target //test/starlark:d, keys:[FooInfo, BarInfo, OutputGroupInfo]>",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1780 StarlarkIntegrationTest.testRuleClassImplicitOutputFunctionPrints
#[test]
fn test_rule_class_implicit_output_function_prints() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  print('implementation', ctx.label)
  files = [ctx.outputs.o]
  ctx.actions.run_shell(
    outputs = files,
    command = 'echo')

def output_func(name):
  print('output function', name)
  return {'o': name + '.txt'}

custom_rule = rule(implementation = custom_rule_impl,
  outputs = output_func)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')

custom_rule(name = 'cr')
"#],
    );

    t.get_configured_target("//test/starlark:cr");
    t.assert_contains_event("output function cr");
    t.assert_contains_event("implementation //test/starlark:cr");
}

/// The `test/BUILD` file with `custom_rule(name = 'r')` loaded from `//test:extension.bzl`.
fn write_test_custom_rule_r_build(t: &BuildViewTestCase) {
    t.scratch.file(
        "test/BUILD",
        &[r#"load('//test:extension.bzl', 'custom_rule')

custom_rule(name = 'r')
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1813 StarlarkIntegrationTest.testNoOutputAttrDefault
#[test]
fn test_no_output_attr_default() {
    let mut t = set_up();
    t.scratch.file(
        "test/extension.bzl",
        &[r#"load('//myinfo:myinfo.bzl', 'MyInfo')
def custom_rule_impl(ctx):
  out_file = ctx.actions.declare_file(ctx.attr._o1.name)
  ctx.actions.write(output=out_file, content='hi')
  return [MyInfo(o1=ctx.attr._o1)]

def output_fn():
  return Label('//test/starlark:foo.txt')

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'_o1': attr.output(default = output_fn)})
"#],
    );
    write_test_custom_rule_r_build(&t);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:r");
    t.assert_contains_event("got unexpected keyword argument 'default'");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1844 StarlarkIntegrationTest.testNoOutputListAttrDefault
#[test]
fn test_no_output_list_attr_default() {
    let mut t = set_up();
    t.scratch.file(
        "test/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  return []

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'outs': attr.output_list(default = [])})
"#],
    );
    write_test_custom_rule_r_build(&t);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:r");
    t.assert_contains_event("got unexpected keyword argument 'default'");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1869 StarlarkIntegrationTest.testRuleClassNonMandatoryEmptyOutputs
#[test]
fn test_rule_class_non_mandatory_empty_outputs() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"load('//myinfo:myinfo.bzl', 'MyInfo')
def custom_rule_impl(ctx):
  return [MyInfo(
      o1=ctx.outputs.o1,
      o2=ctx.outputs.o2)]

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'o1': attr.output(), 'o2': attr.output_list()})
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')

custom_rule(name = 'cr')
"#],
    );

    let target = t
        .get_configured_target("//test/starlark:cr")
        .expect("the configured target");
    let my_info = get_my_info_from_target(&target);
    let info = StarlarkInfo::from_value(my_info.value()).expect("ClassCastException: StructImpl");
    let o1 = info.get_field("o1").expect("no field o1");
    // isEqualTo(Starlark.NONE)
    assert!(o1.is_none(), "{o1}");
    let o2 = info.get_field("o2").expect("no field o2");
    // isEqualTo(StarlarkList.empty())
    let o2_list = starlark::values::list::ListRef::from_value(o2)
        .unwrap_or_else(|| panic!("{} is not a StarlarkList", o2.get_type()));
    assert!(o2_list.is_empty(), "{o2}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1898 StarlarkIntegrationTest.testRuleClassImplicitAndExplicitOutputNamesCollide
#[test]
fn test_rule_class_implicit_and_explicit_output_names_collide() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  return []

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'o': attr.output_list()},
  outputs = {'o': '%{name}.txt'})
"#],
    );

    t.check_error(
        "test/starlark",
        "cr",
        "Implicit output key 'o' collides with output attribute name",
        &[
            "load('//test/starlark:extension.bzl', 'custom_rule')",
            "",
            "custom_rule(name = 'cr', o = [':bar.txt'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1920 StarlarkIntegrationTest.testRuleClassDefaultFilesToBuild
#[test]
fn test_rule_class_default_files_to_build() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  files = [ctx.outputs.o]
  ctx.actions.run_shell(
    outputs = files,
    command = 'echo')
  ftb = depset(files)
  for i in ctx.outputs.out:
    ctx.actions.write(output=i, content='hi there')

def output_func(attr1):
  return {'o': attr1 + '.txt'}

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {
    'attr1': attr.string(),
    'out': attr.output_list()
  },
  outputs = output_func)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')

custom_rule(name = 'cr', attr1 = 'bar', out=['other'])
"#],
    );

    // containsExactly(...).inOrder()
    assert_eq!(
        files_to_build_of_cr(&mut t),
        vec!["bar.txt".to_string(), "other".to_string()]
    );
}

/// The `test/extension.bzl` (`_impl` returns `<returned>`) and `test/BUILD` files of the
/// declared-provider compatibility tests.
fn write_declared_provider_rule(t: &BuildViewTestCase, returned: &str) {
    let extension = format!(
        "my_provider = provider()\ndef _impl(ctx):\n   return {returned}\nmy_rule = rule(_impl)\n"
    );
    t.scratch.file("test/extension.bzl", &[extension.as_str()]);
    t.scratch.file(
        "test/BUILD",
        &[r#"load(':extension.bzl', 'my_rule')
my_rule(name = 'r')
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:1991 StarlarkIntegrationTest.rulesReturningDeclaredProvidersCompatMode
#[test]
fn rules_returning_declared_providers_compat_mode() {
    let mut t = set_up();
    write_declared_provider_rule(&t, "[my_provider(x = 1)]");
    check_declared_provider(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2020 StarlarkIntegrationTest.testRuleReturningUnwrappedDeclaredProvider
#[test]
fn test_rule_returning_unwrapped_declared_provider() {
    let mut t = set_up();
    write_declared_provider_rule(&t, "my_provider(x = 1)");
    check_declared_provider(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2089 StarlarkIntegrationTest.testRecursionDetection
#[test]
fn test_recursion_detection() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def _impl(ctx):
  _impl(ctx)
empty = rule(implementation = _impl)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'empty')
empty(name = 'test_target')
"#],
    );

    t.get_configured_target("//test/starlark:test_target");
    t.assert_contains_event("function '_impl' called recursively");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2110 StarlarkIntegrationTest.testBadCallbackFunction
#[test]
fn test_bad_callback_function() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def impl(): return 0

custom_rule = rule(impl)
"#],
    );

    t.check_error(
        "test/starlark",
        "cr",
        "impl() does not accept positional arguments",
        &[
            "load('//test/starlark:extension.bzl', 'custom_rule')",
            "",
            "custom_rule(name = 'cr')",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2129 StarlarkIntegrationTest.testRuleClassImplicitOutputFunctionBadAttr
#[test]
fn test_rule_class_implicit_output_function_bad_attr() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  return None

def output_func(bad_attr):
  return {'a': bad_attr}

custom_rule = rule(implementation = custom_rule_impl,
  attrs = {'attr1': attr.string()},
  outputs = output_func)
"#],
    );

    t.check_error(
        "test/starlark",
        "cr",
        "Attribute 'bad_attr' either doesn't exist or uses a select()",
        &[
            "load('//test/starlark:extension.bzl', 'custom_rule')",
            "",
            "custom_rule(name = 'cr', attr1 = 'bar')",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2154 StarlarkIntegrationTest.testHelperFunctionInRuleImplementation
#[test]
fn test_helper_function_in_rule_implementation() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def helper_func(attr1):
  return depset(attr1)

def custom_rule_impl(ctx):
  attr1 = ctx.files.attr1
  ftb = helper_func(attr1)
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2188 StarlarkIntegrationTest.testMultipleLoadsOfSameRule
#[test]
fn test_multiple_loads_of_same_rule() {
    let mut t = set_up();
    t.scratch.file("test/starlark/BUILD", &[]);
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  return None

custom_rule = rule(implementation = custom_rule_impl,
     attrs = {'dep': attr.label_list(allow_files=True)})
"#],
    );
    t.scratch.file(
        "test/starlark1/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')
custom_rule(name = 'cr1')
"#],
    );
    t.scratch.file(
        "test/starlark2/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')
custom_rule(name = 'cr2', dep = ['//test/starlark1:cr1'])
"#],
    );

    t.get_configured_target("//test/starlark2:cr2");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2218 StarlarkIntegrationTest.testFunctionGeneratingRules
#[test]
fn test_function_generating_rules() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"def impl(ctx): return None
def gen(): return rule(impl)
r = gen()
s = gen()
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load(':extension.bzl', 'r', 's')
r(name = 'r')
s(name = 's')
"#],
    );

    t.get_configured_target("//test/starlark:r");
    t.get_configured_target("//test/starlark:s");
}
// ---------------------------------------------------------------------------------------------
// Batch 5 (repo-tests-1): the tests of the Java file from `testLoadInStarlark` (:2241) through
// `testAnalysisTestRuleWithFlag` (:2757), in file order, without those ported above.
//
// PORT: `testRecursiveLoad` and `testRecursiveLoad2` here are the base class's methods; their
// overrides in the nested class `StarlarkIntegrationTestsWithInlineCalls` are not applicable
// (docs/not-ported.md, rows on bzl inlining).

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2241 StarlarkIntegrationTest.testLoadInStarlark
#[test]
fn test_load_in_starlark() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/implementation.bzl",
        &[r#"def custom_rule_impl(ctx):
  return None
"#],
    );
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[
            r#"load('//test/starlark:implementation.bzl', 'custom_rule_impl')

custom_rule = rule(implementation = custom_rule_impl,
     attrs = {'dep': attr.label_list(allow_files=True)})
"#,
        ],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'custom_rule')
custom_rule(name = 'cr')
"#],
    );

    t.get_configured_target("//test/starlark:cr");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2269 StarlarkIntegrationTest.testRuleAliasing
#[test]
fn test_rule_aliasing() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/implementation.bzl",
        &[r#"def impl(ctx): return []
custom_rule = rule(implementation = impl)
"#],
    );
    t.scratch.file(
        "test/starlark/ext.bzl",
        &[r#"load('//test/starlark:implementation.bzl', 'custom_rule')
def impl(ctx): return []
custom_rule1 = rule(implementation = impl)
custom_rule2 = custom_rule1
custom_rule3 = custom_rule
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[
            r#"load('//test/starlark:ext.bzl', 'custom_rule1', 'custom_rule2', 'custom_rule3')
custom_rule4 = custom_rule3
custom_rule1(name = 'cr1')
custom_rule2(name = 'cr2')
custom_rule3(name = 'cr3')
custom_rule4(name = 'cr4')
"#,
        ],
    );

    t.get_configured_target("//test/starlark:cr1");
    t.get_configured_target("//test/starlark:cr2");
    t.get_configured_target("//test/starlark:cr3");
    t.get_configured_target("//test/starlark:cr4");
}

/// `assertThrows(BuildFileContainsErrorsException.class, () -> getTarget(label))`.
fn assert_get_target_throws_build_file_contains_errors(t: &mut BuildViewTestCase, label: &str) {
    match t.get_target(label) {
        Err(blaze_sky_loading::package_manager::NoSuchThingOrInterrupted::NoSuchThing(
            blaze_packages::exceptions::NoSuchThingException::Package(e),
        )) if e.kind()
            == blaze_packages::exceptions::NoSuchPackageKind::BuildFileContainsErrors => {}
        Err(other) => panic!("expected BuildFileContainsErrorsException, got {other:?}"),
        Ok(_) => panic!("expected BuildFileContainsErrorsException, got a target"),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2305 StarlarkIntegrationTest.testRecursiveLoad
#[test]
fn test_recursive_load() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/ext2.bzl",
        &["load('//test/starlark:ext1.bzl', 'symbol2')"],
    );
    t.scratch.file(
        "test/starlark/ext1.bzl",
        &["load('//test/starlark:ext2.bzl', 'symbol1')"],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:ext1.bzl', 'custom_rule')
genrule(name = 'rule')
"#],
    );

    t.remove_fail_fast_handler();
    assert_get_target_throws_build_file_contains_errors(&mut t, "//test/starlark:rule");
    t.assert_contains_event(
        "cycle detected in extension files: \n    test/starlark/BUILD\n.-> //test/starlark:ext1.bzl\n|   //test/starlark:ext2.bzl\n`-- //test/starlark:ext1.bzl",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2328 StarlarkIntegrationTest.testRecursiveLoad2
#[test]
fn test_recursive_load2() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/ext1.bzl",
        &["load('//test/starlark:ext2.bzl', 'symbol2')"],
    );
    t.scratch.file(
        "test/starlark/ext2.bzl",
        &["load('//test/starlark:ext3.bzl', 'symbol3')"],
    );
    t.scratch.file(
        "test/starlark/ext3.bzl",
        &["load('//test/starlark:ext4.bzl', 'symbol4')"],
    );
    t.scratch.file(
        "test/starlark/ext4.bzl",
        &["load('//test/starlark:ext2.bzl', 'symbol2')"],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:ext1.bzl', 'custom_rule')
genrule(name = 'rule')
"#],
    );

    t.remove_fail_fast_handler();
    assert_get_target_throws_build_file_contains_errors(&mut t, "//test/starlark:rule");
    t.assert_contains_event(
        "cycle detected in extension files: \n    test/starlark/BUILD\n    //test/starlark:ext1.bzl\n.-> //test/starlark:ext2.bzl\n|   //test/starlark:ext3.bzl\n|   //test/starlark:ext4.bzl\n`-- //test/starlark:ext2.bzl",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2354 StarlarkIntegrationTest.testLoadSymbolTypo
#[test]
fn test_load_symbol_typo() {
    let mut t = set_up();
    t.scratch
        .file("test/starlark/ext1.bzl", &["myvariable = 2"]);
    t.scratch.file(
        "test/starlark/BUILD",
        &["load('//test/starlark:ext1.bzl', 'myvariables')"],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test_target");
    t.assert_contains_event(
        "file '//test/starlark:ext1.bzl' does not contain symbol 'myvariables' (did you mean 'myvariable'?)",
    );
}

/// `configuredTarget.getProvider(FilesToRunProvider.class).getExecutable()
/// .getRootRelativePathString()` of `//test:xxx`.
fn executable_root_relative_path_of_xxx(t: &mut BuildViewTestCase) -> String {
    let configured_target = t
        .get_configured_target("//test:xxx")
        .expect("the configured target");
    configured_target
        .get_provider::<blaze_analysis::providers::file_provider::FilesToRunProvider>()
        .expect("NullPointerException: FilesToRunProvider")
        .get_executable()
        .expect("NullPointerException: getExecutable")
        .get_root_relative_path_string()
}

/// The `test/rule.bzl` file of the custom-executable tests: `_impl` writes `x.sh` and returns it
/// as the executable, after `extra_line` (may be empty).
fn write_custom_executable_rule(t: &BuildViewTestCase, extra_line: Option<&str>) {
    let mut lines = vec![
        "def _impl(ctx):",
        "   o = ctx.actions.declare_file('x.sh')",
        "   ctx.actions.write(o, 'echo Stuff', is_executable = True)",
    ];
    if let Some(extra) = extra_line {
        lines.push(extra);
    }
    lines.push("   return [DefaultInfo(executable = o)]");
    lines.push("my_rule = rule(_impl, executable = True)");
    t.scratch.file("test/rule.bzl", &lines);
    t.scratch.file(
        "test/BUILD",
        &[r#"load(':rule.bzl', 'my_rule')
my_rule(name = 'xxx')
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2392 StarlarkIntegrationTest.testCustomExecutableUsed
#[test]
fn test_custom_executable_used() {
    let mut t = set_up();
    write_custom_executable_rule(&t, None);

    assert_eq!(executable_root_relative_path_of_xxx(&mut t), "test/x.sh");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2445 StarlarkIntegrationTest.testCustomExecutableStrNoEffect
#[test]
fn test_custom_executable_str_no_effect() {
    let mut t = set_up();
    write_custom_executable_rule(&t, Some("   print(str(ctx.outputs))"));

    assert_eq!(executable_root_relative_path_of_xxx(&mut t), "test/x.sh");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2470 StarlarkIntegrationTest.testCustomExecutableDirNoEffect
#[test]
fn test_custom_executable_dir_no_effect() {
    let mut t = set_up();
    write_custom_executable_rule(&t, Some("   print(dir(ctx.outputs))"));

    assert_eq!(executable_root_relative_path_of_xxx(&mut t), "test/x.sh");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2495 StarlarkIntegrationTest.testOutputsObjectInDifferentRuleInaccessible
#[test]
fn test_outputs_object_in_different_rule_inaccessible() {
    let mut t = set_up();
    t.scratch.file(
        "test/rule.bzl",
        &[r#"PInfo = provider(fields = ['outputs'])
def _impl(ctx):
   o = ctx.actions.declare_file('x.sh')
   ctx.actions.write(o, 'echo Stuff', is_executable = True)
   return [PInfo(outputs = ctx.outputs), DefaultInfo(executable = o)]
my_rule = rule(_impl, executable = True)
def _dep_impl(ctx):
   o = ctx.attr.dep[PInfo].outputs.executable  # this is line 8
   pass
my_dep_rule = rule(_dep_impl, attrs = { 'dep' : attr.label() })
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load(':rule.bzl', 'my_rule', 'my_dep_rule')
my_rule(name = 'xxx')
my_dep_rule(name = 'yyy', dep = ':xxx')
"#],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:yyy");
    let first = t.ws("ERROR /workspace/test/BUILD:3:12: in my_dep_rule rule //test:yyy: ");
    t.assert_contains_event(&first);
    let second = t.ws("File \"/workspace/test/rule.bzl\", line 8, column 35, in _dep_impl");
    t.assert_contains_event(&second);
    t.assert_contains_event(
        "cannot access outputs of rule '//test:xxx' outside of its own rule implementation function",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2528 StarlarkIntegrationTest.testOutputsObjectStringRepresentation
#[test]
fn test_outputs_object_string_representation() {
    let mut t = set_up();
    t.scratch.file(
        "test/rule.bzl",
        &[r#"PInfo = provider(fields = ['outputs', 's'])
def _impl(ctx):
   ctx.actions.write(ctx.outputs.executable, 'echo Stuff', is_executable = True)
   ctx.actions.write(ctx.outputs.other, 'Other')
   return [PInfo(outputs = ctx.outputs, s = str(ctx.outputs))]
my_rule = rule(_impl, executable = True, outputs = { 'other' : '%{name}.other' })
def _dep_impl(ctx):
   return [PInfo(s = str(ctx.attr.dep[PInfo].outputs))]
my_dep_rule = rule(_dep_impl, attrs = { 'dep' : attr.label() })
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load(':rule.bzl', 'my_rule', 'my_dep_rule')
my_rule(name = 'xxx')
my_dep_rule(name = 'yyy', dep = ':xxx')
"#],
    );

    // pInfoKey = new StarlarkProvider.Key(keyForBuild(Label.parseCanonical("//test:rule.bzl")),
    // "PInfo")
    let s_of = |target: &blaze_analysis::configured_target::ConfiguredTarget| -> String {
        let p_info = BuildViewTestCase::get_starlark_provider(target, "//test:rule.bzl", "PInfo")
            .expect("NullPointerException: PInfo");
        let info =
            StarlarkInfo::from_value(p_info.value()).expect("ClassCastException: StructImpl");
        let s = info.get_field("s").expect("no field s");
        s.unpack_str()
            .unwrap_or_else(|| panic!("{} is not a string", s.get_type()))
            .to_string()
    };

    let target_xxx = t
        .get_configured_target("//test:xxx")
        .expect("the configured target");
    assert_eq!(
        s_of(&target_xxx),
        "ctx.outputs(executable = <generated file test/xxx>, other = <generated file test/xxx.other>)"
    );

    let target_yyy = t
        .get_configured_target("//test:yyy")
        .expect("the configured target");
    assert_eq!(s_of(&target_yyy), "ctx.outputs(for //test:xxx)");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2665 StarlarkIntegrationTest.testEnvironmentConstraintsFromStarlarkRule
#[test]
fn test_environment_constraints_from_starlark_rule() {
    let mut t = set_up();
    t.scratch.file(
        "buildenv/foo/BUILD",
        &[r#"environment_group(name = 'env_group',
    defaults = [':default'],
    environments = ['default', 'other'])
environment(name = 'default')
environment(name = 'other')
"#],
    );
    // The example Starlark rule explicitly provides the MyProvider provider as a regression test
    // for a bug where a Starlark rule with unsatisfied constraints but explicit providers would
    // result in Bazel throwing a null pointer exception.
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"MyProvider = provider()

def _impl(ctx):
  return [MyProvider(foo = 'bar')]
my_rule = rule(implementation = _impl,
    attrs = { 'deps' : attr.label_list() },
    provides = [MyProvider])
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
load('//test/starlark:extension.bzl',  'my_rule')
java_library(name = 'dep', srcs = ['a.java'], restricted_to = ['//buildenv/foo:other'])
my_rule(name='my', deps = [':dep'])
"#],
    );

    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//test/starlark:my").is_none());
    t.assert_contains_event(
        "//test/starlark:dep doesn't support expected environment: //buildenv/foo:default",
    );
}

/// `(AnalysisTestResultInfo) target.get(AnalysisTestResultInfo.STARLARK_CONSTRUCTOR.getKey())` of
/// `//test:r`: its success and message.
fn analysis_test_result_info_of_r(t: &mut BuildViewTestCase) -> (bool, String) {
    let target = t
        .get_configured_target("//test:r")
        .expect("the configured target");
    let info = target
        .get(&blaze_packages::starlark_defs::builtin_providers::ANALYSIS_TEST_RESULT_INFO.key())
        .expect("NullPointerException: AnalysisTestResultInfo");
    let info = blaze_analysis::info::downcast_info::<
        blaze_analysis::test::execution_info::AnalysisTestResultInfo,
    >(&info)
    .expect("ClassCastException: not an AnalysisTestResultInfo");
    (info.get_success(), info.get_message().to_string())
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2705 StarlarkIntegrationTest.testTestResultInfo
#[test]
fn test_test_result_info() {
    let mut t = set_up();
    t.scratch.file(
        "test/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  return [AnalysisTestResultInfo(success = True, message = 'message contents')]

custom_rule = rule(implementation = custom_rule_impl)
"#],
    );
    write_test_custom_rule_r_build(&t);

    let (success, message) = analysis_test_result_info_of_r(&mut t);
    assert!(success);
    assert_eq!(message, "message contents");
}

/// The `test/BUILD` file with `custom_test(name = 'r')` loaded from `//test:extension.bzl`.
fn write_test_custom_test_r_build(t: &BuildViewTestCase) {
    t.scratch.file(
        "test/BUILD",
        &[r#"load('//test:extension.bzl', 'custom_test')

custom_test(name = 'r')
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2731 StarlarkIntegrationTest.testAnalysisTestRuleWithActionRegistration
#[test]
fn test_analysis_test_rule_with_action_registration() {
    let mut t = set_up();
    t.scratch.file(
        "test/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  out_file = ctx.actions.declare_file('file.txt')
  ctx.actions.write(output=out_file, content='hi')

custom_test = rule(implementation = custom_rule_impl, analysis_test = True)
"#],
    );
    write_test_custom_test_r_build(&t);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:r");
    t.assert_contains_event(
        "implementation function of a rule with analysis_test=true may not register actions",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2757 StarlarkIntegrationTest.testAnalysisTestRuleWithFlag
#[test]
fn test_analysis_test_rule_with_flag() {
    let mut t = set_up();
    t.scratch.file(
        "test/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  return [AnalysisTestResultInfo(success = True, message = 'message contents')]

custom_test = rule(implementation = custom_rule_impl, analysis_test = True)
"#],
    );
    write_test_custom_test_r_build(&t);

    let (success, message) = analysis_test_result_info_of_r(&mut t);
    assert!(success);
    assert_eq!(message, "message contents");

    // TODO(cparsons): Verify implicit action registration via AnalysisTestResultInfo.
}
// ---------------------------------------------------------------------------------------------
// Batch 6 (repo-tests-1): the tests of the Java file from `testAnalysisTestTransitionOnAnalysisTest`
// (:2785) through `testBadAllowlistTransition_automaticAllowlist` (:3280), in file order, without
// `testBuildSettingRule_noDefault` (in rule_class_loading_test.rs).

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2785 StarlarkIntegrationTest.testAnalysisTestTransitionOnAnalysisTest
#[test]
fn test_analysis_test_transition_on_analysis_test() {
    let mut t = set_up();
    t.use_configuration(&["--copt=yeehaw"]);

    t.scratch.file(
        "test/extension.bzl",
        &[r#"MyInfo = provider()
MyDep = provider()

def outer_rule_impl(ctx):
  return [MyInfo(copts = ctx.fragments.cpp.copts),
          MyDep(info = ctx.attr.dep[0][MyInfo]),
          AnalysisTestResultInfo(success = True, message = 'message contents')]
def inner_rule_impl(ctx):
  return [MyInfo(copts = ctx.fragments.cpp.copts)]

my_transition = analysis_test_transition(
    settings = {
        '//command_line_option:copt' : ['cowabunga'] }
)
inner_rule = rule(implementation = inner_rule_impl,
                  fragments = ['cpp'])
outer_rule_test = rule(
  implementation = outer_rule_impl,
  fragments = ['cpp'],
  analysis_test = True,
  attrs = {
    'dep':  attr.label(cfg = my_transition),
  })
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            r#"load('//test:extension.bzl', 'inner_rule', 'outer_rule_test')

inner_rule(name = 'inner')
outer_rule_test(name = 'r', dep = ':inner')
"#,
        ],
    );

    let outer_target = t
        .get_configured_target("//test:r")
        .expect("the configured target");
    let outer_info =
        BuildViewTestCase::get_starlark_provider(&outer_target, "//test:extension.bzl", "MyInfo")
            .expect("NullPointerException: MyInfo");
    let outer_dep_info =
        BuildViewTestCase::get_starlark_provider(&outer_target, "//test:extension.bzl", "MyDep")
            .expect("NullPointerException: MyDep");

    let strings = |v: starlark::values::Value| -> Vec<String> {
        starlark::values::list::ListRef::from_value(v)
            .unwrap_or_else(|| panic!("ClassCastException: {} is not a Sequence", v.get_type()))
            .iter()
            .map(|x| {
                x.unpack_str()
                    .unwrap_or_else(|| panic!("{} is not a string", x.get_type()))
                    .to_string()
            })
            .collect()
    };
    let outer =
        StarlarkInfo::from_value(outer_info.value()).expect("ClassCastException: StructImpl");
    let outer_dep =
        StarlarkInfo::from_value(outer_dep_info.value()).expect("ClassCastException: StructImpl");
    let inner_value = outer_dep.get_field("info").expect("no field info");
    let inner = StarlarkInfo::from_value(inner_value).expect("ClassCastException: StructImpl");

    crate::testing::assert_contains_exactly(
        &strings(outer.get_field("copts").expect("no field copts")),
        &["yeehaw"],
    );
    crate::testing::assert_contains_exactly(
        &strings(inner.get_field("copts").expect("no field copts")),
        &["cowabunga"],
    );
}

// Regression test for b/168715549 which exposed a bug when an analysistest transition
// set an option to the same value it already had in the configuration, depended on a c++ rule,
// and was built at the same time as the same cc rule not under transition. Basically it's
// ensuring that analysistests are never treated as no-op transitions (which don't update the
// output directory).
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2847 StarlarkIntegrationTest.testAnalysisTestTransitionOnAndWithCcRuleHasNoActionConflicts
#[test]
fn test_analysis_test_transition_on_and_with_cc_rule_has_no_action_conflicts() {
    let mut t = set_up();
    t.scratch.file(
        "test/extension.bzl",
        &[r#"test_transition = analysis_test_transition(
  settings = {'//command_line_option:compilation_mode': 'fastbuild'}
)
def _test_impl(ctx):
  return [AnalysisTestResultInfo(success = True, message = 'message contents')]
my_analysis_test = rule(
  implementation = _test_impl,
  attrs = {
    'target_under_test': attr.label(cfg = test_transition),
  },
  test = True,
  analysis_test = True
)
def _impl(ctx):
  pass

parent = rule(
  implementation = _impl,
  attrs = {
    'one': attr.label(),
    'two': attr.label(),
  },
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
load('//test:extension.bzl', 'my_analysis_test', 'parent')
cc_library(name = 'dep')
my_analysis_test(
  name = 'test',
  target_under_test = ':dep',
)
parent(
  name = 'parent',
  # Needs to be testonly to depend on a test rule.
  testonly = True,
  one = ':dep',
  two = ':test',
)
"#],
    );
    t.use_configuration(&["--compilation_mode=fastbuild"]);
    t.get_configured_target("//test:parent");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2898 StarlarkIntegrationTest.testAnalysisTestTransitionOnNonAnalysisTest
#[test]
fn test_analysis_test_transition_on_non_analysis_test() {
    let mut t = set_up();
    t.scratch.file(
        "test/extension.bzl",
        &[r#"def custom_rule_impl(ctx):
  return []
my_transition = analysis_test_transition(
    settings = {
        '//command_line_option:foo' : 'yeehaw' }
)

custom_rule = rule(
  implementation = custom_rule_impl,
  attrs = {
    'dep':  attr.label(cfg = my_transition),
  })
"#],
    );
    write_test_custom_rule_r_build(&t);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:r");
    t.assert_contains_event(
        "Only rule definitions with analysis_test=True may have attributes with analysis_test_transition transitions",
    );
}

/// `getTarget("//test:my_build_setting").getAssociatedRule().getRuleClassObject()
/// .getBuildSetting()`: its type and whether it is a flag, after writing `test/rules.bzl` with
/// `build_setting = <build_setting>` and its `test/BUILD`.
fn build_setting_of(
    t: &mut BuildViewTestCase,
    build_setting: &str,
) -> (blaze_packages::types::Type, bool) {
    let rules = format!(
        "def _impl(ctx): return None\nbuild_setting_rule = rule(_impl, build_setting = {build_setting})\n"
    );
    t.scratch.file("test/rules.bzl", &[rules.as_str()]);
    t.scratch.file(
        "test/BUILD",
        &[r#"load('//test:rules.bzl', 'build_setting_rule')
build_setting_rule(name = 'my_build_setting', build_setting_default = 'default')
"#],
    );

    let target = t
        .get_target("//test:my_build_setting")
        .unwrap_or_else(|e| panic!("{e:?}"));
    let rule = target
        .get_associated_rule()
        .expect("NullPointerException: getAssociatedRule")
        .clone();
    let rule_class = rule.get_rule_class_object();
    let setting = rule_class
        .get_build_setting()
        .expect("NullPointerException: getBuildSetting");
    (setting.get_type(), setting.is_flag())
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2932 StarlarkIntegrationTest.testBuildSettingRule_flag
#[test]
fn test_build_setting_rule_flag() {
    let mut t = set_up();
    let (type_, is_flag) = build_setting_of(&mut t, "config.string(flag=True)");

    assert_eq!(type_, blaze_packages::types::Type::String);
    assert!(is_flag);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2957 StarlarkIntegrationTest.testBuildSettingRule_settingByDefault
#[test]
fn test_build_setting_rule_setting_by_default() {
    let mut t = set_up();
    let (type_, is_flag) = build_setting_of(&mut t, "config.string()");

    assert_eq!(type_, blaze_packages::types::Type::String);
    assert!(!is_flag);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:2982 StarlarkIntegrationTest.testBuildSettingRule_settingByFlagParameter
#[test]
fn test_build_setting_rule_setting_by_flag_parameter() {
    let mut t = set_up();
    let (type_, is_flag) = build_setting_of(&mut t, "config.string(flag=False)");

    assert_eq!(type_, blaze_packages::types::Type::String);
    assert!(!is_flag);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3030 StarlarkIntegrationTest.testAnalysisTestCannotDependOnAnalysisTest
#[test]
fn test_analysis_test_cannot_depend_on_analysis_test() {
    let mut t = set_up();
    t.scratch.file(
        "test/extension.bzl",
        &[r#"def analysis_test_rule_impl(ctx):
  return [AnalysisTestResultInfo(success = True, message = 'message contents')]
def middle_rule_impl(ctx):
  return []
def inner_rule_impl(ctx):
  return [AnalysisTestResultInfo(success = True, message = 'message contents')]

my_transition = analysis_test_transition(
    settings = {
        '//command_line_option:foo' : 'yeehaw' }
)

inner_rule_test = rule(
  implementation = analysis_test_rule_impl,
  analysis_test = True,
)
middle_rule = rule(
  implementation = middle_rule_impl,
  attrs = {'dep':  attr.label()}
)
outer_rule_test = rule(
  implementation = analysis_test_rule_impl,
  analysis_test = True,
  attrs = {
    'dep':  attr.label(cfg = my_transition),
  })
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            r#"load('//test:extension.bzl', 'outer_rule_test', 'middle_rule', 'inner_rule_test')

outer_rule_test(name = 'outer', dep = ':middle')
middle_rule(name = 'middle', dep = ':inner')
inner_rule_test(name = 'inner')
"#,
        ],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:outer");
    t.assert_contains_event(
        "analysis_test rule '//test:inner' cannot be transitively depended on by another analysis test rule",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3080 StarlarkIntegrationTest.testAnalysisTestOverDepsLimit
#[test]
fn test_analysis_test_over_deps_limit() {
    let mut t = set_up();
    setup_analysis_test_deps_limit_test(&mut t, 10, 12, true);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:r");
    t.assert_contains_event(
        "analysis test rule exceeded maximum dependency edge count. Count: 14. Limit is 10.",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3090 StarlarkIntegrationTest.testAnalysisTestUnderDepsLimit
#[test]
fn test_analysis_test_under_deps_limit() {
    let mut t = set_up();
    setup_analysis_test_deps_limit_test(&mut t, 10, 8, true);

    assert!(t.get_configured_target("//test:r").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3097 StarlarkIntegrationTest.testAnalysisDepsLimitOnlyForTransition
#[test]
fn test_analysis_deps_limit_only_for_transition() {
    let mut t = set_up();
    setup_analysis_test_deps_limit_test(&mut t, 3, 10, false);

    assert!(t.get_configured_target("//test:r").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3103 StarlarkIntegrationTest.setupAnalysisTestDepsLimitTest
fn setup_analysis_test_deps_limit_test(
    t: &mut BuildViewTestCase,
    limit: i32,
    dependency_chain_size: i32,
    use_transition: bool,
) {
    assert!(dependency_chain_size > 2, "IllegalArgumentException");
    let limit_flag = format!("--analysis_testing_deps_limit={limit}");
    t.use_configuration(&[limit_flag.as_str()]);

    let transition_definition = if use_transition {
        "my_transition = analysis_test_transition(settings = {'//command_line_option:foo' : 'yeehaw' })"
    } else {
        "my_transition = None"
    };

    t.scratch.file(
        "test/extension.bzl",
        &[
            "",
            "def outer_rule_impl(ctx):",
            "  return [AnalysisTestResultInfo(success = True, message = 'message contents')]",
            "def dep_rule_impl(ctx):",
            "  return []",
            "",
            transition_definition,
            "",
            "dep_rule = rule(",
            "  implementation = dep_rule_impl,",
            "  attrs = {'deps': attr.label_list()}",
            ")",
            "outer_rule_test = rule(",
            "  implementation = outer_rule_impl,",
            "  fragments = ['java'],",
            "  analysis_test = True,",
            "  attrs = {",
            "    'dep':  attr.label(cfg = my_transition),",
            "  })",
        ],
    );

    // Create a chain of targets where 'innerN' depends on 'inner{N+1}' until the max length.
    let mut depending_rules_chain = String::new();
    for i in 0..dependency_chain_size - 1 {
        // Each dep_rule target also depends on the leaf.
        // The leaf should not be counted multiple times.
        depending_rules_chain.push_str(&format!(
            "dep_rule(name = 'inner{}', deps = [':inner{}', ':inner{}'])\n",
            i,
            i + 1,
            dependency_chain_size
        ));
    }
    depending_rules_chain.push_str(&format!(
        "dep_rule(name = 'inner{}', deps = [':inner{}'])\n",
        dependency_chain_size - 1,
        dependency_chain_size
    ));
    depending_rules_chain.push_str(&format!("dep_rule(name = 'inner{dependency_chain_size}')"));

    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:extension.bzl', 'dep_rule', 'outer_rule_test')",
            "",
            "outer_rule_test(name = 'r', dep = ':inner0')",
            depending_rules_chain.as_str(),
        ],
    );
}

/// `FunctionSplitTransitionAllowlist.ATTRIBUTE_NAME`.
// Java: com/google/devtools/build/lib/packages/FunctionSplitTransitionAllowlist.java:22 FunctionSplitTransitionAllowlist.ATTRIBUTE_NAME
const FUNCTION_SPLIT_TRANSITION_ALLOWLIST_ATTRIBUTE_NAME: &str = "$allowlist_function_transition";

/// `test/rules.bzl` with `my_rule = rule(_impl, attrs = {'<allowlist attr>':<attr>})` and its
/// `test/BUILD` (`build_lines`).
fn write_allowlist_attr_rule(t: &BuildViewTestCase, attr: &str, build_lines: &str) {
    let allowlist_attribute_name =
        FUNCTION_SPLIT_TRANSITION_ALLOWLIST_ATTRIBUTE_NAME.replace('$', "_");
    let rule_line =
        format!("my_rule = rule(_impl, attrs = {{'{allowlist_attribute_name}':{attr}}})");
    t.scratch.file(
        "test/rules.bzl",
        &["def _impl(ctx):", "    return []", "", rule_line.as_str()],
    );
    t.scratch.file("test/BUILD", &[build_lines]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3164 StarlarkIntegrationTest.testBadAllowlistTransition_onNonLabelAttr
#[test]
fn test_bad_allowlist_transition_on_non_label_attr() {
    let mut t = set_up();
    write_allowlist_attr_rule(
        &t,
        "attr.string(default = 'blah')",
        "load('//test:rules.bzl', 'my_rule')\nmy_rule(name = 'my_rule')\n",
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:my_rule");
    t.assert_contains_event("_allowlist_function_transition attribute must be a label type");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3188 StarlarkIntegrationTest.testBadAllowlistTransition_noDefaultValue
#[test]
fn test_bad_allowlist_transition_no_default_value() {
    let mut t = set_up();
    write_allowlist_attr_rule(
        &t,
        "attr.label()",
        "load('//test:rules.bzl', 'my_rule')\nmy_rule(name = 'my_rule')\n",
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:my_rule");
    t.assert_contains_event("_allowlist_function_transition attribute must have a default value");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3210 StarlarkIntegrationTest.testBadAllowlistTransition_wrongDefaultValue
#[test]
fn test_bad_allowlist_transition_wrong_default_value() {
    let mut t = set_up();
    write_allowlist_attr_rule(
        &t,
        "attr.label(default = Label('//test:my_other_rule'))",
        "load('//test:rules.bzl', 'my_rule')\nmy_rule(name = 'my_rule')\nmy_rule(name = 'my_other_rule')\n",
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:my_rule");
    t.assert_contains_event(
        " _allowlist_function_transition attribute (//test:my_other_rule) does not have the expected value",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3237 StarlarkIntegrationTest.testBadAnalysisTestRule_notAnalysisTest
#[test]
fn test_bad_analysis_test_rule_not_analysis_test() {
    let mut t = set_up();
    t.scratch.file(
        "test/extension.bzl",
        &[r#"def outer_rule_impl(ctx):
  return [AnalysisTestResultInfo(success = True, message = 'message contents')]
def dep_rule_impl(ctx):
  return []

my_transition = analysis_test_transition(
    settings = {
        '//command_line_option:foo' : 'yeehaw' }
)
dep_rule = rule(
  implementation = dep_rule_impl,
  attrs = {'dep':  attr.label()}
)
outer_rule = rule(
  implementation = outer_rule_impl,
# analysis_test = True,
  fragments = ['java'],
  attrs = {
    'dep':  attr.label(cfg = my_transition),
  })
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load('//test:extension.bzl', 'dep_rule', 'outer_rule')

outer_rule(name = 'r', dep = ':inner')
dep_rule(name = 'inner')
"#],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:outer_rule");
    t.assert_contains_event(
        "Only rule definitions with analysis_test=True may have attributes with analysis_test_transition transitions",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3280 StarlarkIntegrationTest.testBadAllowlistTransition_automaticAllowlist
#[test]
fn test_bad_allowlist_transition_automatic_allowlist() {
    let mut t = set_up();
    let allowlist_build = format!(
        "{}tools/allowlists/function_transition_allowlist/BUILD",
        crate::testing::analysis_mock::TOOLS_REPOSITORY_SCRATCH
    );
    // PORT: `analysisMock.isThisBazel()` is true here (the mock is Bazel's).
    t.scratch.overwrite_file(
        &allowlist_build,
        &[
            "package_group(",
            "    name = 'function_transition_allowlist',",
            "    packages = [",
            // cross-repo allowlists don't work well
            "'public',",
            "    ],",
            ")",
        ],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"def transition_func(settings, attr):
  return {'t0': {'//command_line_option:cpu': 'k8'}}
my_transition = transition(implementation = transition_func, inputs = [],
  outputs = ['//command_line_option:cpu'])
def _my_rule_impl(ctx):
  return []
my_rule = rule(
  implementation = _my_rule_impl,
  attrs = {
    'dep':  attr.label(cfg = my_transition),
  })
def _simple_rule_impl(ctx):
  return []
simple_rule = rule(_simple_rule_impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load('//test:rules.bzl', 'my_rule', 'simple_rule')
my_rule(name = 'my_rule', dep = ':dep')
simple_rule(name = 'dep')
"#],
    );

    t.get_configured_target("//test:my_rule");
    t.assert_no_events();
}
// ---------------------------------------------------------------------------------------------
// Batch 7 (repo-tests-1): the tests of the Java file from `testPrintFromTransitionImpl` (:3323)
// through `testIdentifierAssignmentFromOuterScopeForbidden` (:3904), in file order, without
// `testDisallowStructProviderSyntax` (ported above). `testTransitionEquality` is ignored as owed:
// it needs `StarlarkDefinedConfigTransition.RegularTransition.equals`/`hashCode` and the
// `getStarlarkDefinedConfigTransitionForTesting` accessors, which config ports.

/// `scratch.overwriteFile("tools/allowlists/function_transition_allowlist/BUILD", ...)` with
/// `packages = ['//test/...']`.
fn allow_function_transitions_in_test(t: &BuildViewTestCase) {
    t.scratch.overwrite_file(
        "tools/allowlists/function_transition_allowlist/BUILD",
        &[r#"package_group(
    name = 'function_transition_allowlist',
    packages = [
        '//test/...',
    ],
)
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3323 StarlarkIntegrationTest.testPrintFromTransitionImpl
#[test]
fn test_print_from_transition_impl() {
    let mut t = set_up();
    // This test not only asserts expected behavior, it also checks that Starlark transition caching
    // doesn't suppress non-error transition events like print(). Also see
    // transitionErrorAlwaysReported for the equivalent cache test for error events.
    allow_function_transitions_in_test(&t);
    t.scratch.file(
        "test/rules.bzl",
        &[
            "def _transition_impl(settings, attr):",
            "  print('printing from transition impl', settings['//command_line_option:foo'])",
            "  return {'//command_line_option:foo': settings['//command_line_option:foo']+'meow'}",
            "my_transition = transition(",
            "  implementation = _transition_impl,",
            "  inputs = ['//command_line_option:foo'],",
            "  outputs = ['//command_line_option:foo'],",
            ")",
            "def _rule_impl(ctx):",
            "  return []",
            "my_rule = rule(",
            "  implementation = _rule_impl,",
            "  cfg = my_transition,",
            "  attrs = {",
            "    'dep': attr.label(cfg = my_transition),",
            "  }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load('//test:rules.bzl', 'my_rule')
my_rule(name = 'test', dep = ':dep')
my_rule(name = 'dep')
"#],
    );

    t.use_configuration(&["--foo=meow"]);

    t.get_configured_target("//test");
    // Test print from top level transition
    t.assert_contains_event("printing from transition impl meow");
    // Test print from dep transition
    t.assert_contains_event("printing from transition impl meowmeow");
    // Test print from (non-top level) rule class transition
    t.assert_contains_event("printing from transition impl meowmeowmeow");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3377 StarlarkIntegrationTest.transitionErrorAlwaysReported
#[test]
fn transition_error_always_reported() {
    let mut t = set_up();
    // For performance reasons, Starlark transition calls are cached (see
    // ConfigurationResolver#starlarkTransitionCache). We have to be careful to preserve
    // determinism, which includes consistent error reporting.
    allow_function_transitions_in_test(&t);
    t.scratch.file(
        "test/rules.bzl",
        &[r#"def _transition_impl(settings, attr):
    fail('bad transition')
my_transition = transition(
  implementation = _transition_impl,
  inputs = [],
  outputs = ['//command_line_option:bar'],
)
def _rule_impl(ctx):
  return []
my_rule = rule(
  implementation = _rule_impl,
  cfg = my_transition,
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load('//test:rules.bzl', 'my_rule')
my_rule(name = 'mytarget')
"#],
    );

    t.remove_fail_fast_handler();

    // Try #1: this invokes the transition for the first time, which fails.
    t.get_configured_target("//test:mytarget");
    t.assert_contains_event("bad transition");

    // Try #2: make sure the cache doesn't suppress the error message.
    t.invalidate_packages();
    // skyframeExecutor.clearEmittedEventStateForTesting()
    // PORT: Blaze skips that test-only accessor (skyframe_executor.rs); its body is
    // `emittedEventState.clear()`, the evaluator's emitted-event record here.
    t.skyframe_executor()
        .get_evaluator()
        .emitted_event_state()
        .clear();
    t.event_collector.clear();

    t.get_configured_target("//test:mytarget");
    t.assert_contains_event("bad transition");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3431 StarlarkIntegrationTest.testTransitionEquality
#[test]
fn test_transition_equality() {
    let mut t = set_up();
    allow_function_transitions_in_test(&t);
    t.scratch.file(
        "test/rules.bzl",
        &[r#"def _transition_impl(settings, attr):
  return {'//command_line_option:foo': 'meow'}
my_transition = transition(
  implementation = _transition_impl,
  inputs = [],
  outputs = ['//command_line_option:foo'],
)
def _rule_impl(ctx):
  return []
my_rule = rule(
  implementation = _rule_impl,
  cfg = my_transition,
  attrs = {
    'dep': attr.label(cfg = my_transition),
  }
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load('//test:rules.bzl', 'my_rule')
my_rule(name = 'test', dep = ':dep')
my_rule(name = 'dep')
"#],
    );

    t.use_configuration(&["--foo=meow"]);

    let target = t.get_target("//test").unwrap_or_else(|e| panic!("{e:?}"));
    let rule = target
        .get_associated_rule()
        .expect("NullPointerException: getAssociatedRule")
        .clone();
    let rule_class = rule.get_rule_class_object();
    let attr_factory = rule_class
        .get_attribute_provider()
        .get_attribute_by_name("dep")
        .get_transition_factory()
        .clone();
    let rule_factory = rule_class.get_transition_factory().clone();

    // PORT: Blaze's loading phase holds a Starlark transition as `TransitionFactory::Starlark`;
    // the casts to StarlarkAttributeTransitionProvider and StarlarkRuleTransitionProvider build
    // the providers from it as their analysis-phase `create` does (transitions.rs
    // create_attribute_transition / create_rule_transition).
    let rule_transition = match &attr_factory {
        blaze_packages::attribute::TransitionFactory::Starlark { transition, .. } => {
            blaze_analysis::config::transitions::StarlarkAttributeTransitionProvider::new(
                blaze_analysis::config::transitions::starlark_defined_config_transition_of(
                    transition,
                ),
            )
            .get_starlark_defined_config_transition_for_testing()
            .clone()
        }
        other => {
            panic!("ClassCastException: {other:?} is not a StarlarkAttributeTransitionProvider")
        }
    };

    let attr_transition = match &rule_factory {
        blaze_packages::attribute::TransitionFactory::Starlark { transition, .. } => {
            blaze_analysis::config::transitions::StarlarkRuleTransitionProvider {
                starlark_defined_config_transition:
                    blaze_analysis::config::transitions::starlark_defined_config_transition_of(
                        transition,
                    ),
            }
            .get_starlark_defined_config_transition_for_testing()
            .clone()
        }
        other => panic!("ClassCastException: {other:?} is not a StarlarkRuleTransitionProvider"),
    };

    assert_eq!(rule_transition, attr_transition);
    assert_eq!(attr_transition, rule_transition);
    let hash_code = |v: &std::sync::Arc<
        blaze_build_config::starlark_transition::StarlarkDefinedConfigTransition,
    >| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        v.hash(&mut h);
        h.finish()
    };
    assert_eq!(hash_code(&rule_transition), hash_code(&attr_transition));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3494 StarlarkIntegrationTest.testBadAllowlistTransition_allowlistNoCfg
#[test]
fn test_bad_allowlist_transition_allowlist_no_cfg() {
    let mut t = set_up();
    allow_function_transitions_in_test(&t);
    t.scratch.file(
        "test/rules.bzl",
        &[r#"def _my_rule_impl(ctx):
  return []
my_rule = rule(
  implementation = _my_rule_impl,
  attrs = {
#   'dep':  attr.label(cfg = my_transition),
    '_allowlist_function_transition': attr.label(
        default = '//tools/allowlists/function_transition_allowlist',
    ),
  })
def _simple_rule_impl(ctx):
  return []
simple_rule = rule(_simple_rule_impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load('//test:rules.bzl', 'my_rule', 'simple_rule')
my_rule(name = 'my_rule', dep = ':dep')
simple_rule(name = 'dep')
"#],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:my_rule");
    t.assert_contains_event("Unused function-based split transition allowlist");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3537 StarlarkIntegrationTest.testLicenseType
#[test]
fn test_license_type() {
    let mut t = set_up();
    // Note that attr.license is deprecated, and thus this test is subject to imminent removal.
    // (See --incompatible_no_attr_license). However, this verifies that until the attribute
    // is removed, values of the attribute are a valid Starlark type.
    t.set_build_language_options(&["--incompatible_no_attr_license=false"]);
    t.scratch.file(
        "test/rule.bzl",
        &[r#"def _my_rule_impl(ctx):
  print(ctx.attr.my_license)
my_rule = rule(
  implementation = _my_rule_impl,
  attrs = {
    'my_license':  attr.license(),
  })
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load(':rule.bzl', 'my_rule')
my_rule(name = 'test')
"#],
    );

    t.get_configured_target("//test:test");

    t.assert_contains_event("[\"none\"]");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3566 StarlarkIntegrationTest.testNativeModuleFields
#[test]
fn test_native_module_fields() {
    let mut t = set_up();
    // Check that
    t.scratch.file(
        "test/file.bzl",
        &[r#"def valid(s):
    if not s[0].isalpha(): return False
    for c in s.elems():
        if not (c.isalpha() or c == '_' or c.isdigit()): return False
    return True

bad_names = [name for name in dir(native) if not valid(name)]
print('bad_names =', bad_names)
"#],
    );
    t.scratch
        .file("test/BUILD", &["load('//test:file.bzl', 'bad_names')"]);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:anything");
    t.assert_contains_event("bad_names = []");
}

/// `test/starlark/rule.bzl` (`_my_rule_impl` prints `ctx.attr.dep.<field>`) and its BUILD file.
fn write_target_provider_fields_rule(t: &BuildViewTestCase, field: &str) {
    let rule = format!(
        r#"MyProvider = provider()

def _my_rule_impl(ctx):
  print(ctx.attr.dep.{field})
def _dep_rule_impl(ctx):
  my_info = MyProvider(foo = 'bar')
  return [my_info]
my_rule = rule(
  implementation = _my_rule_impl,
  attrs = {{
    'dep':  attr.label(),
  }})
dep_rule = rule(implementation = _dep_rule_impl)
"#
    );
    t.scratch.file("test/starlark/rule.bzl", &[rule.as_str()]);
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load(':rule.bzl', 'my_rule', 'dep_rule')

my_rule(name = 'r', dep = ':d')
dep_rule(name = 'd')
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3611 StarlarkIntegrationTest.testDisableTargetProviderFields
#[test]
fn test_disable_target_provider_fields() {
    let mut t = set_up();
    write_target_provider_fields_rule(&t, "my_info");

    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:r");
    t.assert_contains_event(
        "Accessing providers via the field syntax on structs is deprecated and removed.",
    );
}

// Verifies that non-provider fields on the 'target' type are still available even with
// --incompatible_disable_target_provider_fields.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3647 StarlarkIntegrationTest.testDisableTargetProviderFields_actionsField
#[test]
fn test_disable_target_provider_fields_actions_field() {
    let mut t = set_up();
    write_target_provider_fields_rule(&t, "actions");

    assert!(t.get_configured_target("//test/starlark:r").is_some());
}

// StarlarkIntegrationTest.testNoRuleOutputsParam (StarlarkIntegrationTest.java:3679) is
// @Ignore("http://b/344577554") in Java: java-ignored, docs/not-ported.md paragraph "Added on
// 2026-12-23, 02:03".

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3707 StarlarkIntegrationTest.testCommandStringList
#[test]
fn test_command_string_list() {
    let mut t = set_up();
    t.set_build_language_options(&["--incompatible_run_shell_command_string"]);
    t.scratch.file(
        "test/starlark/test_rule.bzl",
        &[r#"def _my_rule_impl(ctx):
  exe = ctx.actions.declare_file('exe')
  ctx.actions.run_shell(outputs=[exe], command=['touch', 'exe'])
  return []
my_rule = rule(implementation = _my_rule_impl)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:test_rule.bzl', 'my_rule')
my_rule(name = 'target')
"#],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:target");
    t.assert_contains_event("'command' must be of type string");
}

// Regression test for b/180124719.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3732 StarlarkIntegrationTest.actionsRunShell_argumentsNonSequenceValue_fails
#[test]
fn actions_run_shell_arguments_non_sequence_value_fails() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/test_rule.bzl",
        &[r#"def _my_rule_impl(ctx):
  exe = ctx.actions.declare_file('exe')
  ctx.actions.run_shell(outputs=[exe], command='touch', arguments='exe')
  return []
my_rule = rule(implementation = _my_rule_impl)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:test_rule.bzl', 'my_rule')
my_rule(name = 'target')
"#],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:target");
    t.assert_contains_event("'arguments' got value of type 'string', want 'sequence'");
}

/// `test/extension.bzl` (`lines`) and the `test/BUILD` that loads `y` from it next to a
/// `cc_library(name = 'r')`.
fn write_extension_y_and_cc_library_r(t: &BuildViewTestCase, lines: &[&str]) {
    t.scratch.file("test/extension.bzl", lines);
    t.scratch.file(
        "test/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
load('//test:extension.bzl', 'y')
cc_library(name = 'r')
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3814 StarlarkIntegrationTest.testUnhashableInDictForbidden
#[test]
fn test_unhashable_in_dict_forbidden() {
    let mut t = set_up();
    write_extension_y_and_cc_library_r(&t, &["y = [] in {}"]);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:r");
    t.assert_contains_event("unhashable type: 'list'");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3831 StarlarkIntegrationTest.testDictGetUnhashableForbidden
#[test]
fn test_dict_get_unhashable_forbidden() {
    let mut t = set_up();
    write_extension_y_and_cc_library_r(&t, &["y = {}.get({})"]);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:r");
    t.assert_contains_event("unhashable type: 'dict'");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3848 StarlarkIntegrationTest.testUnknownStringEscapesForbidden
#[test]
fn test_unknown_string_escapes_forbidden() {
    let mut t = set_up();
    write_extension_y_and_cc_library_r(&t, &["y = \"\\z\""]);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:r");
    t.assert_contains_event("invalid escape sequence: \\z");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3865 StarlarkIntegrationTest.testSplitEmptySeparatorForbidden
#[test]
fn test_split_empty_separator_forbidden() {
    let mut t = set_up();
    write_extension_y_and_cc_library_r(&t, &["y = 'abc'.split('')"]);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:r");
    t.assert_contains_event("Empty separator");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3882 StarlarkIntegrationTest.testIdentifierAssignmentFromOuterScope2
#[test]
fn test_identifier_assignment_from_outer_scope2() {
    let mut t = set_up();
    write_extension_y_and_cc_library_r(
        &t,
        &[r#"a = [1, 2, 3]
def f(): a[0] = 9
y = f()
fail() if a[0] != 9 else None
"#],
    );

    t.get_configured_target("//test:r");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3904 StarlarkIntegrationTest.testIdentifierAssignmentFromOuterScopeForbidden
#[test]
fn test_identifier_assignment_from_outer_scope_forbidden() {
    let mut t = set_up();
    write_extension_y_and_cc_library_r(
        &t,
        &[r#"a = []
def f(): a += [1]
y = f()
"#],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:r");
    t.assert_contains_event("local variable 'a' is referenced before assignment");
}
// ---------------------------------------------------------------------------------------------
// Batch 8 (repo-tests-1): the tests of the Java file from `testHashFrozenListForbidden` (:3927)
// through `testStarlarkRulePropagatesRunEnvironmentProvider` (:4218), in file order.

/// `test/extension.bzl` (`y = <y>`) and the `test/BUILD` that loads `y`, evaluates `expr` and
/// declares `cc_library(name = 'r')`.
fn write_hash_frozen_test(t: &BuildViewTestCase, y: &str, expr: &str) {
    let extension = format!("y = {y}");
    t.scratch.file("test/extension.bzl", &[extension.as_str()]);
    let build = format!(
        "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")\nload('//test:extension.bzl', 'y')\n{expr}\ncc_library(name = 'r')\n"
    );
    t.scratch.file("test/BUILD", &[build.as_str()]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3927 StarlarkIntegrationTest.testHashFrozenListForbidden
#[test]
fn test_hash_frozen_list_forbidden() {
    let mut t = set_up();
    write_hash_frozen_test(&t, "[]", "{y: 1}");

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:r");
    t.assert_contains_event("unhashable type: 'list'");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3945 StarlarkIntegrationTest.testHashFrozenDeepMutableForbidden
#[test]
fn test_hash_frozen_deep_mutable_forbidden() {
    let mut t = set_up();
    write_hash_frozen_test(&t, "{}", "{('a', (y,), True): None}");

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:r");
    t.assert_contains_event("unhashable type: 'dict'");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3963 StarlarkIntegrationTest.testNoOutputsError
#[test]
fn test_no_outputs_error() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/test_rule.bzl",
        &[r#"def _my_rule_impl(ctx):
  ctx.actions.run_shell(outputs=[], command='foo')
my_rule = rule(implementation = _my_rule_impl, executable = True)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:test_rule.bzl', 'my_rule')
my_rule(name = 'target')
"#],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:target");
    t.assert_contains_event("param 'outputs' may not be empty");
}

/// `test/dep/test_file.txt`, `test/dep/BUILD`, `test/starlark/test_rule.bzl` (`_my_rule_impl`
/// declares `exe` by `declare_line`) and `test/starlark/BUILD`, for the declare-file tests.
fn write_declare_output_test(t: &BuildViewTestCase, declare_line: &str) {
    t.scratch.file("test/dep/test_file.txt", &["Test file"]);
    t.scratch
        .file("test/dep/BUILD", &["exports_files(['test_file.txt'])"]);
    let rule = format!(
        "def _my_rule_impl(ctx):\n  exe = {declare_line}\n  ctx.actions.run_shell(outputs=[exe], command=['touch', 'exe'])\n  return []\nmy_rule = rule(implementation = _my_rule_impl,\n    attrs = {{'dep': attr.label(allow_single_file = True)}})\n"
    );
    t.scratch
        .file("test/starlark/test_rule.bzl", &[rule.as_str()]);
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:test_rule.bzl', 'my_rule')
my_rule(name = 'target', dep = '//test/dep:test_file.txt')
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:3984 StarlarkIntegrationTest.testDeclareFileInvalidDirectory_withSibling
#[test]
fn test_declare_file_invalid_directory_with_sibling() {
    let mut t = set_up();
    write_declare_output_test(
        &t,
        "ctx.actions.declare_file('exe', sibling = ctx.file.dep)",
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:target");
    t.assert_contains_event(
        "the output artifact 'test/dep/exe' is not under package directory 'test/starlark' for target '//test/starlark:target'",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4014 StarlarkIntegrationTest.testDeclareFileInvalidDirectory_noSibling
#[test]
fn test_declare_file_invalid_directory_no_sibling() {
    let mut t = set_up();
    write_declare_output_test(&t, "ctx.actions.declare_file('/foo/exe')");

    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//test/starlark:target").is_none());
    t.assert_contains_event(
        "the output artifact '/foo/exe' is not under package directory 'test/starlark' for target '//test/starlark:target'",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4044 StarlarkIntegrationTest.testDeclareDirectoryInvalidParent_withSibling
#[test]
fn test_declare_directory_invalid_parent_with_sibling() {
    let mut t = set_up();
    write_declare_output_test(
        &t,
        "ctx.actions.declare_directory('/foo/exe', sibling = ctx.file.dep)",
    );

    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//test/starlark:target").is_none());
    t.assert_contains_event(
        "the output directory '/foo/exe' is not under package directory 'test/starlark' for target '//test/starlark:target'",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4074 StarlarkIntegrationTest.testDeclareDirectoryInvalidParent_noSibling
#[test]
fn test_declare_directory_invalid_parent_no_sibling() {
    let mut t = set_up();
    write_declare_output_test(&t, "ctx.actions.declare_directory('/foo/exe')");

    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//test/starlark:target").is_none());
    t.assert_contains_event(
        "the output directory '/foo/exe' is not under package directory 'test/starlark' for target '//test/starlark:target'",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4104 StarlarkIntegrationTest.testCustomMallocUnset
#[test]
fn test_custom_malloc_unset() {
    let mut t = set_up();
    set_up_custom_malloc_rule(&t);
    let target = t
        .get_configured_target("//test/starlark:malloc")
        .expect("the configured target");
    let provider = get_my_info_from_target(&target);
    let info = StarlarkInfo::from_value(provider.value()).expect("ClassCastException: StructImpl");
    let custom_malloc = info.get_field("malloc").expect("no field malloc");
    // isInstanceOf(NoneType.class)
    assert!(custom_malloc.is_none(), "{custom_malloc}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4113 StarlarkIntegrationTest.testCustomMallocSet
#[test]
fn test_custom_malloc_set() {
    let mut t = set_up();
    set_up_custom_malloc_rule(&t);
    t.use_configuration(&["--custom_malloc=//base:system_malloc"]);
    let target = t
        .get_configured_target("//test/starlark:malloc")
        .expect("the configured target");
    let provider = get_my_info_from_target(&target);
    let info = StarlarkInfo::from_value(provider.value()).expect("ClassCastException: StructImpl");
    let malloc = info.get_field("malloc").expect("no field malloc");
    // provider.getValue("malloc", RuleConfiguredTarget.class)
    let custom_malloc =
        blaze_analysis::configuredtargets::target_value::StarlarkTarget::configured_target_of(
            malloc,
        )
        .unwrap_or_else(|| panic!("ClassCastException: {} is not a Target", malloc.get_type()))
        .clone();
    assert!(
        matches!(
            custom_malloc,
            blaze_analysis::configured_target::ConfiguredTarget::Rule(_)
        ),
        "ClassCastException: not a RuleConfiguredTarget"
    );
    assert_eq!(
        custom_malloc.get_label().get_canonical_form(),
        "//base:system_malloc"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4122 StarlarkIntegrationTest.setUpCustomMallocRule
fn set_up_custom_malloc_rule(t: &BuildViewTestCase) {
    t.scratch.overwrite_file(
        "base/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'system_malloc')",
        ],
    );
    t.scratch.file(
        "test/starlark/extension.bzl",
        &[r#"load('//myinfo:myinfo.bzl', 'MyInfo')
load("@rules_cc//cc/common:cc_info.bzl", "CcInfo")

def _malloc_rule_impl(ctx):
  return [MyInfo(malloc = ctx.attr._custom_malloc)]

malloc_rule = rule(
    implementation = _malloc_rule_impl,
    attrs = {
        '_custom_malloc': attr.label(
            default = configuration_field(
                fragment = 'cpp',
                name = 'custom_malloc',
            ),
            providers = [CcInfo],
        ),
    }
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load('//test/starlark:extension.bzl', 'malloc_rule')

malloc_rule(name = 'malloc')
"#],
    );
}

/// The bzl files of the two `bzlFileWithErrorsLoadedThroughMultipleLoadPaths...` tests and their
/// `test/starlark/BUILD` (`build`); then `assertThrows(BuildFileContainsErrorsException.class,
/// () -> getTarget("//test/starlark:BUILD"))` and the exception's message.
fn bzl_file_with_errors_message(t: &mut BuildViewTestCase, build: &str) -> String {
    t.scratch.file("test/starlark/error.bzl", &["nope"]);
    t.scratch.file("test/starlark/ok.bzl", &["ok = 42"]);
    t.scratch.file(
        "test/starlark/loads-error-and-has-missing-deps.bzl",
        &[r#"load('//test/starlark:error.bzl', 'doesntmatter')
load('//test/starlark:ok.bzl', 'ok')
"#],
    );
    t.scratch.file("test/starlark/BUILD", &[build]);

    t.remove_fail_fast_handler();
    match t.get_target("//test/starlark:BUILD") {
        Err(blaze_sky_loading::package_manager::NoSuchThingOrInterrupted::NoSuchThing(
            blaze_packages::exceptions::NoSuchThingException::Package(e),
        )) if e.kind()
            == blaze_packages::exceptions::NoSuchPackageKind::BuildFileContainsErrors =>
        {
            e.to_string()
        }
        Err(other) => panic!("expected BuildFileContainsErrorsException, got {other:?}"),
        Ok(_) => panic!("expected BuildFileContainsErrorsException, got a target"),
    }
}

// Test for an interesting situation for the inlining implementation's attempt to process
// subsequent load statements even when an earlier one has a missing Skyframe dep.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4161 StarlarkIntegrationTest.bzlFileWithErrorsLoadedThroughMultipleLoadPathsWithTheLatterOneHavingMissingDeps
#[test]
fn bzl_file_with_errors_loaded_through_multiple_load_paths_with_the_latter_one_having_missing_deps()
{
    let mut t = set_up();
    let message = bzl_file_with_errors_message(
        &mut t,
        r#"load('//test/starlark:error.bzl', 'doesntmatter')
load('//test/starlark:loads-error-and-has-missing-deps.bzl', 'doesntmatter')
"#,
    );
    assert!(
        message.contains("compilation of module 'test/starlark/error.bzl' failed"),
        "{message}"
    );
}

// Test for an interesting situation for the inlining implementation's attempt to process
// subsequent load statements even when an earlier one has a missing Skyframe dep.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4190 StarlarkIntegrationTest.bzlFileWithErrorsLoadedThroughMultipleLoadPathsWithTheLatterOneNotHavingMissingDeps
#[test]
fn bzl_file_with_errors_loaded_through_multiple_load_paths_with_the_latter_one_not_having_missing_deps()
 {
    let mut t = set_up();
    let message = bzl_file_with_errors_message(
        &mut t,
        r#"load('//test/starlark:ok.bzl', 'ok')
load('//test/starlark:error.bzl', 'doesntmatter')
load('//test/starlark:loads-error-and-has-missing-deps.bzl', 'doesntmatter')
"#,
    );
    assert!(
        message.contains("compilation of module 'test/starlark/error.bzl' failed"),
        "{message}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4218 StarlarkIntegrationTest.testStarlarkRulePropagatesRunEnvironmentProvider
#[test]
fn test_starlark_rule_propagates_run_environment_provider() {
    let mut t = set_up();
    t.scratch.file(
        "examples/rules.bzl",
        &[r#"def my_rule_impl(ctx):
  script = ctx.actions.declare_file(ctx.attr.name)
  ctx.actions.write(script, '', is_executable = True)
  run_env = RunEnvironmentInfo(
    {'FIXED': 'fixed'},
    ['INHERITED']
  )
  return [
    DefaultInfo(executable = script),
    run_env,
  ]
my_rule = rule(
 implementation = my_rule_impl,
  attrs = {},
  executable = True,
)
"#],
    );
    t.scratch.file(
        "examples/BUILD",
        &[r#"load(':rules.bzl', 'my_rule')
my_rule(
    name = 'my_target',
)
"#],
    );

    let starlark_target = t
        .get_configured_target("//examples:my_target")
        .expect("the configured target");
    let provider = starlark_target
        .get(&blaze_packages::starlark_defs::builtin_providers::RUN_ENVIRONMENT_INFO.key())
        .expect("NullPointerException: RunEnvironmentInfo");
    let provider = blaze_analysis::info::downcast_info::<
        blaze_analysis::providers::run_environment_info::RunEnvironmentInfo,
    >(&provider)
    .expect("ClassCastException: not a RunEnvironmentInfo");

    // containsExactly("FIXED", "fixed")
    let environment: Vec<(String, String)> = provider
        .get_environment()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(
        environment,
        vec![("FIXED".to_string(), "fixed".to_string())]
    );
    assert_eq!(
        provider.get_inherited_environment(),
        &["INHERITED".to_string()]
    );
}
// ---------------------------------------------------------------------------------------------
// Batch 9 (repo-tests-1): the tests of the Java file from
// `nonExecutableStarlarkRuleReturningTestEnvironmentProducesAWarning` (:4285) through
// `testLabelConstructorFailsInBuildFile` (:4436), in file order.

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4285 StarlarkIntegrationTest.nonExecutableStarlarkRuleReturningTestEnvironmentProducesAWarning
#[test]
fn non_executable_starlark_rule_returning_test_environment_produces_a_warning() {
    let mut t = set_up();
    t.scratch.file(
        "examples/rules.bzl",
        &[r#"def my_rule_impl(ctx):
  return [testing.TestEnvironment(environment = {})]
my_rule = rule(
  implementation = my_rule_impl,
  attrs = {},
)
"#],
    );
    t.scratch.file(
        "examples/BUILD",
        &[r#"load(':rules.bzl', 'my_rule')
my_rule(
    name = 'my_target',
)
"#],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//examples:my_target");
    t.assert_contains_event_of_kinds(
        "in my_rule rule //examples:my_target: Returning RunEnvironmentInfo from a non-executable, non-test target has no effect",
        blaze_events::EventKindSet::of(&[blaze_events::EventKind::Warning]),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4314 StarlarkIntegrationTest.identicalPrintStatementsOnSameLineNotDeduplicated_buildFileLoop
#[test]
fn identical_print_statements_on_same_line_not_deduplicated_build_file_loop() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &["[print('this is a print statement') for _ in range(2)]"],
    );
    // update("//foo:all", /*loadingPhaseThreads=*/ 1, /*doAnalysis=*/ false);
    t.update_target("//foo:all", 1, false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    t.assert_contains_event_with_frequency("this is a print statement", 2);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4321 StarlarkIntegrationTest.identicalPrintStatementsOnSameLineNotDeduplicated_macroCalledFromMultipleBuildFiles
#[test]
fn identical_print_statements_on_same_line_not_deduplicated_macro_called_from_multiple_build_files()
{
    let mut t = set_up();
    t.scratch.file("defs/BUILD", &[]);
    t.scratch.file(
        "defs/macro.bzl",
        &[r#"def macro():
  print('this is a print statement')
"#],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load('//defs:macro.bzl', 'macro')
macro()
"#],
    );
    t.scratch.file(
        "bar/BUILD",
        &[r#"load('//defs:macro.bzl', 'macro')
macro()
"#],
    );
    // update("//...", /*loadingPhaseThreads=*/ 1, /*doAnalysis=*/ false);
    t.update_target("//...", 1, false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    t.assert_contains_event_with_frequency("this is a print statement", 2);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4347 StarlarkIntegrationTest.identicalPrintStatementsOnSameLineNotDeduplicated_ruleImplementationFunction
#[test]
fn identical_print_statements_on_same_line_not_deduplicated_rule_implementation_function() {
    let mut t = set_up();
    t.scratch.file(
        "foo/defs.bzl",
        &[r#"def _my_rule_impl(ctx):
  print('this is a print statement')
my_rule = rule(implementation = _my_rule_impl)
"#],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(':defs.bzl', 'my_rule')
my_rule(name = 'a')
my_rule(name = 'b')
"#],
    );
    // update("//foo:all", /*loadingPhaseThreads=*/ 1, /*doAnalysis=*/ true): one target, so
    // keepGoing does not matter (Java passes true).
    t.update_targets(&["//foo:all"], &[], true, 1)
        .unwrap_or_else(|e| panic!("{e:?}"));
    t.assert_contains_event_with_frequency("this is a print statement", 2);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4368 StarlarkIntegrationTest.topLevelAspectOnTargetWithNonIdempotentRuleTransition
#[test]
fn top_level_aspect_on_target_with_non_idempotent_rule_transition() {
    let mut t = set_up();
    t.scratch.file(
        "test/aspect.bzl",
        &[r#"def _impl(target, ctx):
   print('This aspect does nothing')
   return []
MyAspect = aspect(implementation=_impl)
"#],
    );
    allow_function_transitions_in_test(&t);
    t.scratch.file(
        "test/rules.bzl",
        &[
            "def _transition_impl(settings, attr):",
            "  print('printing from transition impl', settings['//command_line_option:foo'])",
            "  return {'//command_line_option:foo': settings['//command_line_option:foo']+'meow'}",
            "my_transition = transition(",
            "  implementation = _transition_impl,",
            "  inputs = ['//command_line_option:foo'],",
            "  outputs = ['//command_line_option:foo'],",
            ")",
            "def _rule_impl(ctx):",
            "  return []",
            "my_rule = rule(",
            "  implementation = _rule_impl,",
            "  cfg = my_transition,",
            "  attrs = {",
            "    'dep': attr.label(cfg = my_transition),",
            "  }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load('//test:rules.bzl', 'my_rule')
my_rule(name = 'test', dep = ':dep')
my_rule(name = 'dep')
"#],
    );

    t.use_configuration(&["--foo=meow"]);

    let analysis_result = t
        .update_targets(&["//test:test"], &["test/aspect.bzl%MyAspect"], true, 1)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let targets = analysis_result.get_targets_to_build();
    assert_eq!(targets.len(), 1, "getOnlyElement: {targets:?}");
    assert_eq!(targets[0].get_label().to_string(), "//test:test");
    let aspect_keys: Vec<_> = analysis_result.get_aspects_map().keys().collect();
    assert_eq!(aspect_keys.len(), 1, "getOnlyElement: {aspect_keys:?}");
    let aspect_key = aspect_keys[0];
    assert_eq!(
        aspect_key.get_aspect_class().get_name(),
        "//test:aspect.bzl%MyAspect"
    );
    assert_eq!(aspect_key.get_label().to_string(), "//test:test");
}

// Regression test for b/295156684.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:4436 StarlarkIntegrationTest.testLabelConstructorFailsInBuildFile
#[test]
fn test_label_constructor_fails_in_build_file() {
    let mut t = set_up();
    // The Label() constructor is not a predeclared symbol for BUILD files, but it can still be
    // called if it's loaded from a .bzl that re-exports it. Test that this doesn't crash.
    t.scratch.file("test/foo.bzl", &["label_builtin = Label"]);
    t.scratch.file(
        "test/BUILD",
        &[r#"load(':foo.bzl', 'label_builtin')
label_builtin(':something')
"#],
    );

    t.remove_fail_fast_handler();
    let _ = t.get_target("//test:BUILD");
    t.assert_contains_event_of_kinds(
        "Label() can only be used during .bzl initialization (top-level evaluation)",
        blaze_events::EventKindSet::of(&[blaze_events::EventKind::Error]),
    );
}
