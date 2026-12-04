//! Port of `src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java`
//! (Starlark functions relating to rule implementation: `ctx.actions.*`, `ctx.runfiles`, `Args`),
//! the cases that evaluate against a rule context (`createRuleContext` + `ev`, which is
//! `BuildViewTestCase::with_rule_context_eval`) or analyze targets.
//!
//! `ruleContext.getRuleContext().getAnalysisEnvironment().getRegisteredActions()` after `ev.exec`
//! is `with_rule_context_eval_registering_actions`: Blaze builds an action holding Starlark values
//! once the module is frozen, so the actions are read after the evaluation.

use blaze_actions::ActionRef;
use blaze_actions::actions::action::{Action, CommandAction};
use blaze_actions::analysis::actions::parameter_file_write_action::ParameterFileWriteAction;
use blaze_actions::analysis::actions::spawn_action::SpawnAction;
use blaze_actions::analysis::actions::template_expansion_action::TemplateExpansionAction;

use crate::testing::{BuildViewTestCase, base_artifact_names};

/// `@Before createBuildFilesAndHostPlatform`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:145 StarlarkRuleImplementationFunctionsTest.createBuildFilesAndHostPlatform
fn set_up() -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    t.scratch
        .file("myinfo/myinfo.bzl", &["MyInfo = provider()"]);
    t.scratch.file("myinfo/BUILD", &[]);
    t.scratch.file(
        "foo/BUILD",
        &[
            r#"load("@rules_java//java:defs.bzl", "java_library")"#,
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "genrule(name = 'foo',",
            "  cmd = 'dummy_cmd',",
            "  srcs = ['a.txt', 'b.img'],",
            "  tools = ['t.exe'],",
            "  outs = ['c.txt'])",
            "genrule(name = 'bar',",
            "  cmd = 'dummy_cmd',",
            "  srcs = [':jl', ':gl'],",
            "  outs = ['d.txt'])",
            "genrule(name = 'baz',",
            "  cmd = 'dummy_cmd',",
            "  outs = ['e.txt'])",
            "java_library(name = 'jl',",
            "  srcs = ['a.java'])",
            "genrule(name = 'gl',",
            "  cmd = 'touch $(OUTS)',",
            "  srcs = ['a.go'],",
            "  outs = [ 'gl.a', 'gl.gcgox', ],",
            "  output_to_bindir = 1,",
            ")",
            "# The target below is used by testResolveCommand and testResolveTools",
            "foo_binary(name = 'mytool',",
            "  srcs = ['mytool.sh'],",
            "  data = ['file1.dat', 'file2.dat'],",
            ")",
            "# The target below is used by testResolveCommand and testResolveTools",
            "genrule(name = 'resolve_me',",
            "  cmd = 'aa',",
            "  tools = [':mytool', 't.exe'],",
            "  srcs = ['file3.dat', 'file4.dat'],",
            "  outs = ['r1.txt', 'r2.txt'],",
            ")",
            "genrule(name = 'mixed_cfgs',",
            "  cmd = 'some_cmd',",
            "  srcs = ['a.txt', ':baz'],",
            "  tools = ['r1.txt'],",
            "  outs = ['out.txt'],",
            ")",
        ],
    );
    // Tests below assume that the actual host OS is reflected in the host platform, but Bazel's
    // test setup forces the host platform to be "linux-x86_64".
    // TestConstants.CONSTRAINTS_PACKAGE_ROOT is "@platforms//"; OS.getCurrent() is LINUX (Blaze
    // runs on Linux x86-64 only).
    t.scratch.file(
        "platforms/BUILD",
        &[
            "platform(",
            "    name = \"host_platform\",",
            "     constraint_values = [",
            "         \"@platforms//os:linux\",",
            "         \"@platforms//cpu:x86_64\",",
            "     ],",
            ")",
        ],
    );
    t.use_configuration(&["--host_platform=//platforms:host_platform"]);
    t
}

/// `(SpawnAction) Iterables.getOnlyElement(actions)`.
fn only_spawn_action(actions: &[ActionRef]) -> &SpawnAction {
    assert_eq!(
        actions.len(),
        1,
        "getOnlyElement: {} actions",
        actions.len()
    );
    as_spawn_action(&actions[0])
}

/// `(SpawnAction) action`.
fn as_spawn_action(action: &ActionRef) -> &SpawnAction {
    action
        .as_any()
        .downcast_ref::<SpawnAction>()
        .expect("ClassCastException: not a SpawnAction")
}

/// `ev.checkEvalErrorContains(msg, lines)` with a rule context of `//foo:foo`.
fn check_eval_error_contains(t: &mut BuildViewTestCase, msg: &str, lines: &[&str]) {
    t.with_rule_context_eval("//foo:foo", |ev| ev.check_eval_error_contains(msg, lines));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:421 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionShellCommandList
#[test]
fn test_create_spawn_action_shell_command_list() {
    let mut t = set_up();
    t.set_build_language_options(&["--incompatible_run_shell_command_string=false"]);
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "ruleContext.actions.run_shell(",
            "  inputs = ruleContext.files.srcs,",
            "  outputs = ruleContext.files.srcs,",
            "  mnemonic = 'DummyMnemonic',",
            "  command = ['dummy_command', '--arg1', '--arg2'],",
            "  progress_message = 'dummy_message')",
        ])
        .unwrap();
    });
    let action = only_spawn_action(&actions);
    assert_eq!(
        action.get_arguments().unwrap(),
        ["dummy_command", "--arg1", "--arg2"]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:488 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionUnknownParam
#[test]
fn test_create_spawn_action_unknown_param() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "run() got unexpected keyword argument 'bad_param'",
        &[
            "f = ruleContext.actions.declare_file('foo.sh')",
            "ruleContext.actions.run(outputs=[], bad_param = 'some text', executable = f)",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:521 StarlarkRuleImplementationFunctionsTest.testRunShellArgumentsWithCommandSequence
#[test]
fn test_run_shell_arguments_with_command_sequence() {
    let mut t = set_up();
    t.set_build_language_options(&["--incompatible_run_shell_command_string=false"]);
    check_eval_error_contains(
        &mut t,
        "'arguments' must be empty if 'command' is a sequence of strings",
        &[
            "ruleContext.actions.run_shell(outputs = ruleContext.files.srcs,",
            "  command = [\"echo\", \"'hello world'\", \"&&\", \"touch\"],",
            "  arguments = [ruleContext.files.srcs[0].path])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1045 StarlarkRuleImplementationFunctionsTest.testBadParamTypeErrorMessage
#[test]
fn test_bad_param_type_error_message() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "got value of type 'int', want 'string or Args'",
        &[
            "ruleContext.actions.write(",
            "  output = ruleContext.files.srcs[0],",
            "  content = 1,",
            "  is_executable = False)",
        ],
    );
}

/// `(TemplateExpansionAction) Iterables.getOnlyElement(actions)`.
fn only_template_expansion_action(actions: &[ActionRef]) -> &TemplateExpansionAction {
    assert_eq!(
        actions.len(),
        1,
        "getOnlyElement: {} actions",
        actions.len()
    );
    actions[0]
        .as_any()
        .downcast_ref::<TemplateExpansionAction>()
        .expect("ClassCastException: not a TemplateExpansionAction")
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1056 StarlarkRuleImplementationFunctionsTest.testCreateTemplateAction
#[test]
fn test_create_template_action() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "ruleContext.actions.expand_template(",
            "  template = ruleContext.files.srcs[0],",
            "  output = ruleContext.files.srcs[1],",
            "  substitutions = {'a': 'b'},",
            "  is_executable = False)",
        ])
        .unwrap();
    });
    let action = only_template_expansion_action(&actions);
    assert_eq!(
        action.get_inputs().get_singleton().get_exec_path_string(),
        "foo/a.txt"
    );
    let outputs = action.get_outputs();
    assert_eq!(outputs.len(), 1, "getOnlyElement");
    assert_eq!(outputs[0].get_exec_path_string(), "foo/b.img");
    let substitutions = action.get_substitutions();
    assert_eq!(substitutions.len(), 1, "getOnlyElement");
    assert_eq!(substitutions[0].get_key(), "a");
    assert_eq!(substitutions[0].get_value().unwrap(), "b");
    assert!(!action.make_executable());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1079 StarlarkRuleImplementationFunctionsTest.testCreateTemplateActionUnicode
#[test]
fn test_create_template_action_unicode() {
    // The following array contains bytes that represent a string of length two when treated as
    // UTF-8 and a string of length four when treated as ISO-8859-1 (a.k.a. Latin 1).
    // `new String(bytes, ISO_8859_1)`: the internal string, one char per byte.
    let internal_string = "\u{c2}\u{a2}\u{c2}\u{a2}";
    let mut t = set_up();
    // In production, Bazel parses Starlark as raw bytes encoded as Latin-1.
    let substitutions_line =
        format!("  substitutions = {{'a{internal_string}': '{internal_string}'}},");
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "ruleContext.actions.expand_template(",
            "  template = ruleContext.files.srcs[0],",
            "  output = ruleContext.files.srcs[1],",
            &substitutions_line,
            "  is_executable = False)",
        ])
        .unwrap();
    });
    let action = only_template_expansion_action(&actions);
    let substitutions = action.get_substitutions();
    assert_eq!(substitutions.len(), 1);
    assert_eq!(substitutions[0].get_key(), format!("a{internal_string}"));
    assert_eq!(substitutions[0].get_value().unwrap(), internal_string);
}

/// `ActionsTestUtil.baseArtifactNames(getRunfileArtifacts(ev.eval(expr)))` for the rule context
/// of `label`: `((Runfiles) runfiles).getAllArtifacts().toList()`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1198 StarlarkRuleImplementationFunctionsTest.getRunfileArtifacts
fn runfile_artifact_names(t: &mut BuildViewTestCase, label: &str, expr: &str) -> Vec<String> {
    t.with_rule_context_eval(label, |ev| {
        let result = ev.eval(&[expr]).unwrap();
        let runfiles = blaze_analysis::starlark::starlark_runfiles::runfiles_from_value(result)
            .expect("ClassCastException: Runfiles");
        base_artifact_names(runfiles.get_all_artifacts().to_list().iter())
    })
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1104 StarlarkRuleImplementationFunctionsTest.testRunfilesAddFromDependencies
#[test]
fn test_runfiles_add_from_dependencies() {
    let mut t = set_up();
    let names = runfile_artifact_names(
        &mut t,
        "//foo:bar",
        "ruleContext.runfiles(collect_default = True)",
    );
    assert!(names.iter().any(|n| n == "libjl.jar"), "{names:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1112 StarlarkRuleImplementationFunctionsTest.testRunfilesBadListGenericType
#[test]
fn test_runfiles_bad_list_generic_type() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "at index 0 of files, got element of type string, want File",
        &["ruleContext.runfiles(files = ['some string'])"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1120 StarlarkRuleImplementationFunctionsTest.testRunfilesBadSetGenericType
#[test]
fn test_runfiles_bad_set_generic_type() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "got a depset of 'int', expected a depset of 'File'",
        &["ruleContext.runfiles(transitive_files=depset([1, 2, 3]))"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1128 StarlarkRuleImplementationFunctionsTest.testRunfilesBadMapGenericType
#[test]
fn test_runfiles_bad_map_generic_type() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        ev.check_eval_error_contains(
            "got dict<int, File> for 'symlinks', want dict<string, File>",
            &["ruleContext.runfiles(symlinks = {123: ruleContext.files.srcs[0]})"],
        );
        ev.check_eval_error_contains(
            "got dict<string, int> for 'symlinks', want dict<string, File>",
            &["ruleContext.runfiles(symlinks = {'some string': 123})"],
        );
        ev.check_eval_error_contains(
            "got dict<int, File> for 'root_symlinks', want dict<string, File>",
            &["ruleContext.runfiles(root_symlinks = {123: ruleContext.files.srcs[0]})"],
        );
        ev.check_eval_error_contains(
            "got dict<string, int> for 'root_symlinks', want dict<string, File>",
            &["ruleContext.runfiles(root_symlinks = {'some string': 123})"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1145 StarlarkRuleImplementationFunctionsTest.testRunfilesArtifactsFromArtifact
#[test]
fn test_runfiles_artifacts_from_artifact() {
    let mut t = set_up();
    let names = runfile_artifact_names(
        &mut t,
        "//foo:foo",
        "ruleContext.runfiles(files = ruleContext.files.tools)",
    );
    assert!(names.iter().any(|n| n == "t.exe"), "{names:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1152 StarlarkRuleImplementationFunctionsTest.testRunfilesArtifactsFromIterableArtifacts
#[test]
fn test_runfiles_artifacts_from_iterable_artifacts() {
    let mut t = set_up();
    let names = runfile_artifact_names(
        &mut t,
        "//foo:foo",
        "ruleContext.runfiles(files = ruleContext.files.srcs)",
    );
    assert_eq!(names, ["a.txt", "b.img"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1160 StarlarkRuleImplementationFunctionsTest.testRunfilesArtifactsFromNestedSetArtifacts
#[test]
fn test_runfiles_artifacts_from_nested_set_artifacts() {
    let mut t = set_up();
    let names = runfile_artifact_names(
        &mut t,
        "//foo:foo",
        "ruleContext.runfiles(transitive_files = depset(ruleContext.files.srcs))",
    );
    assert_eq!(names, ["a.txt", "b.img"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1169 StarlarkRuleImplementationFunctionsTest.testRunfilesArtifactsFromDefaultAndFiles
#[test]
fn test_runfiles_artifacts_from_default_and_files() {
    let mut t = set_up();
    // It would be nice to write [DEFAULT] + ruleContext.files.srcs, but artifacts
    // is an ImmutableList and Starlark interprets it as a tuple.
    let names = runfile_artifact_names(
        &mut t,
        "//foo:bar",
        "ruleContext.runfiles(collect_default = True, files = ruleContext.files.srcs)",
    );
    // From DEFAULT only libjl.jar comes, see testRunfilesAddFromDependencies().
    assert_eq!(names, ["libjl.jar", "gl.a", "gl.gcgox"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1181 StarlarkRuleImplementationFunctionsTest.testRunfilesArtifactsFromSymlink
#[test]
fn test_runfiles_artifacts_from_symlink() {
    let mut t = set_up();
    let names = runfile_artifact_names(
        &mut t,
        "//foo:foo",
        "ruleContext.runfiles(symlinks = {'sym1': ruleContext.files.srcs[0]})",
    );
    assert_eq!(names, ["a.txt"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1189 StarlarkRuleImplementationFunctionsTest.testRunfilesArtifactsFromRootSymlink
#[test]
fn test_runfiles_artifacts_from_root_symlink() {
    let mut t = set_up();
    let names = runfile_artifact_names(
        &mut t,
        "//foo:foo",
        "ruleContext.runfiles(root_symlinks = {'sym1': ruleContext.files.srcs[0]})",
    );
    assert_eq!(names, ["a.txt"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1202 StarlarkRuleImplementationFunctionsTest.testRunfilesBadKeywordArguments
#[test]
fn test_runfiles_bad_keyword_arguments() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "runfiles() got unexpected keyword argument 'bad_keyword'",
        &["ruleContext.runfiles(bad_keyword = '')"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2556 StarlarkRuleImplementationFunctionsTest.testMultipleLazyArgsMixedWithStrings
#[test]
fn test_multiple_lazy_args_mixed_with_strings() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "foo_args = ruleContext.actions.args()",
            "foo_args.add('--foo')",
            "bar_args = ruleContext.actions.args()",
            "bar_args.add('--bar')",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = ['hello', foo_args, 'world', bar_args, 'works'],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ])
        .unwrap();
    });
    let action = only_spawn_action(&actions);
    assert_eq!(
        action.get_arguments().unwrap(),
        ["foo/t.exe", "hello", "--foo", "world", "--bar", "works"]
    );
}

/// `paramFileArgsForAction(action)`: the arguments of the first command line of the action that
/// has a parameter file (`paramFileCommandLineForAction`).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:926 BuildViewTestCase.paramFileArgsForAction
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:911 BuildViewTestCase.paramFileCommandLineForAction
fn param_file_args_for_action(action: &SpawnAction) -> Option<Vec<String>> {
    for pair in action.get_command_lines().unpack() {
        if pair.param_file_info.is_some() {
            return Some(pair.command_line.arguments().unwrap());
        }
    }
    // PORT: not ported, the fallback `paramFileWriteActionForAction` (a ParameterFileWriteAction
    // among the inputs); the case below has a param file in its command lines.
    panic!("unported: BuildViewTestCase.paramFileWriteActionForAction")
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2581 StarlarkRuleImplementationFunctionsTest.testLazyArgsWithParamFile
#[test]
fn test_lazy_args_with_param_file() {
    let mut t = set_up();
    t.scratch.file(
        "test/main_rule.bzl",
        &[
            "def _impl(ctx):",
            "  args = ctx.actions.args()",
            "  args.add('--foo')",
            "  args.use_param_file('--file=%s', use_always=True)",
            "  output=ctx.actions.declare_file('out')",
            "  ctx.actions.run_shell(",
            "    inputs = [output],",
            "    outputs = [output],",
            "    arguments = [args],",
            "    command = 'touch out',",
            "  )",
            "main_rule = rule(implementation = _impl)",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:main_rule.bzl', 'main_rule')",
            "main_rule(name='main')",
        ],
    );
    let ct = t.get_configured_target("//test:main").unwrap();
    let output = t.get_bin_artifact("out", &ct);
    let action = t.get_generating_action(&output).expect("generating action");
    assert_eq!(
        param_file_args_for_action(as_spawn_action(&action)),
        Some(vec!["--foo".to_owned()])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2611 StarlarkRuleImplementationFunctionsTest.testWriteArgsToParamFile
#[test]
fn test_write_args_to_param_file() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "args = ruleContext.actions.args()",
            "args.add('--foo')",
            "output=ruleContext.actions.declare_file('out')",
            "ruleContext.actions.write(",
            "  output=output,",
            "  content=args,",
            ")",
        ])
        .unwrap();
    });
    let param_action = actions
        .iter()
        .find_map(|a| a.as_any().downcast_ref::<ParameterFileWriteAction>())
        .expect("action.isPresent()");
    assert_eq!(param_action.get_arguments().unwrap(), ["--foo"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2632 StarlarkRuleImplementationFunctionsTest.testLazyArgsWithParamFileInvalidFormatString
#[test]
fn test_lazy_args_with_param_file_invalid_format_string() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        ev.check_eval_error_contains(
            "Invalid value for parameter \"param_file_arg\": Expected string with a single \
             \"%s\", got \"--file=\"",
            &["args = ruleContext.actions.args()\nargs.use_param_file('--file=')"],
        );
        ev.check_eval_error_contains(
            "Invalid value for parameter \"param_file_arg\": Expected string with a single \
             \"%s\", got \"--file=%s%s\"",
            &["args = ruleContext.actions.args()\nargs.use_param_file('--file=%s%s')"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2645 StarlarkRuleImplementationFunctionsTest.testLazyArgsWithParamFileInvalidFormat
#[test]
fn test_lazy_args_with_param_file_invalid_format() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "Invalid value for parameter \"format\": Expected one of \"shell\", \"multiline\"",
        &["args = ruleContext.actions.args()\nargs.set_param_file_format('illegal')"],
    );
}

/// `assertThrows(AssertionError.class, () -> getConfiguredTarget(label))`: the message of the
/// fail-fast handler's error.
fn assert_fail_fast(t: &mut BuildViewTestCase, label: &str) -> String {
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        t.get_configured_target(label);
    }))
    .expect_err("expected an AssertionError (an error event with the fail-fast handler)");
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2796 StarlarkRuleImplementationFunctionsTest.testLazyArgsObjectImmutability
#[test]
fn test_lazy_args_object_immutability() {
    let mut t = set_up();
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:rules.bzl', 'main_rule', 'dep_rule')",
            "dep_rule(name = 'dep')",
            "main_rule(name = 'main', deps = [':dep'])",
        ],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _main_impl(ctx):",
            "  dep = ctx.attr.deps[0]",
            "  args = dep[MyInfo].dep_arg",
            "  args.add('hello')",
            "main_rule = rule(",
            "  implementation = _main_impl,",
            "  attrs = {",
            "    'deps': attr.label_list()",
            "  },",
            "  outputs = {'file': 'output.txt'},",
            ")",
            "def _dep_impl(ctx):",
            "  args = ctx.actions.args()",
            "  return [MyInfo(dep_arg = args)]",
            "dep_rule = rule(implementation = _dep_impl)",
        ],
    );
    let e = assert_fail_fast(&mut t, "//test:main");
    assert!(e.contains("trying to mutate a frozen Args value"), "{e}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2948 StarlarkRuleImplementationFunctionsTest.testArgsBuiltTwiceWithExternalLabel
#[test]
fn test_args_built_twice_with_external_label() {
    let mut t = set_up();
    let run = [
        "ruleContext.actions.run(",
        "  inputs = depset(ruleContext.files.srcs),",
        "  outputs = ruleContext.files.srcs,",
        "  arguments = [args],",
        "  executable = ruleContext.files.tools[0],",
        "  toolchain = None",
        ")",
    ];
    let mut lines = vec![
        "args = ruleContext.actions.args()",
        "args.add(Label('@@foo'))",
    ];
    lines.extend(run);
    lines.extend(run);
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&lines).unwrap();
    });
    assert_eq!(actions.len(), 2);
    assert_eq!(
        as_spawn_action(&actions[0]).get_arguments().unwrap(),
        as_spawn_action(&actions[1]).get_arguments().unwrap()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4150 StarlarkRuleImplementationFunctionsTest.testParamFileHasDirectoryAsInput
#[test]
fn test_param_file_has_directory_as_input() {
    let mut t = set_up();
    let ((params, directory), actions) =
        t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
            ev.exec(&[
                "args = ruleContext.actions.args()",
                "directory = ruleContext.actions.declare_directory('dir')",
                "args.add_all([directory])",
                "params = ruleContext.actions.declare_file('params')",
                "ruleContext.actions.write(params, args)",
            ])
            .unwrap();
            let mut artifact = |expr: &str| {
                blaze_actions::analysis::starlark::starlark_file::artifact_from_value(
                    ev.eval(&[expr]).unwrap(),
                )
                .expect("ClassCastException: Artifact")
            };
            (artifact("params"), artifact("directory"))
        });
    // ctx.getRuleContext().getAnalysisEnvironment().getLocalGeneratingAction(params): the
    // registered action with `params` among its outputs.
    let action = actions
        .iter()
        .find(|a| a.get_outputs().contains(&params))
        .expect("getLocalGeneratingAction(params)");
    assert!(action.get_inputs().to_list().contains(&directory));
}

// The cases of StarlarkRuleImplementationFunctionsTest not ported yet: one ignored placeholder
// per Java case, with its name (review 2026-12-04, F4-2).

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:260 StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionPosArgs
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionPosArgs"]
fn test_starlark_function_pos_args() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:271 StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionKwArgs
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionKwArgs"]
fn test_starlark_function_kw_args() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:282 StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionTooFewArguments
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionTooFewArguments"]
fn test_starlark_function_too_few_arguments() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:288 StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionTooManyArguments
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionTooManyArguments"]
fn test_starlark_function_too_many_arguments() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:295 StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionAmbiguousArguments
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionAmbiguousArguments"]
fn test_starlark_function_ambiguous_arguments() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:302 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionCreatesSpawnAction
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionCreatesSpawnAction"]
fn test_create_spawn_action_creates_spawn_action() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:313 StarlarkRuleImplementationFunctionsTest.testArtifactPath
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testArtifactPath"]
fn test_artifact_path() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:320 StarlarkRuleImplementationFunctionsTest.testArtifactShortPath
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testArtifactShortPath"]
fn test_artifact_short_path() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:327 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionArgumentsWithCommand
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionArgumentsWithCommand"]
fn test_create_spawn_action_arguments_with_command() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:346 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionArgumentsWithExecutable
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionArgumentsWithExecutable"]
fn test_create_spawn_action_arguments_with_executable() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:367 StarlarkRuleImplementationFunctionsTest.createSpawnAction_progressMessageWithSubstitutions
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.createSpawnAction_progressMessageWithSubstitutions"]
fn create_spawn_action_progress_message_with_substitutions() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:388 StarlarkRuleImplementationFunctionsTest.testCreateActionWithDepsetInput
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCreateActionWithDepsetInput"]
fn test_create_action_with_depset_input() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:410 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionArgumentsBadExecutable
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionArgumentsBadExecutable"]
fn test_create_spawn_action_arguments_bad_executable() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:443 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionEnvAndExecInfo
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionEnvAndExecInfo"]
fn test_create_spawn_action_env_and_exec_info() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:465 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionEnvAndExecInfo_withWorkerKeyMnemonic
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionEnvAndExecInfo_withWorkerKeyMnemonic"]
fn test_create_spawn_action_env_and_exec_info_with_worker_key_mnemonic() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:511 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionBadGenericArg
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionBadGenericArg"]
fn test_create_spawn_action_bad_generic_arg() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:564 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionWithToolAttribute
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionWithToolAttribute"]
fn test_create_spawn_action_with_tool_attribute() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:580 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionWithToolAttributeIgnoresToolsInInputs
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionWithToolAttributeIgnoresToolsInInputs"]
fn test_create_spawn_action_with_tool_attribute_ignores_tools_in_inputs() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:596 StarlarkRuleImplementationFunctionsTest.testCreateFileAction
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCreateFileAction"]
fn test_create_file_action() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:615 StarlarkRuleImplementationFunctionsTest.testEmptyAction
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testEmptyAction"]
fn test_empty_action() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:632 StarlarkRuleImplementationFunctionsTest.testEmptyActionWithExtraAction
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testEmptyActionWithExtraAction"]
fn test_empty_action_with_extra_action() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:666 StarlarkRuleImplementationFunctionsTest.testExpandLocation
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testExpandLocation"]
fn test_expand_location() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:696 StarlarkRuleImplementationFunctionsTest.testExpandLocationWithShortPathsIsPrivateAPI
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testExpandLocationWithShortPathsIsPrivateAPI"]
fn test_expand_location_with_short_paths_is_private_api() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:721 StarlarkRuleImplementationFunctionsTest.testExpandLocationWithShortPaths
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testExpandLocationWithShortPaths"]
fn test_expand_location_with_short_paths() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:732 StarlarkRuleImplementationFunctionsTest.testExpandLocationWithDollarSignsAndCurlys
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testExpandLocationWithDollarSignsAndCurlys"]
fn test_expand_location_with_dollar_signs_and_curlys() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:740 StarlarkRuleImplementationFunctionsTest.testExpandedLocationWithSingleFileDifferentFromExecutable
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testExpandedLocationWithSingleFileDifferentFromExecutable"]
fn test_expanded_location_with_single_file_different_from_executable() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:799 StarlarkRuleImplementationFunctionsTest.testExpandedLocationsWithMultipleFilesAndExecutable
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testExpandedLocationsWithMultipleFilesAndExecutable"]
fn test_expanded_locations_with_multiple_files_and_executable() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:892 StarlarkRuleImplementationFunctionsTest.testResolveCommandMakeVariables
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testResolveCommandMakeVariables"]
fn test_resolve_command_make_variables() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:907 StarlarkRuleImplementationFunctionsTest.testResolveCommandInputs
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testResolveCommandInputs"]
fn test_resolve_command_inputs() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:918 StarlarkRuleImplementationFunctionsTest.testResolveCommandExpandLocations
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testResolveCommandExpandLocations"]
fn test_resolve_command_expand_locations() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:940 StarlarkRuleImplementationFunctionsTest.testResolveCommandExecutionRequirements
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testResolveCommandExecutionRequirements"]
fn test_resolve_command_execution_requirements() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:952 StarlarkRuleImplementationFunctionsTest.resolveCommandScript
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.resolveCommandScript"]
fn resolve_command_script() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:971 StarlarkRuleImplementationFunctionsTest.multipleResolveCommandScripts_noConflict
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.multipleResolveCommandScripts_noConflict"]
fn multiple_resolve_command_scripts_no_conflict() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1000 StarlarkRuleImplementationFunctionsTest.resolveCommandScript_namingNotDependantOnCommand
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.resolveCommandScript_namingNotDependantOnCommand"]
fn resolve_command_script_naming_not_dependant_on_command() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1019 StarlarkRuleImplementationFunctionsTest.testResolveTools
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testResolveTools"]
fn test_resolve_tools() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1211 StarlarkRuleImplementationFunctionsTest.testNsetContainsList
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testNsetContainsList"]
fn test_nset_contains_list() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1218 StarlarkRuleImplementationFunctionsTest.testStructPlusArtifactErrorMessage
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testStructPlusArtifactErrorMessage"]
fn test_struct_plus_artifact_error_message() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1226 StarlarkRuleImplementationFunctionsTest.testNoSuchProviderErrorMessage
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testNoSuchProviderErrorMessage"]
fn test_no_such_provider_error_message() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1240 StarlarkRuleImplementationFunctionsTest.testFilesForRuleConfiguredTarget
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testFilesForRuleConfiguredTarget"]
fn test_files_for_rule_configured_target() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1248 StarlarkRuleImplementationFunctionsTest.testDefaultProvider
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDefaultProvider"]
fn test_default_provider() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1332 StarlarkRuleImplementationFunctionsTest.testDefaultProviderInStruct
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDefaultProviderInStruct"]
fn test_default_provider_in_struct() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1415 StarlarkRuleImplementationFunctionsTest.testDefaultProviderOnFileTarget
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDefaultProviderOnFileTarget"]
fn test_default_provider_on_file_target() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1476 StarlarkRuleImplementationFunctionsTest.testDefaultProviderProvidedImplicitly
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDefaultProviderProvidedImplicitly"]
fn test_default_provider_provided_implicitly() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1522 StarlarkRuleImplementationFunctionsTest.testDefaultProviderUnknownFields
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDefaultProviderUnknownFields"]
fn test_default_provider_unknown_fields() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1550 StarlarkRuleImplementationFunctionsTest.testDeclaredProviders
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProviders"]
fn test_declared_providers() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1602 StarlarkRuleImplementationFunctionsTest.testAdvertisedProviders
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testAdvertisedProviders"]
fn test_advertised_providers() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1651 StarlarkRuleImplementationFunctionsTest.testLacksAdvertisedDeclaredProvider
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testLacksAdvertisedDeclaredProvider"]
fn test_lacks_advertised_declared_provider() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1686 StarlarkRuleImplementationFunctionsTest.testLacksAdvertisedBuiltinProvider
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testLacksAdvertisedBuiltinProvider"]
fn test_lacks_advertised_builtin_provider() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1717 StarlarkRuleImplementationFunctionsTest.testBadlySpecifiedProvides
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testBadlySpecifiedProvides"]
fn test_badly_specified_provides() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1743 StarlarkRuleImplementationFunctionsTest.testSingleDeclaredProvider
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testSingleDeclaredProvider"]
fn test_single_declared_provider() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1793 StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersAliasTarget
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersAliasTarget"]
fn test_declared_providers_alias_target() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1846 StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersWrongKey
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersWrongKey"]
fn test_declared_providers_wrong_key() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1896 StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersInvalidKey
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersInvalidKey"]
fn test_declared_providers_invalid_key() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1942 StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersFileTarget
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersFileTarget"]
fn test_declared_providers_file_target() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1974 StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersInOperator
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersInOperator"]
fn test_declared_providers_in_operator() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2022 StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersInOperatorInvalidKey
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersInOperatorInvalidKey"]
fn test_declared_providers_in_operator_invalid_key() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2062 StarlarkRuleImplementationFunctionsTest.testReturnNonExportedProvider
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testReturnNonExportedProvider"]
fn test_return_non_exported_provider() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2091 StarlarkRuleImplementationFunctionsTest.testFilesForFileConfiguredTarget
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testFilesForFileConfiguredTarget"]
fn test_files_for_file_configured_target() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2099 StarlarkRuleImplementationFunctionsTest.testCtxStructFieldsCustomErrorMessages
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCtxStructFieldsCustomErrorMessages"]
fn test_ctx_struct_fields_custom_error_messages() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2109 StarlarkRuleImplementationFunctionsTest.testBinDirPath
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testBinDirPath"]
fn test_bin_dir_path() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2118 StarlarkRuleImplementationFunctionsTest.testEmptyLabelListTypeAttrInCtx
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testEmptyLabelListTypeAttrInCtx"]
fn test_empty_label_list_type_attr_in_ctx() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2125 StarlarkRuleImplementationFunctionsTest.testDefinedMakeVariable
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDefinedMakeVariable"]
fn test_defined_make_variable() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2133 StarlarkRuleImplementationFunctionsTest.testCodeCoverageConfigurationAccess
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCodeCoverageConfigurationAccess"]
fn test_code_coverage_configuration_access() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2186 StarlarkRuleImplementationFunctionsTest.testNoStackTraceOnInterrupt
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testNoStackTraceOnInterrupt"]
fn test_no_stack_trace_on_interrupt() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2192 StarlarkRuleImplementationFunctionsTest.testGlobInImplicitOutputs
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testGlobInImplicitOutputs"]
fn test_glob_in_implicit_outputs() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2220 StarlarkRuleImplementationFunctionsTest.testRuleFromBzlFile
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testRuleFromBzlFile"]
fn test_rule_from_bzl_file() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2243 StarlarkRuleImplementationFunctionsTest.testImplicitOutputsFromGlob
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testImplicitOutputsFromGlob"]
fn test_implicit_outputs_from_glob() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2284 StarlarkRuleImplementationFunctionsTest.testBuiltInFunctionAsRuleImplementation
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testBuiltInFunctionAsRuleImplementation"]
fn test_built_in_function_as_rule_implementation() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2311 StarlarkRuleImplementationFunctionsTest.testArgsScalarAdd
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testArgsScalarAdd"]
fn test_args_scalar_add() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2338 StarlarkRuleImplementationFunctionsTest.testArgsScalarAddThrowsWithVectorArg
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testArgsScalarAddThrowsWithVectorArg"]
fn test_args_scalar_add_throws_with_vector_arg() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2354 StarlarkRuleImplementationFunctionsTest.testArgsAddAll
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testArgsAddAll"]
fn test_args_add_all() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2414 StarlarkRuleImplementationFunctionsTest.testArgsAddAllWithMapEach
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testArgsAddAllWithMapEach"]
fn test_args_add_all_with_map_each() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2441 StarlarkRuleImplementationFunctionsTest.testOmitIfEmpty
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testOmitIfEmpty"]
fn test_omit_if_empty() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2485 StarlarkRuleImplementationFunctionsTest.testUniquify
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testUniquify"]
fn test_uniquify() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2511 StarlarkRuleImplementationFunctionsTest.testArgsAddJoined
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testArgsAddJoined"]
fn test_args_add_joined() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2654 StarlarkRuleImplementationFunctionsTest.testArgsAddInvalidTypesForArgAndValues
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testArgsAddInvalidTypesForArgAndValues"]
fn test_args_add_invalid_types_for_arg_and_values() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2676 StarlarkRuleImplementationFunctionsTest.testLazyArgIllegalFormatString
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testLazyArgIllegalFormatString"]
fn test_lazy_arg_illegal_format_string() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2692 StarlarkRuleImplementationFunctionsTest.testMapEachAcceptsBuiltinFunction
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testMapEachAcceptsBuiltinFunction"]
fn test_map_each_accepts_builtin_function() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2700 StarlarkRuleImplementationFunctionsTest.testLazyArgMapEachThrowsError
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testLazyArgMapEachThrowsError"]
fn test_lazy_arg_map_each_throws_error() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2724 StarlarkRuleImplementationFunctionsTest.testLazyArgMapEachReturnsNone
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testLazyArgMapEachReturnsNone"]
fn test_lazy_arg_map_each_returns_none() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2746 StarlarkRuleImplementationFunctionsTest.testLazyArgMapEachReturnsWrongType
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testLazyArgMapEachReturnsWrongType"]
fn test_lazy_arg_map_each_returns_wrong_type() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2771 StarlarkRuleImplementationFunctionsTest.createShellWithLazyArgs
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.createShellWithLazyArgs"]
fn create_shell_with_lazy_args() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2830 StarlarkRuleImplementationFunctionsTest.testArgsMainRepoLabel
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testArgsMainRepoLabel"]
fn test_args_main_repo_label() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2868 StarlarkRuleImplementationFunctionsTest.testArgsCanonicalRepoLabel
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testArgsCanonicalRepoLabel"]
fn test_args_canonical_repo_label() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2907 StarlarkRuleImplementationFunctionsTest.testArgsApparentRepoLabel
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testArgsApparentRepoLabel"]
fn test_args_apparent_repo_label() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2980 StarlarkRuleImplementationFunctionsTest.testConfigurationField_starlarkSplitTransitionProhibited
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testConfigurationField_starlarkSplitTransitionProhibited"]
fn test_configuration_field_starlark_split_transition_prohibited() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3023 StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidFragment
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidFragment"]
fn test_configuration_field_invalid_fragment() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3052 StarlarkRuleImplementationFunctionsTest.testConfigurationField_doesNotChangeFragmentAccess
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testConfigurationField_doesNotChangeFragmentAccess"]
fn test_configuration_field_does_not_change_fragment_access() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3082 StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidFieldName
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidFieldName"]
fn test_configuration_field_invalid_field_name() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3114 StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidVisibility
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidVisibility"]
fn test_configuration_field_invalid_visibility() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3147 StarlarkRuleImplementationFunctionsTest.testFilesToRunInActionsRun
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testFilesToRunInActionsRun"]
fn test_files_to_run_in_actions_run() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3179 StarlarkRuleImplementationFunctionsTest.testFilesToRunInActionsTools
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testFilesToRunInActionsTools"]
fn test_files_to_run_in_actions_tools() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3213 StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidAttributeType
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidAttributeType"]
fn test_configuration_field_invalid_attribute_type() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3246 StarlarkRuleImplementationFunctionsTest.testStarlarkCustomCommandLineKeyComputation
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testStarlarkCustomCommandLineKeyComputation"]
fn test_starlark_custom_command_line_key_computation() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3343 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_differentMapEach
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_differentMapEach"]
fn starlark_custom_command_line_key_computation_different_map_each() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3363 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_differentArg
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_differentArg"]
fn starlark_custom_command_line_key_computation_different_arg() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3381 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_equivalentMapEach_sameKey
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_equivalentMapEach_sameKey"]
fn starlark_custom_command_line_key_computation_with_expander_equivalent_map_each_same_key() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3403 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_mapEachConstantForDir
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_mapEachConstantForDir"]
fn starlark_custom_command_line_key_computation_with_expander_map_each_constant_for_dir() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3426 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_constantForDirWithNestedSet
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_constantForDirWithNestedSet"]
fn starlark_custom_command_line_key_computation_with_expander_constant_for_dir_with_nested_set() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3449 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_mapEachFailsForDir
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_mapEachFailsForDir"]
fn starlark_custom_command_line_key_computation_with_expander_map_each_fails_for_dir() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3478 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_differentExpansion
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_differentExpansion"]
fn starlark_custom_command_line_key_computation_with_expander_different_expansion() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3496 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_differentExpansionNoMapEach
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_differentExpansionNoMapEach"]
fn starlark_custom_command_line_key_computation_with_expander_different_expansion_no_map_each() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3512 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_extraFileInExpansionNoMapEach
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_extraFileInExpansionNoMapEach"]
fn starlark_custom_command_line_key_computation_with_expander_extra_file_in_expansion_no_map_each()
{
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3527 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_constantForDirAddJoined
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_constantForDirAddJoined"]
fn starlark_custom_command_line_key_computation_with_expander_constant_for_dir_add_joined() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3552 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_inconsequentialChangeToStarlarkSemantics
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_inconsequentialChangeToStarlarkSemantics"]
fn starlark_custom_command_line_key_computation_inconsequential_change_to_starlark_semantics() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3577 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_singleLabel_repoMappingChanges_relevant
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_singleLabel_repoMappingChanges_relevant"]
fn starlark_custom_command_line_key_computation_single_label_repo_mapping_changes_relevant() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3603 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_singleLabel_repoMappingChanges_notRelevant
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_singleLabel_repoMappingChanges_notRelevant"]
fn starlark_custom_command_line_key_computation_single_label_repo_mapping_changes_not_relevant() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3634 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_listOfLabels_repoMappingChanges_relevant
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_listOfLabels_repoMappingChanges_relevant"]
fn starlark_custom_command_line_key_computation_list_of_labels_repo_mapping_changes_relevant() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3660 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_listOfLabels_repoMappingChanges_notRelevant
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_listOfLabels_repoMappingChanges_notRelevant"]
fn starlark_custom_command_line_key_computation_list_of_labels_repo_mapping_changes_not_relevant() {
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3695 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_nestedSetOfLabels_repoMappingChanges_relevant
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_nestedSetOfLabels_repoMappingChanges_relevant"]
fn starlark_custom_command_line_key_computation_nested_set_of_labels_repo_mapping_changes_relevant()
{
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3722 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_labelVsString
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_labelVsString"]
fn starlark_custom_command_line_key_computation_label_vs_string() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3752 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_labelDepsetVsMixedList
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_labelDepsetVsMixedList"]
fn starlark_custom_command_line_key_computation_label_depset_vs_mixed_list() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3786 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAdd
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAdd"]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3813 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddFormatted
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddFormatted"]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_formatted() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3841 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllList
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllList"]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_all_list() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3869 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllDepset
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllDepset"]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_all_depset() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3897 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllDepsetMapEach
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllDepsetMapEach"]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_all_depset_map_each()
{
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3935 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllListMapEach
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllListMapEach"]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_all_list_map_each() {
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3973 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringMapEachWithUniquify
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringMapEachWithUniquify"]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_map_each_with_uniquify() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4082 StarlarkRuleImplementationFunctionsTest.testPrintArgs
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testPrintArgs"]
fn test_print_args() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4097 StarlarkRuleImplementationFunctionsTest.testDirectoryInArgs
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDirectoryInArgs"]
fn test_directory_in_args() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4120 StarlarkRuleImplementationFunctionsTest.testDirectoryInArgsExpandDirectories
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDirectoryInArgsExpandDirectories"]
fn test_directory_in_args_expand_directories() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4141 StarlarkRuleImplementationFunctionsTest.testDirectoryInScalarArgsFails
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDirectoryInScalarArgsFails"]
fn test_directory_in_scalar_args_fails() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4169 StarlarkRuleImplementationFunctionsTest.testDirectoryExpansionInArgs
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDirectoryExpansionInArgs"]
fn test_directory_expansion_in_args() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4189 StarlarkRuleImplementationFunctionsTest.testCallDirectoryExpanderWithWrongType
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testCallDirectoryExpanderWithWrongType"]
fn test_call_directory_expander_with_wrong_type() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4203 StarlarkRuleImplementationFunctionsTest.testDeclareSharedArtifactIsPrivateAPI
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDeclareSharedArtifactIsPrivateAPI"]
fn test_declare_shared_artifact_is_private_api() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4228 StarlarkRuleImplementationFunctionsTest.testDisablingRunfilesSymlinkChecksIsPrivateAPI
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDisablingRunfilesSymlinkChecksIsPrivateAPI"]
fn test_disabling_runfiles_symlink_checks_is_private_api() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4253 StarlarkRuleImplementationFunctionsTest.testDeclareSharedArtifact_differentFileRoot
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testDeclareSharedArtifact_differentFileRoot"]
fn test_declare_shared_artifact_different_file_root() {}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4313 StarlarkRuleImplementationFunctionsTest.testHashableProviders
#[test]
#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.testHashableProviders"]
fn test_hashable_providers() {}
