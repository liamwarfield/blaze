//! Path mapping (`--experimental_output_paths=strip`) of the javacopts of the Javac action and of
//! the `--resources` values of the resource jar action.
//!
//! No Java test covers either command line under path stripping at the pin:
//! `PathMappersTest.javaLibraryWithJavacopts` checks only the header compile action (its port is
//! `path_mappers_test.rs`), `JavaCompileActionBuilderTest` has no path-mapping test, and there is
//! no `ResourceJarActionBuilderTest`. The expectations come from the oracle (Bazel 9.3.2) on the
//! same package, `java/p` below, in a workspace with brotli's module setup and rules_java 9.1.0:
//!
//! - Javac: `bazel build //java/p:a --experimental_output_paths=strip --materialize_param_files
//!   --strategy=Javac=sandboxed`, then the flag-line params file
//!   `bazel-out/k8-fastbuild/bin/java/p/liba-class.jar-0.params`, recorded as
//!   `~/.cache/blaze/work/query-6/pm-oracle-javac-liba-class.jar-0.params`.
//! - JavaResourceJar: `bazel aquery --experimental_output_paths=strip 'mnemonic("Javac|JavaResourceJar",
//!   //java/p:all)'`, recorded as `~/.cache/blaze/work/query-6/pm-oracle.txt`.
//!
//! The oracle's paths start with `bazel-out`; the harness's product name gives `{PRODUCT_NAME}-out`.
//! Only the arguments naming `java/p/` are compared (the toolchain's own arguments differ between
//! the harness's mock toolchain and rules_java's).

use blaze_actions::actions::action::Action;
use blaze_actions::actions::action::CommandAction;
use blaze_actions::actions::command_line_limits::CommandLineLimits;
use blaze_actions::analysis::actions::path_mappers;
use blaze_actions::analysis::actions::spawn_action::SpawnActionConfiguration;
use blaze_analysis::rule::config_util::ConfigurationSpawnActionConfiguration;
use blaze_rules::java::java_compile_action::JavaCompileAction;

use crate::testing::BuildViewTestCase;
use crate::testing::analysis_mock::PRODUCT_NAME;

/// `PathMappersTest.setUp`: a `BuildViewTestCase` with `--experimental_output_paths=strip`, and
/// the package of the oracle probe.
fn set_up() -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    t.use_configuration(&["--experimental_output_paths=strip"]);
    t.scratch.file(
        "java/p/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")

genrule(
    name = "gen_b",
    outs = ["B.java"],
    cmd = "touch $@",
)

genrule(
    name = "gen_r",
    outs = ["res.txt"],
    cmd = "touch $@",
)

genrule(
    name = "gen_s",
    outs = ["sub/res2.txt"],
    cmd = "touch $@",
)

java_library(
    name = "a",
    srcs = [
        "A.java",
        "B.java",
    ],
    javacopts = ["-XepOpt:foo:bar=$(location B.java)"],
    resources = [":gen_r"],
)

java_library(
    name = "s",
    srcs = ["A.java"],
    resource_strip_prefix = "java/p/sub",
    resources = [":gen_s"],
)
"#],
    );
    t.scratch.file("java/p/A.java", &["package p; class A {}"]);
    t
}

fn java_p_arguments(arguments: &[String]) -> Vec<String> {
    arguments
        .iter()
        .filter(|arg| arg.contains("java/p/"))
        .cloned()
        .collect()
}

/// The flag line of the Javac action of `//java/p:a` as its spawn writes it to the first params
/// file.
///
/// Java: aquery cannot show it. `JavaCompileAction.getArguments` (JavaCompileAction.java:697) is
/// `getCommandLines().allArguments()`, without a path mapper, so aquery prints unmapped paths;
/// the action maps them only where it builds its spawn (`getReducedSpawn`,
/// JavaCompileAction.java:313, and `getFullSpawn`, :367): `PathMappers.create(this,
/// getOutputPathsMode(configuration), false, inputMetadataProvider)`, then
/// `getCommandLines().expand(...)`. This does the same with the public pieces. The input
/// metadata provider is null: `StrippingPathMapper.haveSameDigest` answers false for a null
/// provider, as it does for the empty `FakeActionInputFileCache` of the Java tests.
fn javac_flag_line(t: &mut BuildViewTestCase) -> Vec<String> {
    let target = t
        .get_configured_target("//java/p:a")
        .expect("the configured target");
    let class_jar = t.get_bin_artifact("liba-class.jar", &target);
    let action = t
        .get_generating_action(&class_jar)
        .expect("the Javac action");
    let javac = action
        .as_any()
        .downcast_ref::<JavaCompileAction>()
        .expect("ClassCastException: JavaCompileAction");
    let configuration = t.get_target_configuration();
    let output_paths_mode =
        ConfigurationSpawnActionConfiguration(configuration.clone()).get_output_paths_mode();
    let path_mapper = path_mappers::create(javac, output_paths_mode, false, None);
    assert!(!path_mapper.is_noop());
    let expanded = javac
        .get_command_lines()
        .expand(
            None,
            javac.get_primary_output().get_exec_path(),
            path_mapper.as_ref(),
            &CommandLineLimits {
                max_length: configuration.get_command_line_limits_max_length() as i64,
            },
        )
        .expect("the command lines expand");
    expanded.get_param_files()[0].get_arguments().to_vec()
}

/// `getArguments()` of the resource jar action of `target` (`SpawnAction.getArguments`,
/// SpawnAction.java:207, maps paths: what aquery prints).
fn resource_jar_arguments(t: &mut BuildViewTestCase, label: &str, jar: &str) -> Vec<String> {
    let target = t
        .get_configured_target(label)
        .expect("the configured target");
    let action = t
        .get_generating_action_for_output(&target, jar)
        .expect("the resource jar action");
    assert_eq!(action.get_mnemonic(), "JavaResourceJar");
    let spawn_action = action
        .as_any()
        .downcast_ref::<blaze_actions::analysis::actions::spawn_action::SpawnAction>()
        .expect("ClassCastException: SpawnAction");
    spawn_action.get_arguments().expect("the arguments")
}

// Oracle: ~/.cache/blaze/work/query-6/pm-oracle-javac-liba-class.jar-0.params (no Java test).
#[test]
fn javac_javacopts_are_path_mapped() {
    let mut t = set_up();
    let out_dir = format!("{PRODUCT_NAME}-out");
    let flag_line = javac_flag_line(&mut t);
    assert_eq!(
        java_p_arguments(&flag_line),
        vec![
            format!("{out_dir}/cfg/bin/java/p/liba-class.jar"),
            format!("{out_dir}/cfg/bin/java/p/liba-native-header.jar"),
            format!("{out_dir}/cfg/bin/java/p/liba.jar_manifest_proto"),
            format!("{out_dir}/cfg/bin/java/p/liba.jdeps"),
            "java/p/A.java".to_string(),
            format!("{out_dir}/cfg/bin/java/p/B.java"),
            format!("-XepOpt:foo:bar={out_dir}/cfg/bin/java/p/B.java"),
        ],
        "{flag_line:?}"
    );
}

// Oracle: ~/.cache/blaze/work/query-6/pm-oracle.txt, actions 'Building Java resource jar' of
// //java/p:a and //java/p:s (no Java test). `a`'s resource takes its default path (the list after
// "--resources" at ResourceJarActionBuilder.java:174); `s`'s does not (the list at :166).
#[test]
fn resource_jar_resources_are_path_mapped() {
    let mut t = set_up();
    let out_dir = format!("{PRODUCT_NAME}-out");
    let a = resource_jar_arguments(&mut t, "//java/p:a", "java/p/liba.jar");
    assert_eq!(
        java_p_arguments(&a),
        vec![
            format!("{out_dir}/cfg/bin/java/p/liba.jar"),
            format!("{out_dir}/cfg/bin/java/p/liba-class.jar"),
            format!("{out_dir}/cfg/bin/java/p/res.txt:p/res.txt"),
        ],
        "{a:?}"
    );
    let s = resource_jar_arguments(&mut t, "//java/p:s", "java/p/libs.jar");
    assert_eq!(
        java_p_arguments(&s),
        vec![
            format!("{out_dir}/cfg/bin/java/p/libs.jar"),
            format!("{out_dir}/cfg/bin/java/p/libs-class.jar"),
            format!("{out_dir}/cfg/bin/java/p/sub/res2.txt:res2.txt"),
        ],
        "{s:?}"
    );
}
