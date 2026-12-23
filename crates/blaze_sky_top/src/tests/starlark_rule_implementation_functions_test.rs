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
use blaze_actions::analysis::actions::file_write_action::FileWriteAction;
use blaze_actions::analysis::actions::parameter_file_write_action::ParameterFileWriteAction;
use blaze_actions::analysis::actions::spawn_action::SpawnAction;
use blaze_actions::analysis::actions::template_expansion_action::TemplateExpansionAction;
use indexmap::IndexMap;

use crate::testing::{BuildViewTestCase, base_artifact_names};

/// `@Before createBuildFilesAndHostPlatform`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:146 StarlarkRuleImplementationFunctionsTest.createBuildFilesAndHostPlatform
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:422 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionShellCommandList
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:489 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionUnknownParam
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:522 StarlarkRuleImplementationFunctionsTest.testRunShellArgumentsWithCommandSequence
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1046 StarlarkRuleImplementationFunctionsTest.testBadParamTypeErrorMessage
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1057 StarlarkRuleImplementationFunctionsTest.testCreateTemplateAction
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1080 StarlarkRuleImplementationFunctionsTest.testCreateTemplateActionUnicode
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1105 StarlarkRuleImplementationFunctionsTest.testRunfilesAddFromDependencies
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1113 StarlarkRuleImplementationFunctionsTest.testRunfilesBadListGenericType
#[test]
fn test_runfiles_bad_list_generic_type() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "at index 0 of files, got element of type string, want File",
        &["ruleContext.runfiles(files = ['some string'])"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1121 StarlarkRuleImplementationFunctionsTest.testRunfilesBadSetGenericType
#[test]
fn test_runfiles_bad_set_generic_type() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "got a depset of 'int', expected a depset of 'File'",
        &["ruleContext.runfiles(transitive_files=depset([1, 2, 3]))"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1129 StarlarkRuleImplementationFunctionsTest.testRunfilesBadMapGenericType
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1146 StarlarkRuleImplementationFunctionsTest.testRunfilesArtifactsFromArtifact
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1153 StarlarkRuleImplementationFunctionsTest.testRunfilesArtifactsFromIterableArtifacts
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1161 StarlarkRuleImplementationFunctionsTest.testRunfilesArtifactsFromNestedSetArtifacts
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1170 StarlarkRuleImplementationFunctionsTest.testRunfilesArtifactsFromDefaultAndFiles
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1182 StarlarkRuleImplementationFunctionsTest.testRunfilesArtifactsFromSymlink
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1190 StarlarkRuleImplementationFunctionsTest.testRunfilesArtifactsFromRootSymlink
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1203 StarlarkRuleImplementationFunctionsTest.testRunfilesBadKeywordArguments
#[test]
fn test_runfiles_bad_keyword_arguments() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "runfiles() got unexpected keyword argument 'bad_keyword'",
        &["ruleContext.runfiles(bad_keyword = '')"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2557 StarlarkRuleImplementationFunctionsTest.testMultipleLazyArgsMixedWithStrings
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

/// `paramFileArgsForAction(action)`: locates the first parameter file used by the action and
/// returns its args.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:926 BuildViewTestCase.paramFileArgsForAction
fn param_file_args_for_action(
    t: &mut BuildViewTestCase,
    action: &ActionRef,
) -> Option<Vec<String>> {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:911 BuildViewTestCase.paramFileCommandLineForAction
    if let Some(spawn_action) = action.as_any().downcast_ref::<SpawnAction>() {
        for pair in spawn_action.get_command_lines().unpack() {
            if pair.param_file_info.is_some() {
                return Some(pair.command_line.arguments().unwrap());
            }
        }
    }
    let parameter_file_write_action = param_file_write_action_for_action(t, action)?;
    let command_line = parameter_file_write_action
        .as_any()
        .downcast_ref::<ParameterFileWriteAction>()
        .expect("a ParameterFileWriteAction")
        .get_command_line();
    Some(command_line.arguments().unwrap())
}

/// `paramFileWriteActionForAction(action)`: the generating action of the first input (not a
/// special artifact) that is a `ParameterFileWriteAction`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:964 BuildViewTestCase.paramFileWriteActionForAction
fn param_file_write_action_for_action(
    t: &mut BuildViewTestCase,
    action: &ActionRef,
) -> Option<ActionRef> {
    for input in action.get_inputs().to_list().iter() {
        if !input.is_special_artifact_instance() {
            let generating_action = t.get_generating_action(input);
            if let Some(generating_action) = generating_action
                && generating_action
                    .as_any()
                    .downcast_ref::<ParameterFileWriteAction>()
                    .is_some()
            {
                return Some(generating_action);
            }
        }
    }
    None
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2582 StarlarkRuleImplementationFunctionsTest.testLazyArgsWithParamFile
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
        param_file_args_for_action(&mut t, &action),
        Some(vec!["--foo".to_owned()])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2612 StarlarkRuleImplementationFunctionsTest.testWriteArgsToParamFile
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2633 StarlarkRuleImplementationFunctionsTest.testLazyArgsWithParamFileInvalidFormatString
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2646 StarlarkRuleImplementationFunctionsTest.testLazyArgsWithParamFileInvalidFormat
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2797 StarlarkRuleImplementationFunctionsTest.testLazyArgsObjectImmutability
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2949 StarlarkRuleImplementationFunctionsTest.testArgsBuiltTwiceWithExternalLabel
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4151 StarlarkRuleImplementationFunctionsTest.testParamFileHasDirectoryAsInput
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

// `def mock(mandatory, optional=None, *, mandatory_key, optional_key='x')`, the test's
// `@StarlarkMethod` (Java: `defineTestMethods`, `Starlark.addMethods(env, this)`): returns its
// arguments as a dict.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:131 StarlarkRuleImplementationFunctionsTest.mock
#[starlark::starlark_module]
fn test_methods(builder: &mut starlark::environment::GlobalsBuilder) {
    fn mock<'v>(
        mandatory: starlark::values::Value<'v>,
        optional: Option<starlark::values::Value<'v>>,
        #[starlark(require = named)] mandatory_key: starlark::values::Value<'v>,
        #[starlark(require = named, default = "x")] optional_key: &str,
        heap: starlark::values::Heap<'v>,
    ) -> starlark::Result<starlark::values::Value<'v>> {
        let none = starlark::values::Value::new_none();
        Ok(heap.alloc(starlark::values::dict::AllocDict([
            ("mandatory", mandatory),
            ("optional", optional.unwrap_or(none)),
            ("mandatory_key", mandatory_key),
            ("optional_key", heap.alloc_str(optional_key).to_value()),
        ])))
    }

    // Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2181 StarlarkRuleImplementationFunctionsTest.throw2
    fn throw2() -> starlark::Result<starlark::values::none::NoneType> {
        // PORT: Java throws InterruptedException; starlark-rust has no such error, and a native
        // raises it as the product's natives do: an error whose text is "Evaluation cancelled",
        // which blaze_starlark reads as `EvalErrorKind::Cancelled` (error.rs:522-523; the glob
        // natives, blaze_packages build/starlark_native_module.rs:108 and :169).
        Err(starlark::Error::new_other(anyhow::anyhow!(
            "Evaluation cancelled"
        )))
    }
}

/// `defineTestMethods()`: binds the test methods (`mock`, `throw2`) in the test module.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:243 StarlarkRuleImplementationFunctionsTest.defineTestMethods
fn define_test_methods(ev: &mut blaze_analysis::starlark::testing::RuleContextEval<'_, '_>) {
    static TEST_METHODS: std::sync::OnceLock<starlark::environment::Globals> =
        std::sync::OnceLock::new();
    let globals = TEST_METHODS.get_or_init(|| {
        starlark::environment::GlobalsBuilder::new()
            .with(test_methods)
            .build()
    });
    for (name, value) in globals.iter() {
        ev.update(name, value.to_value());
    }
}

/// `(Map<?, ?>) ev.lookup("a")`, its values as strings.
fn mock_params(
    ev: &mut blaze_analysis::starlark::testing::RuleContextEval<'_, '_>,
) -> IndexMap<String, String> {
    let a = ev.eval(&["a"]).unwrap();
    let dict = starlark::values::dict::DictRef::from_value(a).expect("ClassCastException: Map");
    dict.iter()
        .map(|(k, v)| {
            (
                k.unpack_str().unwrap_or_default().to_string(),
                v.unpack_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

/// `checkStarlarkFunctionError(errorSubstring, line)`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:251 StarlarkRuleImplementationFunctionsTest.checkStarlarkFunctionError
fn check_starlark_function_error(t: &mut BuildViewTestCase, error_substring: &str, line: &str) {
    let message = t.with_rule_context_eval("//foo:foo", |ev| {
        define_test_methods(ev);
        ev.exec(&[line])
            .expect_err("expected an EvalException")
            .to_string()
    });
    assert!(
        message.contains(error_substring),
        "{message:?} does not contain {error_substring:?}"
    );
}

/// `createTestSpawnAction(ruleContext)`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:497 StarlarkRuleImplementationFunctionsTest.createTestSpawnAction
fn create_test_spawn_action(ev: &mut blaze_analysis::starlark::testing::RuleContextEval<'_, '_>) {
    ev.eval(&[
        "ruleContext.actions.run_shell(",
        "  inputs = ruleContext.files.srcs,",
        "  outputs = ruleContext.files.srcs,",
        "  arguments = ['--a','--b'],",
        "  mnemonic = 'DummyMnemonic',",
        "  command = 'dummy_command',",
        "  progress_message = 'dummy_message',",
        "  use_default_shell_env = True)",
    ])
    .unwrap();
}

/// `assertArtifactFilenames(artifacts, expected...)`: the file names contain at least `expected`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:227 StarlarkRuleImplementationFunctionsTest.assertArtifactFilenames
fn assert_artifact_filenames(artifacts: &[blaze_actions::Artifact], expected: &[&str]) {
    let filenames: Vec<String> = artifacts
        .iter()
        .map(|a| a.get_filename().to_string())
        .collect();
    for name in expected {
        assert!(
            filenames.iter().any(|f| f == name),
            "{filenames:?} does not contain {name:?}"
        );
    }
}

/// `MoreAsserts.assertContainsSublist(list, sublist...)`.
fn assert_contains_sublist(list: &[String], sublist: &[&str]) {
    assert!(
        list.windows(sublist.len())
            .any(|window| window.iter().zip(sublist).all(|(a, b)| a == b)),
        "{list:?} does not contain the sublist {sublist:?}"
    );
}

/// `setupToolInInputsTest(ruleImpl...)`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:532 StarlarkRuleImplementationFunctionsTest.setupToolInInputsTest
fn setup_tool_in_inputs_test(t: &mut BuildViewTestCase, rule_impl: &[&str]) {
    let mut lines: Vec<String> = vec!["def _main_rule_impl(ctx):".to_string()];
    for line in rule_impl {
        lines.push(format!("  {line}"));
    }
    for line in [
        "my_rule = rule(",
        "  _main_rule_impl,",
        "  attrs = { ",
        "    'exe' : attr.label(executable = True, allow_files = True, cfg='exec'),",
        "  },",
        ")",
    ] {
        lines.push(line.to_string());
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    t.scratch.file("bar/bar.bzl", &lines);
    t.scratch.file(
        "bar/BUILD",
        &[
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "load('//bar:bar.bzl', 'my_rule')",
            "foo_binary(",
            "  name = 'mytool',",
            "  srcs = ['mytool.sh'],",
            "  data = ['file1.dat', 'file2.dat'],",
            ")",
            "my_rule(",
            "  name = 'my_rule',",
            "  exe = ':mytool',",
            ")",
        ],
    );
}

/// `checkEmptyAction(namedArgs)`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:626 StarlarkRuleImplementationFunctionsTest.checkEmptyAction
fn check_empty_action(
    ev: &mut blaze_analysis::starlark::testing::RuleContextEval<'_, '_>,
    named_args: &str,
) {
    let result = ev
        .eval(&[&format!("ruleContext.actions.do_nothing({named_args})")])
        .unwrap();
    assert!(result.is_none(), "{result}");
}

/// `BuildViewTestCase.getPseudoActionViaExtraAction(targetLabel, actionListenerLabel)`: the
/// target's extra actions (`getExtraActionActions`) are two, one of them an `ExtraAction` whose
/// shadowed action is a `PseudoAction` with the dummy output.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:2321 BuildViewTestCase.getPseudoActionViaExtraAction
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1850 BuildViewTestCase.getExtraActionActions
fn get_pseudo_action_via_extra_action(
    t: &mut BuildViewTestCase,
    target_label: &str,
    action_listener_label: &str,
) {
    t.use_configuration(&[&format!(
        "--experimental_action_listener={action_listener_label}"
    )]);
    let target = t
        .get_configured_target(target_label)
        .expect("the configured target");
    let artifacts = blaze_analysis::configuredtargets::get_provider::<
        blaze_analysis::configuredtargets::extra_action_artifacts_provider::ExtraActionArtifactsProvider,
    >(&target)
    .map(|provider| provider.get_extra_action_artifacts().to_list())
    .unwrap_or_default();
    let mut actions: Vec<blaze_actions::ActionRef> = Vec::new();
    for artifact in artifacts.iter() {
        let action = t
            .get_generating_action(artifact)
            .expect("a generating action");
        if !actions.iter().any(|a| std::sync::Arc::ptr_eq(a, &action)) {
            actions.push(action);
        }
    }
    assert_eq!(actions.len(), 2, "{actions:?}");
    let extra_action = actions
        .iter()
        .find_map(|a| {
            a.as_any()
                .downcast_ref::<blaze_analysis::extra::extra_action::ExtraAction>()
        })
        .unwrap_or_else(|| panic!("{actions:?}"));
    let pseudo_action = extra_action.get_shadowed_action();
    assert!(
        pseudo_action
            .as_any()
            .downcast_ref::<blaze_analysis::extra::pseudo_action::PseudoAction>()
            .is_some(),
        "not a PseudoAction"
    );
    let genfiles = t
        .get_target_configuration()
        .get_genfiles_fragment(&blaze_cmdline::repository_name::MAIN);
    assert_eq!(
        pseudo_action.get_primary_output().get_exec_path_string(),
        format!(
            "{}{}.extra_action_dummy",
            genfiles.get_path_string(),
            target_label.replace(':', "/")[1..].to_string()
        )
    );
}

/// `(String) ev.eval(expr)`.
fn eval_string(
    ev: &mut blaze_analysis::starlark::testing::RuleContextEval<'_, '_>,
    expr: &str,
) -> String {
    ev.eval(&[expr])
        .unwrap()
        .unpack_str()
        .expect("ClassCastException: String")
        .to_string()
}

/// `ev.lookup(name)` printed (`repr`), to compare two values.
fn eval_repr(
    ev: &mut blaze_analysis::starlark::testing::RuleContextEval<'_, '_>,
    name: &str,
) -> String {
    ev.eval(&[name]).unwrap().to_repr()
}

/// `(List<String>) ev.lookup(name)`.
fn string_list(
    ev: &mut blaze_analysis::starlark::testing::RuleContextEval<'_, '_>,
    name: &str,
) -> Vec<String> {
    let value = ev.eval(&[name]).unwrap();
    starlark::values::list::ListRef::from_value(value)
        .expect("ClassCastException: List")
        .iter()
        .map(|v| {
            v.unpack_str()
                .expect("ClassCastException: String")
                .to_string()
        })
        .collect()
}

/// `(List<Artifact>) ev.lookup(name)`.
fn artifact_list(
    ev: &mut blaze_analysis::starlark::testing::RuleContextEval<'_, '_>,
    name: &str,
) -> Vec<blaze_actions::Artifact> {
    let value = ev.eval(&[name]).unwrap();
    starlark::values::list::ListRef::from_value(value)
        .expect("ClassCastException: List")
        .iter()
        .map(|v| {
            blaze_actions::analysis::starlark::starlark_file::artifact_from_value(v)
                .expect("ClassCastException: Artifact")
        })
        .collect()
}

/// `Pattern.matches(expectedPattern, computedValue)` (Java regex, the whole input).
fn matches_java(pattern: &str, value: &str) -> bool {
    blaze_util::java_regex::Pattern::compile(pattern, 0)
        .unwrap()
        .matches(value)
}

/// `assertMatches(description, expectedPattern, computedValue)`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:882 StarlarkRuleImplementationFunctionsTest.assertMatches
fn assert_matches(description: &str, expected_pattern: &str, computed_value: &str) {
    assert!(
        matches_java(expected_pattern, computed_value),
        "{description} '{computed_value}' did not match pattern '{expected_pattern}'"
    );
}

/// `runExpansion(command, expectedPattern)`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:875 StarlarkRuleImplementationFunctionsTest.runExpansion
fn run_expansion(
    ev: &mut blaze_analysis::starlark::testing::RuleContextEval<'_, '_>,
    command: &str,
    expected_pattern: &str,
) {
    let expanded = eval_string(ev, &format!("ruleContext.expand_location('$({command})')"));
    assert_matches("Expanded string", expected_pattern, &expanded);
}

/// `checkReportedErrorStartsWith(errorMsg, statements...)`: the evaluation reports an event
/// starting with `error_msg` (the fail-fast handler is removed by the caller).
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2141 StarlarkRuleImplementationFunctionsTest.checkReportedErrorStartsWith
fn check_reported_error_starts_with(
    ev: &mut blaze_analysis::starlark::testing::RuleContextEval<'_, '_>,
    collector: &blaze_events::EventCollector,
    error_msg: &str,
    statements: &[&str],
) {
    let result = ev.eval(statements).map(|v| v.to_repr());
    let events: Vec<String> = collector
        .iter()
        .map(|e| e.get_message().into_owned())
        .collect();
    collector.clear();
    if events.iter().any(|m| m.starts_with(error_msg)) {
        return;
    }
    if events.is_empty() {
        panic!("checkReportedErrorStartsWith(): There was no error; the result is '{result:?}'");
    }
    panic!(
        "Found {} error(s), but none with the expected message '{error_msg}'. First error: '{}'",
        events.len(),
        events[0]
    );
}

/// The `s = '<c>' * <max>` + "1" statement of the resolve_command script tests: Java builds it
/// as `"s = 'a' * " + CommandHelper.maxCommandLength(OS.getCurrent()) + 1`, which appends the
/// digit 1 to the number.
fn long_string_statement(name: &str, c: &str) -> String {
    let max =
        blaze_analysis::rule::command_helper::max_command_length(blaze_shell::util::os::OS::Linux);
    format!("{name} = '{c}' * {max}1")
}

/// The `test/defs.bzl` and `test/BUILD` of the two expand-location tests, with `my_binary`'s
/// file lines.
fn write_expand_location_rules(t: &mut BuildViewTestCase, binary_files: &[&str]) {
    let mut lines = vec![
        "def _my_binary_impl(ctx):",
        "  executable = ctx.actions.declare_file(ctx.attr.name + '_executable')",
        "  ctx.actions.write(executable, '', is_executable = True)",
    ];
    lines.extend_from_slice(binary_files);
    lines.extend_from_slice(&[
        "my_binary = rule(",
        "    implementation = _my_binary_impl,",
        "    executable = True,",
        ")",
        "def _expand_location_rule_impl(ctx):",
        "  expansions = []",
        "  for data in ctx.attr.data:",
        "    expansions.append(",
        "        ctx.expand_location('$(location ' + str(data.label) + ')', ctx.attr.data),",
        "    )",
        "    expansions.append(",
        "        ctx.expand_location('$(locations ' + str(data.label) + ')', ctx.attr.data)",
        "    )",
        "  file = ctx.actions.declare_file(ctx.attr.name)",
        "  ctx.actions.write(file, '\\n'.join(expansions))",
        "  return [DefaultInfo(files = depset([file]))]",
        "expand_location_rule = rule(",
        "    implementation = _expand_location_rule_impl,",
        "    attrs = {",
        "       'data': attr.label_list(),",
        "    },",
        ")",
    ]);
    t.scratch.file("test/defs.bzl", &lines);
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:defs.bzl', 'expand_location_rule', 'my_binary')",
            "my_binary(name = 'main')",
            "expand_location_rule(",
            "  name = 'expand',",
            "  data = [':main'],",
            ")",
        ],
    );
}

/// The contents of the file `//test:expand` writes (`FileWriteAction.getFileContents()` of the
/// generating action of its only file to build).
fn expand_target_file_contents(t: &mut BuildViewTestCase) -> String {
    let target = t
        .get_configured_target("//test:expand")
        .expect("the configured target");
    let files = crate::testing::get_files_to_build(&target).to_list();
    assert_eq!(files.len(), 1, "getOnlyElement");
    let action = t
        .get_generating_action(&files[0])
        .expect("a generating action");
    action
        .as_any()
        .downcast_ref::<FileWriteAction>()
        .expect("ClassCastException: not a FileWriteAction")
        .get_file_contents()
}

/// `getMyInfoFromTarget(getConfiguredTarget(label))`: the `//myinfo:myinfo.bzl` `MyInfo` of the
/// target.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:235 StarlarkRuleImplementationFunctionsTest.getMyInfoFromTarget
fn my_info(t: &mut BuildViewTestCase, label: &str) -> starlark::values::OwnedFrozenValue {
    let target = t
        .get_configured_target(label)
        .expect("the configured target");
    BuildViewTestCase::get_starlark_provider(&target, "//myinfo:myinfo.bzl", "MyInfo")
        .expect("MyInfo")
}

/// `myInfo.getValue(name)`, given to `f`.
fn info_field<R>(
    info: &starlark::values::OwnedFrozenValue,
    name: &str,
    f: impl for<'v> FnOnce(starlark::values::Value<'v>) -> R,
) -> R {
    starlark::values::Heap::temp(|heap| {
        // SAFETY: the value is used only while `info` (which keeps its frozen heap alive) is
        // borrowed.
        let value = unsafe { info.unchecked_frozen_value() }.to_value();
        let field = value
            .get_attr(name, heap)
            .unwrap_or_else(|e| panic!("{e}"))
            .unwrap_or_else(|| panic!("no field {name}"));
        f(field)
    })
}

/// `Iterables.transform(((Runfiles) v).getAllArtifacts().toList(), String::valueOf)`.
fn runfiles_artifact_strings(v: starlark::values::Value<'_>) -> Vec<String> {
    blaze_analysis::starlark::starlark_runfiles::runfiles_from_value(v)
        .expect("ClassCastException: Runfiles")
        .get_all_artifacts()
        .to_list()
        .iter()
        .map(|a| a.to_string())
        .collect()
}

/// `DefaultInfo.PROVIDER.getKey()`.
fn default_info_key() -> blaze_packages::rule_class::provider::ProviderKey {
    blaze_packages::rule_class::provider::ProviderKey::Builtin {
        name: "DefaultInfo".to_string(),
        provider_class: "DefaultInfo".to_string(),
    }
}

/// `new StarlarkProvider.Key(keyForBuild(Label.parseCanonical(bzl)), name)`.
fn starlark_provider_key(
    bzl: &str,
    name: &str,
) -> blaze_packages::rule_class::provider::ProviderKey {
    blaze_packages::rule_class::provider::ProviderKey::Starlark {
        extension_label: blaze_cmdline::Label::parse_canonical_unchecked(bzl),
        exported_name: name.to_string(),
    }
}

/// `((StructImpl) myInfo.getValue(name)).getValue(attr)`, given to `f`.
fn info_field_attr<R>(
    info: &starlark::values::OwnedFrozenValue,
    name: &str,
    attr: &str,
    f: impl for<'v> FnOnce(starlark::values::Value<'v>) -> R,
) -> R {
    starlark::values::Heap::temp(|heap| {
        // SAFETY: as in `info_field`.
        let value = unsafe { info.unchecked_frozen_value() }.to_value();
        let field = value
            .get_attr(name, heap)
            .unwrap_or_else(|e| panic!("{e}"))
            .unwrap_or_else(|| panic!("no field {name}"));
        let inner = field
            .get_attr(attr, heap)
            .unwrap_or_else(|e| panic!("{e}"))
            .unwrap_or_else(|| panic!("no field {attr}"));
        f(inner)
    })
}

/// `ev.exec(lines)` with a rule context of `//foo:foo`, then the arguments of the only action
/// registered (`((SpawnAction) getOnlyElement(registeredActions)).getArguments()`).
fn spawn_action_arguments(t: &mut BuildViewTestCase, lines: &[&str]) -> Vec<String> {
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(lines).unwrap();
    });
    only_spawn_action(&actions).get_arguments().unwrap()
}

use blaze_actions::actions::action::InputMetadataProvider;
use blaze_actions::actions::command_line::CommandLineRef;
use blaze_actions::actions::path_mapper::{NOOP, OutputPathsMode, PathMapper};

/// `getCommandLine(mainRepoMapping, lines)` for each `(lines, mainRepoMapping)` of `snippets`, all
/// in one rule context of `label` (Java calls it repeatedly on the same `ev`): `ev.exec(lines)`,
/// then `((Args) ev.eval("args")).build(() -> mainRepoMapping)`.
///
/// Blaze builds the command line of an Args value once it is frozen (`FrozenMutableArgs::build`,
/// as for an action a rule implementation registers), so each `args` is bound to a global of its
/// own and built after the test module is frozen.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4062 StarlarkRuleImplementationFunctionsTest.getCommandLine
fn get_command_lines(
    t: &mut BuildViewTestCase,
    label: &str,
    snippets: &[(&[&str], blaze_cmdline::RepositoryMapping)],
) -> Vec<CommandLineRef> {
    let lines: Vec<Vec<String>> = snippets
        .iter()
        .map(|(lines, _)| lines.iter().map(|l| l.to_string()).collect())
        .collect();
    let ((), frozen) = t.with_rule_context_eval_frozen(label, |ev| {
        for (i, lines) in lines.iter().enumerate() {
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            ev.exec(&lines).unwrap();
            ev.exec(&[format!("command_line_args_{i} = args").as_str()])
                .unwrap();
        }
    });
    snippets
        .iter()
        .enumerate()
        .map(|(i, (_, main_repo_mapping))| {
            let owner = frozen
                .get(&format!("command_line_args_{i}"))
                .expect("the Args value");
            let args = starlark::values::ValueLike::downcast_ref::<
                blaze_actions::analysis::starlark::args::FrozenMutableArgs,
            >(owner.value())
            .expect("ClassCastException: Args");
            args.build(&owner, &mut || main_repo_mapping.clone())
        })
        .collect()
}

/// [`get_command_lines`] with `RepositoryMapping.EMPTY` for each snippet, in a rule context of
/// `//foo:foo`.
fn get_command_lines_empty_mapping(
    t: &mut BuildViewTestCase,
    snippets: &[&[&str]],
) -> Vec<CommandLineRef> {
    let snippets: Vec<(&[&str], blaze_cmdline::RepositoryMapping)> = snippets
        .iter()
        .map(|lines| (*lines, blaze_cmdline::repository_mapping::EMPTY.clone()))
        .collect();
    get_command_lines(t, "//foo:foo", &snippets)
}

/// `createInputMetadataProvider(dirRelativePath, files...)`: `getTreeMetadata` of the tree
/// artifact at `dir_relative_path` has the children `files` (any other tree throws
/// `IllegalStateException`).
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4008 StarlarkRuleImplementationFunctionsTest.createInputMetadataProvider
struct TreeInputMetadataProvider {
    dir_relative_path: String,
    files: Vec<String>,
}

fn create_input_metadata_provider(
    dir_relative_path: &str,
    files: &[&str],
) -> TreeInputMetadataProvider {
    TreeInputMetadataProvider {
        dir_relative_path: dir_relative_path.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
    }
}

impl InputMetadataProvider for TreeInputMetadataProvider {
    fn get_tree_children(
        &self,
        tree: &blaze_actions::Artifact,
    ) -> Option<Vec<blaze_actions::Artifact>> {
        assert_eq!(
            tree.get_root_relative_path_string(),
            self.dir_relative_path,
            "IllegalStateException"
        );
        if !tree.has_generating_action_key() {
            let blaze_actions::actions::action_lookup::ArtifactOwner::ActionLookupKey(owner) =
                tree.get_artifact_owner()
            else {
                panic!("ClassCastException: ActionLookupKey");
            };
            tree.set_generating_action_key(
                blaze_actions::actions::action_lookup::ActionLookupData::create(owner, 0),
            );
        }
        Some(
            self.files
                .iter()
                .map(|file| blaze_actions::Artifact::create_tree_output_str(tree, file))
                .collect(),
        )
    }
}

/// `getDigest(commandLine, inputMetadataProvider, outputPathsMode)`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4051 StarlarkRuleImplementationFunctionsTest.getDigest
fn try_get_digest(
    command_line: &CommandLineRef,
    input_metadata_provider: Option<&dyn InputMetadataProvider>,
    output_paths_mode: OutputPathsMode,
) -> Result<String, blaze_actions::actions::action::CommandLineError> {
    let mut fingerprint = blaze_util::Fingerprint::new();
    command_line.add_to_fingerprint(
        &blaze_actions::actions::action_key_context::ActionKeyContext::new(),
        input_metadata_provider,
        output_paths_mode,
        &mut fingerprint,
    )?;
    Ok(fingerprint.hex_digest_and_reset())
}

/// `getDigest(commandLine)`: no input metadata, `OutputPathsMode.OFF`.
fn get_digest(command_line: &CommandLineRef) -> String {
    try_get_digest(command_line, None, OutputPathsMode::OFF).unwrap()
}

/// `getDigest(commandLine, inputMetadataProvider)`.
fn get_digest_with(
    command_line: &CommandLineRef,
    input_metadata_provider: &dyn InputMetadataProvider,
) -> String {
    try_get_digest(
        command_line,
        Some(input_metadata_provider),
        OutputPathsMode::OFF,
    )
    .unwrap()
}

/// `getDigest(commandLine, outputPathsMode)`.
fn get_digest_mode(command_line: &CommandLineRef, output_paths_mode: OutputPathsMode) -> String {
    try_get_digest(command_line, None, output_paths_mode).unwrap()
}

/// `NON_TRIVIAL_PATH_MAPPER`: `path.subFragment(0, 1).getChild("cfg").getRelative(path.subFragment(2))`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4072 StarlarkRuleImplementationFunctionsTest.NON_TRIVIAL_PATH_MAPPER
struct NonTrivialPathMapper;

impl PathMapper for NonTrivialPathMapper {
    fn map(&self, path: &blaze_vfs::PathFragment) -> blaze_vfs::PathFragment {
        path.sub_fragment(0, 1)
            .get_child("cfg")
            .get_relative(&path.sub_fragment_from(2))
    }
}

/// `getArguments(commandLine, pathMapper)`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4075 StarlarkRuleImplementationFunctionsTest.getArguments
fn get_arguments(command_line: &CommandLineRef, path_mapper: &dyn PathMapper) -> Vec<String> {
    command_line.arguments_with(None, path_mapper).unwrap()
}

/// `assertThat(actual).containsExactly(expected...)` (any order).
fn assert_contains_exactly(actual: Vec<String>, expected: &[&str]) {
    let mut actual_sorted = actual.clone();
    actual_sorted.sort();
    let mut expected_sorted: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
    expected_sorted.sort();
    assert_eq!(actual_sorted, expected_sorted, "{actual:?}");
}

// The cases of StarlarkRuleImplementationFunctionsTest not ported yet: one ignored placeholder
// per Java case, with its name (review 2026-12-04, F4-2).

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:260 StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionPosArgs
#[test]
fn test_starlark_function_pos_args() {
    let mut t = set_up();
    let params = t.with_rule_context_eval("//foo:foo", |ev| {
        define_test_methods(ev);
        ev.exec(&["a = mock('a', 'b', mandatory_key='c')"]).unwrap();
        mock_params(ev)
    });
    assert_eq!(params.get("mandatory").map(String::as_str), Some("a"));
    assert_eq!(params.get("optional").map(String::as_str), Some("b"));
    assert_eq!(params.get("mandatory_key").map(String::as_str), Some("c"));
    assert_eq!(params.get("optional_key").map(String::as_str), Some("x"));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:271 StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionKwArgs
#[test]
fn test_starlark_function_kw_args() {
    let mut t = set_up();
    let params = t.with_rule_context_eval("//foo:foo", |ev| {
        define_test_methods(ev);
        ev.exec(&["a = mock(optional='b', mandatory='a', mandatory_key='c')"])
            .unwrap();
        mock_params(ev)
    });
    assert_eq!(params.get("mandatory").map(String::as_str), Some("a"));
    assert_eq!(params.get("optional").map(String::as_str), Some("b"));
    assert_eq!(params.get("mandatory_key").map(String::as_str), Some("c"));
    assert_eq!(params.get("optional_key").map(String::as_str), Some("x"));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:282 StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionTooFewArguments
#[test]
fn test_starlark_function_too_few_arguments() {
    let mut t = set_up();
    check_starlark_function_error(
        &mut t,
        "missing 1 required positional argument: mandatory",
        "mock(mandatory_key='y')",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:288 StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionTooManyArguments
#[test]
fn test_starlark_function_too_many_arguments() {
    let mut t = set_up();
    check_starlark_function_error(
        &mut t,
        "mock() accepts no more than 2 positional arguments but got 3",
        "mock('a', 'b', 'c', mandatory_key='y')",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:295 StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionAmbiguousArguments
#[test]
fn test_starlark_function_ambiguous_arguments() {
    let mut t = set_up();
    check_starlark_function_error(
        &mut t,
        "mock() got multiple values for argument 'mandatory'",
        "mock('by position', mandatory='by_key', mandatory_key='c')",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:302 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionCreatesSpawnAction
#[test]
fn test_create_spawn_action_creates_spawn_action() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        create_test_spawn_action(ev);
    });
    // assertThat(action).isInstanceOf(SpawnAction.class)
    only_spawn_action(&actions);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:313 StarlarkRuleImplementationFunctionsTest.testArtifactPath
#[test]
fn test_artifact_path() {
    let mut t = set_up();
    let result = t.with_rule_context_eval("//foo:foo", |ev| {
        ev.eval(&["ruleContext.files.tools[0].path"])
            .unwrap()
            .unpack_str()
            .expect("ClassCastException: String")
            .to_string()
    });
    assert_eq!(result, "foo/t.exe");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:320 StarlarkRuleImplementationFunctionsTest.testArtifactShortPath
#[test]
fn test_artifact_short_path() {
    let mut t = set_up();
    let result = t.with_rule_context_eval("//foo:foo", |ev| {
        ev.eval(&["ruleContext.files.tools[0].short_path"])
            .unwrap()
            .unpack_str()
            .expect("ClassCastException: String")
            .to_string()
    });
    assert_eq!(result, "foo/t.exe");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:327 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionArgumentsWithCommand
#[test]
fn test_create_spawn_action_arguments_with_command() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        create_test_spawn_action(ev);
    });
    let action = only_spawn_action(&actions);
    assert_artifact_filenames(&action.get_inputs().to_list(), &["a.txt", "b.img"]);
    assert_artifact_filenames(&action.get_outputs(), &["a.txt", "b.img"]);
    assert_contains_sublist(
        &action.get_arguments().unwrap(),
        &["-c", "dummy_command", "", "--a", "--b"],
    );
    assert_eq!(action.get_mnemonic(), "DummyMnemonic");
    assert_eq!(
        action.get_progress_message(None).as_deref(),
        Some("dummy_message")
    );
    let target_config = t.get_target_configuration();
    let local_shell_environment = target_config.get_action_environment().get_fixed_env();
    assert_eq!(
        action
            .get_incomplete_environment_for_testing()
            .into_iter()
            .collect::<std::collections::BTreeMap<_, _>>(),
        *local_shell_environment
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:346 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionArgumentsWithExecutable
#[test]
fn test_create_spawn_action_arguments_with_executable() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "ruleContext.actions.run(",
            "  inputs = ruleContext.files.srcs,",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = ['--a','--b'],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ])
        .unwrap();
    });
    let action = only_spawn_action(&actions);
    assert_artifact_filenames(&action.get_inputs().to_list(), &["a.txt", "b.img", "t.exe"]);
    assert_artifact_filenames(&action.get_outputs(), &["a.txt", "b.img"]);
    assert_contains_sublist(
        &action.get_arguments().unwrap(),
        &["foo/t.exe", "--a", "--b"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:367 StarlarkRuleImplementationFunctionsTest.createSpawnAction_progressMessageWithSubstitutions
#[test]
fn create_spawn_action_progress_message_with_substitutions() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "ruleContext.actions.run(",
            "  inputs = ruleContext.files.srcs,",
            "  outputs = ruleContext.files.srcs[1:],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None,",
            "  mnemonic = 'DummyMnemonic',",
            "  progress_message = 'message %{label} %{input} %{output}')",
        ])
        .unwrap();
    });
    let action = only_spawn_action(&actions);
    assert_eq!(
        action.get_progress_message(None).as_deref(),
        Some("message //foo:foo foo/a.txt foo/b.img")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:388 StarlarkRuleImplementationFunctionsTest.testCreateActionWithDepsetInput
#[test]
fn test_create_action_with_depset_input() {
    // Same test as above, with depset as inputs.
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = ['--a','--b'],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ])
        .unwrap();
    });
    let action = only_spawn_action(&actions);
    assert_artifact_filenames(&action.get_inputs().to_list(), &["a.txt", "b.img", "t.exe"]);
    assert_artifact_filenames(&action.get_outputs(), &["a.txt", "b.img"]);
    assert_contains_sublist(
        &action.get_arguments().unwrap(),
        &["foo/t.exe", "--a", "--b"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:410 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionArgumentsBadExecutable
#[test]
fn test_create_spawn_action_arguments_bad_executable() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "got value of type 'int', want 'File, string, or FilesToRunProvider'",
        &[
            "ruleContext.actions.run(",
            "  inputs = ruleContext.files.srcs,",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = ['--a','--b'],",
            "  executable = 123)",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:443 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionEnvAndExecInfo
#[test]
fn test_create_spawn_action_env_and_exec_info() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "ruleContext.actions.run_shell(",
            "  inputs = ruleContext.files.srcs,",
            "  outputs = ruleContext.files.srcs,",
            "  env = {'a' : 'b'},",
            "  execution_requirements = {'timeout' : '10', 'block-network' : 'foo'},",
            "  mnemonic = 'DummyMnemonic',",
            "  command = 'dummy_command',",
            "  progress_message = 'dummy_message')",
        ])
        .unwrap();
    });
    let action = only_spawn_action(&actions);
    assert_eq!(
        action.get_incomplete_environment_for_testing(),
        IndexMap::from([("a".to_string(), "b".to_string())])
    );
    // We expect "timeout" to be filtered by TargetUtils.
    assert_eq!(
        action.get_execution_info(),
        IndexMap::from([("block-network".to_string(), "foo".to_string())])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:465 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionEnvAndExecInfo_withWorkerKeyMnemonic
#[test]
fn test_create_spawn_action_env_and_exec_info_with_worker_key_mnemonic() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "ruleContext.actions.run_shell(",
            "  inputs = ruleContext.files.srcs,",
            "  outputs = ruleContext.files.srcs,",
            "  env = {'a' : 'b'},",
            "  execution_requirements = {",
            "    'supports-workers': '1',",
            "    'worker-key-mnemonic': 'MyMnemonic',",
            "  },",
            "  mnemonic = 'DummyMnemonic',",
            "  command = 'dummy_command',",
            "  progress_message = 'dummy_message')",
        ])
        .unwrap();
    });
    let action = only_spawn_action(&actions);
    let mut execution_info: Vec<(String, String)> =
        action.get_execution_info().into_iter().collect();
    execution_info.sort();
    // containsExactly (any order)
    assert_eq!(
        execution_info,
        vec![
            ("supports-workers".to_string(), "1".to_string()),
            ("worker-key-mnemonic".to_string(), "MyMnemonic".to_string()),
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:511 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionBadGenericArg
#[test]
fn test_create_spawn_action_bad_generic_arg() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "at index 0 of outputs, got element of type string, want File",
        &[
            "l = ['a', 'b']",
            "ruleContext.actions.run_shell(",
            "  outputs = l,",
            "  command = 'dummy_command')",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:564 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionWithToolAttribute
#[test]
fn test_create_spawn_action_with_tool_attribute() {
    let mut t = set_up();
    setup_tool_in_inputs_test(
        &mut t,
        &[
            "output = ctx.actions.declare_file('bar.out')",
            "ctx.actions.run_shell(",
            "  inputs = [],",
            "  tools = ctx.attr.exe.files,",
            "  outputs = [output],",
            "  command = 'boo bar baz',",
            "  toolchain = None",
            ")",
        ],
    );
    let actions = t.get_actions("//bar:my_rule");
    let action = only_spawn_action(&actions);
    assert!(!action.get_tools().to_list().is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:580 StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionWithToolAttributeIgnoresToolsInInputs
#[test]
fn test_create_spawn_action_with_tool_attribute_ignores_tools_in_inputs() {
    let mut t = set_up();
    setup_tool_in_inputs_test(
        &mut t,
        &[
            "output = ctx.actions.declare_file('bar.out')",
            "ctx.actions.run_shell(",
            "  inputs = ctx.attr.exe.files,",
            "  tools = ctx.attr.exe.files,",
            "  outputs = [output],",
            "  command = 'boo bar baz',",
            "  toolchain = None",
            ")",
        ],
    );
    let actions = t.get_actions("//bar:my_rule");
    let action = only_spawn_action(&actions);
    assert!(!action.get_tools().to_list().is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:596 StarlarkRuleImplementationFunctionsTest.testCreateFileAction
#[test]
fn test_create_file_action() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "ruleContext.actions.write(",
            "  output = ruleContext.files.srcs[0],",
            "  content = 'hello world',",
            "  is_executable = False)",
        ])
        .unwrap();
    });
    assert_eq!(actions.len(), 1, "getOnlyElement");
    let action = actions[0]
        .as_any()
        .downcast_ref::<FileWriteAction>()
        .expect("ClassCastException: not a FileWriteAction");
    let outputs = action.get_outputs();
    assert_eq!(outputs.len(), 1, "getOnlyElement");
    assert_eq!(outputs[0].get_exec_path_string(), "foo/a.txt");
    assert_eq!(action.get_file_contents(), "hello world");
    assert!(!action.make_executable());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:615 StarlarkRuleImplementationFunctionsTest.testEmptyAction
#[test]
fn test_empty_action() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        check_empty_action(ev, "mnemonic = 'test'");
        check_empty_action(ev, "mnemonic = 'test', inputs = ruleContext.files.srcs");
        check_empty_action(
            ev,
            "mnemonic = 'test', inputs = depset(ruleContext.files.srcs)",
        );

        ev.check_eval_error_contains(
            "do_nothing() missing 1 required named argument: mnemonic",
            &["ruleContext.actions.do_nothing(inputs = ruleContext.files.srcs)"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:632 StarlarkRuleImplementationFunctionsTest.testEmptyActionWithExtraAction
#[test]
fn test_empty_action_with_extra_action() {
    let mut t = set_up();
    t.scratch.file(
        "test/empty.bzl",
        &[
            "def _impl(ctx):",
            "  ctx.actions.do_nothing(",
            "      inputs = ctx.files.srcs,",
            "      mnemonic = 'EA',",
            "  )",
            "empty_action_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       \"srcs\": attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:empty.bzl', 'empty_action_rule')",
            "empty_action_rule(name = 'my_empty_action',",
            "                srcs = ['foo.in', 'other_foo.in'])",
            "action_listener(name = 'listener',",
            "                mnemonics = ['EA'],",
            "                extra_actions = [':extra'])",
            "extra_action(name = 'extra',",
            "             cmd='')",
        ],
    );

    get_pseudo_action_via_extra_action(&mut t, "//test:my_empty_action", "//test:listener");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:666 StarlarkRuleImplementationFunctionsTest.testExpandLocation
#[test]
fn test_expand_location() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    let collector = t.event_collector.clone();
    t.with_rule_context_eval("//foo:bar", |ev| {
        // If there is only a single target, both "location" and "locations" should work
        run_expansion(ev, "location :jl", "[blaze]*-out/.*/bin/foo/libjl.jar");
        run_expansion(ev, "locations :jl", "[blaze]*-out/.*/bin/foo/libjl.jar");

        run_expansion(ev, "location //foo:jl", "[blaze]*-out/.*/bin/foo/libjl.jar");

        // Multiple targets and "location" should result in an error
        check_reported_error_starts_with(
            ev,
            &collector,
            "in genrule rule //foo:bar: label '//foo:gl' in $(location) expression expands to more than one file, please use $(locations //foo:gl) instead.",
            &["ruleContext.expand_location('$(location :gl)')"],
        );

        // We have to use "locations" for multiple targets
        run_expansion(
            ev,
            "locations :gl",
            "[blaze]*-out/.*/bin/foo/gl.a [blaze]*-out/.*/bin/foo/gl.gcgox",
        );

        // LocationExpander just returns the input string if there is no label
        run_expansion(ev, "location", "\\$\\(location\\)");

        check_reported_error_starts_with(
            ev,
            &collector,
            "in genrule rule //foo:bar: label '//foo:abc' in $(locations) expression is not a declared prerequisite of this rule",
            &["ruleContext.expand_location('$(locations :abc)')"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:696 StarlarkRuleImplementationFunctionsTest.testExpandLocationWithShortPathsIsPrivateAPI
#[test]
fn test_expand_location_with_short_paths_is_private_api() {
    let mut t = set_up();
    t.scratch.file(
        "abc/rule.bzl",
        &[
            "def _impl(ctx):",
            " ctx.expand_location('', short_paths = True)",
            " return []",
            "",
            "r = rule(implementation = _impl)",
        ],
    );
    t.scratch.file(
        "abc/BUILD",
        &["load(':rule.bzl', 'r')", "", "r(name = 'foo')"],
    );

    let error = assert_fail_fast(&mut t, "//abc:foo");

    assert!(
        error.contains("file '//abc:rule.bzl' cannot use private API"),
        "{error}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:721 StarlarkRuleImplementationFunctionsTest.testExpandLocationWithShortPaths
#[test]
fn test_expand_location_with_short_paths() {
    let mut t = set_up();
    let loc = t.with_rule_context_eval("//foo:bar", |ev| {
        eval_string(
            ev,
            "ruleContext.expand_location('$(location :jl)', short_paths = True)",
        )
    });
    assert_eq!(loc, "foo/libjl.jar");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:732 StarlarkRuleImplementationFunctionsTest.testExpandLocationWithDollarSignsAndCurlys
#[test]
fn test_expand_location_with_dollar_signs_and_curlys() {
    // Regression test to check that expand_location allows ${var} and $$.
    let mut t = set_up();
    let result = t.with_rule_context_eval("//foo:bar", |ev| {
        eval_string(ev, "ruleContext.expand_location('${abc} $(echo) $$ $')")
    });
    assert_eq!(result, "${abc} $(echo) $$ $");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:740 StarlarkRuleImplementationFunctionsTest.testExpandedLocationWithSingleFileDifferentFromExecutable
#[test]
fn test_expanded_location_with_single_file_different_from_executable() {
    // @TestParameter boolean locationsPrefersExecutable
    for locations_prefers_executable in [false, true] {
        let mut t = set_up();
        t.set_build_language_options(&[&format!(
            "--incompatible_locations_prefers_executable={locations_prefers_executable}"
        )]);
        write_expand_location_rules(
            &mut t,
            &[
                "  file = ctx.actions.declare_file(ctx.attr.name + '_file')",
                "  ctx.actions.write(file, '')",
                "  return [DefaultInfo(executable = executable, files = depset([file]))]",
            ],
        );

        let contents = expand_target_file_contents(&mut t);
        assert!(
            matches_java(
                r"^\S*/bin/test/main_file\n\S*/bin/test/main_file$",
                &contents
            ),
            "{locations_prefers_executable}: {contents:?}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:799 StarlarkRuleImplementationFunctionsTest.testExpandedLocationsWithMultipleFilesAndExecutable
#[test]
fn test_expanded_locations_with_multiple_files_and_executable() {
    // @TestParameter boolean locationsPrefersExecutable
    for locations_prefers_executable in [false, true] {
        let mut t = set_up();
        t.set_build_language_options(&[&format!(
            "--incompatible_locations_prefers_executable={locations_prefers_executable}"
        )]);
        write_expand_location_rules(
            &mut t,
            &[
                "  file1 = ctx.actions.declare_file(ctx.attr.name + '_file1')",
                "  file2 = ctx.actions.declare_file(ctx.attr.name + '_file2')",
                "  ctx.actions.write(file1, '')",
                "  ctx.actions.write(file2, '')",
                "  return [DefaultInfo(executable = executable, files = depset([file1, file2]))]",
            ],
        );

        t.remove_fail_fast_handler();
        if locations_prefers_executable {
            let contents = expand_target_file_contents(&mut t);
            assert!(
                matches_java(
                    r"^\S*/bin/test/main_executable\n\S*/bin/test/main_executable$",
                    &contents
                ),
                "{contents:?}"
            );
        } else {
            let _ = t.get_configured_target("//test:expand");
            t.assert_contains_event(
                "label '//test:main' in $(location) expression expands to more than one file",
            );
            t.assert_contains_event("/bin/test/main_file1,");
            t.assert_contains_event("/bin/test/main_file2]");
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:892 StarlarkRuleImplementationFunctionsTest.testResolveCommandMakeVariables
#[test]
fn test_resolve_command_make_variables() {
    let mut t = set_up();
    let argv = t.with_rule_context_eval("//foo:resolve_me", |ev| {
        ev.exec(&[
            "inputs, argv, manifests = ruleContext.resolve_command(",
            "  command='I got the $(HELLO) on a $(DAVE)', ",
            "  make_variables={'HELLO': 'World', 'DAVE': type('')})",
        ])
        .unwrap();
        string_list(ev, "argv")
    });
    assert_eq!(argv.len(), 3);
    assert_matches("argv[0]", "^.*/bash$", &argv[0]);
    assert_eq!(argv[1], "-c");
    assert_eq!(argv[2], "I got the World on a string");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:907 StarlarkRuleImplementationFunctionsTest.testResolveCommandInputs
#[test]
fn test_resolve_command_inputs() {
    let mut t = set_up();
    let inputs = t.with_rule_context_eval("//foo:resolve_me", |ev| {
        ev.exec(&[
            "inputs, argv, input_manifests = ruleContext.resolve_command(",
            "   tools=ruleContext.attr.tools)",
        ])
        .unwrap();
        artifact_list(ev, "inputs")
    });
    assert_artifact_filenames(
        &inputs,
        &["mytool.sh", "mytool", "mytool.runfiles", "t.exe"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:918 StarlarkRuleImplementationFunctionsTest.testResolveCommandExpandLocations
#[test]
fn test_resolve_command_expand_locations() {
    let mut t = set_up();
    let argv = t.with_rule_context_eval("//foo:resolve_me", |ev| {
        ev.exec(&[
            "def foo():", // no for loops at top-level
            "  label_dict = {}",
            "  all = []",
            "  for dep in ruleContext.attr.srcs + ruleContext.attr.tools:",
            "    all.extend(dep[DefaultInfo].files.to_list())",
            "    label_dict[dep.label] = dep[DefaultInfo].files.to_list()",
            "  return ruleContext.resolve_command(",
            "    command='A$(locations //foo:mytool) B$(location //foo:file3.dat)',",
            "    attribute='cmd', expand_locations=True, label_dict=label_dict)",
            "inputs, argv, manifests = foo()",
        ])
        .unwrap();
        string_list(ev, "argv")
    });
    assert_eq!(argv.len(), 3);
    assert_matches("argv[0]", "^.*/bash$", &argv[0]);
    assert_eq!(argv[1], "-c");
    assert_matches("argv[2]", "A.*/mytool .*/mytool.sh B.*file3.dat", &argv[2]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:940 StarlarkRuleImplementationFunctionsTest.testResolveCommandExecutionRequirements
#[test]
fn test_resolve_command_execution_requirements() {
    // Tests that requires-darwin execution requirements result in the usage of /bin/bash.
    let mut t = set_up();
    let argv = t.with_rule_context_eval("//foo:resolve_me", |ev| {
        ev.exec(&[
            "inputs, argv, manifests = ruleContext.resolve_command(",
            "  execution_requirements={'requires-darwin': ''})",
        ])
        .unwrap();
        string_list(ev, "argv")
    });
    assert_matches("argv[0]", "^/bin/bash$", &argv[0]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:952 StarlarkRuleImplementationFunctionsTest.resolveCommandScript
#[test]
fn resolve_command_script() {
    let mut t = set_up();
    let (inputs, argv) = t.with_rule_context_eval("//foo:resolve_me", |ev| {
        ev.exec(&[
            &long_string_statement("s", "a"),
            "inputs, argv, _ = ruleContext.resolve_command(command = s)",
        ])
        .unwrap();
        (artifact_list(ev, "inputs"), string_list(ev, "argv"))
    });

    assert_eq!(inputs.len(), 1);
    assert_eq!(argv.len(), 2);
    assert!(argv[0].ends_with("/bash"), "{}", argv[0]);
    assert_eq!(argv[1], inputs[0].get_exec_path_string());
    assert!(
        inputs[0].get_exec_path_string().ends_with(".script.sh"),
        "{}",
        inputs[0].get_exec_path_string()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:971 StarlarkRuleImplementationFunctionsTest.multipleResolveCommandScripts_noConflict
#[test]
fn multiple_resolve_command_scripts_no_conflict() {
    let mut t = set_up();
    let (inputs1, argv1, inputs2, argv2) = t.with_rule_context_eval("//foo:resolve_me", |ev| {
        ev.exec(&[
            &long_string_statement("s1", "1"),
            &long_string_statement("s2", "2"),
            "inputs1, argv1, _ = ruleContext.resolve_command(command = s1)",
            "inputs2, argv2, __ = ruleContext.resolve_command(command = s2)",
        ])
        .unwrap();
        (
            artifact_list(ev, "inputs1"),
            string_list(ev, "argv1"),
            artifact_list(ev, "inputs2"),
            string_list(ev, "argv2"),
        )
    });

    assert_eq!(inputs1.len(), 1);
    assert_eq!(inputs2.len(), 1);
    assert_ne!(
        inputs1[0].get_exec_path_string(),
        inputs2[0].get_exec_path_string()
    );
    assert_eq!(argv1.len(), 2);
    assert_eq!(argv2.len(), 2);
    assert!(argv1[0].ends_with("/bash"), "{}", argv1[0]);
    assert!(argv2[0].ends_with("/bash"), "{}", argv2[0]);
    assert_eq!(argv1[1], inputs1[0].get_exec_path_string());
    assert_eq!(argv2[1], inputs2[0].get_exec_path_string());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1000 StarlarkRuleImplementationFunctionsTest.resolveCommandScript_namingNotDependantOnCommand
#[test]
fn resolve_command_script_naming_not_dependant_on_command() {
    let mut t = set_up();
    let result1 = t.with_rule_context_eval("//foo:resolve_me", |ev| {
        ev.exec(&[
            &long_string_statement("s", "1"),
            "result1 = ruleContext.resolve_command(command = s)",
        ])
        .unwrap();
        eval_repr(ev, "result1")
    });

    // Reset the rule context to simulate a build in a different configuration that results in a
    // different command.
    let result2 = t.with_rule_context_eval("//foo:resolve_me", |ev| {
        ev.exec(&[
            &long_string_statement("s", "2"),
            "result2 = ruleContext.resolve_command(command = s)",
        ])
        .unwrap();
        eval_repr(ev, "result2")
    });

    // assertThat(result1).isEqualTo(result2): the tuples (inputs, argv, manifests) are equal.
    assert_eq!(result1, result2);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1019 StarlarkRuleImplementationFunctionsTest.testResolveTools
#[test]
fn test_resolve_tools() {
    let mut t = set_up();
    t.set_build_language_options(&["--incompatible_disallow_ctx_resolve_tools=false"]);
    let (inputs, actions) =
        t.with_rule_context_eval_registering_actions("//foo:resolve_me", |ev| {
            ev.exec(&[
                "inputs, input_manifests = ruleContext.resolve_tools(tools=ruleContext.attr.tools)",
                "ruleContext.actions.run(",
                "    outputs = [ruleContext.actions.declare_file('x.out')],",
                "    inputs = inputs,",
                "    executable = 'dummy',",
                ")",
            ])
            .unwrap();
            ev.exec(&["inputs_list = inputs.to_list()"]).unwrap();
            artifact_list(ev, "inputs_list")
        });
    assert_artifact_filenames(
        &inputs,
        &["mytool.sh", "mytool", "mytool.runfiles", "t.exe"],
    );

    let action = only_spawn_action(&actions);
    let names = base_artifact_names(action.get_inputs().to_list().iter());
    for name in ["mytool.sh", "mytool", "mytool.runfiles", "t.exe"] {
        assert!(names.iter().any(|n| n == name), "{names:?} lacks {name}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1211 StarlarkRuleImplementationFunctionsTest.testNsetContainsList
#[test]
fn test_nset_contains_list() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "depset elements must not be mutable values",
        &["depset([[ruleContext.files.srcs]])"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1218 StarlarkRuleImplementationFunctionsTest.testStructPlusArtifactErrorMessage
#[test]
fn test_struct_plus_artifact_error_message() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "unsupported binary operation: File + struct",
        &["ruleContext.files.tools[0] + struct(a = 1)"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1226 StarlarkRuleImplementationFunctionsTest.testNoSuchProviderErrorMessage
#[test]
fn test_no_such_provider_error_message() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:bar", |ev| {
        let provider = ev.heap().alloc(
            blaze_packages::starlark_defs::provider::StarlarkProviderBuilder::new(
                blaze_starlark::error::Location::builtin(),
            )
            .build_exported(
                blaze_packages::rule_class::provider::ProviderKey::Starlark {
                    extension_label: blaze_cmdline::Label::parse_canonical_unchecked(
                        "//myinfo:myinfo.bzl",
                    ),
                    exported_name: "MyInfo".to_string(),
                },
            ),
        );
        ev.update("MyInfo", provider);
        ev.check_eval_error_contains(
            "<target //foo:jl> (rule 'java_library') doesn't contain declared provider 'MyInfo'",
            &["ruleContext.attr.srcs[0][MyInfo]"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1240 StarlarkRuleImplementationFunctionsTest.testFilesForRuleConfiguredTarget
#[test]
fn test_files_for_rule_configured_target() {
    let mut t = set_up();
    let files = t.with_rule_context_eval("//foo:foo", |ev| {
        ev.exec(&["files = ruleContext.attr.srcs[0].files.to_list()"])
            .unwrap();
        artifact_list(ev, "files")
    });
    // ActionsTestUtil.baseNamesOf(...): the base names joined with spaces.
    assert_eq!(base_artifact_names(files.iter()).join(" "), "a.txt");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1248 StarlarkRuleImplementationFunctionsTest.testDefaultProvider
#[test]
fn test_default_provider() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "foo_provider = provider()",
            "def _impl(ctx):",
            "    default = DefaultInfo(",
            "        runfiles=ctx.runfiles(ctx.files.runs),",
            "    )",
            "    foo = foo_provider()",
            "    return [foo, default]",
            "foo_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'runs': attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/bar.bzl",
        &[
            "load(':foo.bzl', 'foo_provider')",
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _impl(ctx):",
            "    provider = ctx.attr.deps[0][DefaultInfo]",
            "    return [MyInfo(",
            "        is_provided = DefaultInfo in ctx.attr.deps[0],",
            "        provider = provider,",
            "        dir = str(sorted(dir(provider))),",
            "        rule_data_runfiles = provider.data_runfiles,",
            "        rule_default_runfiles = provider.default_runfiles,",
            "        rule_files = provider.files,",
            "        rule_files_to_run = provider.files_to_run,",
            "        rule_file_executable = provider.files_to_run.executable",
            "    )]",
            "bar_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'deps': attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':foo.bzl', 'foo_rule')",
            "load(':bar.bzl', 'bar_rule')",
            "foo_rule(name = 'dep_rule', runs = ['run.file', 'run2.file'])",
            "bar_rule(name = 'my_rule', deps = [':dep_rule', 'file.txt'])",
        ],
    );
    let info = my_info(&mut t, "//test:my_rule");
    assert!(info_field(&info, "is_provided", |v| v
        .unpack_bool()
        .expect("Boolean")));
    assert_eq!(
        info_field(&info, "provider", |v| v.get_type().to_string()),
        "DefaultInfo"
    );
    assert!(info_field(&info, "provider", |v| {
        blaze_analysis::info::info_provider_key(v) == Some(default_info_key())
    }));
    assert_eq!(
        info_field(&info, "dir", |v| v
            .unpack_str()
            .expect("String")
            .to_string()),
        "[\"data_runfiles\", \"default_runfiles\", \"files\", \"files_to_run\"]"
    );
    for field in ["rule_data_runfiles", "rule_default_runfiles"] {
        assert_eq!(
            info_field(&info, field, |v| v.get_type().to_string()),
            "runfiles"
        );
        let mut artifacts = info_field(&info, field, runfiles_artifact_strings);
        artifacts.sort();
        let mut expected: Vec<String> = vec![
            t.ws("File:[/workspace[source]]test/run.file"),
            t.ws("File:[/workspace[source]]test/run2.file"),
        ];
        expected.sort();
        // containsExactly
        assert_eq!(artifacts, expected, "{field}");
    }
    assert_eq!(
        info_field(&info, "rule_files", |v| v.get_type().to_string()),
        "depset"
    );
    assert_eq!(
        info_field(&info, "rule_files_to_run", |v| v.get_type().to_string()),
        "FilesToRunProvider"
    );
    assert!(info_field(&info, "rule_file_executable", |v| v.is_none()));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1332 StarlarkRuleImplementationFunctionsTest.testDefaultProviderInStruct
#[test]
fn test_default_provider_in_struct() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "foo_provider = provider()",
            "def _impl(ctx):",
            "    default = DefaultInfo(",
            "        runfiles=ctx.runfiles(ctx.files.runs),",
            "    )",
            "    foo = foo_provider()",
            "    return [foo, default]",
            "foo_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'runs': attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/bar.bzl",
        &[
            "load(':foo.bzl', 'foo_provider')",
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _impl(ctx):",
            "    provider = ctx.attr.deps[0][DefaultInfo]",
            "    return [MyInfo(",
            "        is_provided = DefaultInfo in ctx.attr.deps[0],",
            "        provider = provider,",
            "        dir = str(sorted(dir(provider))),",
            "        rule_data_runfiles = provider.data_runfiles,",
            "        rule_default_runfiles = provider.default_runfiles,",
            "        rule_files = provider.files,",
            "        rule_files_to_run = provider.files_to_run,",
            "    )]",
            "bar_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'deps': attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':foo.bzl', 'foo_rule')",
            "load(':bar.bzl', 'bar_rule')",
            "foo_rule(name = 'dep_rule', runs = ['run.file', 'run2.file'])",
            "bar_rule(name = 'my_rule', deps = [':dep_rule', 'file.txt'])",
        ],
    );
    let info = my_info(&mut t, "//test:my_rule");
    assert!(info_field(&info, "is_provided", |v| v
        .unpack_bool()
        .expect("Boolean")));
    assert_eq!(
        info_field(&info, "provider", |v| v.get_type().to_string()),
        "DefaultInfo"
    );
    assert!(info_field(&info, "provider", |v| {
        blaze_analysis::info::info_provider_key(v) == Some(default_info_key())
    }));
    assert_eq!(
        info_field(&info, "dir", |v| v
            .unpack_str()
            .expect("String")
            .to_string()),
        "[\"data_runfiles\", \"default_runfiles\", \"files\", \"files_to_run\"]"
    );
    for field in ["rule_data_runfiles", "rule_default_runfiles"] {
        assert_eq!(
            info_field(&info, field, |v| v.get_type().to_string()),
            "runfiles"
        );
        let mut artifacts = info_field(&info, field, runfiles_artifact_strings);
        artifacts.sort();
        let mut expected: Vec<String> = vec![
            t.ws("File:[/workspace[source]]test/run.file"),
            t.ws("File:[/workspace[source]]test/run2.file"),
        ];
        expected.sort();
        // containsExactly
        assert_eq!(artifacts, expected, "{field}");
    }
    assert_eq!(
        info_field(&info, "rule_files", |v| v.get_type().to_string()),
        "depset"
    );
    assert_eq!(
        info_field(&info, "rule_files_to_run", |v| v.get_type().to_string()),
        "FilesToRunProvider"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1415 StarlarkRuleImplementationFunctionsTest.testDefaultProviderOnFileTarget
#[test]
fn test_default_provider_on_file_target() {
    let mut t = set_up();
    t.scratch.file(
        "test/bar.bzl",
        &[
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _impl(ctx):",
            "    provider = ctx.attr.deps[0][DefaultInfo]",
            "    return [MyInfo(",
            "        is_provided = DefaultInfo in ctx.attr.deps[0],",
            "        provider = provider,",
            "        dir = str(sorted(dir(provider))),",
            "        file_data_runfiles = provider.data_runfiles,",
            "        file_default_runfiles = provider.default_runfiles,",
            "        file_files = provider.files,",
            "        file_files_to_run = provider.files_to_run,",
            "    )]",
            "bar_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'deps': attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':bar.bzl', 'bar_rule')",
            "bar_rule(name = 'my_rule', deps = ['file.txt'])",
        ],
    );
    let info = my_info(&mut t, "//test:my_rule");
    assert!(info_field(&info, "is_provided", |v| v
        .unpack_bool()
        .expect("Boolean")));
    assert_eq!(
        info_field(&info, "provider", |v| v.get_type().to_string()),
        "DefaultInfo"
    );
    assert!(info_field(&info, "provider", |v| {
        blaze_analysis::info::info_provider_key(v) == Some(default_info_key())
    }));
    assert_eq!(
        info_field(&info, "dir", |v| v
            .unpack_str()
            .expect("String")
            .to_string()),
        "[\"data_runfiles\", \"default_runfiles\", \"files\", \"files_to_run\"]"
    );
    for field in ["file_data_runfiles", "file_default_runfiles"] {
        assert_eq!(
            info_field(&info, field, |v| v.get_type().to_string()),
            "runfiles"
        );
        let mut artifacts = info_field(&info, field, runfiles_artifact_strings);
        artifacts.sort();
        let mut expected: Vec<String> = Vec::new();
        expected.sort();
        // containsExactly
        assert_eq!(artifacts, expected, "{field}");
    }
    assert_eq!(
        info_field(&info, "file_files", |v| v.get_type().to_string()),
        "depset"
    );
    assert_eq!(
        info_field(&info, "file_files_to_run", |v| v.get_type().to_string()),
        "FilesToRunProvider"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1476 StarlarkRuleImplementationFunctionsTest.testDefaultProviderProvidedImplicitly
#[test]
fn test_default_provider_provided_implicitly() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "foo_provider = provider()",
            "def _impl(ctx):",
            "    foo = foo_provider()",
            "    return [foo]",
            "foo_rule = rule(",
            "    implementation = _impl,",
            ")",
        ],
    );
    t.scratch.file(
        "test/bar.bzl",
        &[
            "load(':foo.bzl', 'foo_provider')",
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _impl(ctx):",
            "    dep = ctx.attr.deps[0]",
            "    provider = dep[DefaultInfo]  # The goal is to test this object",
            "    return [MyInfo(  # so we return it here",
            "        default = provider,",
            "    )]",
            "bar_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'deps': attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':foo.bzl', 'foo_rule')",
            "load(':bar.bzl', 'bar_rule')",
            "foo_rule(name = 'dep_rule')",
            "bar_rule(name = 'my_rule', deps = [':dep_rule'])",
        ],
    );
    let info = my_info(&mut t, "//test:my_rule");
    assert_eq!(
        info_field(&info, "default", |v| v.get_type().to_string()),
        "DefaultInfo"
    );
    assert!(info_field(&info, "default", |v| {
        blaze_analysis::info::info_provider_key(v) == Some(default_info_key())
    }));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1522 StarlarkRuleImplementationFunctionsTest.testDefaultProviderUnknownFields
#[test]
fn test_default_provider_unknown_fields() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "foo_provider = provider()",
            "def _impl(ctx):",
            "    default = DefaultInfo(",
            "        foo=ctx.runfiles(),",
            "    )",
            "    return [default]",
            "foo_rule = rule(",
            "    implementation = _impl,",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &["load(':foo.bzl', 'foo_rule')", "foo_rule(name = 'my_rule')"],
    );
    let expected = assert_fail_fast(&mut t, "//test:my_rule");
    assert!(
        expected.contains("DefaultInfo() got unexpected keyword argument 'foo'"),
        "{expected}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1550 StarlarkRuleImplementationFunctionsTest.testDeclaredProviders
#[test]
fn test_declared_providers() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "foo_provider = provider()",
            "foobar_provider = provider()",
            "def _impl(ctx):",
            "    foo = foo_provider()",
            "    foobar = foobar_provider()",
            "    return [foo, foobar]",
            "foo_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       \"srcs\": attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/bar.bzl",
        &[
            "load(':foo.bzl', 'foo_provider')",
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _impl(ctx):",
            "    dep = ctx.attr.deps[0]",
            "    provider = dep[foo_provider]  # The goal is to test this object",
            "    return [MyInfo(proxy = provider)]  # so we return it here",
            "bar_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'srcs': attr.label_list(allow_files=True),",
            "       'deps': attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':foo.bzl', 'foo_rule')",
            "load(':bar.bzl', 'bar_rule')",
            "foo_rule(name = 'dep_rule')",
            "bar_rule(name = 'my_rule', deps = [':dep_rule'])",
        ],
    );
    let info = my_info(&mut t, "//test:my_rule");
    assert!(info_field(&info, "proxy", |v| {
        blaze_analysis::info::info_provider_key(v)
            == Some(starlark_provider_key("//test:foo.bzl", "foo_provider"))
    }));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1602 StarlarkRuleImplementationFunctionsTest.testAdvertisedProviders
#[test]
fn test_advertised_providers() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "FooInfo = provider()",
            "BarInfo = provider()",
            "def _impl(ctx):",
            "    foo = FooInfo()",
            "    bar = BarInfo()",
            "    return [foo, bar]",
            "foo_rule = rule(",
            "    implementation = _impl,",
            "    provides = [FooInfo, BarInfo]",
            ")",
        ],
    );
    t.scratch.file(
        "test/bar.bzl",
        &[
            "load(':foo.bzl', 'FooInfo')",
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _impl(ctx):",
            "    dep = ctx.attr.deps[0]",
            "    proxy = dep[FooInfo]  # The goal is to test this object",
            "    return [MyInfo(proxy = proxy)]  # so we return it here",
            "bar_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'deps': attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':foo.bzl', 'foo_rule')",
            "load(':bar.bzl', 'bar_rule')",
            "foo_rule(name = 'dep_rule')",
            "bar_rule(name = 'my_rule', deps = [':dep_rule'])",
        ],
    );
    let info = my_info(&mut t, "//test:my_rule");
    assert!(info_field(&info, "proxy", |v| {
        blaze_analysis::info::info_provider_key(v)
            == Some(starlark_provider_key("//test:foo.bzl", "FooInfo"))
    }));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1651 StarlarkRuleImplementationFunctionsTest.testLacksAdvertisedDeclaredProvider
#[test]
fn test_lacks_advertised_declared_provider() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "FooInfo = provider()",
            "def _impl(ctx):",
            "    default = DefaultInfo(",
            "        runfiles=ctx.runfiles(ctx.files.runs),",
            "    )",
            "    return [default]",
            "foo_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'runs': attr.label_list(allow_files=True),",
            "    },",
            "    provides = [FooInfo, DefaultInfo]",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':foo.bzl', 'foo_rule')",
            "foo_rule(name = 'my_rule', runs = ['run.file', 'run2.file'])",
        ],
    );
    let expected = assert_fail_fast(&mut t, "//test:my_rule");
    assert!(
        expected.contains(
            "rule advertised the 'FooInfo' provider, but this provider was not among those returned"
        ),
        "{expected}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1686 StarlarkRuleImplementationFunctionsTest.testLacksAdvertisedBuiltinProvider
#[test]
fn test_lacks_advertised_builtin_provider() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "load(\"@rules_java//java/common:java_info.bzl\", \"JavaInfo\")",
            "FooInfo = provider()",
            "def _impl(ctx):",
            "    MyFooInfo = FooInfo()",
            "    return [MyFooInfo]",
            "foo_rule = rule(",
            "    implementation = _impl,",
            "    provides = [FooInfo, JavaInfo]",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &["load(':foo.bzl', 'foo_rule')", "foo_rule(name = 'my_rule')"],
    );
    let expected = assert_fail_fast(&mut t, "//test:my_rule");
    assert!(expected.contains("rule advertised the 'JavaInfo' provider, but this provider was not among those returned"), "{expected}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1717 StarlarkRuleImplementationFunctionsTest.testBadlySpecifiedProvides
#[test]
fn test_badly_specified_provides() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "def _impl(ctx):",
            "    return []",
            "foo_rule = rule(",
            "    implementation = _impl,",
            "    provides = [1]",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &["load(':foo.bzl', 'foo_rule')", "foo_rule(name = 'my_rule')"],
    );
    let expected = assert_fail_fast(&mut t, "//test:my_rule");
    assert!(
        expected.contains(
            "Error in rule: at index 0 of provides, got element of type int, want Provider"
        ),
        "{expected}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1743 StarlarkRuleImplementationFunctionsTest.testSingleDeclaredProvider
#[test]
fn test_single_declared_provider() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "foo_provider = provider()",
            "def _impl(ctx):",
            "    return foo_provider(a=123)",
            "foo_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       \"srcs\": attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/bar.bzl",
        &[
            "load(':foo.bzl', 'foo_provider')",
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _impl(ctx):",
            "    dep = ctx.attr.deps[0]",
            "    provider = dep[foo_provider]  # The goal is to test this object",
            "    return [MyInfo(proxy = provider)]  # so we return it here",
            "bar_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'srcs': attr.label_list(allow_files=True),",
            "       'deps': attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':foo.bzl', 'foo_rule')",
            "load(':bar.bzl', 'bar_rule')",
            "foo_rule(name = 'dep_rule')",
            "bar_rule(name = 'my_rule', deps = [':dep_rule'])",
        ],
    );
    let info = my_info(&mut t, "//test:my_rule");
    assert!(info_field(&info, "proxy", |v| {
        blaze_analysis::info::info_provider_key(v)
            == Some(starlark_provider_key("//test:foo.bzl", "foo_provider"))
    }));
    // ((StructImpl) provider).getValue("a")
    assert_eq!(
        info_field_attr(&info, "proxy", "a", |v| v.unpack_i32()),
        Some(123)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1793 StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersAliasTarget
#[test]
fn test_declared_providers_alias_target() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "foo_provider = provider()",
            "foobar_provider = provider()",
            "def _impl(ctx):",
            "    foo = foo_provider()",
            "    foobar = foobar_provider()",
            "    return [foo, foobar]",
            "foo_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       \"srcs\": attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/bar.bzl",
        &[
            "load(':foo.bzl', 'foo_provider')",
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _impl(ctx):",
            "    dep = ctx.attr.deps[0]",
            "    provider = dep[foo_provider]  # The goal is to test this object",
            "    return [MyInfo(proxy = provider)]  # so we return it here",
            "bar_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'srcs': attr.label_list(allow_files=True),",
            "       'deps': attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':foo.bzl', 'foo_rule')",
            "load(':bar.bzl', 'bar_rule')",
            "foo_rule(name = 'foo_rule')",
            "alias(name = 'dep_rule', actual=':foo_rule')",
            "bar_rule(name = 'my_rule', deps = [':dep_rule'])",
        ],
    );
    let info = my_info(&mut t, "//test:my_rule");
    assert!(info_field(&info, "proxy", |v| {
        blaze_analysis::info::info_provider_key(v)
            == Some(starlark_provider_key("//test:foo.bzl", "foo_provider"))
    }));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1846 StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersWrongKey
#[test]
fn test_declared_providers_wrong_key() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "foo_provider = provider()",
            "unused_provider = provider()",
            "def _impl(ctx):",
            "    foo = foo_provider()",
            "    return [foo]",
            "foo_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       \"srcs\": attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/bar.bzl",
        &[
            "load(':foo.bzl', 'unused_provider')",
            "def _impl(ctx):",
            "    dep = ctx.attr.deps[0]",
            "    provider = dep[unused_provider]  # Should throw an error here",
            "bar_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'srcs': attr.label_list(allow_files=True),",
            "       'deps': attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':foo.bzl', 'foo_rule')",
            "load(':bar.bzl', 'bar_rule')",
            "foo_rule(name = 'dep_rule')",
            "bar_rule(name = 'my_rule', deps = [':dep_rule'])",
        ],
    );
    let expected = assert_fail_fast(&mut t, "//test:my_rule");
    assert!(expected.contains("<target //test:dep_rule> (rule 'foo_rule') doesn't contain declared provider 'unused_provider'"), "{expected}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1896 StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersInvalidKey
#[test]
fn test_declared_providers_invalid_key() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "foo_provider = provider()",
            "def _impl(ctx):",
            "    foo = foo_provider()",
            "    return [foo]",
            "foo_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       \"srcs\": attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/bar.bzl",
        &[
            "def _impl(ctx):",
            "    dep = ctx.attr.deps[0]",
            "    provider = dep['foo_provider']  # Should throw an error here",
            "bar_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'srcs': attr.label_list(allow_files=True),",
            "       'deps': attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':foo.bzl', 'foo_rule')",
            "load(':bar.bzl', 'bar_rule')",
            "foo_rule(name = 'dep_rule')",
            "bar_rule(name = 'my_rule', deps = [':dep_rule'])",
        ],
    );
    let expected = assert_fail_fast(&mut t, "//test:my_rule");
    assert!(
        expected.contains(
            "Type Target only supports indexing by object constructors, got string instead"
        ),
        "{expected}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1942 StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersFileTarget
#[test]
fn test_declared_providers_file_target() {
    let mut t = set_up();
    t.scratch.file(
        "test/bar.bzl",
        &[
            "unused_provider = provider()",
            "def _impl(ctx):",
            "    src = ctx.attr.srcs[0]",
            "    provider = src[unused_provider]  # Should throw an error here",
            "bar_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "       'srcs': attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':bar.bzl', 'bar_rule')",
            "bar_rule(name = 'my_rule', srcs = ['input.txt'])",
        ],
    );
    let expected = assert_fail_fast(&mut t, "//test:my_rule");
    assert!(expected.contains("<input file target //test:input.txt> doesn't contain declared provider 'unused_provider'"), "{expected}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:1974 StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersInOperator
#[test]
fn test_declared_providers_in_operator() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "foo_provider = provider()",
            "bar_provider = provider()",
            "def _inner_impl(ctx):",
            "    foo = foo_provider()",
            "    return [foo]",
            "inner_rule = rule(",
            "    implementation = _inner_impl,",
            ")",
            "def _outer_impl(ctx):",
            "    dep = ctx.attr.deps[0]",
            "    return [MyInfo(",
            "        foo = (foo_provider in dep),  # Should be true",
            "        bar = (bar_provider in dep),  # Should be false",
            "    )]",
            "outer_rule = rule(",
            "    implementation = _outer_impl,",
            "    attrs = {",
            "       'deps': attr.label_list(),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':foo.bzl', 'inner_rule', 'outer_rule')",
            "inner_rule(name = 'dep_rule')",
            "outer_rule(name = 'my_rule', deps = [':dep_rule'])",
        ],
    );
    let info = my_info(&mut t, "//test:my_rule");
    assert_eq!(info_field(&info, "foo", |v| v.unpack_bool()), Some(true));
    assert_eq!(info_field(&info, "bar", |v| v.unpack_bool()), Some(false));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2022 StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersInOperatorInvalidKey
#[test]
fn test_declared_providers_in_operator_invalid_key() {
    let mut t = set_up();
    t.scratch.file(
        "test/foo.bzl",
        &[
            "foo_provider = provider()",
            "bar_provider = provider()",
            "def _inner_impl(ctx):",
            "    foo = foo_provider()",
            "    return [foo]",
            "inner_rule = rule(",
            "    implementation = _inner_impl,",
            ")",
            "def _outer_impl(ctx):",
            "    dep = ctx.attr.deps[0]",
            "    'foo_provider' in dep  # Should throw an error here",
            "outer_rule = rule(",
            "    implementation = _outer_impl,",
            "    attrs = {",
            "       'deps': attr.label_list(),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':foo.bzl', 'inner_rule', 'outer_rule')",
            "inner_rule(name = 'dep_rule')",
            "outer_rule(name = 'my_rule', deps = [':dep_rule'])",
        ],
    );
    let expected = assert_fail_fast(&mut t, "//test:my_rule");
    assert!(
        expected.contains(
            "Type Target only supports querying by object constructors, got string instead"
        ),
        "{expected}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2062 StarlarkRuleImplementationFunctionsTest.testReturnNonExportedProvider
#[test]
fn test_return_non_exported_provider() {
    let mut t = set_up();
    t.scratch.file(
        "test/my_rule.bzl",
        &[
            "def _rule_impl(ctx):",
            "    foo_provider = provider()",
            "    foo = foo_provider()",
            "    return [foo]",
            "my_rule = rule(",
            "    implementation = _rule_impl,",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':my_rule.bzl', 'my_rule')",
            "my_rule(name = 'my_rule')",
        ],
    );
    let expected = assert_fail_fast(&mut t, "//test:my_rule");
    assert!(
        expected
            .contains("rule implementation function returned an instance of an unnamed provider"),
        "{expected}"
    );
    let defined_at = t.ws("Provider defined at /workspace/test/my_rule.bzl:2:28");
    assert!(expected.contains(&defined_at), "{expected}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2091 StarlarkRuleImplementationFunctionsTest.testFilesForFileConfiguredTarget
#[test]
fn test_files_for_file_configured_target() {
    let mut t = set_up();
    let files = t.with_rule_context_eval("//foo:bar", |ev| {
        ev.exec(&["files = ruleContext.attr.srcs[0].files.to_list()"])
            .unwrap();
        artifact_list(ev, "files")
    });
    assert_eq!(base_artifact_names(files.iter()).join(" "), "libjl.jar");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2099 StarlarkRuleImplementationFunctionsTest.testCtxStructFieldsCustomErrorMessages
#[test]
fn test_ctx_struct_fields_custom_error_messages() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        ev.check_eval_error_contains("No attribute 'foo' in attr.", &["ruleContext.attr.foo"]);
        ev.check_eval_error_contains(
            "No attribute 'foo' in outputs.",
            &["ruleContext.outputs.foo"],
        );
        ev.check_eval_error_contains("No attribute 'foo' in files.", &["ruleContext.files.foo"]);
        ev.check_eval_error_contains("No attribute 'foo' in file.", &["ruleContext.file.foo"]);
        ev.check_eval_error_contains(
            "No attribute 'foo' in executable.",
            &["ruleContext.executable.foo"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2109 StarlarkRuleImplementationFunctionsTest.testBinDirPath
#[test]
fn test_bin_dir_path() {
    let mut t = set_up();
    let result = t.with_rule_context_eval("//foo:bar", |ev| {
        eval_string(ev, "ruleContext.bin_dir.path")
    });
    // ctx.getConfiguration(): the target configuration of the rule context.
    let expected = t
        .get_target_configuration()
        .get_bin_fragment(&blaze_cmdline::repository_name::MAIN)
        .get_path_string()
        .to_string();
    assert_eq!(result, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2118 StarlarkRuleImplementationFunctionsTest.testEmptyLabelListTypeAttrInCtx
#[test]
fn test_empty_label_list_type_attr_in_ctx() {
    let mut t = set_up();
    let result = t.with_rule_context_eval("//foo:baz", |ev| {
        ev.eval(&["ruleContext.attr.srcs"]).unwrap().to_repr()
    });
    // StarlarkList.empty()
    assert_eq!(result, "[]");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2125 StarlarkRuleImplementationFunctionsTest.testDefinedMakeVariable
#[test]
fn test_defined_make_variable() {
    let mut t = set_up();
    t.use_configuration(&["--define=FOO=bar"]);
    let foo = t.with_rule_context_eval("//foo:baz", |ev| eval_string(ev, "ruleContext.var['FOO']"));
    assert_eq!(foo, "bar");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2133 StarlarkRuleImplementationFunctionsTest.testCodeCoverageConfigurationAccess
#[test]
fn test_code_coverage_configuration_access() {
    let mut t = set_up();
    let coverage = t.with_rule_context_eval("//foo:baz", |ev| {
        ev.eval(&["ruleContext.configuration.coverage_enabled"])
            .unwrap()
            .unpack_bool()
            .expect("ClassCastException: Boolean")
    });
    // ctx.getRuleContext().getConfiguration().isCodeCoverageEnabled()
    let config = t.get_target_configuration();
    let enabled = config
        .get_options()
        .get::<blaze_optdefs::fragment::core_options::CoreOptions>()
        .expect("CoreOptions")
        .collect_code_coverage;
    assert_eq!(enabled, coverage);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2186 StarlarkRuleImplementationFunctionsTest.testNoStackTraceOnInterrupt
#[test]
fn test_no_stack_trace_on_interrupt() {
    let mut t = set_up();
    let error = t.with_rule_context_eval("//foo:foo", |ev| {
        define_test_methods(ev);
        ev.eval(&["throw2()"])
            .expect_err("expected an InterruptedException")
    });
    // assertThrows(InterruptedException.class, ...): the Blaze form is EvalErrorKind::Cancelled.
    assert_eq!(
        error.kind,
        blaze_starlark::error::EvalErrorKind::Cancelled,
        "{error}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2192 StarlarkRuleImplementationFunctionsTest.testGlobInImplicitOutputs
#[test]
fn test_glob_in_implicit_outputs() {
    let mut t = set_up();
    t.scratch.file(
        "test/glob.bzl",
        &[
            "def _impl(ctx):",
            "  ctx.actions.do_nothing(",
            "    inputs = [],",
            "  )",
            "def _foo():",
            "  return native.glob(['*'])",
            "glob_rule = rule(",
            "  implementation = _impl,",
            "  outputs = _foo,",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:glob.bzl', 'glob_rule')",
            "glob_rule(name = 'my_glob',",
            "  srcs = ['foo.bar', 'other_foo.bar'])",
        ],
    );
    t.remove_fail_fast_handler();
    let _ = t.get_configured_target("//test:my_glob");
    t.assert_contains_event(
        "glob() can only be used while evaluating a BUILD file or a legacy macro",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2220 StarlarkRuleImplementationFunctionsTest.testRuleFromBzlFile
#[test]
fn test_rule_from_bzl_file() {
    let mut t = set_up();
    t.scratch.file(
        "test/rule.bzl",
        &[
            "def _impl(ctx): return",
            "foo = rule(implementation = _impl)",
        ],
    );
    t.scratch.file(
        "test/ext.bzl",
        &["load('//test:rule.bzl', 'foo')", "a = 1", "foo(name = 'x')"],
    );
    t.scratch
        .file("test/BUILD", &["load('//test:ext.bzl', 'a')"]);
    t.remove_fail_fast_handler();
    let _ = t.get_configured_target("//test:x");
    t.assert_contains_event(
        "a rule can only be instantiated while evaluating a BUILD file or a legacy or symbolic macro",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2243 StarlarkRuleImplementationFunctionsTest.testImplicitOutputsFromGlob
#[test]
fn test_implicit_outputs_from_glob() {
    let mut t = set_up();
    t.scratch.file(
        "test/glob.bzl",
        &[
            "def _impl(ctx):",
            "  outs = ctx.outputs",
            "  for i in ctx.attr.srcs:",
            "    o = getattr(outs, 'foo_' + i.label.name)",
            "    ctx.actions.write(",
            "      output = o,",
            "      content = 'hoho')",
            "def _foo(srcs):",
            "  outs = {}",
            "  for i in srcs:",
            "    outs['foo_' + i.name] = i.name + '.out'",
            "  return outs",
            "glob_rule = rule(",
            "    attrs = {",
            "        'srcs': attr.label_list(allow_files = True),",
            "    },",
            "    outputs = _foo,",
            "    implementation = _impl,",
            ")",
        ],
    );
    t.scratch.file("test/a.bar", &["a"]);
    t.scratch.file("test/b.bar", &["b"]);
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:glob.bzl', 'glob_rule')",
            "glob_rule(name = 'my_glob', srcs = glob(['*.bar']))",
        ],
    );
    let ct = t
        .get_configured_target("//test:my_glob")
        .expect("assertThat(ct).isNotNull()");
    for name in ["a.bar.out", "b.bar.out"] {
        let artifact = t.get_bin_artifact(name, &ct);
        assert!(t.get_generating_action(&artifact).is_some(), "{name}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2284 StarlarkRuleImplementationFunctionsTest.testBuiltInFunctionAsRuleImplementation
#[test]
fn test_built_in_function_as_rule_implementation() {
    let mut t = set_up();
    // Using built-in functions as rule implementations shouldn't cause runtime errors
    t.scratch.file(
        "test/rule.bzl",
        &[
            "silly_rule = rule(",
            "    implementation = int,",
            "    attrs = {",
            "       \"srcs\": attr.label_list(allow_files=True),",
            "    }",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:rule.bzl', 'silly_rule')",
            "silly_rule(name = 'silly')",
        ],
    );
    let error = assert_fail_fast(&mut t, "//test:silly");
    assert!(
        error.contains(
            "in call to rule(), parameter 'implementation' got value of type 'builtin_function_or_method', want 'function'"
        ),
        "{error}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2311 StarlarkRuleImplementationFunctionsTest.testArgsScalarAdd
#[test]
fn test_args_scalar_add() {
    let mut t = set_up();
    let arguments = spawn_action_arguments(
        &mut t,
        &[
            "args = ruleContext.actions.args()",
            "args.add('--foo')",
            "args.add('-')",
            "args.add('foo', format='format%s')",
            "args.add('-')",
            "args.add('--foo', 'val')",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = [args],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ],
    );
    // containsExactly(...).inOrder()
    assert_eq!(
        arguments,
        ["foo/t.exe", "--foo", "-", "formatfoo", "-", "--foo", "val",]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2338 StarlarkRuleImplementationFunctionsTest.testArgsScalarAddThrowsWithVectorArg
#[test]
fn test_args_scalar_add_throws_with_vector_arg() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "Args.add() doesn't accept vectorized arguments",
        &[
            "args = ruleContext.actions.args()",
            "args.add([1, 2])",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = [args],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2354 StarlarkRuleImplementationFunctionsTest.testArgsAddAll
#[test]
fn test_args_add_all() {
    let mut t = set_up();
    let arguments = spawn_action_arguments(
        &mut t,
        &[
            "args = ruleContext.actions.args()",
            "args.add_all([1, 2])",
            "args.add('-')",
            "args.add_all('--foo', [1, 2])",
            "args.add('-')",
            "args.add_all([1, 2], before_each='-before')",
            "args.add('-')",
            "args.add_all([1, 2], format_each='format/%s')",
            "args.add('-')",
            "args.add_all(ruleContext.files.srcs)",
            "args.add('-')",
            "args.add_all(ruleContext.files.srcs, format_each='format/%s')",
            "args.add('-')",
            "args.add_all([1, 2], terminate_with='--terminator')",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = [args],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ],
    );
    // containsExactly(...).inOrder()
    assert_eq!(
        arguments,
        [
            "foo/t.exe",
            "1",
            "2",
            "-",
            "--foo",
            "1",
            "2",
            "-",
            "-before",
            "1",
            "-before",
            "2",
            "-",
            "format/1",
            "format/2",
            "-",
            "foo/a.txt",
            "foo/b.img",
            "-",
            "format/foo/a.txt",
            "format/foo/b.img",
            "-",
            "1",
            "2",
            "--terminator",
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2414 StarlarkRuleImplementationFunctionsTest.testArgsAddAllWithMapEach
#[test]
fn test_args_add_all_with_map_each() {
    let mut t = set_up();
    let arguments = spawn_action_arguments(
        &mut t,
        &[
            "def add_one(val): return str(val + 1)",
            "def expand_to_many(val): return ['hey', 'hey']",
            "args = ruleContext.actions.args()",
            "args.add_all([1, 2], map_each=add_one)",
            "args.add('-')",
            "args.add_all([1, 2], map_each=expand_to_many)",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = [args],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ],
    );
    // containsExactly(...).inOrder()
    assert_eq!(
        arguments,
        ["foo/t.exe", "2", "3", "-", "hey", "hey", "hey", "hey",]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2441 StarlarkRuleImplementationFunctionsTest.testOmitIfEmpty
#[test]
fn test_omit_if_empty() {
    let mut t = set_up();
    let arguments = spawn_action_arguments(
        &mut t,
        &[
            "def add_one(val): return str(val + 1)",
            "def filter(val): return None",
            "args = ruleContext.actions.args()",
            "args.add_joined([], join_with=',')",
            "args.add('-')",
            "args.add_joined([], join_with=',', omit_if_empty=False)",
            "args.add('-')",
            "args.add_all('--foo', [])",
            "args.add('-')",
            "args.add_all('--foo', [], omit_if_empty=False)",
            "args.add('-')",
            "args.add_all('--foo', [1], map_each=filter, terminate_with='hello')",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = [args],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ],
    );
    // containsExactly(...).inOrder()
    assert_eq!(arguments, ["foo/t.exe", "-", "", "-", "-", "--foo", "-",]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2485 StarlarkRuleImplementationFunctionsTest.testUniquify
#[test]
fn test_uniquify() {
    let mut t = set_up();
    let arguments = spawn_action_arguments(
        &mut t,
        &[
            "def add_one(val): return str(val + 1)",
            "args = ruleContext.actions.args()",
            "args.add_all(['a', 'b', 'a'])",
            "args.add('-')",
            "args.add_all(['a', 'b', 'a', 'c', 'b'], uniquify=True)",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = [args],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ],
    );
    // containsExactly(...).inOrder()
    assert_eq!(arguments, ["foo/t.exe", "a", "b", "a", "-", "a", "b", "c",]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2511 StarlarkRuleImplementationFunctionsTest.testArgsAddJoined
#[test]
fn test_args_add_joined() {
    let mut t = set_up();
    let arguments = spawn_action_arguments(
        &mut t,
        &[
            "def add_one(val): return str(val + 1)",
            "args = ruleContext.actions.args()",
            "args.add_joined([1, 2], join_with=':')",
            "args.add('-')",
            "args.add_joined([1, 2], join_with=':', format_each='format/%s')",
            "args.add('-')",
            "args.add_joined([1, 2], join_with=':', format_each='format/%s', format_joined='--foo=%s')",
            "args.add('-')",
            "args.add_joined([1, 2], join_with=':', map_each=add_one)",
            "args.add('-')",
            "args.add_joined(ruleContext.files.srcs, join_with=':')",
            "args.add('-')",
            "args.add_joined(ruleContext.files.srcs, join_with=':', format_each='format/%s')",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = [args],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ],
    );
    // containsExactly(...).inOrder()
    assert_eq!(
        arguments,
        [
            "foo/t.exe",
            "1:2",
            "-",
            "format/1:format/2",
            "-",
            "--foo=format/1:format/2",
            "-",
            "2:3",
            "-",
            "foo/a.txt:foo/b.img",
            "-",
            "format/foo/a.txt:format/foo/b.img",
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2654 StarlarkRuleImplementationFunctionsTest.testArgsAddInvalidTypesForArgAndValues
#[test]
fn test_args_add_invalid_types_for_arg_and_values() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        ev.check_eval_error_contains(
            "expected value of type 'string' for arg name, got 'int'",
            &["args = ruleContext.actions.args()", "args.add(1, 'value')"],
        );
        ev.check_eval_error_contains(
            "expected value of type 'string' for arg name, got 'int'",
            &["args = ruleContext.actions.args()", "args.add_all(1, [1, 2])"],
        );
        ev.check_eval_error_contains(
            "expected value of type 'sequence or depset' for values, got 'int'",
            &["args = ruleContext.actions.args()", "args.add_all(1)"],
        );
        ev.check_eval_error_contains(
            "in call to add_all(), parameter 'values' got value of type 'int', want 'sequence or depset'",
            &["args = ruleContext.actions.args()", "args.add_all('--foo', 1)"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2676 StarlarkRuleImplementationFunctionsTest.testLazyArgIllegalFormatString
#[test]
fn test_lazy_arg_illegal_format_string() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "Invalid value for parameter \"format\": Expected string with a single \"%s\"",
        &[
            "args = ruleContext.actions.args()",
            "args.add('foo', format='illegal_format')",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = [args],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2692 StarlarkRuleImplementationFunctionsTest.testMapEachAcceptsBuiltinFunction
#[test]
fn test_map_each_accepts_builtin_function() {
    let mut t = set_up();
    // map_each accepts a non-Starlark built-in function such as str.
    t.with_rule_context_eval("//foo:foo", |ev| {
        ev.exec(&["ruleContext.actions.args().add_all(['foo'], map_each = str)"])
            .unwrap();
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2700 StarlarkRuleImplementationFunctionsTest.testLazyArgMapEachThrowsError
#[test]
fn test_lazy_arg_map_each_throws_error() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "args = ruleContext.actions.args()",
            "def bad_fn(val): 'hello'.nosuchmethod()",
            "args.add_all([1, 2], map_each=bad_fn)",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = [args],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ])
        .unwrap();
    });
    let action = only_spawn_action(&actions);
    let e = action
        .get_arguments()
        .expect_err("expected a CommandLineExpansionException");
    let message = e.to_string();
    assert!(
        message.contains("'string' value has no field or method 'nosuchmethod'"),
        "{message}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2724 StarlarkRuleImplementationFunctionsTest.testLazyArgMapEachReturnsNone
#[test]
fn test_lazy_arg_map_each_returns_none() {
    let mut t = set_up();
    let arguments = spawn_action_arguments(
        &mut t,
        &[
            "args = ruleContext.actions.args()",
            "def none_fn(val): return None if val == 'nokeep' else val",
            "args.add_all(['keep', 'nokeep'], map_each=none_fn)",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = [args],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ],
    );
    // containsExactly(...).inOrder()
    assert_eq!(arguments, ["foo/t.exe", "keep",]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2746 StarlarkRuleImplementationFunctionsTest.testLazyArgMapEachReturnsWrongType
#[test]
fn test_lazy_arg_map_each_returns_wrong_type() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "args = ruleContext.actions.args()",
            "def bad_fn(val): return 1",
            "args.add_all([1, 2], map_each=bad_fn)",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = [args],",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ])
        .unwrap();
    });
    let action = only_spawn_action(&actions);
    let e = action
        .get_arguments()
        .expect_err("expected a CommandLineExpansionException");
    let message = e.to_string();
    assert!(
        message.contains("Expected map_each to return string, None, or list of strings, found int"),
        "{message}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2771 StarlarkRuleImplementationFunctionsTest.createShellWithLazyArgs
#[test]
fn create_shell_with_lazy_args() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "args = ruleContext.actions.args()",
            "args.add('--foo')",
            "ruleContext.actions.run_shell(",
            "  inputs = ruleContext.files.srcs,",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = [args],",
            "  mnemonic = 'DummyMnemonic',",
            "  command = 'dummy_command',",
            "  progress_message = 'dummy_message',",
            "  use_default_shell_env = True)",
        ])
        .unwrap();
    });
    let args = only_spawn_action(&actions).get_arguments().unwrap();
    // We don't need to assert the entire arg list, just check that
    // the dummy empty string is inserted followed by '--foo'
    assert!(args[args.len() - 2].is_empty(), "{args:?}");
    assert_eq!(args.last().map(String::as_str), Some("--foo"));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2830 StarlarkRuleImplementationFunctionsTest.testArgsMainRepoLabel
#[test]
fn test_args_main_repo_label() {
    let mut t = set_up();
    let arguments = spawn_action_arguments(
        &mut t,
        &[
            "actions = ruleContext.actions",
            "a = []",
            "a.append(actions.args().add(Label('//bar')))",
            "a.append(actions.args().add('-flag', Label('//bar')))",
            "a.append(actions.args().add('-flag', Label('//bar'), format = '_%s_'))",
            "a.append(actions.args().add_all(['foo', Label('//bar')]))",
            "a.append(actions.args().add_all(depset([Label('//foo'), Label('//bar')])))",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = a,",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ],
    );
    // containsExactly(...).inOrder()
    assert_eq!(
        arguments,
        [
            "foo/t.exe",
            "//bar:bar",
            "-flag",
            "//bar:bar",
            "-flag",
            "_//bar:bar_",
            "foo",
            "//bar:bar",
            "//foo:foo",
            "//bar:bar",
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2868 StarlarkRuleImplementationFunctionsTest.testArgsCanonicalRepoLabel
#[test]
fn test_args_canonical_repo_label() {
    let mut t = set_up();
    let arguments = spawn_action_arguments(
        &mut t,
        &[
            "actions = ruleContext.actions",
            "a = []",
            "a.append(actions.args().add(Label('@@repo+//:foo')))",
            "a.append(actions.args().add('-flag', Label('@@repo+//:foo')))",
            "a.append(actions.args().add('-flag', Label('@@repo+//:foo'), format = '_%s_'))",
            "a.append(actions.args().add_all(['foo', Label('@@repo+//:foo')]))",
            "a.append(actions.args().add_all(depset([Label('@@other_repo+//:foo'), Label('@@repo+//:foo')])))",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = a,",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ],
    );
    // containsExactly(...).inOrder()
    assert_eq!(
        arguments,
        [
            "foo/t.exe",
            "@@repo+//:foo",
            "-flag",
            "@@repo+//:foo",
            "-flag",
            "_@@repo+//:foo_",
            "foo",
            "@@repo+//:foo",
            "@@other_repo+//:foo",
            "@@repo+//:foo",
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2907 StarlarkRuleImplementationFunctionsTest.testArgsApparentRepoLabel
#[test]
fn test_args_apparent_repo_label() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &["bazel_dep(name = 'foo', version = '1.0')"],
    );
    t.registry().add_module(
        &crate::testing::fake_registry::create_module_key("foo", "1.0"),
        &["module(name='foo', version='1.0')"],
    );
    t.invalidate_packages();
    let arguments = spawn_action_arguments(
        &mut t,
        &[
            "actions = ruleContext.actions",
            "a = []",
            "a.append(actions.args().add(Label('@@foo+//:foo')))",
            "a.append(actions.args().add('-flag', Label('@@foo+//:foo')))",
            "a.append(actions.args().add('-flag', Label('@@foo+//:foo'), format = '_%s_'))",
            "a.append(actions.args().add_all(['foo', Label('@@foo+//:foo')]))",
            "a.append(actions.args().add_all(depset([Label('@@repo+//:foo'), Label('@@foo+//:foo')])))",
            "ruleContext.actions.run(",
            "  inputs = depset(ruleContext.files.srcs),",
            "  outputs = ruleContext.files.srcs,",
            "  arguments = a,",
            "  executable = ruleContext.files.tools[0],",
            "  toolchain = None",
            ")",
        ],
    );
    assert_eq!(
        arguments,
        [
            "foo/t.exe",
            "@foo//:foo",
            "-flag",
            "@foo//:foo",
            "-flag",
            "_@foo//:foo_",
            "foo",
            "@foo//:foo",
            "@@repo+//:foo",
            "@foo//:foo",
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:2980 StarlarkRuleImplementationFunctionsTest.testConfigurationField_starlarkSplitTransitionProhibited
#[test]
fn test_configuration_field_starlark_split_transition_prohibited() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "tools/allowlists/function_transition_allowlist/BUILD",
        &[
            "package_group(",
            "    name = 'function_transition_allowlist',",
            "    packages = [",
            "        '//...',",
            "    ],",
            ")",
        ],
    );
    t.scratch.file(
        "test/rule.bzl",
        &[
            "def _foo_impl(ctx):",
            "  return []",
            "",
            "def _foo_transition_impl(settings):",
            "  return {'t1': {}, 't2': {}}",
            "foo_transition = transition(implementation=_foo_transition_impl, inputs=[], outputs=[])",
            "",
            "foo = rule(",
            "  implementation = _foo_impl,",
            "  attrs = {",
            "    '_attr': attr.label(",
            "        cfg = foo_transition,",
            "        default = configuration_field(fragment = \"coverage\", name = \"output_generator\"))})",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &["load('//test:rule.bzl', 'foo')", "foo(name='foo')"],
    );
    t.remove_fail_fast_handler();
    let _ = t.get_configured_target("//test:foo");
    t.assert_contains_event("late-bound attributes must not have a split configuration transition");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3023 StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidFragment
#[test]
fn test_configuration_field_invalid_fragment() {
    let mut t = set_up();
    t.scratch.file(
        "test/main_rule.bzl",
        &[
            "def _impl(ctx):",
            "  return []",
            "main_rule = rule(implementation = _impl,",
            "    attrs = { '_myattr': attr.label(",
            "        default = configuration_field(",
            "        fragment = 'notarealfragment', name = 'method_name')),",
            "    },",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:main_rule.bzl', 'main_rule')",
            "main_rule(name='main')",
        ],
    );
    let error = assert_fail_fast(&mut t, "//test:main");
    assert!(
        error.contains("invalid configuration fragment name 'notarealfragment'"),
        "{error}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3052 StarlarkRuleImplementationFunctionsTest.testConfigurationField_doesNotChangeFragmentAccess
#[test]
fn test_configuration_field_does_not_change_fragment_access() {
    let mut t = set_up();
    t.scratch.file(
        "test/main_rule.bzl",
        &[
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _impl(ctx):",
            "  return [MyInfo(platform = ctx.fragments.apple.single_arch_platform)]",
            "main_rule = rule(implementation = _impl,",
            "    attrs = { '_myattr': attr.label(",
            "        default = configuration_field(",
            "        fragment = 'apple', name = 'xcode_config_label')),",
            "    },",
            "    fragments = [],",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:main_rule.bzl', 'main_rule')",
            "main_rule(name='main')",
        ],
    );
    let error = assert_fail_fast(&mut t, "//test:main");
    assert!(
        error.contains("has to declare 'apple' as a required fragment"),
        "{error}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3082 StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidFieldName
#[test]
fn test_configuration_field_invalid_field_name() {
    let mut t = set_up();
    t.scratch.file(
        "test/main_rule.bzl",
        &[
            "def _impl(ctx):",
            "  return []",
            "main_rule = rule(implementation = _impl,",
            "    attrs = { '_myattr': attr.label(",
            "        default = configuration_field(",
            "        fragment = 'apple', name = 'notarealfield')),",
            "    },",
            "    fragments = ['apple'],",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:main_rule.bzl', 'main_rule')",
            "main_rule(name='main')",
        ],
    );
    let error = assert_fail_fast(&mut t, "//test:main");
    assert!(
        error.contains("invalid configuration field name 'notarealfield' on fragment 'apple'"),
        "{error}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3114 StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidVisibility
#[test]
fn test_configuration_field_invalid_visibility() {
    let mut t = set_up();
    // Verifies that configuration_field can only be used on 'private' attributes.
    t.scratch.file(
        "test/main_rule.bzl",
        &[
            "def _impl(ctx):",
            "  return []",
            "main_rule = rule(implementation = _impl,",
            "    attrs = { 'myattr': attr.label(",
            "        default = configuration_field(",
            "        fragment = 'apple', name = 'xcode_config_label')),",
            "    },",
            "    fragments = ['apple'],",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:main_rule.bzl', 'main_rule')",
            "main_rule(name='main')",
        ],
    );
    let error = assert_fail_fast(&mut t, "//test:main");
    assert!(error.contains("When an attribute value is a function, the attribute must be private (i.e. start with '_')"), "{error}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3147 StarlarkRuleImplementationFunctionsTest.testFilesToRunInActionsRun
#[test]
fn test_files_to_run_in_actions_run() {
    let mut t = set_up();
    t.scratch.file(
        "a/a.bzl",
        &[
            "def _impl(ctx):",
            "    f = ctx.actions.declare_file('output')",
            "    ctx.actions.run(",
            "        inputs = [],",
            "        outputs = [f],",
            "        executable = ctx.attr._tool[DefaultInfo].files_to_run,",
            "        toolchain = None",
            "    )",
            "    return [DefaultInfo(files=depset([f]))]",
            "r = rule(implementation=_impl, attrs = {'_tool': attr.label(default='//a:tool')})",
        ],
    );
    t.scratch.file(
        "a/BUILD",
        &[
            "load(':a.bzl', 'r')",
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "r(name='r')",
            "foo_binary(name='tool', srcs=['tool.sh'], data=['data'])",
        ],
    );
    let r = t
        .get_configured_target("//a:r")
        .expect("the configured target");
    let files = crate::testing::get_files_to_build(&r).to_list();
    assert_eq!(files.len(), 1, "getSingleton");
    let action = t
        .get_generating_action(&files[0])
        .expect("a generating action");
    let names = base_artifact_names(action.get_inputs().to_list().iter());
    assert!(names.iter().any(|n| n == "tool.runfiles"), "{names:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3179 StarlarkRuleImplementationFunctionsTest.testFilesToRunInActionsTools
#[test]
fn test_files_to_run_in_actions_tools() {
    let mut t = set_up();
    t.scratch.file(
        "a/a.bzl",
        &[
            "def _impl(ctx):",
            "    f = ctx.actions.declare_file('output')",
            "    ctx.actions.run(",
            "        inputs = [],",
            "        outputs = [f],",
            "        tools = [ctx.attr._tool[DefaultInfo].files_to_run],",
            "        executable = 'a/tool',",
            "        toolchain = None",
            "    )",
            "    return [DefaultInfo(files=depset([f]))]",
            "r = rule(implementation=_impl, attrs = {'_tool': attr.label(default='//a:tool')})",
        ],
    );
    t.scratch.file(
        "a/BUILD",
        &[
            "load(':a.bzl', 'r')",
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "r(name='r')",
            "foo_binary(name='tool', srcs=['tool.sh'], data=['data'])",
        ],
    );
    let r = t
        .get_configured_target("//a:r")
        .expect("the configured target");
    let files = crate::testing::get_files_to_build(&r).to_list();
    assert_eq!(files.len(), 1, "getSingleton");
    let action = t
        .get_generating_action(&files[0])
        .expect("a generating action");
    let names = base_artifact_names(action.get_inputs().to_list().iter());
    assert!(names.iter().any(|n| n == "tool.runfiles"), "{names:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3213 StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidAttributeType
#[test]
fn test_configuration_field_invalid_attribute_type() {
    let mut t = set_up();
    // Verifies that configuration_field can only be used on 'label' attributes.
    t.scratch.file(
        "test/main_rule.bzl",
        &[
            "def _impl(ctx):",
            "  return []",
            "main_rule = rule(implementation = _impl,",
            "    attrs = { '_myattr': attr.int(",
            "        default = configuration_field(",
            "        fragment = 'apple', name = 'xcode_config_label')),",
            "    },",
            "    fragments = ['apple'],",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:main_rule.bzl', 'main_rule')",
            "main_rule(name='main')",
        ],
    );
    let error = assert_fail_fast(&mut t, "//test:main");
    assert!(
        error.contains(
            "in call to int(), parameter 'default' got value of type 'LateBoundDefault', want 'int'"
        ),
        "{error}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3246 StarlarkRuleImplementationFunctionsTest.testStarlarkCustomCommandLineKeyComputation
#[test]
fn test_starlark_custom_command_line_key_computation() {
    let mut t = set_up();
    let command_lines = get_command_lines_empty_mapping(
        &mut t,
        &[
            &["args = ruleContext.actions.args()"],
            &["args = ruleContext.actions.args()", "args.add('foo')"],
            &[
                "args = ruleContext.actions.args()",
                "args.add('--foo', 'foo')",
            ],
            &[
                "args = ruleContext.actions.args()",
                "args.add('foo', format='--foo=%s')",
            ],
            &[
                "args = ruleContext.actions.args()",
                "args.add_all(['foo', 'bar'])",
            ],
            &[
                "args = ruleContext.actions.args()",
                "args.add_all('-foo', ['foo', 'bar'])",
            ],
            &[
                "args = ruleContext.actions.args()",
                "args.add_all(['foo', 'bar'], format_each='format%s')",
            ],
            &[
                "args = ruleContext.actions.args()",
                "args.add_all(['foo', 'bar'], before_each='-I')",
            ],
            &[
                "args = ruleContext.actions.args()",
                "args.add_all(['boing', 'boing', 'boing'])",
            ],
            &[
                "args = ruleContext.actions.args()",
                "args.add_all(['boing', 'boing', 'boing'], uniquify=True)",
            ],
            &[
                "args = ruleContext.actions.args()",
                "args.add_all(['foo', 'bar'], terminate_with='baz')",
            ],
            &[
                "args = ruleContext.actions.args()",
                "args.add_joined(['foo', 'bar'], join_with=',')",
            ],
            &[
                "args = ruleContext.actions.args()",
                "args.add_joined(['foo', 'bar'], join_with=',', format_joined='--foo=%s')",
            ],
            &[
                "args = ruleContext.actions.args()",
                "def _map_each(s): return s + '_mapped'",
                "args.add_all(['foo', 'bar'], map_each=_map_each)",
            ],
            &[
                "args = ruleContext.actions.args()",
                "values = depset(['a', 'b'])",
                "args.add_all(values)",
            ],
            &[
                "args = ruleContext.actions.args()",
                "def _map_each(s): return s + '_mapped'",
                "values = depset(['a', 'b'])",
                "args.add_all(values, map_each=_map_each)",
            ],
            &[
                "args = ruleContext.actions.args()",
                "def _map_each(s): return s + '_mapped_again'",
                "values = depset(['a', 'b'])",
                "args.add_all(values, map_each=_map_each)",
            ],
            &[
                "args = ruleContext.actions.args()",
                "def _bad_fn(s): return s.doesnotexist()",
                "values = depset(['a', 'b'])",
                "args.add_all(values, map_each=_bad_fn)",
            ],
        ],
    );
    let (command_line, command_lines) = command_lines.split_last().unwrap();

    // Ensure all these command lines have distinct keys
    let mut digests: std::collections::HashMap<String, &CommandLineRef> =
        std::collections::HashMap::new();
    for command_line in command_lines {
        let digest = get_digest(command_line);
        if let Some(previous) = digests.insert(digest.clone(), command_line) {
            panic!(
                "Found two command lines with identical digest {digest}: '{}' and '{}'",
                previous.arguments().unwrap().join(" "),
                command_line.arguments().unwrap().join(" ")
            );
        }
    }

    // Ensure errors are handled
    let result = try_get_digest(command_line, None, OutputPathsMode::OFF);
    assert!(
        matches!(
            result,
            Err(blaze_collect::command_line_item::MapFnError::CommandLineExpansion(_))
        ),
        "assertThrows(CommandLineExpansionException): {result:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3343 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_differentMapEach
#[test]
fn starlark_custom_command_line_key_computation_different_map_each() {
    let mut t = set_up();
    let command_lines = get_command_lines_empty_mapping(
        &mut t,
        &[
            &[
                "args = ruleContext.actions.args()",
                "def _fun1(arg): return 'val1'",
                "def _fun2(arg): return 'val2'",
                "args.add_all(['a'], map_each=_fun1)",
            ],
            &[
                "args = ruleContext.actions.args()",
                "def _fun1(arg): return 'val1'",
                "def _fun2(arg): return 'val2'",
                "args.add_all(['a'], map_each=_fun2)",
            ],
        ],
    );
    assert_ne!(get_digest(&command_lines[0]), get_digest(&command_lines[1]));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3363 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_differentArg
#[test]
fn starlark_custom_command_line_key_computation_different_arg() {
    let mut t = set_up();
    let command_lines = get_command_lines_empty_mapping(
        &mut t,
        &[
            &[
                "args = ruleContext.actions.args()",
                "def _fun(arg): return arg",
                "args.add_all(['a'], map_each=_fun)",
            ],
            &[
                "args = ruleContext.actions.args()",
                "def _fun(arg): return arg",
                "args.add_all(['b'], map_each=_fun)",
            ],
        ],
    );
    assert_ne!(get_digest(&command_lines[0]), get_digest(&command_lines[1]));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3381 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_equivalentMapEach_sameKey
#[test]
fn starlark_custom_command_line_key_computation_with_expander_equivalent_map_each_same_key() {
    let mut t = set_up();
    let command_lines = get_command_lines_empty_mapping(
        &mut t,
        &[
            &[
                "args = ruleContext.actions.args()",
                "directory = ruleContext.actions.declare_directory('dir')",
                "args.add_joined([directory], join_with=',', map_each=str, expand_directories=True)",
            ],
            &[
                "args = ruleContext.actions.args()",
                "directory = ruleContext.actions.declare_directory('dir')",
                "def mystr(file): return str(file)",
                "args.add_joined([directory], join_with=',', map_each=mystr, expand_directories=True)",
            ],
        ],
    );
    let input_metadata_provider = create_input_metadata_provider("foo/dir", &["file"]);
    assert_eq!(
        get_digest_with(&command_lines[0], &input_metadata_provider),
        get_digest_with(&command_lines[1], &input_metadata_provider)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3403 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_mapEachConstantForDir
#[test]
fn starlark_custom_command_line_key_computation_with_expander_map_each_constant_for_dir() {
    let mut t = set_up();
    let command_lines = get_command_lines_empty_mapping(
        &mut t,
        &[
            &[
                "args = ruleContext.actions.args()",
                "directory = ruleContext.actions.declare_directory('dir')",
                "def _constant_for_dir(f): return 'constant' if f.path.endswith('dir') else 'value1'",
                "args.add_all([directory], map_each=_constant_for_dir, expand_directories=True)",
            ],
            &[
                "args = ruleContext.actions.args()",
                "directory = ruleContext.actions.declare_directory('dir')",
                "def _constant_for_dir(f): return 'constant' if f.path.endswith('dir') else 'value2'",
                "args.add_all([directory], map_each=_constant_for_dir, expand_directories=True)",
            ],
        ],
    );
    let input_metadata_provider = create_input_metadata_provider("foo/dir", &["file"]);
    assert_ne!(
        get_digest_with(&command_lines[0], &input_metadata_provider),
        get_digest_with(&command_lines[1], &input_metadata_provider)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3426 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_constantForDirWithNestedSet
#[test]
fn starlark_custom_command_line_key_computation_with_expander_constant_for_dir_with_nested_set() {
    let mut t = set_up();
    let command_lines = get_command_lines_empty_mapping(
        &mut t,
        &[
            &[
                "args = ruleContext.actions.args()",
                "dir = ruleContext.actions.declare_directory('dir')",
                "def _constant_for_dir(f): return 'constant' if f.path.endswith('dir') else 'value1'",
                "args.add_all(depset([dir]), map_each=_constant_for_dir, expand_directories=True)",
            ],
            &[
                "args = ruleContext.actions.args()",
                "dir = ruleContext.actions.declare_directory('dir')",
                "def _constant_for_dir(f): return 'constant' if f.path.endswith('dir') else 'value2'",
                "args.add_all(depset([dir]), map_each=_constant_for_dir, expand_directories=True)",
            ],
        ],
    );
    let input_metadata_provider = create_input_metadata_provider("foo/dir", &["file"]);
    assert_ne!(
        get_digest_with(&command_lines[0], &input_metadata_provider),
        get_digest_with(&command_lines[1], &input_metadata_provider)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3449 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_mapEachFailsForDir
#[test]
fn starlark_custom_command_line_key_computation_with_expander_map_each_fails_for_dir() {
    let mut t = set_up();
    let command_lines = get_command_lines_empty_mapping(
        &mut t,
        &[
            &[
                "args = ruleContext.actions.args()",
                "directory = ruleContext.actions.declare_directory('dir')",
                "ruleContext.actions.run_shell(outputs=[directory], command='')",
                "def _fail_for_dir(file):",
                "   if file.path.endswith('dir'): fail('hello')",
                "   return 'value1'",
                "args.add_all([directory], map_each=_fail_for_dir, expand_directories=True)",
            ],
            &[
                "args = ruleContext.actions.args()",
                "ruleContext.actions.run_shell(outputs=[directory], command='')",
                "directory = ruleContext.actions.declare_directory('dir')",
                "def _fail_for_dir(file):",
                "   if file.path.endswith('dir'): fail('hello')",
                "   return 'value2'",
                "args.add_all([directory], map_each=_fail_for_dir, expand_directories=True)",
            ],
        ],
    );
    let input_metadata_provider = create_input_metadata_provider("foo/dir", &["file"]);
    assert_ne!(
        get_digest_with(&command_lines[0], &input_metadata_provider),
        get_digest_with(&command_lines[1], &input_metadata_provider)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3478 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_differentExpansion
#[test]
fn starlark_custom_command_line_key_computation_with_expander_different_expansion() {
    let mut t = set_up();
    let command_lines = get_command_lines_empty_mapping(
        &mut t,
        &[&[
            "args = ruleContext.actions.args()",
            "directory = ruleContext.actions.declare_directory('dir')",
            "ruleContext.actions.run_shell(outputs=[directory], command='')",
            "def _get_path(file): return file.path",
            "args.add_all([directory], map_each=_get_path, expand_directories=True)",
        ]],
    );
    let input_metadata_provider1 = create_input_metadata_provider("foo/dir", &["file1"]);
    let input_metadata_provider2 = create_input_metadata_provider("foo/dir", &["file2"]);
    assert_ne!(
        get_digest_with(&command_lines[0], &input_metadata_provider1),
        get_digest_with(&command_lines[0], &input_metadata_provider2)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3496 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_differentExpansionNoMapEach
#[test]
fn starlark_custom_command_line_key_computation_with_expander_different_expansion_no_map_each() {
    let mut t = set_up();
    let command_lines = get_command_lines_empty_mapping(
        &mut t,
        &[&[
            "args = ruleContext.actions.args()",
            "directory = ruleContext.actions.declare_directory('dir')",
            "args.add_all([directory])",
        ]],
    );
    let input_metadata_provider1 = create_input_metadata_provider("foo/dir", &["file1"]);
    let input_metadata_provider2 = create_input_metadata_provider("foo/dir", &["file2"]);
    assert_ne!(
        get_digest_with(&command_lines[0], &input_metadata_provider1),
        get_digest_with(&command_lines[0], &input_metadata_provider2)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3512 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_extraFileInExpansionNoMapEach
#[test]
fn starlark_custom_command_line_key_computation_with_expander_extra_file_in_expansion_no_map_each()
{
    let mut t = set_up();
    let command_lines = get_command_lines_empty_mapping(
        &mut t,
        &[&[
            "args = ruleContext.actions.args()",
            "directory = ruleContext.actions.declare_directory('dir')",
            "args.add_all([directory])",
        ]],
    );
    let input_metadata_provider1 = create_input_metadata_provider("foo/dir", &["file1"]);
    let input_metadata_provider2 = create_input_metadata_provider("foo/dir", &["file1", "file2"]);
    assert_ne!(
        get_digest_with(&command_lines[0], &input_metadata_provider1),
        get_digest_with(&command_lines[0], &input_metadata_provider2)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3527 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_constantForDirAddJoined
#[test]
fn starlark_custom_command_line_key_computation_with_expander_constant_for_dir_add_joined() {
    let mut t = set_up();
    let command_lines = get_command_lines_empty_mapping(
        &mut t,
        &[
            &[
                "args = ruleContext.actions.args()",
                "directory = ruleContext.actions.declare_directory('dir')",
                "def _constant_for_dir(f): return 'constant' if f.path.endswith('dir') else 'value1'",
                "args.add_joined([directory], join_with=',', map_each=_constant_for_dir, expand_directories=True)",
            ],
            &[
                "args = ruleContext.actions.args()",
                "directory = ruleContext.actions.declare_directory('dir')",
                "def _constant_for_dir(f): return 'constant' if f.path.endswith('dir') else 'value2'",
                "args.add_joined([directory], join_with=',', map_each=_constant_for_dir, expand_directories=True)",
            ],
        ],
    );
    let input_metadata_provider = create_input_metadata_provider("foo/dir", &["file"]);
    assert_ne!(
        get_digest_with(&command_lines[0], &input_metadata_provider),
        get_digest_with(&command_lines[1], &input_metadata_provider)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3552 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_inconsequentialChangeToStarlarkSemantics
#[test]
fn starlark_custom_command_line_key_computation_inconsequential_change_to_starlark_semantics() {
    let mut t = set_up();
    let command_lines1 = get_command_lines_empty_mapping(
        &mut t,
        &[&[
            "args = ruleContext.actions.args()",
            "directory = ruleContext.actions.declare_directory('dir')",
            "def _path(f): return f.path",
            "args.add_all([directory], map_each=_path)",
        ]],
    );

    t.set_build_language_options(&["--incompatible_run_shell_command_string=false"]);
    // setBuildLanguageOptions reinitializes the thread -- set the ruleContext on the new one.
    let command_lines2 = get_command_lines_empty_mapping(
        &mut t,
        &[&[
            "args = ruleContext.actions.args()",
            "directory = ruleContext.actions.declare_directory('dir')",
            "def _path(f): return f.path",
            "args.add_all([directory], map_each=_path)",
        ]],
    );

    assert_eq!(
        get_digest(&command_lines1[0]),
        get_digest(&command_lines2[0])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3577 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_singleLabel_repoMappingChanges_relevant
#[test]
fn starlark_custom_command_line_key_computation_single_label_repo_mapping_changes_relevant() {
    let mut t = set_up();
    use blaze_cmdline::repository_name::RepositoryName;
    let main_repo_mapping1 = blaze_cmdline::RepositoryMapping::create(
        [(
            "apparent1",
            RepositoryName::create_unvalidated("canonical+"),
        )],
        blaze_cmdline::repository_name::MAIN.clone(),
    );
    let main_repo_mapping2 = blaze_cmdline::RepositoryMapping::create(
        [(
            "apparent2",
            RepositoryName::create_unvalidated("canonical+"),
        )],
        blaze_cmdline::repository_name::MAIN.clone(),
    );
    let command_lines = get_command_lines(
        &mut t,
        "//foo:foo",
        &[
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add(Label(\"@@canonical+//foo:bar\"))",
                ],
                main_repo_mapping1,
            ),
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add(Label(\"@@canonical+//foo:bar\"))",
                ],
                main_repo_mapping2,
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    assert_ne!(
        command_line1.arguments().unwrap(),
        command_line2.arguments().unwrap()
    );
    assert_ne!(get_digest(command_line1), get_digest(command_line2));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3603 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_singleLabel_repoMappingChanges_notRelevant
#[test]
fn starlark_custom_command_line_key_computation_single_label_repo_mapping_changes_not_relevant() {
    let mut t = set_up();
    use blaze_cmdline::repository_name::RepositoryName;
    let main_repo_mapping1 = blaze_cmdline::RepositoryMapping::create(
        [
            ("apparent", RepositoryName::create_unvalidated("canonical+")),
            (
                "other_repo1",
                RepositoryName::create_unvalidated("other_repo+"),
            ),
        ],
        blaze_cmdline::repository_name::MAIN.clone(),
    );
    let main_repo_mapping2 = blaze_cmdline::RepositoryMapping::create(
        [
            ("apparent", RepositoryName::create_unvalidated("canonical+")),
            (
                "other_repo2",
                RepositoryName::create_unvalidated("other_repo+"),
            ),
        ],
        blaze_cmdline::repository_name::MAIN.clone(),
    );
    let command_lines = get_command_lines(
        &mut t,
        "//foo:foo",
        &[
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add(Label(\"@@canonical+//foo:bar\"))",
                ],
                main_repo_mapping1,
            ),
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add(Label(\"@@canonical+//foo:bar\"))",
                ],
                main_repo_mapping2,
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    // containsExactlyElementsIn(...).inOrder()
    assert_eq!(
        command_line1.arguments().unwrap(),
        command_line2.arguments().unwrap()
    );
    assert_eq!(get_digest(command_line1), get_digest(command_line2));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3634 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_listOfLabels_repoMappingChanges_relevant
#[test]
fn starlark_custom_command_line_key_computation_list_of_labels_repo_mapping_changes_relevant() {
    let mut t = set_up();
    use blaze_cmdline::repository_name::RepositoryName;
    let main_repo_mapping1 = blaze_cmdline::RepositoryMapping::create(
        [(
            "apparent1",
            RepositoryName::create_unvalidated("canonical+"),
        )],
        blaze_cmdline::repository_name::MAIN.clone(),
    );
    let main_repo_mapping2 = blaze_cmdline::RepositoryMapping::create(
        [(
            "apparent2",
            RepositoryName::create_unvalidated("canonical+"),
        )],
        blaze_cmdline::repository_name::MAIN.clone(),
    );
    let command_lines = get_command_lines(
        &mut t,
        "//foo:foo",
        &[
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add_all([Label(\"@@canonical+//foo:bar\"), Label(\"@@canonical+//foo:baz\")])",
                ],
                main_repo_mapping1,
            ),
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add_all([Label(\"@@canonical+//foo:bar\"), Label(\"@@canonical+//foo:baz\")])",
                ],
                main_repo_mapping2,
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    assert_ne!(
        command_line1.arguments().unwrap(),
        command_line2.arguments().unwrap()
    );
    assert_ne!(get_digest(command_line1), get_digest(command_line2));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3660 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_listOfLabels_repoMappingChanges_notRelevant
#[test]
fn starlark_custom_command_line_key_computation_list_of_labels_repo_mapping_changes_not_relevant() {
    let mut t = set_up();
    use blaze_cmdline::repository_name::RepositoryName;
    let main_repo_mapping1 = blaze_cmdline::RepositoryMapping::create(
        [
            ("apparent", RepositoryName::create_unvalidated("canonical+")),
            (
                "other_repo1",
                RepositoryName::create_unvalidated("other_repo+"),
            ),
        ],
        blaze_cmdline::repository_name::MAIN.clone(),
    );
    let main_repo_mapping2 = blaze_cmdline::RepositoryMapping::create(
        [
            ("apparent", RepositoryName::create_unvalidated("canonical+")),
            (
                "other_repo2",
                RepositoryName::create_unvalidated("other_repo+"),
            ),
        ],
        blaze_cmdline::repository_name::MAIN.clone(),
    );
    let command_lines = get_command_lines(
        &mut t,
        "//foo:foo",
        &[
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add_all([Label(\"@@canonical+//foo:bar\"), Label(\"@@canonical+//foo:baz\")])",
                ],
                main_repo_mapping1,
            ),
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add_all([Label(\"@@canonical+//foo:bar\"), Label(\"@@canonical+//foo:baz\")])",
                ],
                main_repo_mapping2,
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    // containsExactlyElementsIn(...).inOrder()
    assert_eq!(
        command_line1.arguments().unwrap(),
        command_line2.arguments().unwrap()
    );
    assert_eq!(get_digest(command_line1), get_digest(command_line2));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3696 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_nestedSetOfLabels_repoMappingChanges_relevant
#[test]
fn starlark_custom_command_line_key_computation_nested_set_of_labels_repo_mapping_changes_relevant()
{
    let mut t = set_up();
    use blaze_cmdline::repository_name::RepositoryName;
    let main_repo_mapping1 = blaze_cmdline::RepositoryMapping::create(
        [(
            "apparent1",
            RepositoryName::create_unvalidated("canonical+"),
        )],
        blaze_cmdline::repository_name::MAIN.clone(),
    );
    let main_repo_mapping2 = blaze_cmdline::RepositoryMapping::create(
        [(
            "apparent2",
            RepositoryName::create_unvalidated("canonical+"),
        )],
        blaze_cmdline::repository_name::MAIN.clone(),
    );
    let command_lines = get_command_lines(
        &mut t,
        "//foo:foo",
        &[
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add_all(depset([Label(\"@@canonical+//foo:bar\"), Label(\"@@canonical+//foo:baz\")]))",
                ],
                main_repo_mapping1,
            ),
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add_all(depset([Label(\"@@canonical+//foo:bar\"), Label(\"@@canonical+//foo:baz\")]))",
                ],
                main_repo_mapping2,
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    assert_ne!(
        command_line1.arguments().unwrap(),
        command_line2.arguments().unwrap()
    );
    assert_ne!(get_digest(command_line1), get_digest(command_line2));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3722 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_labelVsString
#[test]
fn starlark_custom_command_line_key_computation_label_vs_string() {
    let mut t = set_up();
    use blaze_cmdline::repository_name::RepositoryName;
    let main_repo_mapping = blaze_cmdline::RepositoryMapping::create(
        [("apparent", RepositoryName::create_unvalidated("canonical+"))],
        blaze_cmdline::repository_name::MAIN.clone(),
    );
    let command_lines = get_command_lines(
        &mut t,
        "//foo:foo",
        &[
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add(Label(\"@@canonical+//foo:bar\"))",
                    "args.add(str(Label(\"@@canonical+//foo:bar\")))",
                ],
                main_repo_mapping.clone(),
            ),
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add(Label(\"@@canonical+//foo:bar\"))",
                    "args.add(Label(\"@@canonical+//foo:bar\"))",
                ],
                main_repo_mapping,
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    assert_ne!(
        get_arguments(command_line1, &NOOP),
        get_arguments(command_line2, &NOOP)
    );
    assert_ne!(get_digest(command_line1), get_digest(command_line2));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3752 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_labelDepsetVsMixedList
#[test]
fn starlark_custom_command_line_key_computation_label_depset_vs_mixed_list() {
    let mut t = set_up();
    // Verify that a depset with elements of type Label and a list that starts with a Label and has
    // elements with identical string representation to those of the depset have different keys.
    use blaze_cmdline::repository_name::RepositoryName;
    let main_repo_mapping = blaze_cmdline::RepositoryMapping::create(
        [
            (
                "apparent1",
                RepositoryName::create_unvalidated("canonical1+"),
            ),
            (
                "apparent2",
                RepositoryName::create_unvalidated("canonical2+"),
            ),
        ],
        blaze_cmdline::repository_name::MAIN.clone(),
    );
    let command_lines = get_command_lines(
        &mut t,
        "//foo:foo",
        &[
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add_all(depset([Label(\"@@canonical1+//foo:bar\"), Label(\"@@canonical2+//foo:bar\")]))",
                ],
                main_repo_mapping.clone(),
            ),
            (
                &[
                    "args = ruleContext.actions.args()",
                    "args.add_all([Label(\"@@canonical1+//foo:bar\"), str(Label(\"@@canonical2+//foo:bar\"))])",
                ],
                main_repo_mapping,
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    assert_ne!(
        get_arguments(command_line1, &NOOP),
        get_arguments(command_line2, &NOOP)
    );
    assert_ne!(get_digest(command_line1), get_digest(command_line2));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3786 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAdd
#[test]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add() {
    let mut t = set_up();
    let command_lines = get_command_lines(
        &mut t,
        "//foo:foo",
        &[
            (
                &[
                    "file = ruleContext.actions.declare_file('file')",
                    "args = ruleContext.actions.args()",
                    "args.add(file)",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
            (
                &[
                    "file = ruleContext.actions.declare_file('file')",
                    "args = ruleContext.actions.args()",
                    "args.add(file.path)",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    assert_eq!(
        get_arguments(command_line1, &NOOP),
        get_arguments(command_line2, &NOOP)
    );
    assert_ne!(
        get_arguments(command_line1, &NonTrivialPathMapper),
        get_arguments(command_line2, &NonTrivialPathMapper)
    );
    assert_ne!(
        get_digest_mode(command_line1, OutputPathsMode::STRIP),
        get_digest_mode(command_line2, OutputPathsMode::STRIP)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3813 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddFormatted
#[test]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_formatted() {
    let mut t = set_up();
    let command_lines = get_command_lines(
        &mut t,
        "//foo:foo",
        &[
            (
                &[
                    "file = ruleContext.actions.declare_file('file')",
                    "args = ruleContext.actions.args()",
                    "args.add(file, format = '--%s')",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
            (
                &[
                    "file = ruleContext.actions.declare_file('file')",
                    "args = ruleContext.actions.args()",
                    "args.add(file.path, format = '--%s')",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    assert_eq!(
        get_arguments(command_line1, &NOOP),
        get_arguments(command_line2, &NOOP)
    );
    assert_ne!(
        get_arguments(command_line1, &NonTrivialPathMapper),
        get_arguments(command_line2, &NonTrivialPathMapper)
    );
    assert_ne!(
        get_digest_mode(command_line1, OutputPathsMode::STRIP),
        get_digest_mode(command_line2, OutputPathsMode::STRIP)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3841 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllList
#[test]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_all_list() {
    let mut t = set_up();
    let command_lines = get_command_lines(
        &mut t,
        "//foo:foo",
        &[
            (
                &[
                    "file = ruleContext.actions.declare_file('file')",
                    "args = ruleContext.actions.args()",
                    "args.add_all([file])",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
            (
                &[
                    "file = ruleContext.actions.declare_file('file')",
                    "args = ruleContext.actions.args()",
                    "args.add_all([file.path])",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    assert_eq!(
        get_arguments(command_line1, &NOOP),
        get_arguments(command_line2, &NOOP)
    );
    assert_ne!(
        get_arguments(command_line1, &NonTrivialPathMapper),
        get_arguments(command_line2, &NonTrivialPathMapper)
    );
    assert_ne!(
        get_digest_mode(command_line1, OutputPathsMode::STRIP),
        get_digest_mode(command_line2, OutputPathsMode::STRIP)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3869 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllDepset
#[test]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_all_depset() {
    let mut t = set_up();
    let command_lines = get_command_lines(
        &mut t,
        "//foo:foo",
        &[
            (
                &[
                    "file = ruleContext.actions.declare_file('file')",
                    "args = ruleContext.actions.args()",
                    "args.add_all(depset([file]))",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
            (
                &[
                    "file = ruleContext.actions.declare_file('file')",
                    "args = ruleContext.actions.args()",
                    "args.add_all(depset([file.path]))",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    assert_eq!(
        get_arguments(command_line1, &NOOP),
        get_arguments(command_line2, &NOOP)
    );
    assert_ne!(
        get_arguments(command_line1, &NonTrivialPathMapper),
        get_arguments(command_line2, &NonTrivialPathMapper)
    );
    assert_ne!(
        get_digest_mode(command_line1, OutputPathsMode::STRIP),
        get_digest_mode(command_line2, OutputPathsMode::STRIP)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3897 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllDepsetMapEach
#[test]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_all_depset_map_each()
{
    let mut t = set_up();
    let command_lines = get_command_lines(
        &mut t,
        "//foo:foo",
        &[
            (
                &[
                    "def _map_each(x):",
                    "  if type(x.obj) == \"File\":",
                    "    return x.obj.path",
                    "  return str(x.obj)",
                    "file = ruleContext.actions.declare_file('file')",
                    "args = ruleContext.actions.args()",
                    "args.add_all(depset([struct(obj = file.path)]), map_each=_map_each)",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
            (
                &[
                    "def _map_each(x):",
                    "  if type(x.obj) == \"File\":",
                    "    return x.obj.path",
                    "  return str(x.obj)",
                    "file = ruleContext.actions.declare_file('file')",
                    "args = ruleContext.actions.args()",
                    "args.add_all(depset([struct(obj = file)]), map_each=_map_each)",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    assert_eq!(
        get_arguments(command_line1, &NOOP),
        get_arguments(command_line2, &NOOP)
    );
    assert_eq!(get_digest(command_line1), get_digest(command_line2));

    assert_ne!(
        get_arguments(command_line1, &NonTrivialPathMapper),
        get_arguments(command_line2, &NonTrivialPathMapper)
    );
    assert_ne!(
        get_digest_mode(command_line1, OutputPathsMode::STRIP),
        get_digest_mode(command_line2, OutputPathsMode::STRIP)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3935 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllListMapEach
#[test]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_all_list_map_each() {
    let mut t = set_up();
    let command_lines = get_command_lines(
        &mut t,
        "//foo:foo",
        &[
            (
                &[
                    "def _map_each(x):",
                    "  if type(x.obj) == \"File\":",
                    "    return x.obj.path",
                    "  return str(x.obj)",
                    "file = ruleContext.actions.declare_file('file')",
                    "args = ruleContext.actions.args()",
                    "args.add_all(depset([struct(obj = file.path)]), map_each=_map_each)",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
            (
                &[
                    "def _map_each(x):",
                    "  if type(x.obj) == \"File\":",
                    "    return x.obj.path",
                    "  return str(x.obj)",
                    "file = ruleContext.actions.declare_file('file')",
                    "args = ruleContext.actions.args()",
                    "args.add_all(depset([struct(obj = file)]), map_each=_map_each)",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    assert_eq!(
        get_arguments(command_line1, &NOOP),
        get_arguments(command_line2, &NOOP)
    );
    assert_eq!(get_digest(command_line1), get_digest(command_line2));

    assert_ne!(
        get_arguments(command_line1, &NonTrivialPathMapper),
        get_arguments(command_line2, &NonTrivialPathMapper)
    );
    assert_ne!(
        get_digest_mode(command_line1, OutputPathsMode::STRIP),
        get_digest_mode(command_line2, OutputPathsMode::STRIP)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:3973 StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringMapEachWithUniquify
#[test]
fn starlark_custom_command_line_key_computation_artifact_vs_path_string_map_each_with_uniquify() {
    let mut t = set_up();
    let command_lines = get_command_lines(
        &mut t,
        "//foo:mixed_cfgs",
        &[
            (
                &[
                    "def _map_each(x):",
                    "  return x.field.root.path",
                    "args = ruleContext.actions.args()",
                    "d = depset([struct(field = f) for f in ruleContext.files.srcs + ruleContext.files.tools])",
                    "args.add_all(d, map_each = _map_each, uniquify = True)",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
            (
                &[
                    "def _map_each(x):",
                    "  return x.field",
                    "args = ruleContext.actions.args()",
                    "d = depset([struct(field = f.root.path) for f in ruleContext.files.srcs + ruleContext.files.tools])",
                    "args.add_all(d, map_each = _map_each, uniquify = True)",
                ],
                blaze_cmdline::repository_mapping::EMPTY.clone(),
            ),
        ],
    );
    let (command_line1, command_line2) = (&command_lines[0], &command_lines[1]);

    assert_eq!(
        get_arguments(command_line1, &NOOP),
        get_arguments(command_line2, &NOOP)
    );
    assert_eq!(get_digest(command_line1), get_digest(command_line2));

    let arguments1 = get_arguments(command_line1, &NonTrivialPathMapper);
    let arguments2 = get_arguments(command_line2, &NonTrivialPathMapper);
    assert_ne!(arguments1, arguments2);
    assert_ne!(arguments1.len(), arguments2.len());
    assert_ne!(
        get_digest_mode(command_line1, OutputPathsMode::STRIP),
        get_digest_mode(command_line2, OutputPathsMode::STRIP)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4082 StarlarkRuleImplementationFunctionsTest.testPrintArgs
#[test]
fn test_print_args() {
    let mut t = set_up();
    let printed = t.with_rule_context_eval("//foo:foo", |ev| {
        ev.exec(&[
            "args = ruleContext.actions.args()",
            "args.add_all(['--foo', '--bar'])",
        ])
        .unwrap();
        let args = ev.eval(&["args"]).unwrap();
        // new Printer().debugPrint(args, thread)
        blaze_starlark::printer::debug_print(args, ev.evaluator())
    });
    assert_eq!(printed, "--foo --bar");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4097 StarlarkRuleImplementationFunctionsTest.testDirectoryInArgs
#[test]
fn test_directory_in_args() {
    let mut t = set_up();
    let ((directory, ()), frozen) = t.with_rule_context_eval_frozen("//foo:foo", |ev| {
        ev.exec(&[
            "args = ruleContext.actions.args()",
            "directory = ruleContext.actions.declare_directory('dir')",
            "def _short_path(f): return f.short_path",
            "args.add_all([directory], map_each=_short_path)",
        ])
        .unwrap();
        let directory = blaze_actions::analysis::starlark::starlark_file::artifact_from_value(
            ev.eval(&["directory"]).unwrap(),
        )
        .expect("ClassCastException: Artifact");
        (directory, ())
    });
    let owner = frozen.get("args").expect("the Args value");
    let command_line = starlark::values::ValueLike::downcast_ref::<
        blaze_actions::analysis::starlark::args::FrozenMutableArgs,
    >(owner.value())
    .expect("ClassCastException: Args")
    .build(&owner, &mut || {
        blaze_cmdline::repository_mapping::EMPTY.clone()
    });

    // When asking for arguments without an artifact expander we just return the directory
    assert_contains_exactly(command_line.arguments().unwrap(), &["foo/dir"]);

    // Now ask for one with an expanded directory
    let input_metadata_provider = create_input_metadata_provider(
        &directory.get_root_relative_path_string(),
        &["file1", "file2"],
    );
    assert_contains_exactly(
        command_line
            .arguments_with(Some(&input_metadata_provider), &NOOP)
            .unwrap(),
        &["foo/dir/file1", "foo/dir/file2"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4120 StarlarkRuleImplementationFunctionsTest.testDirectoryInArgsExpandDirectories
#[test]
fn test_directory_in_args_expand_directories() {
    let mut t = set_up();
    let ((directory, ()), frozen) = t.with_rule_context_eval_frozen("//foo:foo", |ev| {
        ev.exec(&[
            "args = ruleContext.actions.args()",
            "directory = ruleContext.actions.declare_directory('dir')",
            "def _short_path(f): return f.short_path",
            "args.add_all([directory], map_each=_short_path, expand_directories=True)",
            "args.add_all([directory], map_each=_short_path, expand_directories=False)",
        ])
        .unwrap();
        let directory = blaze_actions::analysis::starlark::starlark_file::artifact_from_value(
            ev.eval(&["directory"]).unwrap(),
        )
        .expect("ClassCastException: Artifact");
        (directory, ())
    });
    let owner = frozen.get("args").expect("the Args value");
    let command_line = starlark::values::ValueLike::downcast_ref::<
        blaze_actions::analysis::starlark::args::FrozenMutableArgs,
    >(owner.value())
    .expect("ClassCastException: Args")
    .build(&owner, &mut || {
        blaze_cmdline::repository_mapping::EMPTY.clone()
    });
    let input_metadata_provider = create_input_metadata_provider(
        &directory.get_root_relative_path_string(),
        &["file1", "file2"],
    );
    assert_contains_exactly(
        command_line
            .arguments_with(Some(&input_metadata_provider), &NOOP)
            .unwrap(),
        &["foo/dir/file1", "foo/dir/file2", "foo/dir"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4141 StarlarkRuleImplementationFunctionsTest.testDirectoryInScalarArgsFails
#[test]
fn test_directory_in_scalar_args_fails() {
    let mut t = set_up();
    check_eval_error_contains(
        &mut t,
        "Cannot add directories to Args#add",
        &[
            "args = ruleContext.actions.args()",
            "directory = ruleContext.actions.declare_directory('dir')",
            "args.add(directory)",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4169 StarlarkRuleImplementationFunctionsTest.testDirectoryExpansionInArgs
#[test]
fn test_directory_expansion_in_args() {
    let mut t = set_up();
    let ((directory, ()), frozen) = t.with_rule_context_eval_frozen("//foo:foo", |ev| {
        ev.exec(&[
            "args = ruleContext.actions.args()",
            "directory = ruleContext.actions.declare_directory('dir')",
            "file3 = ruleContext.actions.declare_file('file3')",
            "def _expand_dirs(artifact, dir_expander):",
            "  return [f.short_path for f in dir_expander.expand(artifact)]",
            "args.add_all([directory, file3], map_each=_expand_dirs)",
        ])
        .unwrap();
        let directory = blaze_actions::analysis::starlark::starlark_file::artifact_from_value(
            ev.eval(&["directory"]).unwrap(),
        )
        .expect("ClassCastException: Artifact");
        (directory, ())
    });
    let owner = frozen.get("args").expect("the Args value");
    let command_line = starlark::values::ValueLike::downcast_ref::<
        blaze_actions::analysis::starlark::args::FrozenMutableArgs,
    >(owner.value())
    .expect("ClassCastException: Args")
    .build(&owner, &mut || {
        blaze_cmdline::repository_mapping::EMPTY.clone()
    });
    let input_metadata_provider = create_input_metadata_provider(
        &directory.get_root_relative_path_string(),
        &["file1", "file2"],
    );
    assert_contains_exactly(
        command_line
            .arguments_with(Some(&input_metadata_provider), &NOOP)
            .unwrap(),
        &["foo/dir/file1", "foo/dir/file2", "foo/file3"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4189 StarlarkRuleImplementationFunctionsTest.testCallDirectoryExpanderWithWrongType
#[test]
fn test_call_directory_expander_with_wrong_type() {
    let mut t = set_up();
    let error = t.with_rule_context_eval("//foo:foo", |ev| {
        ev.exec(&[
            "args = ruleContext.actions.args()",
            "f = ruleContext.actions.declare_file('file')",
            "def _expand_dirs(artifact, dir_expander):",
            "  return dir_expander.expand('oh no a string')",
            "args.add_all([f], map_each=_expand_dirs)",
        ])
        .unwrap();
        let args = ev.eval(&["args"]).unwrap();
        // args.build(() -> RepositoryMapping.EMPTY): the Args value is not frozen here, so it is
        // built by MutableArgs::build_unfrozen.
        let command_line = starlark::values::ValueLike::downcast_ref::<
            blaze_actions::analysis::starlark::args::MutableArgs,
        >(args)
        .expect("ClassCastException: Args")
        .build_unfrozen(
            ev.evaluator(),
            Some(blaze_cmdline::repository_mapping::EMPTY.clone()),
        );
        blaze_actions::actions::command_line::CommandLine::arguments(&*command_line).map(|_| ())
    });
    // assertThrows(CommandLineExpansionException.class, commandLine::arguments)
    assert!(error.is_err(), "{error:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4203 StarlarkRuleImplementationFunctionsTest.testDeclareSharedArtifactIsPrivateAPI
#[test]
fn test_declare_shared_artifact_is_private_api() {
    let mut t = set_up();
    t.scratch.file(
        "abc/rule.bzl",
        &[
            "def _impl(ctx):",
            " ctx.actions.declare_shareable_artifact('foo')",
            " return []",
            "",
            "r = rule(implementation = _impl)",
        ],
    );
    t.scratch.file(
        "abc/BUILD",
        &["load(':rule.bzl', 'r')", "", "r(name = 'foo')"],
    );
    let error = assert_fail_fast(&mut t, "//abc:foo");
    assert!(
        error.contains("file '//abc:rule.bzl' cannot use private API"),
        "{error}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4228 StarlarkRuleImplementationFunctionsTest.testDisablingRunfilesSymlinkChecksIsPrivateAPI
#[test]
fn test_disabling_runfiles_symlink_checks_is_private_api() {
    let mut t = set_up();
    t.scratch.file(
        "abc/rule.bzl",
        &[
            "def _impl(ctx):",
            " ctx.runfiles(skip_conflict_checking = True)",
            " return []",
            "",
            "r = rule(implementation = _impl)",
        ],
    );
    t.scratch.file(
        "abc/BUILD",
        &["load(':rule.bzl', 'r')", "", "r(name = 'foo')"],
    );
    let error = assert_fail_fast(&mut t, "//abc:foo");
    assert!(
        error.contains("file '//abc:rule.bzl' cannot use private API"),
        "{error}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4253 StarlarkRuleImplementationFunctionsTest.testDeclareSharedArtifact_differentFileRoot
#[test]
fn test_declare_shared_artifact_different_file_root() {
    let mut t = set_up();
    t.scratch.file(
        "test/rule.bzl",
        &[
            "RootProvider = provider(fields = ['root'])",
            "def _impl(ctx):",
            "  if not ctx.attr.dep:",
            "      return [RootProvider(root = ctx.configuration.bin_dir)]  # This is the child.",
            "  exec_config_root = ctx.attr.dep[RootProvider].root",
            "  a1 = ctx.actions.declare_shareable_artifact(ctx.label.name + '1.so')",
            "  ctx.actions.write(a1, '')",
            "  a2 = ctx.actions.declare_shareable_artifact(",
            "           ctx.label.name + '2.so',",
            "           exec_config_root",
            "       )",
            "  ctx.actions.write(a2, '')",
            "  return [DefaultInfo(files = depset([a1, a2]))]",
            "",
            "r = rule(",
            "    implementation = _impl,",
            "    attrs = {'dep': attr.label(cfg = 'exec')},",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':rule.bzl', 'r')",
            "r(name = 'foo', dep = ':exec_configured_child')",
            "r(name = 'exec_configured_child')",
        ],
    );
    let platform = crate::testing::analysis_mock::PLATFORM_LABEL;
    t.use_configuration(&[
        &format!("--platforms={platform}"),
        "--experimental_platform_in_output_dir",
        &format!("--experimental_override_name_platform_in_output_dir={platform}=k8"),
    ]);
    let target = t
        .get_configured_target("//test:foo")
        .expect("assertThat(target).isNotNull()");
    let files = crate::testing::get_files_to_build(&target).to_list();
    let named = |name: &str| {
        files
            .iter()
            .find(|a| a.get_filename() == name)
            .unwrap_or_else(|| panic!("{name}: assertThat(a).isNotNull()"))
            .clone()
    };
    // getRelativeOutputPath(): BlazeDirectories.getRelativeOutputPath(productName), which is
    // productName + "-out".
    let relative_output_path = format!("{}-out", crate::testing::analysis_mock::PRODUCT_NAME);
    let a1 = named("foo1.so");
    assert_eq!(
        a1.get_root().get_exec_path_string(),
        format!("{relative_output_path}/k8-fastbuild/bin")
    );
    let a2 = named("foo2.so");
    let pattern = format!("{relative_output_path}/[\\w\\-]+\\-exec/bin");
    let root = a2.get_root().get_exec_path_string();
    assert!(
        matches_java(&pattern, root),
        "{root} does not match {pattern}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleImplementationFunctionsTest.java:4313 StarlarkRuleImplementationFunctionsTest.testHashableProviders
#[test]
fn test_hashable_providers() {
    let mut t = set_up();
    let size = t.with_rule_context_eval("//foo:foo", |ev| {
        ev.exec(&["p = provider()"]).unwrap();
        // BzlLoadFunction.execAndExport with the test case's label (BazelEvaluationTestCase
        // DEFAULT_LABEL "//test:label"): the rule-context evaluation has no post-assignment
        // export hook, so `p` is exported here as the hook would.
        let p = ev.eval(&["p"]).unwrap();
        blaze_packages::starlark_defs::provider::StarlarkProvider::from_value(p)
            .expect("a StarlarkProvider")
            .export(
                blaze_cmdline::Label::parse_canonical_unchecked("//test:label"),
                "p",
            );
        let dict = ev
            .eval(&["{k: None for k in [DefaultInfo, p, DefaultInfo, p]}"])
            .unwrap();
        starlark::values::dict::DictRef::from_value(dict)
            .expect("ClassCastException: Dict")
            .len()
    });
    assert_eq!(size, 2);
}
