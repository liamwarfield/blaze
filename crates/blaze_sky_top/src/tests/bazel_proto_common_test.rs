//! Port of `rules/proto/BazelProtoCommonTest.java` (src/test/java): `proto_common.compile`
//! from a Starlark rule.

use blaze_actions::analysis::actions::spawn_action::ResourceSet;
use blaze_shell::util::os::OS;
use blaze_util::java_regex::Pattern;
use indexmap::IndexMap;

use crate::testing::BuildViewTestCase;
use crate::testing::analysis_mock::{MockProtoSupport, PLATFORM_LABEL};
use crate::testing::test_constants::LOAD_PROTO_LANG_TOOLCHAIN;

// Java: src/test/java/com/google/devtools/build/lib/rules/proto/BazelProtoCommonTest.java:37 BazelProtoCommonTest

/// `MATCHES_REGEX` with Truth's `containsExactly(...).inOrder()`: `actual` has exactly one
/// element per pattern, and the element at each position fully matches the pattern there
/// (`Pattern.matches(expected, actual)`).
// Java: src/test/java/com/google/devtools/build/lib/rules/proto/BazelProtoCommonTest.java:38 BazelProtoCommonTest.MATCHES_REGEX
fn assert_matches_exactly_in_order(actual: &[String], patterns: &[&str]) {
    let matches = |a: &str, b: &str| {
        Pattern::compile(b, 0)
            .unwrap_or_else(|e| panic!("bad pattern {b}: {e}"))
            .matches(a)
    };
    assert_eq!(
        actual.len(),
        patterns.len(),
        "{actual:?} does not have one element per pattern of {patterns:?}"
    );
    for (a, b) in actual.iter().zip(patterns) {
        assert!(matches(a, b), "{actual:?}: {a:?} does not match {b:?}");
    }
}

/// `ResourceSet.createWithRamCpu(memoryMb, cpu)`: the resources `{memory, cpu}`, no local tests.
// PORT: blaze_actions' spawn_action::ResourceSet has no createWithRamCpu (blaze_exec's ResourceSet has it, resource_set.rs:33); this sets the fields as ResourceSet.java:51 does.
fn create_with_ram_cpu(memory_mb: f64, cpu: f64) -> ResourceSet {
    ResourceSet {
        memory_mb,
        cpu_usage: cpu,
        extra_resource_usage: IndexMap::new(),
        local_test_count: 0,
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/proto/BazelProtoCommonTest.java:42 BazelProtoCommonTest.setup
fn setup(t: &mut BuildViewTestCase) {
    MockProtoSupport::setup(&t.mock_tools_config);
    t.invalidate_packages();

    t.scratch.file(
        "third_party/x/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_cc//cc:cc_library.bzl", "cc_library")
load("@com_google_protobuf//bazel:proto_library.bzl", "proto_library")
licenses(['unencumbered'])
cc_binary(name = 'plugin', srcs = ['plugin.cc'])
cc_library(name = 'runtime', srcs = ['runtime.cc'])
filegroup(name = 'descriptors', srcs = ['metadata.proto', 'descriptor.proto'])
filegroup(name = 'any', srcs = ['any.proto'])
filegroup(name = 'something', srcs = ['something.proto'])
proto_library(name = 'mixed', srcs = [':descriptors', ':something'])
proto_library(name = 'denied', srcs = [':descriptors', ':any'])
"#],
    );
    t.scratch.file(
        "foo/BUILD",
        &[
            LOAD_PROTO_LANG_TOOLCHAIN,
            "proto_lang_toolchain(",
            "    name = 'toolchain',",
            "    command_line = '--java_out=param1,param2:$(OUT)',",
            "    plugin_format_flag = '--plugin=%s',",
            "    plugin = '//third_party/x:plugin',",
            "    runtime = '//third_party/x:runtime',",
            "    blacklisted_protos = ['//third_party/x:denied'],",
            "    progress_message = 'Progress Message %{label}',",
            "    mnemonic = 'MyMnemonic',",
            concat!(
                "    allowlist_different_package =",
                " '//tools/allowlists/proto_library_allowlists:lang_proto_library_allowed_in_different_package'"
            ),
            ")",
            "proto_lang_toolchain(",
            "    name = 'toolchain_noplugin',",
            "    command_line = '--java_out=param1,param2:$(OUT)',",
            "    runtime = '//third_party/x:runtime',",
            "    blacklisted_protos = ['//third_party/x:denied'],",
            "    progress_message = 'Progress Message %{label}',",
            "    mnemonic = 'MyMnemonic',",
            ")",
        ],
    );

    t.mock_tools_config.overwrite(
        "tools/allowlists/proto_library_allowlists/BUILD",
        &[r#"package_group(
    name='lang_proto_library_allowed_in_different_package',
    packages=['//...', '-//test/...'],
)
"#],
    );

    t.scratch.file(
        "foo/generate.bzl",
        &[
            r#"load("@com_google_protobuf//bazel/common:proto_info.bzl", "ProtoInfo")
load("@com_google_protobuf//bazel/common:proto_common.bzl", "proto_common")
load("@com_google_protobuf//bazel/common:proto_lang_toolchain_info.bzl", "ProtoLangToolchainInfo")
def _resource_set_callback(os, inputs_size):
   return {'memory': 25 + 0.15 * inputs_size, 'cpu': 1}
def _impl(ctx):
  outfile = ctx.actions.declare_file('out')
  kwargs = {}
  if ctx.attr.plugin_output == 'single':
    kwargs['plugin_output'] = outfile.path
  elif ctx.attr.plugin_output == 'multiple':
    kwargs['plugin_output'] = ctx.genfiles_dir.path
  elif ctx.attr.plugin_output == 'wrong':
    kwargs['plugin_output'] = ctx.genfiles_dir.path + '///'
  if ctx.attr.additional_args:
    additional_args = ctx.actions.args()
    additional_args.add_all(ctx.attr.additional_args)
    kwargs['additional_args'] = additional_args
  if ctx.files.additional_tools:
    kwargs['additional_tools'] = ctx.files.additional_tools
  if ctx.files.additional_inputs:
    kwargs['additional_inputs'] = depset(ctx.files.additional_inputs)
  if ctx.attr.use_resource_set:
    kwargs['resource_set'] = _resource_set_callback
  if ctx.attr.progress_message:
    kwargs['experimental_progress_message'] = ctx.attr.progress_message
  proto_common.compile(
    ctx.actions,
    ctx.attr.proto_dep[ProtoInfo],
    ctx.attr.toolchain[ProtoLangToolchainInfo],
    [outfile],
    **kwargs)
  return [DefaultInfo(files = depset([outfile]))]
compile_rule = rule(_impl,
  attrs = {
     'proto_dep': attr.label(),
     'plugin_output': attr.string(),
     'toolchain': attr.label(default = '//foo:toolchain'),
     'additional_args': attr.string_list(),
     'additional_tools': attr.label_list(cfg = 'exec'),
     'additional_inputs': attr.label_list(allow_files = True),
     'use_resource_set': attr.bool(),
     'progress_message': attr.string(),
  })
"#,
        ],
    );
}

/// Verifies usage of `proto_common.compile` with `resource_set` parameter.
// Java: src/test/java/com/google/devtools/build/lib/rules/proto/BazelProtoCommonTest.java:148 BazelProtoCommonTest.protoCommonCompile_resourceSet
#[test]
fn proto_common_compile_resource_set() {
    let mut t = BuildViewTestCase::new();
    setup(&mut t);
    t.scratch.file(
        "bar/BUILD",
        &[
            "load('@com_google_protobuf//bazel:proto_library.bzl', 'proto_library')",
            "load('//foo:generate.bzl', 'compile_rule')",
            "proto_library(name = 'proto', srcs = ['A.proto'])",
            "compile_rule(name = 'simple', proto_dep = ':proto', use_resource_set = True)",
        ],
    );

    let target = t
        .get_configured_target("//bar:simple")
        .expect("//bar:simple");

    let out = t.get_bin_artifact("out", &target);
    let spawn_action = t
        .get_generating_spawn_action(&out)
        .expect("a generating action");
    let builder = spawn_action
        .get_resource_set_builder()
        .expect("a resource set builder");
    assert_eq!(
        builder.build_resource_set(OS::Darwin, 0),
        Ok(create_with_ram_cpu(25.0, 1.0))
    );
    assert_eq!(
        builder.build_resource_set(OS::Linux, 2),
        Ok(create_with_ram_cpu(25.3, 1.0))
    );
}

/// Verifies `proto_common.compile` correctly handles external `proto_library`-es.
///
/// The four `@TestParameters` cases run in turn, each on a new test case (Java makes a new
/// instance, with its own `setup`, for each).
// Java: src/test/java/com/google/devtools/build/lib/rules/proto/BazelProtoCommonTest.java:178 BazelProtoCommonTest.protoCommonCompile_externalProtoLibrary
#[test]
fn proto_common_compile_external_proto_library() {
    let cases: [(bool, bool, &[&str]); 4] = [
        (false, false, &["-Iexternal/foo\\+"]),
        (
            false,
            true,
            &["-Ibl?azel?-out/k8-fastbuild/bin/external/foo\\+"],
        ),
        (true, false, &["-I../foo\\+"]),
        (true, true, &["-Ibl?azel?-out/foo\\+/k8-fastbuild/bin"]),
    ];
    for (sibling, generated, expected_flags) in cases {
        let mut t = BuildViewTestCase::new();
        setup(&mut t);
        // PORT: `analysisMock.isThisBazel()` is always true here (the mock is Bazel's).
        if sibling {
            t.set_build_language_options(&["--experimental_sibling_repository_layout"]);
        }
        // PORT: Java's `/foo` is on the test's in-memory file system; Blaze's tests use the real
        // one, so the repository is `foo` next to the workspace, in the test's own directory (as
        // in compile_build_variables_test.rs).
        let foo = t
            .root_directory
            .get_parent_directory()
            .expect("the workspace has a parent")
            .get_child("foo")
            .get_path_string()
            .to_owned();
        let override_line = format!("local_path_override(module_name = 'foo', path = '{foo}')");
        t.scratch.append_file(
            "MODULE.bazel",
            &["bazel_dep(name = 'foo')", override_line.as_str()],
        );
        t.scratch
            .file(&format!("{foo}/MODULE.bazel"), &["module(name = 'foo')"]);
        t.scratch.file(
            &format!("{foo}/e/BUILD"),
            &[
                "load('@com_google_protobuf//bazel:proto_library.bzl', 'proto_library')",
                "proto_library(name='e', srcs=['E.proto'])",
                if generated {
                    "genrule(name = 'generate', srcs = ['A.txt'], cmd = '', outs = ['E.proto'])"
                } else {
                    ""
                },
            ],
        );
        t.scratch.file(
            "bar/BUILD",
            &[
                "load('@com_google_protobuf//bazel:proto_library.bzl', 'proto_library')",
                "load('//foo:generate.bzl', 'compile_rule')",
                "proto_library(name = 'proto', srcs = ['A.proto'], deps = ['@foo//e:e'])",
                "compile_rule(name = 'simple', proto_dep = ':proto')",
            ],
        );
        t.invalidate_packages();
        let platforms = format!("--platforms={PLATFORM_LABEL}");
        let override_name =
            format!("--experimental_override_name_platform_in_output_dir={PLATFORM_LABEL}=k8");
        t.use_configuration(&[
            &platforms,
            "--experimental_platform_in_output_dir",
            &override_name,
        ]);

        let target = t
            .get_configured_target("//bar:simple")
            .expect("//bar:simple");

        let out = t.get_bin_artifact("out", &target);
        let spawn_action = t
            .get_generating_spawn_action(&out)
            .expect("a generating action");
        let cmd_line = spawn_action
            .get_remaining_arguments()
            .expect("the command line expands");
        assert_matches_exactly_in_order(
            &cmd_line,
            &[
                "--plugin=bl?azel?-out/[^/]*-exec/bin/third_party/x/plugin",
                expected_flags[0],
                "-I.",
                "bar/A.proto",
            ],
        );
    }
}
