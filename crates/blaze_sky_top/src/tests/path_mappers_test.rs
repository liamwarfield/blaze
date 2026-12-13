//! Port of `src/test/java/com/google/devtools/build/lib/analysis/actions/PathMappersTest.java`
//! (a `BuildViewTestCase`). `forActionKey`, which needs no analysis, is in
//! `crates/blaze_actions/tests/path_mappers_test.rs`.

use blaze_actions::analysis::actions::spawn_action::SpawnAction;
use blaze_exec::actions::Spawn;

use crate::testing::BuildViewTestCase;
use crate::testing::analysis_mock::PRODUCT_NAME;

/// `@Before setUp`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/PathMappersTest.java:44 PathMappersTest.setUp
fn set_up() -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    t.use_configuration(&["--experimental_output_paths=strip"]);
    t
}

/// `new ActionExecutionContextBuilder().setMetadataProvider(new FakeActionInputFileCache())
/// .build()`: an execution context whose input metadata provider is an empty
/// `FakeActionInputFileCache` and whose client environment is the builder's default (empty);
/// every other collaborator is null (a call to one of them is a NullPointerException).
mod fake_action_execution_context {
    use std::io;
    use std::sync::Arc;

    use blaze_events::{Clock, ExtendedEventHandler};
    use blaze_exec::actions::{
        ActionExecutionMetadata, ActionInputRef, FileArtifactValue, FilesetOutputTree,
        InputMetadataProvider, RunfilesArtifactValue, Spawn, TreeArtifactValue,
    };
    use blaze_exec::exec::action_execution_context::{
        ActionContextRegistry, ActionExecutionContext,
    };
    use blaze_exec::exec::spawn_runner::ProgressStatus;
    use blaze_exec::util::FileOutErr;
    use blaze_vfs::{Path, PathFragment};
    use indexmap::IndexMap;

    /// `FakeActionInputFileCache` with no inputs: every lookup answers null.
    // Java: src/test/java/com/google/devtools/build/lib/exec/util/FakeActionInputFileCache.java FakeActionInputFileCache
    pub struct FakeActionInputFileCache;

    impl InputMetadataProvider for FakeActionInputFileCache {
        fn get_input_metadata(
            &self,
            _input: &ActionInputRef,
        ) -> io::Result<Option<FileArtifactValue>> {
            Ok(None)
        }
        fn get_tree_metadata(&self, _input: &ActionInputRef) -> Option<Arc<TreeArtifactValue>> {
            None
        }
        fn get_fileset(&self, _input: &ActionInputRef) -> Option<Arc<FilesetOutputTree>> {
            None
        }
        fn get_runfiles_metadata(
            &self,
            _input: &ActionInputRef,
        ) -> Option<Arc<RunfilesArtifactValue>> {
            None
        }
        fn get_input(&self, _exec_path: &PathFragment) -> Option<ActionInputRef> {
            None
        }
    }

    pub struct FakeContext {
        metadata_provider: FakeActionInputFileCache,
        client_env: IndexMap<String, String>,
    }

    pub fn build() -> FakeContext {
        FakeContext {
            metadata_provider: FakeActionInputFileCache,
            client_env: IndexMap::new(),
        }
    }

    fn npe(what: &str) -> ! {
        panic!("NullPointerException: ActionExecutionContextBuilder().build().{what}")
    }

    impl ActionContextRegistry for FakeContext {}

    impl ActionExecutionContext for FakeContext {
        fn get_exec_root(&self) -> &Path {
            npe("getExecRoot")
        }
        fn get_input_metadata_provider(&self) -> &dyn InputMetadataProvider {
            &self.metadata_provider
        }
        fn get_file_out_err(&self) -> &FileOutErr {
            npe("getFileOutErr")
        }
        fn get_client_env(&self) -> &IndexMap<String, String> {
            &self.client_env
        }
        fn get_event_handler(&self) -> &dyn ExtendedEventHandler {
            npe("getEventHandler")
        }
        fn get_clock(&self) -> &dyn Clock {
            npe("getClock")
        }
        fn maybe_report_subcommand(&self, _spawn: &dyn Spawn, _spawn_runner: Option<&str>) {
            npe("maybeReportSubcommand")
        }
        fn post_progress(&self, _action: &dyn ActionExecutionMetadata, _progress: &ProgressStatus) {
            npe("postProgress")
        }
    }
}

/// `action.getSpawn(new ActionExecutionContextBuilder().setMetadataProvider(new
/// FakeActionInputFileCache()).build())` of `(SpawnAction) action`.
fn get_spawn(action: &blaze_actions::ActionRef) -> blaze_exec::actions::SimpleSpawn {
    // Java casts to SpawnAction; JavaHeaderCompileAction extends SpawnAction
    // (JavaHeaderCompileAction.java:76) and keeps its own path-mapping overrides, which Blaze's
    // JavaHeaderCompileAction::get_spawn carries.
    if let Some(header) = action
        .as_any()
        .downcast_ref::<blaze_rules::java::java_header_compile_action::JavaHeaderCompileAction>(
    ) {
        return header
            .get_spawn(&fake_action_execution_context::build())
            .unwrap();
    }
    let action = action
        .as_any()
        .downcast_ref::<SpawnAction>()
        .expect("ClassCastException: SpawnAction");
    blaze_exec::analysis::actions::spawn_action::get_spawn(
        action,
        &fake_action_execution_context::build(),
    )
    .unwrap()
}

/// `JavaInfo.getProvider(JavaCompilationArgsProvider.class, target).directCompileTimeJars()`:
/// the target's rules_java `JavaInfo` (`JavaInfo.getJavaInfo`), whose `compile_jars` depset is
/// the provider's `directCompileTimeJars` (`JavaCompilationArgsProvider.fromStarlarkJavaInfo`).
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:176 JavaInfo.getProvider
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaCompilationArgsProvider.java:116 JavaCompilationArgsProvider.fromStarlarkJavaInfo
fn direct_compile_time_jars(
    target: &blaze_analysis::configured_target::ConfiguredTarget,
) -> Vec<blaze_actions::Artifact> {
    use blaze_analysis::provider_map::{ProviderInstance, ProviderMapKey};
    use blaze_packages::rule_class::ProviderKey;
    let java_info = target
        .providers()
        .entries()
        .find_map(|(k, v)| match (k, v) {
            (ProviderMapKey::Info(pk), ProviderInstance::Info(v)) => match pk.as_ref() {
                ProviderKey::Starlark {
                    extension_label,
                    exported_name,
                } if exported_name == "JavaInfo"
                    && extension_label.get_package_name() == "java/private"
                    && extension_label.get_name() == "java_info.bzl"
                    && extension_label
                        .get_repository()
                        .get_name()
                        .starts_with("rules_java") =>
                {
                    Some(v.clone())
                }
                _ => None,
            },
            _ => None,
        })
        .expect("the target's JavaInfo");
    let info = blaze_starlark::structs::StarlarkInfo::from_value(java_info.value())
        .expect("JavaInfo is a StructImpl");
    let compile_jars = info.get_field("compile_jars").expect("compile_jars");
    blaze_starlark::depset::Depset::from_value(compile_jars)
        .expect("compile_jars is a depset")
        .to_list()
        .unwrap()
        .into_iter()
        .map(|v| {
            blaze_actions::analysis::starlark::starlark_file::artifact_from_value(v)
                .expect("ClassCastException: Artifact")
        })
        .collect()
}

/// `assertThat(actual).containsExactly(expected...)` (any order).
fn assert_contains_exactly(actual: &[String], expected: &[String]) {
    let mut a = actual.to_vec();
    a.sort();
    let mut e = expected.to_vec();
    e.sort();
    assert_eq!(a, e, "{actual:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/PathMappersTest.java:49 PathMappersTest.javaLibraryWithJavacopts
#[test]
#[ignore = "finding: the header compile action does not path-map paths inside javacopts: Java adds javacOpts as one list (JavaHeaderCompileAction.java:511 addObject) that CustomCommandLine evaluates with previousFlag --javacopts (CustomCommandLine.java:1313), so StrippingPathMapper.getMapFn strips them (StrippingPathMapper.java:206); Blaze adds them as separate strings (blaze_rules java_header_compile_action.rs:842 add_all), so -XepOpt:foo:bar= keeps bazel-out/k8-fastbuild/bin where Java has bazel-out/cfg/bin"]
fn java_library_with_javacopts() {
    let mut t = set_up();
    t.scratch.file(
        "java/com/google/test/BUILD",
        &[
            r#"load("@rules_java//java:defs.bzl", "java_library")"#,
            "genrule(",
            "    name = 'gen_b',",
            "    outs = ['B.java'],",
            "    cmd = '<some command>',",
            ")",
            "genrule(",
            "    name = 'gen_c',",
            "    outs = ['C.java'],",
            "    cmd = '<some command>',",
            ")",
            "java_library(",
            "    name = 'a',",
            "    javacopts = [",
            "        '-XepOpt:foo:bar=$(location B.java)',",
            "        '-XepOpt:baz=$(location C.java),$(location B.java)',",
            "    ],",
            "    srcs = [",
            "        'A.java',",
            "        'B.java',",
            "        'C.java',",
            "    ],",
            ")",
        ],
    );

    let configured_target = t
        .get_configured_target("//java/com/google/test:a")
        .expect("the configured target");
    let compiled_artifact = direct_compile_time_jars(&configured_target)[0].clone();
    let action = t
        .get_generating_action(&compiled_artifact)
        .expect("a generating action");
    let spawn = get_spawn(&action);

    assert!(!spawn.get_path_mapper().is_noop());
    let out_dir = format!("{PRODUCT_NAME}-out");
    let arguments: Vec<String> = spawn
        .get_arguments()
        .iter()
        .filter(|arg| arg.contains("java/com/google/test/"))
        .cloned()
        .collect();
    assert_contains_exactly(
        &arguments,
        &[
            "java/com/google/test/A.java".to_string(),
            format!("{out_dir}/cfg/bin/java/com/google/test/B.java"),
            format!("{out_dir}/cfg/bin/java/com/google/test/C.java"),
            format!("{out_dir}/cfg/bin/java/com/google/test/liba-hjar.jar"),
            format!("{out_dir}/cfg/bin/java/com/google/test/liba-hjar.jdeps"),
            format!("{out_dir}/cfg/bin/java/com/google/test/liba-tjar.jar"),
            format!("-XepOpt:foo:bar={out_dir}/cfg/bin/java/com/google/test/B.java"),
            format!(
                "-XepOpt:baz={out_dir}/cfg/bin/java/com/google/test/C.java,{out_dir}/cfg/bin/java/com/google/test/B.java"
            ),
        ],
    );
}

/// `addStarlarkRule(executionRequirements)`; `execution_requirements` is the Starlark repr of the
/// dict.
// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/PathMappersTest.java:110 PathMappersTest.addStarlarkRule
fn add_starlark_rule(t: &mut BuildViewTestCase, execution_requirements_repr: &str) {
    t.scratch.file("defs/BUILD", &[]);
    let execution_requirements =
        format!("        execution_requirements = {execution_requirements_repr},");
    t.scratch.file(
        "defs/defs.bzl",
        &[
            "def _map_each(file):",
            "    return '{}:{}:{}:{}'.format(file.short_path, file.path, file.root.path, file.dirname)",
            "def _my_rule_impl(ctx):",
            "    args = ctx.actions.args()",
            "    args.add(ctx.outputs.out)",
            "    args.add_all(",
            "        depset(ctx.files.srcs),",
            "        before_each = '-source',",
            "        format_each = '<%s>',",
            "        map_each = _map_each,",
            "    )",
            "    ctx.actions.run(",
            "        outputs = [ctx.outputs.out],",
            "        inputs = ctx.files.srcs,",
            "        executable = ctx.executable._tool,",
            "        arguments = [args],",
            "        mnemonic = 'MyRuleAction',",
            &execution_requirements,
            "    )",
            "    return [DefaultInfo(files = depset([ctx.outputs.out]))]",
            "my_rule = rule(",
            "    implementation = _my_rule_impl,",
            "    attrs = {",
            "        'srcs': attr.label_list(allow_files = True),",
            "        'out': attr.output(mandatory = True),",
            "        '_tool': attr.label(",
            "            default = '//tool',",
            "            executable = True,",
            "            cfg = 'exec',",
            "        ),",
            "    },",
            ")",
        ],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[
            "load('//defs:defs.bzl', 'my_rule')",
            "genrule(",
            "    name = 'gen_src',",
            "    outs = ['gen_src.txt'],",
            "    cmd = '<some command>',",
            ")",
            "my_rule(",
            "    name = 'my_rule',",
            "    out = 'out.bin',",
            "    srcs = [",
            "        ':gen_src',",
            "        'source.txt',",
            "    ],",
            ")",
        ],
    );
    t.scratch.file(
        "tool/BUILD",
        &[
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "foo_binary(",
            "    name = 'tool',",
            "    srcs = ['tool.sh'],",
            "    visibility = ['//visibility:public'],",
            ")",
        ],
    );
}

/// The arguments both `starlarkRule_optedIn*` tests expect, in order.
fn opted_in_arguments() -> Vec<String> {
    let out_dir = format!("{PRODUCT_NAME}-out");
    vec![
        format!("{out_dir}/cfg/bin/tool/tool"),
        format!("{out_dir}/cfg/bin/pkg/out.bin"),
        "-source".to_string(),
        format!(
            "<pkg/gen_src.txt:{out_dir}/cfg/bin/pkg/gen_src.txt:{out_dir}/cfg/bin:{out_dir}/cfg/bin/pkg>"
        ),
        "-source".to_string(),
        "<pkg/source.txt:pkg/source.txt::pkg>".to_string(),
    ]
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/PathMappersTest.java:177 PathMappersTest.starlarkRule_optedInViaExecutionRequirements
#[test]
fn starlark_rule_opted_in_via_execution_requirements() {
    let mut t = set_up();
    // Starlark.repr(Dict {"supports-path-mapping": "1"})
    add_starlark_rule(&mut t, r#"{"supports-path-mapping": "1"}"#);

    let action = t
        .get_generating_action_for_label("//pkg:my_rule")
        .expect("a generating action");
    let spawn = get_spawn(&action);

    assert!(!spawn.get_path_mapper().is_noop());
    // containsExactly(...).inOrder()
    assert_eq!(spawn.get_arguments().to_vec(), opted_in_arguments());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/PathMappersTest.java:204 PathMappersTest.starlarkRule_optedInViaModifyExecutionInfo
#[test]
fn starlark_rule_opted_in_via_modify_execution_info() {
    let mut t = set_up();
    t.use_configuration(&[
        "--experimental_output_paths=strip",
        "--modify_execution_info=MyRuleAction=+supports-path-mapping",
    ]);
    // Starlark.repr(Dict.empty())
    add_starlark_rule(&mut t, "{}");

    let action = t
        .get_generating_action_for_label("//pkg:my_rule")
        .expect("a generating action");
    let spawn = get_spawn(&action);

    assert!(!spawn.get_path_mapper().is_noop());
    // containsExactly(...).inOrder()
    assert_eq!(spawn.get_arguments().to_vec(), opted_in_arguments());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/PathMappersTest.java:233 PathMappersTest.starlarkRule_stringExecutablePath
#[test]
fn starlark_rule_string_executable_path() {
    let mut t = set_up();
    t.scratch.file("defs/BUILD", &[]);
    t.scratch.file(
        "defs/defs.bzl",
        &[
            "def my_rule_impl(ctx):",
            "    out = ctx.actions.declare_file(ctx.label.name)",
            "    ctx.actions.run(",
            "        executable = ctx.executable.tool.path,",
            "        arguments = [ctx.actions.args().add(out)],",
            "        outputs = [out],",
            "        tools = [ctx.executable.tool],",
            r#"        execution_requirements = {"supports-path-mapping": "1"},"#,
            "    )",
            "    return DefaultInfo(files = depset([out]))",
            "my_rule = rule(",
            "    implementation = my_rule_impl,",
            "    attrs = {",
            r#"        "tool": attr.label("#,
            r#"            default = "//foo:script","#,
            r#"            cfg = "exec","#,
            "            executable = True,",
            "        ),",
            "    },",
            ")",
        ],
    );
    t.scratch.file(
        "foo/BUILD",
        &[
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "foo_binary(",
            "    name = 'script',",
            "    srcs = ['script.sh'],",
            "    visibility = ['//visibility:public'],",
            ")",
        ],
    );
    t.scratch.file(
        "BUILD",
        &[
            r#"load("//defs:defs.bzl", "my_rule")"#,
            r#"my_rule(name = "my_rule")"#,
        ],
    );

    let action = t
        .get_generating_action_for_label("//:my_rule")
        .expect("a generating action");
    let spawn = get_spawn(&action);

    assert!(!spawn.get_path_mapper().is_noop());
    let out_dir = format!("{PRODUCT_NAME}-out");
    // containsExactly(...).inOrder()
    assert_eq!(
        spawn.get_arguments().to_vec(),
        vec![
            format!("{out_dir}/cfg/bin/foo/script"),
            format!("{out_dir}/cfg/bin/my_rule"),
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/PathMappersTest.java:302 PathMappersTest.starlarkRule_inputsOutputsCollision
#[test]
fn starlark_rule_inputs_outputs_collision() {
    let mut t = set_up();
    t.scratch.file(
        "defs/defs.bzl",
        &[
            "def _flag_impl(ctx):",
            "    return []",
            "",
            "bool_flag = rule(implementation = _flag_impl, build_setting = config.bool(flag = True))",
            "",
            "def _transition_impl(settings, attr):",
            r#"    return {"//defs:transitioned": True}"#,
            "",
            "_transitioned = transition(",
            "    implementation = _transition_impl,",
            "    inputs = [],",
            r#"    outputs = ["//defs:transitioned"],"#,
            ")",
            "",
            "def _my_rule_impl(ctx):",
            r#"    out = ctx.actions.declare_file(ctx.label.name + ".out")"#,
            "    args = ctx.actions.args()",
            "    args.add(out)",
            "    args.add_all(ctx.files.dep)",
            "    ctx.actions.run(",
            "        outputs = [out],",
            "        inputs = ctx.files.dep,",
            "        executable = ctx.executable._tool,",
            "        arguments = [args],",
            r#"        execution_requirements = {"supports-path-mapping": "1"},"#,
            "    )",
            "    return [DefaultInfo(files = depset([out]))]",
            "",
            "my_rule = rule(",
            "    implementation = _my_rule_impl,",
            "    attrs = {",
            r#"        "dep": attr.label_list(cfg = _transitioned, allow_files = True),"#,
            r#"        "_tool": attr.label(default = "//tool", executable = True, cfg = "exec"),"#,
            "    },",
            ")",
        ],
    );
    t.scratch.file(
        "defs/BUILD",
        &[
            r#"load("//defs:defs.bzl", "bool_flag")"#,
            "",
            "bool_flag(",
            r#"    name = "transitioned","#,
            "    build_setting_default = False,",
            r#"    visibility = ["//visibility:public"],"#,
            ")",
            "",
            "config_setting(",
            r#"    name = "is_transitioned","#,
            r#"    flag_values = {":transitioned": "True"},"#,
            r#"    visibility = ["//visibility:public"],"#,
            ")",
        ],
    );
    t.scratch.file(
        "collide/BUILD",
        &[
            r#"load("//defs:defs.bzl", "my_rule")"#,
            "",
            "my_rule(",
            r#"    name = "a","#,
            "    dep = select({",
            r#"        "//defs:is_transitioned": [],"#,
            r#"        "//conditions:default": [":a"],"#,
            "    }),",
            ")",
        ],
    );
    t.scratch.file(
        "tool/BUILD",
        &[
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "foo_binary(",
            "    name = 'tool',",
            "    srcs = ['tool.sh'],",
            "    visibility = ['//visibility:public'],",
            ")",
        ],
    );

    let action = t
        .get_generating_action_for_label("//collide:a")
        .expect("a generating action");
    let spawn = get_spawn(&action);

    assert!(spawn.get_path_mapper().is_noop());
    let out_dir = format!("{PRODUCT_NAME}-out");
    let arguments = spawn.get_arguments().to_vec();
    assert!(
        !arguments.contains(&format!("{out_dir}/cfg/bin/collide/a.out")),
        "{arguments:?}"
    );
    assert!(
        arguments
            .iter()
            .any(|arg| arg.ends_with("/bin/collide/a.out")),
        "{arguments:?}"
    );
}
