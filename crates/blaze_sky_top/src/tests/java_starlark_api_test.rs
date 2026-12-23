//! Port of `src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java`, on
//! the harness's mock `rules_java`.
//!
//! The Java class is parameterized over three target platforms (linux, darwin, windows; the
//! windows value is added because the mock is Bazel's); the parameter is read only by its
//! `useConfiguration` override. A test that does not call `useConfiguration` runs once here (the
//! three Java runs are the same). A test that calls it is one Rust test per value, named after
//! the Java method with the value's name as a suffix (`_linux`, `_darwin`, `_windows`). Bodies transcribed by
//! the converter of `docs/analysis-harness.md` (expectations character for character).

use blaze_actions::actions::action::{Action, CommandAction};
use blaze_actions::analysis::actions::spawn_action::SpawnAction;
use blaze_actions::analysis::starlark::starlark_file::artifact_from_value;
use blaze_actions::{ActionRef, Artifact};
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configuredtargets::target_value::StarlarkTarget;
use blaze_cmdline::Label;
use blaze_collect::NestedSet;
use blaze_rules::java::java_compile_action::JavaCompileAction;
use blaze_rules::java::java_header_compile_action::JavaHeaderCompileAction;
use blaze_rules::java::java_toolchain_provider::JavaToolchainProvider;
use blaze_starlark::depset::Depset;
use blaze_starlark::structs::StarlarkInfo;
use starlark::environment::Module;
use starlark::eval::Evaluator;
use starlark::values::list::ListRef;
use starlark::values::tuple::TupleRef;
use starlark::values::{FrozenValue, Heap, OwnedFrozenValue, Value};

use blaze_analysis::configuredtargets::get_legacy;
use blaze_analysis::info::downcast_info;
use blaze_analysis::test::instrumented_files_info::InstrumentedFilesInfo;
use blaze_packages::builtins::java_common::{JAVA_COMMON_METHODS, JAVA_COMMON_STRUCT_FIELDS};
use blaze_packages::starlark_defs::builtin_providers::INSTRUMENTED_FILES_INFO;

use crate::testing::cpp::{CcInfo, LibraryToLink};
use crate::testing::java::java_compile_action_test_helper;
use crate::testing::java::java_info::JavaInfoProvider;
use crate::testing::java::{
    JavaCompilationArgsProvider, JavaInfo, JavaInfoInternalProvider, JavaModuleFlagsProvider,
};
use crate::testing::java_test_util::{setup_platform, write_build_file_for_java_toolchain};
use crate::testing::{
    BuildViewTestCase, assert_contains_exactly, assert_contains_exactly_in_order,
    pretty_artifact_names,
};

/// `@Before setupMyInfo`.
// Java: JavaStarlarkApiTest.setupMyInfo
fn new_test() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
    t.scratch
        .file("myinfo/myinfo.bzl", &["MyInfo = provider()"]);
    t.scratch.file("myinfo/BUILD", &[]);
    t
}

/// `TestConstants.TOOLS_REPOSITORY` (`RepositoryName.BAZEL_TOOLS`, printed with its `@`).
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestConstants.java:119 TestConstants.TOOLS_REPOSITORY
const TOOLS_REPOSITORY: &str = "@bazel_tools";

// Java: src/test/java/com/google/devtools/build/lib/testutil/TestConstants.java:182 TestConstants.JAVA_TOOLCHAIN_TYPE
const JAVA_TOOLCHAIN_TYPE: &str = "@@bazel_tools//tools/jdk:toolchain_type";

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:59 JavaStarlarkApiTest.PLATFORMS_PACKAGE_PATH
const PLATFORMS_PACKAGE_PATH: &str = "my/java/platforms";

/// One value of the class's `@TestParameters` (`platform`, `os`, `cpu`).
struct TargetPlatform {
    platform: &'static str,
    os: &'static str,
    cpu: &'static str,
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1938 JavaStarlarkApiTest.PlatformsParametersProvider.provideValues
const LINUX: TargetPlatform = TargetPlatform {
    platform: "linux-x86_64",
    os: "linux",
    cpu: "x86_64",
};
const DARWIN: TargetPlatform = TargetPlatform {
    platform: "darwin-x86_64",
    os: "macos",
    cpu: "x86_64",
};
/// Added because `AnalysisMock.get().isThisBazel()`.
const WINDOWS: TargetPlatform = TargetPlatform {
    platform: "windows-x86_64",
    os: "windows",
    cpu: "x86_64",
};

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:72 JavaStarlarkApiTest.setupTargetPlatform
fn setup_target_platform(t: &BuildViewTestCase, target: &TargetPlatform) {
    setup_platform(
        &t.mock_tools_config,
        &t.scratch,
        PLATFORMS_PACKAGE_PATH,
        target.platform,
        target.os,
        target.cpu,
    );
}

/// The class's `useConfiguration` override: the target platform as `--platforms` and
/// `--extra_execution_platforms` after the given flags.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:91 JavaStarlarkApiTest.useConfiguration
fn use_configuration(t: &mut BuildViewTestCase, target: &TargetPlatform, args: &[&str]) {
    // Must actually define the platform before using it in a flag.
    setup_target_platform(t, target);
    let platforms = format!("--platforms=//{PLATFORMS_PACKAGE_PATH}:{}", target.platform);
    let extra_execution_platforms = format!(
        "--extra_execution_platforms=//{PLATFORMS_PACKAGE_PATH}:{}",
        target.platform
    );
    let mut all: Vec<&str> = args.to_vec();
    all.push(&platforms);
    all.push(&extra_execution_platforms);
    t.use_configuration(&all);
}

/// One Rust test per value of the class's `@TestParameters`, each running `body`.
macro_rules! for_each_platform {
    ($body:ident => $linux:ident, $darwin:ident, $windows:ident) => {
        #[test]
        fn $linux() {
            $body(&LINUX);
        }
        #[test]
        fn $darwin() {
            $body(&DARWIN);
        }
        #[test]
        fn $windows() {
            $body(&WINDOWS);
        }
    };
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1645 JavaStarlarkApiTest.getInstrumentedFilesProvider
fn get_instrumented_files_provider(t: &mut BuildViewTestCase, label: &str) -> OwnedFrozenValue {
    t.get_configured_target(label)
        .unwrap_or_else(|| panic!("NullPointerException: {label}"))
        .get(&INSTRUMENTED_FILES_INFO.key())
        .unwrap_or_else(|| panic!("NullPointerException: no InstrumentedFilesInfo on {label}"))
}

/// `myInfo.getValue(name, Artifact.class)`.
fn as_artifact(v: Value<'_>) -> Artifact {
    artifact_from_value(v)
        .unwrap_or_else(|| panic!("EvalException: {} is not a File", v.get_type()))
}

/// `getMyInfoFromTarget(configuredTarget)`: the `//myinfo:myinfo.bzl` `MyInfo` of the target
/// (`null` in Java when absent; the caller's `getValue` then throws).
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:104 JavaStarlarkApiTest.getMyInfoFromTarget
fn get_my_info_from_target(configured_target: &ConfiguredTarget) -> OwnedFrozenValue {
    BuildViewTestCase::get_starlark_provider(configured_target, "//myinfo:myinfo.bzl", "MyInfo")
        .expect("NullPointerException: no MyInfo")
}

/// `(StructImpl) configuredTarget.get(new StarlarkProvider.Key(keyForBuild(
/// Label.parseCanonical("//foo:rule.bzl")), "result"))`.
fn result_info(configured_target: &ConfiguredTarget) -> OwnedFrozenValue {
    BuildViewTestCase::get_starlark_provider(configured_target, "//foo:rule.bzl", "result")
        .expect("NullPointerException: no result")
}

/// `info.getValue(name)`, given to `f`.
fn with_field<R>(
    info: &OwnedFrozenValue,
    name: &str,
    f: impl for<'v> FnOnce(Value<'v>, Heap<'v>) -> R,
) -> R {
    Heap::temp(|heap| {
        // SAFETY: the value is used only while `info` (which keeps its frozen heap alive) lives.
        let value = unsafe { info.unchecked_frozen_value() }.to_value();
        let field = value
            .get_attr(name, heap)
            .unwrap_or_else(|e| panic!("{e}"))
            .unwrap_or_else(|| panic!("NullPointerException: no field {name}"));
        f(field, heap)
    })
}

/// `value`, given to `f`.
fn with_value<R>(value: &OwnedFrozenValue, f: impl for<'v> FnOnce(Value<'v>) -> R) -> R {
    // SAFETY: the value is used only while `value` (which keeps its frozen heap alive) lives.
    f(unsafe { value.unchecked_frozen_value() }.to_value())
}

/// `(Sequence<StarlarkInfo>) info.getValue(name)`: its elements, each sharing `info`'s frozen
/// heap.
fn sequence_field_elements(info: &OwnedFrozenValue, name: &str) -> Vec<OwnedFrozenValue> {
    let elements: Vec<FrozenValue> = with_field(info, name, |v, _| {
        let elements: Vec<Value<'_>> = if let Some(list) = ListRef::from_value(v) {
            list.iter().collect()
        } else if let Some(tuple) = TupleRef::from_value(v) {
            tuple.iter().collect()
        } else {
            panic!("ClassCastException: {} is not a Sequence", v.get_type())
        };
        elements
            .into_iter()
            .map(|e| {
                e.unpack_frozen()
                    .expect("an element of a frozen provider's list is frozen")
            })
            .collect()
    });
    elements.into_iter().map(|e| info.map(|_| e)).collect()
}

/// `(String) value`.
fn as_string(v: Value<'_>) -> String {
    v.unpack_str()
        .unwrap_or_else(|| panic!("ClassCastException: {} is not a String", v.get_type()))
        .to_owned()
}

/// `(Sequence<String>) value`, read by `String.join` (which casts each element).
fn as_string_sequence(v: Value<'_>) -> Vec<String> {
    let elements: Vec<Value<'_>> = if let Some(list) = ListRef::from_value(v) {
        list.iter().collect()
    } else if let Some(tuple) = TupleRef::from_value(v) {
        tuple.iter().collect()
    } else {
        panic!("ClassCastException: {} is not a Sequence", v.get_type())
    };
    elements.into_iter().map(as_string).collect()
}

/// `Depset.cast(value, String.class, what).toList()`.
fn depset_cast_string(v: Value<'_>, what: &str) -> Vec<String> {
    Depset::from_value(v)
        .unwrap_or_else(|| {
            panic!(
                "EvalException: for {what}, got {}, want a depset of string",
                v.get_type()
            )
        })
        .to_list()
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .map(as_string)
        .collect()
}

/// A Starlark `Target` value as the configured target (the Java cast to `ConfiguredTarget`).
fn as_configured_target(v: Value<'_>) -> ConfiguredTarget {
    StarlarkTarget::configured_target_of(v)
        .unwrap_or_else(|| panic!("ClassCastException: {} is not a Target", v.get_type()))
        .clone()
}

/// `JavaToolchainProvider.from(target).getToolchainLabel()`.
fn java_toolchain_label_of(target: &ConfiguredTarget) -> Label {
    Module::with_temp_heap(|module| {
        let eval = Evaluator::new(&module);
        JavaToolchainProvider::from_provider_collection(target, &eval)
            .expect("NullPointerException: JavaToolchainProvider.from returned null")
            .get_toolchain_label()
            .unwrap_or_else(|e| panic!("{e}"))
    })
}

/// `(JavaCompileAction) action`.
fn as_java_compile_action(action: &ActionRef) -> &JavaCompileAction {
    action
        .as_any()
        .downcast_ref::<JavaCompileAction>()
        .expect("ClassCastException: not a JavaCompileAction")
}

/// `(SpawnAction) action`, read through the action's own (virtual) methods. Java's subclasses of
/// `SpawnAction` are Rust types that wrap one: `JavaHeaderCompileAction` (Java: `extends
/// SpawnAction`, JavaHeaderCompileAction.java:76), whose `getArguments` reads its own overrides.
fn as_spawn_action_command(action: &ActionRef) -> &dyn CommandAction {
    if let Some(header) = action.as_any().downcast_ref::<JavaHeaderCompileAction>() {
        return header;
    }
    as_spawn_action(action)
}

/// `(SpawnAction) action`.
fn as_spawn_action(action: &ActionRef) -> &SpawnAction {
    action
        .as_any()
        .downcast_ref::<SpawnAction>()
        .expect("ClassCastException: not a SpawnAction")
}

/// Truth `assertThat(actual).containsAtLeast(expected...).inOrder()`: every expected element is
/// in `actual`, and they appear there in the given order (other elements may come between).
fn assert_contains_at_least_in_order(actual: &[String], expected: &[&str]) {
    for e in expected {
        assert!(
            actual.iter().any(|a| a == e),
            "missing {e:?}; expected at least {expected:?}; got {actual:?}"
        );
    }
    let mut rest = actual.iter();
    for e in expected {
        assert!(
            rest.any(|a| a == e),
            "required elements were all found, but order was wrong; expected order {expected:?}; got {actual:?}"
        );
    }
}

/// `getConfiguredTarget(label)`, dereferenced by the caller (a `null` target throws there).
fn get_target(t: &mut BuildViewTestCase, label: &str) -> ConfiguredTarget {
    t.get_configured_target(label)
        .unwrap_or_else(|| panic!("NullPointerException: no configured target {label}"))
}

/// `JavaInfo.getJavaInfo(target)`, dereferenced by the caller.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:185 JavaInfo.getJavaInfo
fn get_java_info(target: &ConfiguredTarget) -> JavaInfo {
    JavaInfo::get_java_info(target)
        .unwrap_or_else(|e| panic!("{}", e.to_java_string()))
        .expect("NullPointerException: JavaInfo.getJavaInfo returned null")
}

/// `JavaInfo.getProvider(P.class, target)`, dereferenced by the caller.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:176 JavaInfo.getProvider
fn get_java_provider<P: JavaInfoInternalProvider>(target: &ConfiguredTarget) -> P {
    JavaInfo::get_provider_of::<P>(target)
        .unwrap_or_else(|e| panic!("{}", e.to_java_string()))
        .expect("NullPointerException: JavaInfo.getProvider returned null")
}

/// `(StructImpl) configuredTarget.get(PROVIDER.getKey())`.
fn java_info_struct(configured_target: &ConfiguredTarget) -> OwnedFrozenValue {
    let info = configured_target
        .get(&JavaInfoProvider::Provider.get_key())
        .expect("NullPointerException: no JavaInfo under JavaInfo.PROVIDER's key");
    with_value(&info, |v| {
        assert!(
            StarlarkInfo::from_value(v).is_some(),
            "ClassCastException: {} is not a StructImpl",
            v.get_type()
        )
    });
    info
}

/// `Depset.cast(info.getValue(name), StarlarkInfo.class, what).toList()`: the elements, each
/// sharing `info`'s frozen heap.
fn depset_cast_starlark_info(
    info: &OwnedFrozenValue,
    name: &str,
    what: &str,
) -> Vec<OwnedFrozenValue> {
    let elements: Vec<FrozenValue> = with_field(info, name, |v, _| {
        let depset = Depset::from_value(v).unwrap_or_else(|| {
            panic!(
                "EvalException: Depset.cast({what}, StarlarkInfo.class): {} is not a depset",
                v.get_type()
            )
        });
        depset
            .to_list()
            .unwrap_or_else(|e| panic!("{e}"))
            .into_iter()
            .map(|e| {
                assert!(
                    StarlarkInfo::from_value(e).is_some(),
                    "TypeException: Depset.cast({what}, StarlarkInfo.class): element of type {}",
                    e.get_type()
                );
                e.unpack_frozen()
                    .expect("an element of a frozen provider's depset is frozen")
            })
            .collect()
    });
    elements.into_iter().map(|e| info.map(|_| e)).collect()
}

/// `nativeLibraries.toList().stream().map(lib -> lib.getStaticLibrary().prettyPrint())`.
fn static_library_pretty_names(native_libraries: &NestedSet<LibraryToLink>) -> Vec<String> {
    native_libraries
        .to_list()
        .iter()
        .map(|lib| {
            lib.get_static_library()
                .expect("NullPointerException: getStaticLibrary() is null")
                .pretty_print()
        })
        .collect()
}

/// `artifactFilesNames(artifacts)`: each artifact's file name.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:115 JavaStarlarkApiTest.artifactFilesNames
fn artifact_files_names<'a>(artifacts: impl IntoIterator<Item = &'a Artifact>) -> Vec<String> {
    artifacts
        .into_iter()
        .map(|a| a.get_filename().to_owned())
        .collect()
}

// Java: JavaStarlarkApiTest.testCompileWithDisablingCompileJarIsPrivateApi
#[test]
fn test_compile_with_disabling_compile_jar_is_private_api() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file("foo/custom_rule.bzl", &["load('@rules_java//java:defs.bzl', 'java_common')", "def _impl(ctx):", "  java_common.compile(", "    ctx,", "    output = ctx.actions.declare_file('output.jar'),", "    java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],", "    enable_compile_jar_action = False,", "  )", "  return []", "java_custom_library = rule(", "  implementation = _impl,", "  attrs = {", "    'srcs': attr.label_list(),", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java']", ")"]);
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(name = "custom")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//foo:custom");
    t.assert_contains_event("got unexpected keyword argument: enable_compile_jar_action");
}

// Java: JavaStarlarkApiTest.testCompileWithClasspathResourcesIsPrivateApi
#[test]
fn test_compile_with_classpath_resources_is_private_api() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch
        .file("foo/resource.txt", &["Totally real resource content"]);
    t.scratch.file("foo/custom_rule.bzl", &["load('@rules_java//java:defs.bzl', 'java_common')", "def _impl(ctx):", "  java_common.compile(", "    ctx,", "    output = ctx.actions.declare_file('output.jar'),", "    classpath_resources = ctx.files.classpath_resources,", "    java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],", "  )", "  return []", "java_custom_library = rule(", "  implementation = _impl,", "  attrs = {", "    'srcs': attr.label_list(),", "    'classpath_resources': attr.label_list(allow_files = True),", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java']", ")"]);
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(
    name = "custom",
    classpath_resources = ["resource.txt"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//foo:custom");
    t.assert_contains_event("got unexpected keyword argument: classpath_resources");
}

// Java: JavaStarlarkApiTest.testInjectingRuleKindIsPrivateApi
#[test]
fn test_injecting_rule_kind_is_private_api() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file("foo/custom_rule.bzl", &["load('@rules_java//java:defs.bzl', 'java_common')", "def _impl(ctx):", "  java_common.compile(", "    ctx,", "    output = ctx.actions.declare_file('output.jar'),", "    java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],", "    injecting_rule_kind = 'example_rule_kind',", "  )", "  return []", "java_custom_library = rule(", "  implementation = _impl,", "  attrs = {", "    'srcs': attr.label_list(),", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java']", ")"]);
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(name = "custom")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//foo:custom");
    t.assert_contains_event("got unexpected keyword argument: injecting_rule_kind");
}

// Java: JavaStarlarkApiTest.testEnableJSpecifyIsPrivateApi
#[test]
fn test_enable_j_specify_is_private_api() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file("foo/custom_rule.bzl", &["load('@rules_java//java:defs.bzl', 'java_common')", "def _impl(ctx):", "  java_common.compile(", "    ctx,", "    output = ctx.actions.declare_file('output.jar'),", "    java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],", "    enable_jspecify = False,", "  )", "  return []", "java_custom_library = rule(", "  implementation = _impl,", "  attrs = {", "    'srcs': attr.label_list(),", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java']", ")"]);
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(name = "custom")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//foo:custom");
    t.assert_contains_event("got unexpected keyword argument: enable_jspecify");
}

// Java: JavaStarlarkApiTest.testMergeJavaOutputsIsPrivateApi
#[test]
fn test_merge_java_outputs_is_private_api() {
    let mut t = new_test();
    t.scratch.file(
        "foo/custom_rule.bzl",
        &[
            r#"load("@rules_java//java:defs.bzl", "java_common", "JavaInfo")
def _impl(ctx):
    output_jar = ctx.actions.declare_file("lib.jar")
    java_info = JavaInfo(output_jar = output_jar, compile_jar = None)
    java_common.merge(
        [java_info],
        merge_java_outputs = False,
    )
    return []

java_custom_library = rule(
    implementation = _impl,
    fragments = ["java"],
)
"#,
        ],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(name = "custom")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//foo:custom");
    t.assert_contains_event("got unexpected keyword argument: merge_java_outputs");
}

// Java: JavaStarlarkApiTest.testMergeSourceJarsIsPrivateApi
#[test]
fn test_merge_source_jars_is_private_api() {
    let mut t = new_test();
    t.scratch.file(
        "foo/custom_rule.bzl",
        &[
            r#"load("@rules_java//java:defs.bzl", "java_common", "JavaInfo")
def _impl(ctx):
    output_jar = ctx.actions.declare_file("lib.jar")
    java_info = JavaInfo(output_jar = output_jar, compile_jar = None)
    java_common.merge(
        [java_info],
        merge_source_jars = False,
    )
    return []

java_custom_library = rule(
    implementation = _impl,
    fragments = ["java"],
)
"#,
        ],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(name = "custom")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//foo:custom");
    t.assert_contains_event("got unexpected keyword argument: merge_source_jars");
}

// Java: JavaStarlarkApiTest.testCompileIncludeCompilationInfoIsPrivateApi
#[test]
fn test_compile_include_compilation_info_is_private_api() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file("foo/custom_rule.bzl", &["load('@rules_java//java:defs.bzl', 'java_common')", "def _impl(ctx):", "  java_common.compile(", "    ctx,", "    output = ctx.actions.declare_file('output.jar'),", "    java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],", "    include_compilation_info = False,", "  )", "  return []", "java_custom_library = rule(", "  implementation = _impl,", "  attrs = {", "    'srcs': attr.label_list(),", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java']", ")"]);
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(name = "custom")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//foo:custom");
    t.assert_contains_event("got unexpected keyword argument: include_compilation_info");
}

// Java: JavaStarlarkApiTest.testCompileWithResourceJarsIsPrivateApi
#[test]
fn test_compile_with_resource_jars_is_private_api() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file("foo/custom_rule.bzl", &["load('@rules_java//java:defs.bzl', 'java_common')", "def _impl(ctx):", "  java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo]", "  java_common.compile(", "    ctx,", "    output = ctx.actions.declare_file('output.jar'),", "    java_toolchain = java_toolchain,", "    resource_jars = ['foo.jar'],", "  )", "  return []", "java_custom_library = rule(", "  implementation = _impl,", "  attrs = {", "    'srcs': attr.label_list(),", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java']", ")"]);
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(name = "custom")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//foo:custom");
    t.assert_contains_event("got unexpected keyword argument: resource_jars");
}

// Java: JavaStarlarkApiTest.testRunIjarWithOutputParameterIsPrivateApi
#[test]
fn test_run_ijar_with_output_parameter_is_private_api() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file("foo/custom_rule.bzl", &["load('@rules_java//java:defs.bzl', 'java_common')", "def _impl(ctx):", "  java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo]", "  java_common.run_ijar(", "    ctx.actions,", "    jar = ctx.actions.declare_file('input.jar'),", "    output = ctx.actions.declare_file('output.jar'),", "    java_toolchain = java_toolchain,", "  )", "  return []", "java_custom_library = rule(", "  implementation = _impl,", "  attrs = {", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java']", ")"]);
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(name = "custom")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//foo:custom");
    t.assert_contains_event("got unexpected keyword argument: output");
}

/// The body of `testNoArgsPrivateAPIsAreIndeedPrivate(module, api)`: calling `module.api()` from a
/// rule outside the builtins fails with the private-API error.
fn check_no_args_private_apis_are_indeed_private(module: &str, api: &str) {
    let mut t = new_test();
    t.set_build_language_options(&["--experimental_builtins_injection_override=+java_import"]);
    write_build_file_for_java_toolchain(&t.scratch);
    let toolchain_line = format!("  java_toolchain = ctx.toolchains['{JAVA_TOOLCHAIN_TYPE}'].java");
    let call_line = format!("  {module}.{api}()");
    let toolchains_line = format!("  toolchains = ['{JAVA_TOOLCHAIN_TYPE}'],");
    t.scratch.file(
        "foo/custom_rule.bzl",
        &[
            "def _impl(ctx):",
            "  java_config = ctx.fragments.java",
            &toolchain_line,
            &call_line,
            "  return []",
            "java_custom_library = rule(",
            "  implementation = _impl,",
            &toolchains_line,
            "  fragments = ['java']",
            ")",
        ],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(name = "custom")
"#],
    );
    t.remove_fail_fast_handler();

    t.get_configured_target("//foo:custom");

    t.assert_contains_event(&format!(
        "Error in {api}: file '//foo:custom_rule.bzl' cannot use private API"
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1817 JavaStarlarkApiTest.testNoArgsPrivateAPIsAreIndeedPrivate
#[test]
fn test_no_args_private_apis_are_indeed_private_use_ijars() {
    check_no_args_private_apis_are_indeed_private("java_config", "use_ijars");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1817 JavaStarlarkApiTest.testNoArgsPrivateAPIsAreIndeedPrivate
#[test]
fn test_no_args_private_apis_are_indeed_private_disallow_java_import_exports() {
    check_no_args_private_apis_are_indeed_private("java_config", "disallow_java_import_exports");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1817 JavaStarlarkApiTest.testNoArgsPrivateAPIsAreIndeedPrivate
#[test]
fn test_no_args_private_apis_are_indeed_private_enforce_explicit_java_test_deps() {
    check_no_args_private_apis_are_indeed_private("java_config", "enforce_explicit_java_test_deps");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1817 JavaStarlarkApiTest.testNoArgsPrivateAPIsAreIndeedPrivate
#[test]
fn test_no_args_private_apis_are_indeed_private_use_header_compilation() {
    check_no_args_private_apis_are_indeed_private("java_config", "use_header_compilation");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1817 JavaStarlarkApiTest.testNoArgsPrivateAPIsAreIndeedPrivate
#[test]
fn test_no_args_private_apis_are_indeed_private_generate_java_deps() {
    check_no_args_private_apis_are_indeed_private("java_config", "generate_java_deps");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1817 JavaStarlarkApiTest.testNoArgsPrivateAPIsAreIndeedPrivate
#[test]
fn test_no_args_private_apis_are_indeed_private_reduce_java_classpath() {
    check_no_args_private_apis_are_indeed_private("java_config", "reduce_java_classpath");
}

/// The body of `testJavaCommonPrivateApis_areNotVisibleToPublicStarlark(api)`: the api is declared
/// on `java_common` (so the test fails when it is deleted), and a rule outside the builtins does not
/// see it.
fn check_java_common_private_apis_are_not_visible_to_public_starlark(api: &str) {
    // The api is one of the `@StarlarkMethod` names of `JavaCommonApi`.
    let declared = JAVA_COMMON_STRUCT_FIELDS
        .iter()
        .chain(JAVA_COMMON_METHODS.iter())
        .any(|name| *name == api);
    assert!(
        declared,
        "IllegalArgumentException: API not declared on java_common: {api}"
    );
    let mut t = new_test();
    let call_line = format!("  java_common.{api}()");
    t.scratch.file(
        "foo/custom_rule.bzl",
        &[
            "load('@rules_java//java:defs.bzl', 'java_common')",
            "def _impl(ctx):",
            &call_line,
            "  return []",
            "custom_rule = rule(implementation = _impl)",
        ],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_rule.bzl", "custom_rule")

custom_rule(name = "custom")
"#],
    );
    t.remove_fail_fast_handler();

    t.get_configured_target("//foo:custom");

    t.assert_contains_event(&format!("no field or method '{api}'"));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1859 JavaStarlarkApiTest.testJavaCommonPrivateApis_areNotVisibleToPublicStarlark
#[test]
fn test_java_common_private_apis_are_not_visible_to_public_starlark_create_header_compilation_action()
 {
    check_java_common_private_apis_are_not_visible_to_public_starlark(
        "create_header_compilation_action",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1859 JavaStarlarkApiTest.testJavaCommonPrivateApis_areNotVisibleToPublicStarlark
#[test]
fn test_java_common_private_apis_are_not_visible_to_public_starlark_create_compilation_action() {
    check_java_common_private_apis_are_not_visible_to_public_starlark("create_compilation_action");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1859 JavaStarlarkApiTest.testJavaCommonPrivateApis_areNotVisibleToPublicStarlark
#[test]
fn test_java_common_private_apis_are_not_visible_to_public_starlark_target_kind() {
    check_java_common_private_apis_are_not_visible_to_public_starlark("target_kind");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1859 JavaStarlarkApiTest.testJavaCommonPrivateApis_areNotVisibleToPublicStarlark
#[test]
fn test_java_common_private_apis_are_not_visible_to_public_starlark_collect_native_deps_dirs() {
    check_java_common_private_apis_are_not_visible_to_public_starlark("collect_native_deps_dirs");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1859 JavaStarlarkApiTest.testJavaCommonPrivateApis_areNotVisibleToPublicStarlark
#[test]
fn test_java_common_private_apis_are_not_visible_to_public_starlark_get_runtime_classpath_for_archive()
 {
    check_java_common_private_apis_are_not_visible_to_public_starlark(
        "get_runtime_classpath_for_archive",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1859 JavaStarlarkApiTest.testJavaCommonPrivateApis_areNotVisibleToPublicStarlark
#[test]
fn test_java_common_private_apis_are_not_visible_to_public_starlark_check_provider_instances() {
    check_java_common_private_apis_are_not_visible_to_public_starlark("check_provider_instances");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1859 JavaStarlarkApiTest.testJavaCommonPrivateApis_areNotVisibleToPublicStarlark
#[test]
fn test_java_common_private_apis_are_not_visible_to_public_starlark_google_legacy_api_enabled() {
    check_java_common_private_apis_are_not_visible_to_public_starlark("_google_legacy_api_enabled");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1859 JavaStarlarkApiTest.testJavaCommonPrivateApis_areNotVisibleToPublicStarlark
#[test]
fn test_java_common_private_apis_are_not_visible_to_public_starlark_check_java_toolchain_is_declared_on_rule()
 {
    check_java_common_private_apis_are_not_visible_to_public_starlark(
        "_check_java_toolchain_is_declared_on_rule",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1859 JavaStarlarkApiTest.testJavaCommonPrivateApis_areNotVisibleToPublicStarlark
#[test]
fn test_java_common_private_apis_are_not_visible_to_public_starlark_tokenize_javacopts() {
    check_java_common_private_apis_are_not_visible_to_public_starlark("tokenize_javacopts");
}

// Java: JavaStarlarkApiTest.testProviderValidationPrintsProviderName
#[test]
fn test_provider_validation_prints_provider_name() {
    let mut t = new_test();
    t.scratch.file(
        "foo/rule.bzl",
        &[
            r#"load("@rules_java//java/common:java_info.bzl", "JavaInfo")
load("@rules_cc//cc/common:cc_info.bzl", "CcInfo")

def _impl(ctx):
    cc_info = ctx.attr.dep[CcInfo]
    JavaInfo(output_jar = None, compile_jar = None, deps = [cc_info])
    return []

myrule = rule(
    implementation = _impl,
    attrs = {"dep": attr.label()},
    fragments = [],
)
"#,
        ],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
load(":rule.bzl", "myrule")

cc_library(name = "cc_lib")

myrule(
    name = "myrule",
    dep = ":cc_lib",
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//foo:myrule");
    t.assert_contains_event("got element of type CcInfo, want JavaInfo");
}

// Java: JavaStarlarkApiTest.javaInfoConstructorWithNeverlink
#[test]
fn java_info_constructor_with_neverlink() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file(
        "java/test/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(name = "somedep")
"#],
    );
    t.scratch.file(
        "java/test/custom_rule.bzl",
        &[r#"load("@rules_java//java:defs.bzl", "JavaInfo")
def _impl(ctx):
    output_jar = ctx.actions.declare_file("lib" + ctx.label.name + ".jar")
    ctx.actions.write(output_jar, "")
    java_info = JavaInfo(
        output_jar = output_jar,
        compile_jar = None,
        neverlink = True,
    )
    return [
        java_info,
    ]

java_custom_library = rule(
    implementation = _impl,
    fragments = ["java"],
    provides = [JavaInfo],
)
"#],
    );

    let target = get_target(&mut t, "//java/test:somedep");

    let java_info = get_java_info(&target);
    assert!(java_info.is_neverlink());
}

// Java: JavaStarlarkApiTest.javaCommonMergeWithNeverlink
#[test]
fn java_common_merge_with_neverlink() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file(
        "java/test/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(name = "somedep")
"#],
    );
    t.scratch.file(
        "java/test/custom_rule.bzl",
        &[
            r#"load("@rules_java//java:defs.bzl", "JavaInfo", "java_common")
def _impl(ctx):
    output_jar = ctx.actions.declare_file("lib" + ctx.label.name + ".jar")
    ctx.actions.write(output_jar, "")
    java_info_with_neverlink = JavaInfo(
        output_jar = output_jar,
        compile_jar = None,
        neverlink = True,
    )
    java_info_without_neverlink = JavaInfo(
        output_jar = output_jar,
        compile_jar = None,
    )
    java_info = java_common.merge([java_info_with_neverlink, java_info_without_neverlink])
    return [
        java_info,
    ]

java_custom_library = rule(
    implementation = _impl,
    fragments = ["java"],
    provides = [JavaInfo],
)
"#,
        ],
    );

    let target = get_target(&mut t, "//java/test:somedep");

    let java_info = get_java_info(&target);
    assert!(java_info.is_neverlink());
}

// Java: JavaStarlarkApiTest.javaCommonCompileWithNeverlink
#[test]
fn java_common_compile_with_neverlink() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file(
        "java/test/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(
    name = "somedep",
    srcs = ["Dependency.java"],
)
"#],
    );
    t.scratch.file("java/test/custom_rule.bzl", &["load('@rules_java//java:defs.bzl', 'java_common', 'JavaInfo')", "def _impl(ctx):", "  output_jar = ctx.actions.declare_file('lib' + ctx.label.name + '.jar')", "  java_info = java_common.compile(", "    ctx,", "    source_files = ctx.files.srcs,", "    output = output_jar,", "    java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],", "    neverlink = True,", "  )", "  return [", "      java_info", "  ]", "java_custom_library = rule(", "  implementation = _impl,", "  attrs = {", "    'srcs': attr.label_list(allow_files=['.java']),", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java'],", "  provides = [JavaInfo],", ")"]);

    let target = get_target(&mut t, "//java/test:somedep");

    let java_info = get_java_info(&target);
    assert!(java_info.is_neverlink());
}

// Java: JavaStarlarkApiTest.javaCommonCompile_nativeLibrariesPropagate
#[test]
fn java_common_compile_native_libraries_propagate() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file(
        "java/test/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
load("@rules_java//java:defs.bzl", "java_library")
load(":custom_rule.bzl", "java_custom_library")

java_custom_library(
    name = "custom",
    srcs = ["A.java"],
    exports = [":lib_exports"],
    runtime_deps = [":lib_runtime_deps"],
    deps = [":lib_deps"],
)

java_library(
    name = "lib_deps",
    srcs = ["B.java"],
    deps = [":native_deps1.so"],
)

cc_library(
    name = "native_deps1.so",
    srcs = ["a.cc"],
)

java_library(
    name = "lib_runtime_deps",
    srcs = ["C.java"],
    deps = [":native_rdeps1.so"],
)

cc_library(
    name = "native_rdeps1.so",
    srcs = ["c.cc"],
)

java_library(
    name = "lib_exports",
    srcs = ["D.java"],
    deps = [":native_exports1.so"],
)

cc_library(
    name = "native_exports1.so",
    srcs = ["e.cc"],
)
"#],
    );
    t.scratch.file("java/test/custom_rule.bzl", &["load('@rules_java//java:defs.bzl', 'java_common', 'JavaInfo')", "def _impl(ctx):", "  output_jar = ctx.actions.declare_file('lib' + ctx.label.name + '.jar')", "  compilation_provider = java_common.compile(", "    ctx,", "    source_files = ctx.files.srcs,", "    output = output_jar,", "    deps = [dep[JavaInfo] for dep in ctx.attr.deps if JavaInfo in dep],", "    runtime_deps = [dep[JavaInfo] for dep in ctx.attr.runtime_deps if JavaInfo in dep],", "    exports = [dep[JavaInfo] for dep in ctx.attr.exports if JavaInfo in dep],", "    java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],", "  )", "  return [", "      compilation_provider", "  ]", "java_custom_library = rule(", "  implementation = _impl,", "  outputs = {", "    'my_output': 'lib%{name}.jar'", "  },", "  attrs = {", "    'srcs': attr.label_list(allow_files=True),", "    'deps': attr.label_list(),", "    'runtime_deps': attr.label_list(),", "    'exports': attr.label_list(),", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java']", ")"]);

    let configured_target = get_target(&mut t, "//java/test:custom");

    let info = java_info_struct(&configured_target);
    let native_libraries = LibraryToLink::wrap_set(depset_cast_starlark_info(
        &info,
        "transitive_native_libraries",
        "transitive_native_libraries",
    ));
    assert_contains_exactly_in_order(
        &static_library_pretty_names(&native_libraries),
        &[
            "java/test/libnative_rdeps1.so.a",
            "java/test/libnative_exports1.so.a",
            "java/test/libnative_deps1.so.a",
        ],
    );
}

// Java: JavaStarlarkApiTest.javaCommonCompile_directNativeLibraries
#[test]
fn java_common_compile_direct_native_libraries() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file(
        "java/test/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
load(":custom_rule.bzl", "java_custom_library")

java_custom_library(
    name = "custom",
    srcs = ["A.java"],
    ccdeps = [":native.so"],
)

cc_library(
    name = "native.so",
    srcs = ["a.cc"],
)
"#],
    );
    t.scratch.file("java/test/custom_rule.bzl", &["load('@rules_java//java:defs.bzl', 'java_common')", "load('@rules_cc//cc/common:cc_info.bzl', 'CcInfo')", "def _impl(ctx):", "  output_jar = ctx.actions.declare_file('lib' + ctx.label.name + '.jar')", "  compilation_provider = java_common.compile(", "    ctx,", "    source_files = ctx.files.srcs,", "    output = output_jar,", "    native_libraries = [dep[CcInfo] for dep in ctx.attr.ccdeps if CcInfo in dep],", "    java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],", "  )", "  return [", "      compilation_provider", "  ]", "java_custom_library = rule(", "  implementation = _impl,", "  outputs = {", "    'my_output': 'lib%{name}.jar'", "  },", "  attrs = {", "    'srcs': attr.label_list(allow_files=True),", "    'ccdeps': attr.label_list(),", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java']", ")"]);

    let configured_target = get_target(&mut t, "//java/test:custom");

    let info = java_info_struct(&configured_target);
    let native_libraries = LibraryToLink::wrap_set(depset_cast_starlark_info(
        &info,
        "transitive_native_libraries",
        "transitive_native_libraries",
    ));
    assert_contains_exactly_in_order(
        &static_library_pretty_names(&native_libraries),
        &["java/test/libnative.so.a"],
    );
}

// Java: JavaStarlarkApiTest.strictDepsEnabled
#[test]
fn strict_deps_enabled() {
    let mut t = new_test();
    t.scratch.file(
        "foo/custom_library.bzl",
        &[r#"load("@rules_java//java:defs.bzl", "java_common")
load("@rules_java//java/common:java_info.bzl", "JavaInfo")
def _impl(ctx):
    java_provider = java_common.merge([dep[JavaInfo] for dep in ctx.attr.deps])
    if not ctx.attr.strict_deps:
        java_provider = java_common.make_non_strict(java_provider)
    return [java_provider]

custom_library = rule(
    attrs = {
        "deps": attr.label_list(),
        "strict_deps": attr.bool(),
    },
    implementation = _impl,
)
"#],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
load(":custom_library.bzl", "custom_library")

custom_library(
    name = "custom",
    strict_deps = True,
    deps = [":a"],
)

java_library(
    name = "a",
    srcs = ["java/A.java"],
    deps = [":b"],
)

java_library(
    name = "b",
    srcs = ["java/B.java"],
)
"#],
    );

    let my_rule_target = get_target(&mut t, "//foo:custom");
    let java_compilation_args_provider =
        get_java_provider::<JavaCompilationArgsProvider>(&my_rule_target);
    assert_contains_exactly(
        &pretty_artifact_names(
            java_compilation_args_provider
                .direct_compile_time_jars()
                .to_list()
                .iter(),
        ),
        &["foo/liba-hjar.jar"],
    );
    assert_contains_exactly(
        &pretty_artifact_names(
            java_compilation_args_provider
                .direct_full_compile_time_jars()
                .to_list()
                .iter(),
        ),
        &["foo/liba.jar"],
    );
    assert_contains_exactly(
        &pretty_artifact_names(
            java_compilation_args_provider
                .direct_header_compilation_jars()
                .to_list()
                .iter(),
        ),
        &["foo/liba-tjar.jar"],
    );
}

// Java: JavaStarlarkApiTest.strictDepsDisabled
#[test]
fn strict_deps_disabled() {
    let mut t = new_test();
    t.scratch.file(
        "foo/custom_library.bzl",
        &[r#"load("@rules_java//java:defs.bzl", "java_common")
load("@rules_java//java/common:java_info.bzl", "JavaInfo")
def _impl(ctx):
    java_provider = java_common.merge([dep[JavaInfo] for dep in ctx.attr.deps])
    if not ctx.attr.strict_deps:
        java_provider = java_common.make_non_strict(java_provider)
    return [java_provider]

custom_library = rule(
    attrs = {
        "deps": attr.label_list(),
        "strict_deps": attr.bool(),
    },
    implementation = _impl,
)
"#],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
load(":custom_library.bzl", "custom_library")

custom_library(
    name = "custom",
    strict_deps = False,
    deps = [":a"],
)

java_library(
    name = "a",
    srcs = ["java/A.java"],
    deps = [":b"],
)

java_library(
    name = "b",
    srcs = ["java/B.java"],
)
"#],
    );

    let my_rule_target = get_target(&mut t, "//foo:custom");
    let java_compilation_args_provider =
        get_java_provider::<JavaCompilationArgsProvider>(&my_rule_target);
    assert_contains_exactly(
        &pretty_artifact_names(
            java_compilation_args_provider
                .runtime_jars()
                .to_list()
                .iter(),
        ),
        &["foo/liba.jar", "foo/libb.jar"],
    );
    assert_contains_exactly(
        &pretty_artifact_names(
            java_compilation_args_provider
                .direct_compile_time_jars()
                .to_list()
                .iter(),
        ),
        &["foo/liba-hjar.jar", "foo/libb-hjar.jar"],
    );
    assert_contains_exactly(
        &pretty_artifact_names(
            java_compilation_args_provider
                .direct_full_compile_time_jars()
                .to_list()
                .iter(),
        ),
        &["foo/liba.jar", "foo/libb.jar"],
    );
    assert_contains_exactly(
        &pretty_artifact_names(
            java_compilation_args_provider
                .direct_header_compilation_jars()
                .to_list()
                .iter(),
        ),
        &["foo/liba-hjar.jar", "foo/libb-hjar.jar"],
    );
}

// Java: JavaStarlarkApiTest.strictJavaDepsFlagExposed_default
#[test]
fn strict_java_deps_flag_exposed_default() {
    let mut t = new_test();
    t.scratch.file(
        "foo/rule.bzl",
        &[r#"result = provider()

def _impl(ctx):
    return [result(strict_java_deps = ctx.fragments.java.strict_java_deps)]

myrule = rule(
    implementation = _impl,
    fragments = ["java"],
)
"#],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":rule.bzl", "myrule")

myrule(name = "myrule")
"#],
    );
    let configured_target = t
        .get_configured_target("//foo:myrule")
        .expect("NullPointerException: //foo:myrule");
    let info = result_info(&configured_target);
    let strict_java_deps = with_field(&info, "strict_java_deps", |v, _| as_string(v));
    assert_eq!(strict_java_deps, "default");
}

// Java: JavaStarlarkApiTest.strictJavaDepsFlagExposed_error
fn strict_java_deps_flag_exposed_error(target: &TargetPlatform) {
    let mut t = new_test();
    t.scratch.file(
        "foo/rule.bzl",
        &[r#"result = provider()

def _impl(ctx):
    return [result(strict_java_deps = ctx.fragments.java.strict_java_deps)]

myrule = rule(
    implementation = _impl,
    fragments = ["java"],
)
"#],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":rule.bzl", "myrule")

myrule(name = "myrule")
"#],
    );
    use_configuration(&mut t, target, &["--strict_java_deps=ERROR"]);
    let configured_target = t
        .get_configured_target("//foo:myrule")
        .expect("NullPointerException: //foo:myrule");
    let info = result_info(&configured_target);
    let strict_java_deps = with_field(&info, "strict_java_deps", |v, _| as_string(v));
    assert_eq!(strict_java_deps, "error");
}
for_each_platform!(strict_java_deps_flag_exposed_error =>
    strict_java_deps_flag_exposed_error_linux,
    strict_java_deps_flag_exposed_error_darwin,
    strict_java_deps_flag_exposed_error_windows);

// Java: JavaStarlarkApiTest.mergeRuntimeOutputJarsTest
#[test]
fn merge_runtime_output_jars_test() {
    let mut t = new_test();
    t.scratch.file(
        "foo/custom_library.bzl",
        &[r#"load("@rules_java//java:defs.bzl", "java_common")
load("@rules_java//java/common:java_info.bzl", "JavaInfo")
def _impl(ctx):
    java_provider = java_common.merge([dep[JavaInfo] for dep in ctx.attr.deps])
    return [java_provider]

custom_library = rule(
    attrs = {
        "deps": attr.label_list(),
        "strict_deps": attr.bool(),
    },
    implementation = _impl,
)
"#],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_library.bzl", "custom_library")
load("@rules_java//java:defs.bzl", "java_library")

custom_library(
    name = "custom",
    deps = [
        ":a",
        ":b",
    ],
)

java_library(
    name = "a",
    srcs = ["java/A.java"],
)

java_library(
    name = "b",
    srcs = ["java/B.java"],
)
"#],
    );

    let my_rule_target = get_target(&mut t, "//foo:custom");
    let java_info = get_java_info(&my_rule_target);
    let direct_jars = pretty_artifact_names(java_info.get_runtime_output_jars().iter());
    assert_contains_exactly(&direct_jars, &["foo/liba.jar", "foo/libb.jar"]);
}

// Java: JavaStarlarkApiTest.javaToolchainFlag_default
#[test]
fn java_toolchain_flag_default() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file(
        "foo/rule.bzl",
        &[r#"result = provider()

def _impl(ctx):
    return [result(java_toolchain_label = ctx.attr._java_toolchain)]

myrule = rule(
    implementation = _impl,
    fragments = ["java"],
    attrs = {"_java_toolchain": attr.label(default = Label("//foo:alias"))},
)
"#],
    );
    let load_alias = format!(
        "load('{TOOLS_REPOSITORY}//tools/jdk:java_toolchain_alias.bzl', 'java_toolchain_alias')"
    );
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(':rule.bzl', 'myrule')",
            &load_alias,
            "java_toolchain_alias(name='alias')",
            "myrule(name='myrule')",
        ],
    );
    let configured_target = t
        .get_configured_target("//foo:myrule")
        .expect("NullPointerException: //foo:myrule");
    let info = result_info(&configured_target);
    let toolchain_target = with_field(&info, "java_toolchain_label", |v, _| {
        as_configured_target(v)
    });
    let java_toolchain_label = java_toolchain_label_of(&toolchain_target).to_string();
    assert!(
        java_toolchain_label.ends_with("jdk:remote_toolchain")
            || java_toolchain_label.ends_with("jdk:toolchain")
            || java_toolchain_label.ends_with("jdk:toolchain_host"),
        "{java_toolchain_label}"
    );
}

// Java: JavaStarlarkApiTest.javaToolchainFlag_set
fn java_toolchain_flag_set(target: &TargetPlatform) {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file(
        "foo/rule.bzl",
        &[r#"result = provider()

def _impl(ctx):
    return [result(java_toolchain_label = ctx.attr._java_toolchain)]

myrule = rule(
    implementation = _impl,
    fragments = ["java"],
    attrs = {"_java_toolchain": attr.label(default = Label("//foo:alias"))},
)
"#],
    );
    let load_alias = format!(
        "load('{TOOLS_REPOSITORY}//tools/jdk:java_toolchain_alias.bzl', 'java_toolchain_alias')"
    );
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(':rule.bzl', 'myrule')",
            &load_alias,
            "java_toolchain_alias(name='alias')",
            "myrule(name='myrule')",
        ],
    );
    use_configuration(
        &mut t,
        target,
        &["--extra_toolchains=//java/com/google/test:all"],
    );
    let configured_target = t
        .get_configured_target("//foo:myrule")
        .expect("NullPointerException: //foo:myrule");
    let info = result_info(&configured_target);
    let toolchain_target = with_field(&info, "java_toolchain_label", |v, _| {
        as_configured_target(v)
    });
    let java_toolchain_label = java_toolchain_label_of(&toolchain_target);
    assert_eq!(
        java_toolchain_label.to_string(),
        "//java/com/google/test:toolchain"
    );
}
for_each_platform!(java_toolchain_flag_set =>
    java_toolchain_flag_set_linux,
    java_toolchain_flag_set_darwin,
    java_toolchain_flag_set_windows);

// Java: JavaStarlarkApiTest.testCompileOutputJarHasManifestProto
#[test]
fn test_compile_output_jar_has_manifest_proto() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file("foo/java_custom_library.bzl", &["load('@rules_java//java:defs.bzl', 'java_common')", "def _impl(ctx):", "  output_jar = ctx.actions.declare_file('lib%s.jar' % ctx.label.name)", "  compilation_provider = java_common.compile(", "    ctx,", "    source_files = ctx.files.srcs,", "    output = output_jar,", "    java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],", "  )", "  return [compilation_provider]", "java_custom_library = rule(", "  implementation = _impl,", "  attrs = {", "    'srcs': attr.label_list(allow_files=['.java']),", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java'],", ")"]);
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":java_custom_library.bzl", "java_custom_library")

java_custom_library(
    name = "b",
    srcs = ["java/B.java"],
)
"#],
    );

    let configured_target = get_target(&mut t, "//foo:b");
    let info = get_java_info(&configured_target);
    let java_outputs = info.get_java_outputs();
    assert_eq!(java_outputs.len(), 1, "{java_outputs:?}");
    let output = &java_outputs[0];
    assert_eq!(
        output
            .get_manifest_proto()
            .expect("NullPointerException: manifestProto() is null")
            .get_filename(),
        "libb.jar_manifest_proto"
    );
}

// Java: JavaStarlarkApiTest.testCompileWithNeverlinkDeps
#[test]
fn test_compile_with_neverlink_deps() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file("foo/java_custom_library.bzl", &["load('@rules_java//java:defs.bzl', 'java_common', 'JavaInfo')", "def _impl(ctx):", "  output_jar = ctx.actions.declare_file('lib%s.jar' % ctx.label.name)", "  deps = [deps[JavaInfo] for deps in ctx.attr.deps]", "  compilation_provider = java_common.compile(", "    ctx,", "    source_files = ctx.files.srcs,", "    output = output_jar,", "    deps = deps,", "    java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],", "  )", "  return [compilation_provider]", "java_custom_library = rule(", "  implementation = _impl,", "  attrs = {", "    'srcs': attr.label_list(allow_files=['.java']),", "    'deps': attr.label_list(),", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java'],", ")"]);
    t.scratch.file(
        "foo/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
load(":java_custom_library.bzl", "java_custom_library")

java_library(
    name = "b",
    srcs = ["java/B.java"],
    neverlink = 1,
)

java_custom_library(
    name = "a",
    srcs = ["java/A.java"],
    deps = [":b"],
)
"#],
    );

    let configured_target = get_target(&mut t, "//foo:a");
    let info = get_java_info(&configured_target);
    assert_contains_exactly(
        &artifact_files_names(info.get_transitive_runtime_jars().to_list().iter()),
        &["liba.jar"],
    );
    assert_contains_exactly(
        &artifact_files_names(info.get_transitive_source_jars().to_list().iter()),
        &["liba-src.jar", "libb-src.jar"],
    );
    assert_contains_exactly(
        &artifact_files_names(info.get_transitive_compile_time_jars().to_list().iter()),
        &["liba-hjar.jar", "libb-hjar.jar"],
    );
}

// Java: JavaStarlarkApiTest.testCompileOutputJarNotInRuntimePathWithoutAnySourcesDefined
#[test]
fn test_compile_output_jar_not_in_runtime_path_without_any_sources_defined() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file("foo/java_custom_library.bzl", &["load('@rules_java//java:defs.bzl', 'java_common', 'JavaInfo')", "def _impl(ctx):", "  output_jar = ctx.actions.declare_file('lib%s.jar' % ctx.label.name)", "  exports = [export[JavaInfo] for export in ctx.attr.exports]", "  compilation_provider = java_common.compile(", "    ctx,", "    source_files = ctx.files.srcs,", "    output = output_jar,", "    exports = exports,", "    java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],", "  )", "  return [compilation_provider]", "java_custom_library = rule(", "  implementation = _impl,", "  attrs = {", "    'srcs': attr.label_list(allow_files=['.java']),", "    'exports': attr.label_list(),", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java'],", ")"]);
    t.scratch.file(
        "foo/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
load(":java_custom_library.bzl", "java_custom_library")

java_library(
    name = "b",
    srcs = ["java/B.java"],
)

java_custom_library(
    name = "c",
    srcs = [],
    exports = [":b"],
)
"#],
    );

    let configured_target = get_target(&mut t, "//foo:c");
    let info = get_java_info(&configured_target);
    assert_contains_exactly(
        &artifact_files_names(info.get_transitive_runtime_jars().to_list().iter()),
        &["libb.jar"],
    );
    assert_contains_exactly(
        &artifact_files_names(info.get_transitive_compile_time_jars().to_list().iter()),
        &["libb-hjar.jar"],
    );
    let java_outputs = info.get_java_outputs();
    assert_eq!(java_outputs.len(), 1, "{java_outputs:?}");
    let output = &java_outputs[0];
    assert_eq!(output.get_class_jar().get_filename(), "libc.jar");
    assert!(
        output.get_compile_jar().is_none(),
        "compileJar: {:?}",
        output.get_compile_jar()
    );
}

// Java: JavaStarlarkApiTest.testConfiguredTargetToolchain
#[test]
fn test_configured_target_toolchain() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);

    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_runtime")
load(":rule.bzl", "jrule")

java_runtime(
    name = "jvm",
    srcs = [],
    java_home = "/foo/bar",
)

jrule(
    name = "r",
    srcs = ["S.java"],
)
"#],
    );

    let toolchains = format!("  toolchains = ['{JAVA_TOOLCHAIN_TYPE}'],");
    t.scratch.file(
        "a/rule.bzl",
        &[
            "load('@rules_java//java:defs.bzl', 'java_common')",
            "def _impl(ctx):",
            "  output_jar = ctx.actions.declare_file('lib' + ctx.label.name + '.jar')",
            "  java_common.compile(",
            "    ctx,",
            "    source_files = ctx.files.srcs,",
            "    output = output_jar,",
            "    java_toolchain = ctx.attr._java_toolchain[platform_common.ToolchainInfo],",
            "  )",
            "  return []",
            "jrule = rule(",
            "  implementation = _impl,",
            "  outputs = {",
            "    'my_output': 'lib%{name}.jar'",
            "  },",
            "  attrs = {",
            "    'srcs': attr.label_list(allow_files=['.java']),",
            "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),",
            "  },",
            &toolchains,
            "  fragments = ['java'])",
        ],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//a:r");
    t.assert_contains_event("got element of type ToolchainInfo, want JavaToolchainInfo");
}

// Java: JavaStarlarkApiTest.defaultJavacOpts
#[test]
fn default_javac_opts() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file(
        "a/rule.bzl",
        &[r#"load("@rules_java//java:defs.bzl", "java_common")
load("//myinfo:myinfo.bzl", "MyInfo")

def _impl(ctx):
    return MyInfo(
        javac_opts = java_common.default_javac_opts(
            java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],
        ),
    )

get_javac_opts = rule(
    _impl,
    attrs = {
        "_java_toolchain": attr.label(default = Label("//java/com/google/test:toolchain")),
    },
)
"#],
    );

    t.scratch.file(
        "a/BUILD",
        &[r#"load(":rule.bzl", "get_javac_opts")

get_javac_opts(name = "r")
"#],
    );

    let r = t
        .get_configured_target("//a:r")
        .expect("NullPointerException: //a:r");
    let javacopts = with_field(&get_my_info_from_target(&r), "javac_opts", |v, _| {
        as_string_sequence(v)
    });
    assert!(
        javacopts.join(" ").contains("-source 6 -target 6"),
        "{javacopts:?}"
    );
}

// Java: JavaStarlarkApiTest.defaultJavacOpts_asDepset
#[test]
fn default_javac_opts_as_depset() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file(
        "a/rule.bzl",
        &[r#"load("@rules_java//java:defs.bzl", "java_common")
load("//myinfo:myinfo.bzl", "MyInfo")

def _impl(ctx):
    return MyInfo(
        javac_opts = java_common.default_javac_opts_depset(
            java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],
        ),
    )

get_javac_opts = rule(
    _impl,
    attrs = {
        "_java_toolchain": attr.label(default = Label("//java/com/google/test:toolchain")),
    },
)
"#],
    );

    t.scratch.file(
        "a/BUILD",
        &[r#"load(":rule.bzl", "get_javac_opts")

get_javac_opts(name = "r")
"#],
    );

    let r = t
        .get_configured_target("//a:r")
        .expect("NullPointerException: //a:r");
    let javacopts = with_field(&get_my_info_from_target(&r), "javac_opts", |v, _| {
        depset_cast_string(v, "javac_opts")
    });

    assert!(
        javacopts.join(" ").contains("-source 6 -target 6"),
        "{javacopts:?}"
    );
}

// Java: JavaStarlarkApiTest.defaultJavacOpts_toolchainProvider
#[test]
fn default_javac_opts_toolchain_provider() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file(
        "a/rule.bzl",
        &[r#"load("@rules_java//java:defs.bzl", "java_common")
load("//myinfo:myinfo.bzl", "MyInfo")

def _impl(ctx):
    return MyInfo(
        javac_opts = java_common.default_javac_opts(
            java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],
        ),
    )

get_javac_opts = rule(
    _impl,
    attrs = {
        "_java_toolchain": attr.label(default = Label("//java/com/google/test:toolchain")),
    },
)
"#],
    );

    t.scratch.file(
        "a/BUILD",
        &[r#"load(":rule.bzl", "get_javac_opts")

get_javac_opts(name = "r")
"#],
    );

    let r = t
        .get_configured_target("//a:r")
        .expect("NullPointerException: //a:r");
    let javacopts = with_field(&get_my_info_from_target(&r), "javac_opts", |v, _| {
        as_string_sequence(v)
    });
    assert!(
        javacopts.join(" ").contains("-source 6 -target 6"),
        "{javacopts:?}"
    );
}

// Java: JavaStarlarkApiTest.testJavaRuntimeProviderFiles
fn test_java_runtime_provider_files(target: &TargetPlatform) {
    let mut t = new_test();
    t.scratch.file("a/a.txt", &["hello"]);
    let load_alias = format!(
        "load('{TOOLS_REPOSITORY}//tools/jdk:java_toolchain_alias.bzl', 'java_runtime_alias')"
    );
    let toolchain_type =
        format!("    toolchain_type = '{TOOLS_REPOSITORY}//tools/jdk:runtime_toolchain_type',");
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_runtime')",
            "load(':rule.bzl', 'jrule')",
            &load_alias,
            "java_runtime(name='jvm', srcs=['a.txt'], java_home='foo/bar')",
            "java_runtime_alias(name='alias')",
            "jrule(name='r')",
            "toolchain(",
            "    name = 'java_runtime_toolchain',",
            "    toolchain = ':jvm',",
            &toolchain_type,
            ")",
        ],
    );

    t.scratch.file(
        "a/rule.bzl",
        &[
            r#"load("@rules_java//java/common:java_common.bzl", "java_common")
def _impl(ctx):
    provider = ctx.attr._java_runtime[java_common.JavaRuntimeInfo]
    return DefaultInfo(
        files = provider.files,
    )

jrule = rule(_impl, attrs = {"_java_runtime": attr.label(default = Label("//a:alias"))})
"#,
        ],
    );

    use_configuration(&mut t, target, &["--extra_toolchains=//a:all"]);
    let ct = t
        .get_configured_target("//a:r")
        .expect("NullPointerException: //a:r");
    let files = get_legacy(&ct, "files").expect("NullPointerException: files");
    let files = with_value(&files, |v| {
        Depset::from_value(v)
            .unwrap_or_else(|| panic!("ClassCastException: {} is not a Depset", v.get_type()))
            .to_list()
            .unwrap_or_else(|e| panic!("{e}"))
            .into_iter()
            .map(as_artifact)
            .collect::<Vec<_>>()
    });
    assert_eq!(pretty_artifact_names(&files), ["a/a.txt"]);
}
#[test]
fn test_java_runtime_provider_files_linux() {
    test_java_runtime_provider_files(&LINUX);
}

#[test]
fn test_java_runtime_provider_files_darwin() {
    test_java_runtime_provider_files(&DARWIN);
}

#[test]
fn test_java_runtime_provider_files_windows() {
    test_java_runtime_provider_files(&WINDOWS);
}

// Java: JavaStarlarkApiTest.testJavaLibraryCollectsCoverageDependenciesFromResources
fn test_java_library_collects_coverage_dependencies_from_resources(target: &TargetPlatform) {
    let mut t = new_test();
    use_configuration(&mut t, target, &["--collect_code_coverage"]);

    t.scratch.file(
        "java/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_java//java:defs.bzl", "java_library")
java_library(
    name = "lib",
    resources = [":libjni.so"],
)

cc_binary(
    name = "libjni.so",
    srcs = ["jni.cc"],
    linkshared = 1,
)
"#],
    );

    let info = get_instrumented_files_provider(&mut t, "//java:lib");
    let info = downcast_info::<InstrumentedFilesInfo>(&info)
        .expect("ClassCastException: not an InstrumentedFilesInfo");

    assert_eq!(
        pretty_artifact_names(info.get_instrumented_files().to_list().iter()),
        ["java/jni.cc"]
    );
    assert_eq!(
        pretty_artifact_names(info.get_instrumentation_metadata_files().to_list().iter()),
        ["java/_objs/libjni.so/jni.gcno"]
    );
}
for_each_platform!(test_java_library_collects_coverage_dependencies_from_resources =>
    test_java_library_collects_coverage_dependencies_from_resources_linux,
    test_java_library_collects_coverage_dependencies_from_resources_darwin,
    test_java_library_collects_coverage_dependencies_from_resources_windows);

// Java: JavaStarlarkApiTest.testSkipAnnotationProcessing
#[test]
fn test_skip_annotation_processing() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    t.scratch.file("foo/custom_rule.bzl", &["load('@rules_java//java:defs.bzl', 'java_common', 'JavaInfo', 'JavaPluginInfo')", "def _impl(ctx):", "  output_jar = ctx.actions.declare_file('lib' + ctx.label.name + '.jar')", "  compilation_provider = java_common.compile(", "    ctx,", "    source_files = ctx.files.srcs,", "    output = output_jar,", "    java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo],", "    deps = [p[JavaInfo] for p in ctx.attr.deps],", "    plugins = [p[JavaPluginInfo] for p in ctx.attr.plugins],", "    enable_annotation_processing = False,", "  )", "  return [DefaultInfo(files = depset([output_jar])), compilation_provider]", "java_custom_library = rule(", "  implementation = _impl,", "  outputs = {", "    'my_output': 'lib%{name}.jar'", "  },", "  attrs = {", "    'srcs': attr.label_list(allow_files=True),", "    'deps': attr.label_list(providers=[JavaInfo]),", "    'plugins': attr.label_list(providers=[JavaPluginInfo]),", "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),", "  },", "  toolchains = ['@@bazel_tools//tools/jdk:toolchain_type'],", "  fragments = ['java']", ")"
    ]);
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")
load("@rules_java//java:defs.bzl", "java_library", "java_plugin")

java_plugin(
    name = "processor",
    srcs = ["processor.java"],
    data = ["processor_data.txt"],
    generates_api = 1,  # so Turbine would normally run it
    processor_class = "Foo",
)

java_library(
    name = "exports_processor",
    exported_plugins = [":processor"],
)

java_custom_library(
    name = "custom",
    srcs = ["custom.java"],
    plugins = [":processor"],
    deps = [":exports_processor"],
)

java_custom_library(
    name = "custom_noproc",
    srcs = ["custom.java"],
)
"#],
    );

    let custom = get_target(&mut t, "//foo:custom");
    let custom_noproc = get_target(&mut t, "//foo:custom_noproc");
    t.assert_no_events();

    let javac_action_ref = t
        .get_generating_action_for_label("//foo:libcustom.jar")
        .expect("NullPointerException: no generating action for //foo:libcustom.jar");
    let javac_action = as_java_compile_action(&javac_action_ref);
    assert_eq!(javac_action.get_mnemonic(), "Javac");
    let processor_names = java_compile_action_test_helper::get_processor_names(javac_action)
        .unwrap_or_else(|e| panic!("{}", e.to_java_string()));
    assert!(processor_names.is_empty(), "{processor_names:?}");
    let processor_path = java_compile_action_test_helper::get_processor_path(javac_action)
        .unwrap_or_else(|e| panic!("{}", e.to_java_string()));
    assert!(!processor_path.is_empty());
    let input_names = artifact_files_names(javac_action.get_inputs().to_list().iter());
    assert!(
        input_names.iter().any(|n| n == "processor_data.txt"),
        "{input_names:?}"
    );

    let hjar = t.get_bin_artifact("libcustom-hjar.jar", &custom);
    let turbine_action_ref = t
        .get_generating_action(&hjar)
        .expect("NullPointerException: no generating action for libcustom-hjar.jar");
    let turbine_action = as_java_compile_action(&turbine_action_ref);
    assert_eq!(turbine_action.get_mnemonic(), "JavacTurbine");
    let args = turbine_action
        .get_arguments()
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!args.iter().any(|a| a == "--processors"), "{args:?}");

    // enable_annotation_processing=False shouldn't disable direct classpaths if there are no
    // annotation processors that need to be disabled
    let hjar_noproc = t.get_bin_artifact("libcustom_noproc-hjar.jar", &custom_noproc);
    let turbine_action_no_proc_ref = t
        .get_generating_action(&hjar_noproc)
        .expect("NullPointerException: no generating action for libcustom_noproc-hjar.jar");
    let turbine_action_no_proc = as_spawn_action_command(&turbine_action_no_proc_ref);
    assert_eq!(turbine_action_no_proc.get_mnemonic(), "Turbine");
    let args = turbine_action_no_proc
        .get_arguments()
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!args.iter().any(|a| a == "--processors"), "{args:?}");
}

// Java: JavaStarlarkApiTest.testPackSourcesWithExternalResourceArtifact
#[test]
fn test_pack_sources_with_external_resource_artifact() {
    let mut t = new_test();
    write_build_file_for_java_toolchain(&t.scratch);
    let toolchains = format!("  toolchains = ['{JAVA_TOOLCHAIN_TYPE}'],");
    t.scratch.file(
        "foo/custom_rule.bzl",
        &[
            "load('@rules_java//java:defs.bzl', 'java_common')",
            "def _impl(ctx):",
            "  out = ctx.actions.declare_file('output.jar')",
            "  java_toolchain = ctx.attr._java_toolchain[java_common.JavaToolchainInfo]",
            "  java_common.pack_sources(",
            "    ctx.actions,",
            "    java_toolchain = java_toolchain,",
            "    output_source_jar = out,",
            "    sources = ctx.files.srcs,",
            "  )",
            "  return [DefaultInfo(files = depset([out]))]",
            "java_custom_library = rule(",
            "  implementation = _impl,",
            "  attrs = {",
            "    'srcs': attr.label_list(allow_files = True),",
            "    '_java_toolchain': attr.label(default = Label('//java/com/google/test:toolchain')),",
            "  },",
            &toolchains,
            "  fragments = ['java']",
            ")",
        ],
    );
    t.scratch
        .file("my_other_repo/MODULE.bazel", &["module(name='other_repo')"]);
    t.scratch.file("my_other_repo/external-file.txt", &[]);
    t.scratch.file(
        "my_other_repo/BUILD",
        &["exports_files(['external-file.txt'])"],
    );
    t.scratch.append_file(
        "MODULE.bazel",
        &[
            "bazel_dep(name = 'other_repo')",
            "local_path_override(module_name = 'other_repo', path = 'my_other_repo')",
        ],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":custom_rule.bzl", "java_custom_library")

java_custom_library(
    name = "custom",
    srcs = [
        "internal-file.txt",
        "@other_repo//:external-file.txt",
    ],
)
"#],
    );
    t.invalidate_packages();

    let target = t
        .get_configured_target("//foo:custom")
        .expect("NullPointerException: //foo:custom");
    let action = t
        .get_generating_action_for_output(&target, "foo/output.jar")
        .expect("NullPointerException: no generating action of foo/output.jar");
    let arguments = as_spawn_action(&action)
        .get_arguments()
        .unwrap_or_else(|e| panic!("{e:?}"));

    assert_contains_at_least_in_order(
        &arguments,
        &[
            "--resources",
            "foo/internal-file.txt:foo/internal-file.txt",
            "external/other_repo+/external-file.txt:external-file.txt",
        ],
    );
}

// Java: JavaStarlarkApiTest.mergeAddExports
#[test]
fn merge_add_exports() {
    let mut t = new_test();
    t.scratch.file(
        "foo/custom_library.bzl",
        &[
            r#"load("@rules_java//java:defs.bzl", "java_common", "JavaInfo")
def _impl(ctx):
    java_provider = java_common.merge([dep[JavaInfo] for dep in ctx.attr.deps])
    return [java_provider]

custom_library = rule(
    attrs = {
        "deps": attr.label_list(),
    },
    implementation = _impl,
)
"#,
        ],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
load(":custom_library.bzl", "custom_library")

custom_library(
    name = "custom",
    deps = [":a"],
)

java_library(
    name = "a",
    srcs = ["java/A.java"],
    add_exports = ["java.base/java.lang"],
)
"#],
    );

    let my_rule_target = get_target(&mut t, "//foo:custom");
    let provider = get_java_provider::<JavaModuleFlagsProvider>(&my_rule_target);
    assert_contains_exactly(
        &provider.to_flags(),
        &["--add-exports=java.base/java.lang=ALL-UNNAMED"],
    );
}

// Java: JavaStarlarkApiTest.hermeticStaticLibs
fn hermetic_static_libs(target: &TargetPlatform) {
    let mut t = new_test();
    t.scratch.file("a/libStatic.a", &[]);
    let load_alias = format!(
        "load('{TOOLS_REPOSITORY}//tools/jdk:java_toolchain_alias.bzl', 'java_runtime_alias')"
    );
    let toolchain_type =
        format!("    toolchain_type = '{TOOLS_REPOSITORY}//tools/jdk:runtime_toolchain_type',");
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc:cc_import.bzl', 'cc_import')",
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "load('@rules_java//java:defs.bzl', 'java_runtime')",
            "load(':rule.bzl', 'jrule')",
            &load_alias,
            "genrule(name='gen', cmd='', outs=['foo/bar/bin/java'])",
            "cc_import(name='libs', static_library = 'libStatic.a')",
            "cc_library(name = 'jdk_static_libs00', data = ['libStatic.a'], linkstatic = 1)",
            "java_runtime(name='jvm', srcs=[], java='foo/bar/bin/java', lib_modules='lib/modules', \
             hermetic_srcs = ['lib/hermetic.properties'], hermetic_static_libs = ['libs'])",
            "java_runtime_alias(name='alias')",
            "jrule(name='r')",
            "toolchain(",
            "    name = 'java_runtime_toolchain',",
            "    toolchain = ':jvm',",
            &toolchain_type,
            ")",
        ],
    );
    t.scratch.file(
        "a/rule.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load("@rules_java//java/common:java_common.bzl", "java_common")

def _impl(ctx):
    provider = ctx.attr._java_runtime[java_common.JavaRuntimeInfo]
    return MyInfo(
        hermetic_static_libs = provider.hermetic_static_libs,
    )

jrule = rule(_impl, attrs = {"_java_runtime": attr.label(default = Label("//a:alias"))})
"#],
    );

    use_configuration(&mut t, target, &["--extra_toolchains=//a:all"]);
    let ct = t
        .get_configured_target("//a:r")
        .expect("NullPointerException: //a:r");
    let my_info = get_my_info_from_target(&ct);
    let hermetic_static_libs = sequence_field_elements(&my_info, "hermetic_static_libs");
    assert_eq!(hermetic_static_libs.len(), 1, "hasSize(1)");
    let static_libraries: Vec<String> = CcInfo::wrap(hermetic_static_libs[0].clone())
        .get_cc_linking_context()
        .get_libraries()
        .to_list()
        .iter()
        .map(|lib| {
            lib.get_static_library()
                .expect("NullPointerException: getStaticLibrary() is null")
                .pretty_print()
        })
        .collect();
    assert_eq!(static_libraries, ["a/libStatic.a"]);
}
for_each_platform!(hermetic_static_libs =>
    hermetic_static_libs_linux,
    hermetic_static_libs_darwin,
    hermetic_static_libs_windows);

// Java: JavaStarlarkApiTest.implicitLibCtSym
fn implicit_lib_ct_sym(target: &TargetPlatform) {
    let mut t = new_test();
    t.scratch.file("a/libStatic.a", &[]);
    let load_alias = format!(
        "load('{TOOLS_REPOSITORY}//tools/jdk:java_toolchain_alias.bzl', 'java_runtime_alias')"
    );
    let toolchain_type =
        format!("    toolchain_type = '{TOOLS_REPOSITORY}//tools/jdk:runtime_toolchain_type',");
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_runtime')",
            "load(':rule.bzl', 'jrule')",
            &load_alias,
            "java_runtime(",
            "    name='jvm',",
            "    srcs=[",
            "        'foo/bar/bin/java',",
            "        'foo/bar/lib/ct.sym',",
            "    ],",
            "    java='foo/bar/bin/java',",
            ")",
            "java_runtime_alias(name='alias')",
            "jrule(name='r')",
            "toolchain(",
            "    name = 'java_runtime_toolchain',",
            "    toolchain = ':jvm',",
            &toolchain_type,
            ")",
        ],
    );
    t.scratch.file(
        "a/rule.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load("@rules_java//java/common:java_common.bzl", "java_common")

def _impl(ctx):
    provider = ctx.attr._java_runtime[java_common.JavaRuntimeInfo]
    return MyInfo(
        lib_ct_sym = provider.lib_ct_sym,
    )

jrule = rule(_impl, attrs = {"_java_runtime": attr.label(default = Label("//a:alias"))})
"#],
    );

    use_configuration(&mut t, target, &["--extra_toolchains=//a:all"]);
    let ct = t
        .get_configured_target("//a:r")
        .expect("NullPointerException: //a:r");
    let my_info = get_my_info_from_target(&ct);
    let lib_ct_sym = with_field(&my_info, "lib_ct_sym", |v, _| as_artifact(v));
    assert_eq!(lib_ct_sym.get_exec_path_string(), "a/foo/bar/lib/ct.sym");
}
for_each_platform!(implicit_lib_ct_sym =>
    implicit_lib_ct_sym_linux,
    implicit_lib_ct_sym_darwin,
    implicit_lib_ct_sym_windows);

// Java: JavaStarlarkApiTest.explicitLibCtSym
fn explicit_lib_ct_sym(target: &TargetPlatform) {
    let mut t = new_test();
    t.scratch.file("a/libStatic.a", &[]);
    let load_alias = format!(
        "load('{TOOLS_REPOSITORY}//tools/jdk:java_toolchain_alias.bzl', 'java_runtime_alias')"
    );
    let toolchain_type =
        format!("    toolchain_type = '{TOOLS_REPOSITORY}//tools/jdk:runtime_toolchain_type',");
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_runtime')",
            "load(':rule.bzl', 'jrule')",
            &load_alias,
            "java_runtime(",
            "    name='jvm',",
            "    srcs=[",
            "        'foo/bar/bin/java',",
            "        'foo/bar/lib/ct.sym',",
            "    ],",
            "    java='foo/bar/bin/java',",
            "    lib_ct_sym='lib/ct.sym',",
            ")",
            "java_runtime_alias(name='alias')",
            "jrule(name='r')",
            "toolchain(",
            "    name = 'java_runtime_toolchain',",
            "    toolchain = ':jvm',",
            &toolchain_type,
            ")",
        ],
    );
    t.scratch.file(
        "a/rule.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load("@rules_java//java/common:java_common.bzl", "java_common")

def _impl(ctx):
    provider = ctx.attr._java_runtime[java_common.JavaRuntimeInfo]
    return MyInfo(
        lib_ct_sym = provider.lib_ct_sym,
    )

jrule = rule(_impl, attrs = {"_java_runtime": attr.label(default = Label("//a:alias"))})
"#],
    );

    use_configuration(&mut t, target, &["--extra_toolchains=//a:all"]);
    let ct = t
        .get_configured_target("//a:r")
        .expect("NullPointerException: //a:r");
    let my_info = get_my_info_from_target(&ct);
    let lib_ct_sym = with_field(&my_info, "lib_ct_sym", |v, _| as_artifact(v));
    assert_eq!(lib_ct_sym.get_exec_path_string(), "a/lib/ct.sym");
}
for_each_platform!(explicit_lib_ct_sym =>
    explicit_lib_ct_sym_linux,
    explicit_lib_ct_sym_darwin,
    explicit_lib_ct_sym_windows);

// Java: JavaStarlarkApiTest.testNativeJavaInfoPrintableType_isJavaInfo
#[test]
#[ignore = "not applicable (root's ruling 2026-12-13, row in docs/not-ported.md): the test passes the test-side native JavaInfo (src/test/java/.../rules/java/JavaInfo.java:63 extends NativeInfo) to the NativeInfo arm of JavaStarlarkCommon.printableType (JavaStarlarkCommon.java:376); the only class JavaInfo at the pin is that test class, and testing/java/JavaInfo is a plain Rust value, not a Starlark value"]
fn test_native_java_info_printable_type_is_java_info() {}
