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

/// The `@Before` method `setupMyInfo`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkIntegrationTest.java:93 StarlarkIntegrationTest.setupMyInfo
fn set_up() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
    t.scratch
        .file("myinfo/myinfo.bzl", &["MyInfo = provider()"]);
    t.scratch.file("myinfo/BUILD", &[]);
    t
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
