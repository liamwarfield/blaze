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
