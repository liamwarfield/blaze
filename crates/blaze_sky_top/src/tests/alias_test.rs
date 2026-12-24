//! Port of `src/test/java/com/google/devtools/build/lib/rules/AliasTest.java`.

use std::sync::Arc;

use crate::testing::analysis_mock::PLATFORM_LABEL;
use crate::testing::mock_cc_support::BazelMockCcSupport;
use crate::testing::{BuildViewTestCase, assert_contains_exactly, base_artifact_names};
use blaze_analysis::aspect_value::AspectValue;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::providers::file_provider::{FileProvider, RunfilesProvider};
use blaze_analysis::starlark::starlark_configuration::StarlarkConfiguration;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_starlark::structs::StarlarkInfo;
use starlark::values::{OwnedFrozenValue, ValueLike};

// Java: AliasTest.smoke
#[test]
fn smoke() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "a",
    srcs = ["a.cc"],
)

alias(
    name = "b",
    actual = "a",
)
"#],
    );

    let b = t.get_configured_target("//a:b").expect("//a:b");
    let cc_info = cc_info_get(&b).expect("CcInfo");
    // assertThat(CcInfo.get(b).getCcCompilationContext()).isNotNull()
    starlark::values::Heap::temp(|heap| {
        // SAFETY: the value is used only while `cc_info` (which keeps its frozen heap alive) is
        // borrowed.
        let compilation_context = unsafe { cc_info.unchecked_frozen_value() }
            .to_value()
            .get_attr("compilation_context", heap)
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(compilation_context.is_some_and(|v| !v.is_none()));
    });
}

/// The test's `CcInfo.get(target)` (rules/cpp/CcInfo.java in src/test/java): the
/// `@_builtins` CcInfo, else the `@rules_cc+` one.
fn cc_info_get(
    target: &blaze_analysis::configured_target::ConfiguredTarget,
) -> Option<starlark::values::OwnedFrozenValue> {
    let builtins = blaze_packages::rule_class::ProviderKey::Starlark {
        extension_label: blaze_cmdline::Label::parse_canonical_unchecked(
            "@_builtins//:common/cc/cc_info.bzl",
        ),
        exported_name: "CcInfo".to_string(),
    };
    target.get(&builtins).or_else(|| {
        BuildViewTestCase::get_starlark_provider(
            target,
            "@rules_cc+//cc/private:cc_info.bzl",
            "CcInfo",
        )
    })
}

/// Blaze only: `getConfiguredTargetAndData` of an alias (and of an alias of an alias) carries
/// the actual target, as `ConfiguredTargetAndDataProducer.constructResult` takes the target of
/// `configuredTarget.getLabel()` (ConfiguredTargetAndDataProducer.java:220), which an
/// `AliasConfiguredTarget` answers with the actual's label (AliasConfiguredTarget.java:177);
/// the configured target keeps the alias's label as its original label
/// (AliasConfiguredTarget.java:236).
#[test]
fn blaze_only_configured_target_and_data_of_an_alias_has_the_actual_target() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &["filegroup(name = \"a\")\n\nalias(\n    name = \"b\",\n    actual = \"a\",\n)\n\nalias(\n    name = \"c\",\n    actual = \"b\",\n)\n"],
    );
    for alias in ["//a:b", "//a:c"] {
        let ctad = t.get_configured_target_and_data(alias).expect(alias);
        assert_eq!(ctad.get_target_label().to_string(), "//a:a");
        assert_eq!(ctad.get_target().get_target_kind(), "filegroup rule");
        assert_eq!(
            ctad.get_configured_target()
                .get_original_label()
                .to_string(),
            alias
        );
    }
}

// Java: AliasTest.aliasToInputFile
#[test]
fn alias_to_input_file() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &["exports_files([\"a\"])\n\nalias(\n    name = \"b\",\n    actual = \"a\",\n)\n"],
    );
    let b = t.get_configured_target("//a:b").unwrap();
    assert_contains_exactly(
        &base_artifact_names(crate::testing::get_files_to_build(&b).to_list().iter()),
        &["a"],
    );
}

// Java: AliasTest.visibilityIsOverriddenAndIsOkay
#[test]
fn visibility_is_overridden_and_is_okay() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &["filegroup(name='a', visibility=['//b:__pkg__'])"],
    );
    t.scratch.file(
        "b/BUILD",
        &["alias(name='b', actual='//a:a', visibility=['//visibility:public'])"],
    );
    t.scratch
        .file("c/BUILD", &["filegroup(name='c', srcs=['//b:b'])"]);
    t.get_configured_target("//c:c");
}

// Java: AliasTest.visibilityIsOverriddenAndIsError
#[test]
fn visibility_is_overridden_and_is_error() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &["filegroup(name='a', visibility=['//visibility:public'])"],
    );
    t.scratch.file(
        "b/BUILD",
        &["alias(name='b', actual='//a:a', visibility=['//visibility:private'])"],
    );
    t.scratch
        .file("c/BUILD", &["filegroup(name='c', srcs=['//b:b'])"]);

    t.remove_fail_fast_handler();
    t.get_configured_target("//c:c");
    t.assert_contains_event(
        "alias '//b:b' referring to target '//a:a' is not visible from\ntarget '//c:c'",
    );
}

// Java: AliasTest.visibilityIsOverriddenAndIsErrorAfterMultipleAliases
#[test]
fn visibility_is_overridden_and_is_error_after_multiple_aliases() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &["filegroup(name='a', visibility=['//visibility:public'])"],
    );
    t.scratch.file(
        "b/BUILD",
        &["alias(name='b', actual='//a:a', visibility=['//visibility:public'])"],
    );
    t.scratch.file(
        "c/BUILD",
        &["alias(name='c', actual='//b:b', visibility=['//visibility:private'])"],
    );
    t.scratch
        .file("d/BUILD", &["filegroup(name='d', srcs=['//c:c'])"]);

    t.remove_fail_fast_handler();
    t.get_configured_target("//d:d");
    t.assert_contains_event(
        "alias '//c:c' referring to target '//a:a' through '//b:b' is not visible from\ntarget '//d:d'",
    );
}

// Java: AliasTest.testAliasWithPrivateVisibilityAccessibleFromSamePackage
#[test]
fn test_alias_with_private_visibility_accessible_from_same_package() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file("a/BUILD", &["exports_files(['af'])"]);
    t.scratch.file(
        "b/BUILD",
        &[r#"package(default_visibility = ["//visibility:private"])

alias(
    name = "al",
    actual = "//a:af",
)

filegroup(
    name = "ta",
    srcs = [":al"],
)
"#],
    );
    t.get_configured_target("//b:ta");
}

// Java: AliasTest.testAliasCycle
#[test]
fn test_alias_cycle() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &[r#"alias(
    name = "a",
    actual = ":b",
)

alias(
    name = "b",
    actual = ":c",
)

alias(
    name = "c",
    actual = ":a",
)

filegroup(
    name = "d",
    srcs = [":c"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//a:d");
    t.assert_contains_event("cycle in dependency graph");
}

// Java: AliasTest.testAliasedInvalidDependency
#[test]
fn test_aliased_invalid_dependency() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "a",
    deps = [":b"],
)

alias(
    name = "b",
    actual = ":c",
)

filegroup(name = "c")
"#],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//a:a");
    t.assert_contains_event("alias '//a:b' referring to filegroup rule '//a:c' is misplaced here");
}

/// `TestConstants.CONSTRAINTS_PACKAGE_ROOT`.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestConstants.java:173 TestConstants.CONSTRAINTS_PACKAGE_ROOT
const CONSTRAINTS_PACKAGE_ROOT: &str = "@platforms//";

// Java: src/test/java/com/google/devtools/build/lib/rules/AliasTest.java:206 AliasTest.testAspectPropagation
#[test]
fn test_aspect_propagation() {
    let mut t = BuildViewTestCase::new();
    write_config_transition_test_files(&mut t);
    t.scratch.file(
        "test/aspect.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def _impl(target, ctx):
    if not target[MyInfo]:
        fail("missing MyInfo")
    if target[MyInfo].config != ctx.configuration:
        fail("mismatched configs")
    return MyInfo(
        origin = "aspect",
        config = target[MyInfo].config,
    )

MyAspect = aspect(implementation = _impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[&format!(
            r#"alias(
    name = "simple_alias",
    actual = "//test/starlark:test",
)

alias(
    name = "selecting_alias",
    actual = select(
      {{"{}": ":simple_alias"}}
    ),
)
"#,
            format!("{CONSTRAINTS_PACKAGE_ROOT}cpu:x86_64")
        )],
    );

    // Set --platforms so we can test alias :selecting_alias that selects on the CPU.
    t.use_configuration(&[&format!("--platforms={PLATFORM_LABEL}")]);

    // 1. Query "actual" target to establish reference values to compare to below. Make some basic
    // assertions that tie aspect's config to underlying target.
    let analysis_result = t
        .update_targets(
            &["//test/starlark:test"],
            &["//test:aspect.bzl%MyAspect"],
            /* keep_going= */ true,
            /* loading_phase_threads= */ 1,
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(analysis_result.get_targets_to_build().len(), 1);
    assert_eq!(analysis_result.get_aspects_map().len(), 1);

    let actual_target = analysis_result.get_targets_to_build()[0].clone();
    let (actual_key, aspect) = analysis_result
        .get_aspects_map()
        .iter()
        .next()
        .map(|(k, v)| (k.clone(), v.clone()))
        .unwrap();
    assert_eq!(
        actual_key
            .get_base_configured_target_key()
            .get_configuration_key()
            .cloned(),
        actual_target.get_configuration_key()
    );
    assert_eq!(my_info_origin(&aspect), "aspect");
    let actual_config = my_info_config(&aspect);
    assert_eq!(
        actual_key
            .get_base_configured_target_key()
            .get_configuration_key()
            .expect("getConfigurationKey")
            .get_options()
            .checksum(),
        actual_config.checksum()
    );

    // 2. Query :simple_alias and assert that its aspect value is the same as above.
    let analysis_result = t
        .update_targets(
            &["//test:simple_alias"],
            &["//test:aspect.bzl%MyAspect"],
            /* keep_going= */ true,
            /* loading_phase_threads= */ 1,
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(analysis_result.get_targets_to_build().len(), 1);
    assert_eq!(analysis_result.get_aspects_map().len(), 1);

    let alias = analysis_result.get_targets_to_build()[0].clone();
    assert_same_configured_target(&alias.get_actual(), &actual_target);
    // Alias and actual must have different configs for this test to be meaningful
    assert_ne!(
        alias.get_configuration_key(),
        alias.get_actual().get_configuration_key()
    );
    let (aspect_key, aspect) = analysis_result
        .get_aspects_map()
        .iter()
        .next()
        .map(|(k, v)| (k.clone(), v.clone()))
        .unwrap();
    assert_eq!(
        aspect_key
            .get_base_configured_target_key()
            .get_configuration_key()
            .cloned(),
        alias.get_configuration_key()
    );

    assert_eq!(my_info_origin(&aspect), "aspect");
    // We should be seeing actual's config here
    assert!(*my_info_config(&aspect) == *actual_config);

    // 3. Do the same with :selecting_alias, which is an indirect alias through :simple_alias.
    // This alias also uses a (non-trivial) select to resolve its actual.
    let analysis_result = t
        .update_targets(
            &["//test:selecting_alias"],
            &["//test:aspect.bzl%MyAspect"],
            /* keep_going= */ true,
            /* loading_phase_threads= */ 1,
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(analysis_result.get_targets_to_build().len(), 1);
    assert_eq!(analysis_result.get_aspects_map().len(), 1);

    let indirect_alias = analysis_result.get_targets_to_build()[0].clone();
    assert_same_configured_target(&indirect_alias.get_actual(), &actual_target);
    assert_eq!(
        indirect_alias.get_configuration_key(),
        alias.get_configuration_key()
    );

    let aspect = analysis_result
        .get_aspects_map()
        .values()
        .next()
        .unwrap()
        .clone();
    assert_eq!(my_info_origin(&aspect), "aspect");
    assert!(*my_info_config(&aspect) == *actual_config);
}

/// `assertThat(a).isEqualTo(b)` for two configured targets.
/// PORT: Java compares the instances, of which the graph holds one per key; Blaze's
/// `ConfiguredTarget` has no equality, so the label and the configuration key are compared.
fn assert_same_configured_target(a: &ConfiguredTarget, b: &ConfiguredTarget) {
    assert_eq!(a.get_label(), b.get_label());
    assert_eq!(a.get_configuration_key(), b.get_configuration_key());
}

// Java: src/test/java/com/google/devtools/build/lib/rules/AliasTest.java:317 AliasTest.writeAllowlistFile
fn write_allowlist_file(t: &mut BuildViewTestCase) {
    t.scratch.overwrite_file(
        "tools/allowlists/function_transition_allowlist/BUILD",
        &[r#"package_group(
    name = "function_transition_allowlist",
    packages = [
        "//test/...",
    ],
)
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/AliasTest.java:330 AliasTest.getMyInfoFromTarget
fn get_my_info_from_target(configured_aspect: &AspectValue) -> OwnedFrozenValue {
    BuildViewTestCase::get_starlark_provider_of_aspect(
        configured_aspect,
        "//myinfo:myinfo.bzl",
        "MyInfo",
    )
    .expect("MyInfo")
}

/// `getMyInfoFromTarget(aspect).getValue("origin")`.
fn my_info_origin(configured_aspect: &AspectValue) -> String {
    let info = get_my_info_from_target(configured_aspect);
    let info = StarlarkInfo::from_value(info.value()).expect("ClassCastException: StructImpl");
    let origin = info.get_field("origin").expect("origin");
    origin
        .unpack_str()
        .expect("ClassCastException: String")
        .to_string()
}

/// `(BuildConfigurationValue) getMyInfoFromTarget(aspect).getValue("config")`.
fn my_info_config(configured_aspect: &AspectValue) -> Arc<BuildConfigurationValue> {
    let info = get_my_info_from_target(configured_aspect);
    let info = StarlarkInfo::from_value(info.value()).expect("ClassCastException: StructImpl");
    let config = info.get_field("config").expect("config");
    config
        .downcast_ref::<StarlarkConfiguration>()
        .expect("ClassCastException: BuildConfigurationValue")
        .0
        .clone()
}

// Java: src/test/java/com/google/devtools/build/lib/rules/AliasTest.java:338 AliasTest.setupMyInfo
fn setup_my_info(t: &mut BuildViewTestCase) {
    t.scratch
        .file("myinfo/myinfo.bzl", &["MyInfo = provider()"]);
    t.scratch.file("myinfo/BUILD", &[]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/AliasTest.java:343 AliasTest.writeConfigTransitionTestFiles
fn write_config_transition_test_files(t: &mut BuildViewTestCase) {
    write_allowlist_file(t);
    setup_my_info(t);
    BazelMockCcSupport.setup_cc_toolchain_config_for_cpu(&t.mock_tools_config, &["armeabi-v7a"]);
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def transition_func(settings, attr):
    return [
        {"//command_line_option:cpu": "k8"},
        {"//command_line_option:cpu": "armeabi-v7a"},
    ]

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = ["//command_line_option:cpu"],
)

def impl(ctx):
    print(ctx.label, ctx.configuration)
    return MyInfo(
        config = ctx.configuration,
        attr_deps = ctx.split_attr.deps,
        attr_dep = ctx.split_attr.dep,
    )

my_rule = rule(
    implementation = impl,
    attrs = {
        "deps": attr.label_list(cfg = my_transition),
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );

    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
    deps = [
        ":main1",
        ":main2",
    ],
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)

cc_binary(
    name = "main2",
    srcs = ["main2.c"],
)
"#],
    );
}

// Java: AliasTest.assertNoLicensesAttribute
#[test]
fn assert_no_licenses_attribute() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &[r#"filegroup(name = "a")

alias(
    name = "b",
    actual = ":a",
    licenses = ["unencumbered"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//a:b");
    t.assert_contains_event("no such attribute 'licenses' in 'alias' rule");
}

// Java: AliasTest.passesTargetTypeCheck
#[test]
fn passes_target_type_check() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "a",
    srcs = ["a.cc"],
    deps = [":b"],
)

alias(
    name = "b",
    actual = ":c",
)

cc_library(
    name = "c",
    srcs = ["c.cc"],
)
"#],
    );

    t.get_configured_target("//a:a");
}

// Java: AliasTest.packageGroupInAlias
#[test]
fn package_group_in_alias() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &[r#"package_group(
    name = "a",
    packages = ["//a"],
)

alias(
    name = "b",
    actual = ":a",
)

filegroup(
    name = "c",
    srcs = [":b"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//a:c");
    t.assert_contains_event(
        "in actual attribute of alias rule //a:b: package group '//a:a' is misplaced here",
    );
}

// Java: AliasTest.aliasedFile
#[test]
fn aliased_file() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &[r#"exports_files(["a"])

alias(
    name = "b",
    actual = "a",
)

filegroup(
    name = "c",
    srcs = [":b"],
)
"#],
    );
    let c = t.get_configured_target("//a:c").unwrap();
    assert_contains_exactly(
        &base_artifact_names(
            c.get_provider::<FileProvider>()
                .unwrap()
                .get_files_to_build()
                .to_list()
                .iter(),
        ),
        &["a"],
    );
}

// Java: AliasTest.aliasedConfigSetting
#[test]
fn aliased_config_setting() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &[r#"filegroup(
    name = "a",
    srcs = select({
        ":b": ["f1"],
        "//conditions:default": ["f2"],
    }),
)

alias(
    name = "b",
    actual = ":c",
)

config_setting(
    name = "c",
    values = {"define": "foo=bar"},
)
"#],
    );
    t.use_configuration(&["--define=foo=bar"]);
    t.get_configured_target("//a");
}

// Java: AliasTest.aliasedTestSuiteDep
#[test]
fn aliased_test_suite_dep() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &[
            "load('//test_defs:foo_test.bzl', 'foo_test')",
            "foo_test(name='a', srcs=['a.sh'])",
        ],
    );
    t.scratch.file(
        "b/BUILD",
        &[r#"alias(
    name = "b",
    testonly = 1,
    actual = "//a:a",
)

test_suite(
    name = "c",
    tests = [":b"],
)
"#],
    );
    let c = t.get_configured_target("//b:c").unwrap();
    let runfiles = c
        .get_provider::<RunfilesProvider>()
        .unwrap()
        .get_data_runfiles()
        .get_all_artifacts();
    assert!(
        base_artifact_names(runfiles.to_list().iter()).contains(&"a.sh".to_string()),
        "{:?}",
        base_artifact_names(runfiles.to_list().iter())
    );
}

// Java: AliasTest.testRedirectChasing
#[test]
fn test_redirect_chasing() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            &format!(
                "alias(name='cc', actual='{}')",
                crate::testing::analysis_mock::PLATFORM_LABEL
            ),
            "cc_library(name='a', srcs=['a.cc'])",
        ],
    );

    t.use_configuration(&["--platforms=//a:cc"]);
    t.get_configured_target("//a:a");
}

// Java: AliasTest.testNoActual
#[test]
fn test_no_actual() {
    let mut t = BuildViewTestCase::new();
    t.check_error(
        "a",
        "a",
        "missing value for mandatory attribute 'actual'",
        &["alias(name='a')"],
    );
}
