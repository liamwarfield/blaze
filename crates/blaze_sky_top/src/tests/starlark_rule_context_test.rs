//! Port of `src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java`
//! (tests of `StarlarkRuleContext`, the `ctx` of a Starlark rule), the tests that run on the
//! `BuildViewTestCase` fixture alone.
//!
//! PORT: the Java test class adds two `MockRule`s to its rule class provider (`fake_cc_library`
//! and `testing_rule_for_mandatory_providers`, `createRuleClassProvider`); Blaze's fixture has no
//! mock rules, so the tests that use them are ignored with that reason. The tests that evaluate
//! Starlark against a rule context (`createRuleContext` + `ev.eval`) are still the stubs in
//! blaze_analysis `starlark/java_tests.rs`.

use crate::testing::BuildViewTestCase;

/// `@Before defineStarlarkProviders` and `@Before setupMyInfoAndGenerateBuildFile`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:105 StarlarkRuleContextTest.defineStarlarkProviders
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:162 StarlarkRuleContextTest.setupMyInfoAndGenerateBuildFile
fn set_up() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
    t.scratch.file(
        "test/providers.bzl",
        &[
            "AInfo = provider()",
            "BInfo = provider()",
            "CInfo = provider()",
        ],
    );
    t.scratch
        .file("myinfo/myinfo.bzl", &["MyInfo = provider()"]);
    t.scratch.file("myinfo/BUILD", &[]);
    t.scratch.file(
        "foo/BUILD",
        &[
            r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")"#,
            r#"load("@rules_java//java:defs.bzl", "java_library", "java_import")"#,
            r#"package(features = ['-f1', 'f2', 'f3'])"#,
            r#"genrule(name = 'foo',"#,
            r#"  cmd = 'dummy_cmd',"#,
            r#"  srcs = ['a.txt', 'b.img'],"#,
            r#"  tools = ['t.exe'],"#,
            r#"  outs = ['c.txt'])"#,
            r#"genrule(name = 'foo2',"#,
            r#"  cmd = 'dummy_cmd',"#,
            r#"  outs = ['e.txt'])"#,
            r#"genrule(name = 'bar',"#,
            r#"  cmd = 'dummy_cmd',"#,
            r#"  srcs = [':jl', ':gl'],"#,
            r#"  outs = ['d.txt'])"#,
            r#"java_library(name = 'jl',"#,
            r#"  srcs = ['a.java'])"#,
            r#"java_import(name = 'asr',"#,
            r#"  jars = [ 'asr.jar' ],"#,
            r#"  srcjar = 'asr-src.jar',"#,
            r#")"#,
            r#"genrule(name = 'gl',"#,
            r#"  cmd = 'touch $(OUTS)',"#,
            r#"  srcs = ['a.go'],"#,
            r#"  outs = [ 'gl.a', 'gl.gcgox', ],"#,
            r#"  output_to_bindir = 1,"#,
            r#")"#,
            r#"cc_library(name = 'cc_with_features',"#,
            r#"           srcs = ['dummy.cc'],"#,
            r#"           features = ['f1', '-f3'],"#,
            r#")"#,
        ],
    );
    t
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:380 StarlarkRuleContextTest.testPackageBoundaryError_nativeRule
#[test]
#[ignore = "needs the test's MockRules (fake_cc_library, testing_rule_for_mandatory_providers) in the rule class provider"]
fn test_package_boundary_error_native_rule() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"fake_cc_library(name = 'cclib',"#,
            r#"  srcs = ['sub/my_sub_lib.h'])"#,
        ],
    );
    t.scratch.file(
        r#"test/sub/BUILD"#,
        &[r#"fake_cc_library(name = 'my_sub_lib', srcs = ['my_sub_lib.h'])"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target(r#"//test:cclib"#);
    t.assert_contains_event(&t.ws(r#"ERROR /workspace/test/BUILD:1:16: Label '//test:sub/my_sub_lib.h' is invalid because 'test/sub' is a subpackage; perhaps you meant to put the colon here: '//test/sub:my_sub_lib.h'?"#));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:397 StarlarkRuleContextTest.testPackageBoundaryError_starlarkRule
#[test]
fn test_package_boundary_error_starlark_rule() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load('//test:macros.bzl', 'starlark_rule')"#,
            r#"starlark_rule(name = 'skyrule',"#,
            r#"  srcs = ['sub/my_sub_lib.h'])"#,
        ],
    );
    t.scratch.file(
        r#"test/sub/BUILD"#,
        &[r#"cc_library(name = 'my_sub_lib', srcs = ['my_sub_lib.h'])"#],
    );
    t.scratch.file(
        r#"test/macros.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"starlark_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'srcs': attr.label_list(allow_files=True)"#,
            r#"  })"#,
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target(r#"//test:skyrule"#);
    t.assert_contains_event(&t.ws(r#"ERROR /workspace/test/BUILD:2:14: Label '//test:sub/my_sub_lib.h' is invalid because 'test/sub' is a subpackage; perhaps you meant to put the colon here: '//test/sub:my_sub_lib.h'?"#));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:427 StarlarkRuleContextTest.testPackageBoundaryError_starlarkMacro
#[test]
fn test_package_boundary_error_starlark_macro() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load('//test:macros.bzl', 'macro_starlark_rule')"#,
            r#"macro_starlark_rule(name = 'm_starlark',"#,
            r#"  srcs = ['sub/my_sub_lib.h'])"#,
        ],
    );
    t.scratch.file(
        r#"test/sub/BUILD"#,
        &[r#"cc_library(name = 'my_sub_lib', srcs = ['my_sub_lib.h'])"#],
    );
    t.scratch.file(
        r#"test/macros.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"starlark_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'srcs': attr.label_list(allow_files=True)"#,
            r#"  })"#,
            r#"def macro_starlark_rule(name, srcs=[]):"#,
            r#"  starlark_rule(name = name, srcs = srcs)"#,
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target(r#"//test:m_starlark"#);
    t.assert_contains_event(&t.ws(r#"ERROR /workspace/test/BUILD:2:20: Label '//test:sub/my_sub_lib.h' is invalid because 'test/sub' is a subpackage; perhaps you meant to put the colon here: '//test/sub:my_sub_lib.h'?"#));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:491 StarlarkRuleContextTest.testPackageBoundaryError_starlarkMacroWithErrorInBzlFile
#[test]
fn test_package_boundary_error_starlark_macro_with_error_in_bzl_file() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load('//test:macros.bzl', 'macro_starlark_rule')"#,
            r#"macro_starlark_rule(name = 'm_starlark')"#,
        ],
    );
    t.scratch.file(
        r#"test/sub/BUILD"#,
        &[r#"cc_library(name = 'my_sub_lib', srcs = ['my_sub_lib.h'])"#],
    );
    t.scratch.file(
        r#"test/macros.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"starlark_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'srcs': attr.label_list(allow_files=True)"#,
            r#"  })"#,
            r#"def macro_starlark_rule(name, srcs=[]):"#,
            r#"  starlark_rule(name = name, srcs = srcs + ['sub/my_sub_lib.h'])"#,
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target(r#"//test:m_starlark"#);
    t.assert_contains_event(&t.ws(r#"ERROR /workspace/test/BUILD:2:20: Label '//test:sub/my_sub_lib.h' is invalid because 'test/sub' is a subpackage"#));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:521 StarlarkRuleContextTest.testPackageBoundaryError_nativeMacro
#[test]
#[ignore = "needs the test's MockRules (fake_cc_library, testing_rule_for_mandatory_providers) in the rule class provider"]
fn test_package_boundary_error_native_macro() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load('//test:macros.bzl', 'macro_native_rule')"#,
            r#"macro_native_rule(name = 'm_native',"#,
            r#"  srcs = ['sub/my_sub_lib.h'])"#,
        ],
    );
    t.scratch.file(
        r#"test/sub/BUILD"#,
        &[r#"cc_library(name = 'my_sub_lib', srcs = ['my_sub_lib.h'])"#],
    );
    t.scratch.file(
        r#"test/macros.bzl"#,
        &[
            r#"def macro_native_rule(name, deps=[], srcs=[]):"#,
            r#"  native.fake_cc_library(name = name, deps = deps, srcs = srcs)"#,
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target(r#"//test:m_native"#);
    t.assert_contains_event(&t.ws(r#"ERROR /workspace/test/BUILD:2:18: Label '//test:sub/my_sub_lib.h' is invalid because 'test/sub' is a subpackage"#));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1094 StarlarkRuleContextTest.outputsAddOutput_keyCollision_failsCleanly
#[test]
fn outputs_add_output_key_collision_fails_cleanly() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/rules.bzl"#,
        &[
            r#"def _undertest_impl(ctx):"#,
            r#"    pass"#,
            r#""#,
            r#"undertest_rule = rule(implementation = _undertest_impl,"#,
            r#"    attrs = {'out_collision': attr.output(),},"#,
            r#"    outputs = {'out_collision': '%{name}.out'},)"#,
        ],
    );
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load(':rules.bzl', 'undertest_rule')"#,
            r#"undertest_rule(name = 'undertest',)"#,
        ],
    );
    t.check_error_for_label(
        r#"//test:undertest"#,
        r#"Multiple outputs with the same key: out_collision"#,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1428 StarlarkRuleContextTest.testLabelKeyedStringDictForbidsFilesOfIncorrectTypes
#[test]
fn test_label_keyed_string_dict_forbids_files_of_incorrect_types() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(allow_files=['.cc']),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(r#"myfile.cpp"#, &[]);
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_dict={'myfile.cpp': 'value'})"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_contains_event(r#"file '//:myfile.cpp' is misplaced here (expected .cc)"#);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1457 StarlarkRuleContextTest.testLabelKeyedStringDictForbidsFilesWhenAllowFilesIsFalse
#[test]
fn test_label_keyed_string_dict_forbids_files_when_allow_files_is_false() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(allow_files=False),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(r#"myfile.cpp"#, &[]);
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_dict={'myfile.cpp': 'value'})"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_contains_event(r#"in label_dict attribute of my_rule rule //:r: source file '//:myfile.cpp' is misplaced here (expected no files)"#);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1488 StarlarkRuleContextTest.testLabelKeyedStringDictAllowsRulesWithRequiredProviders
#[test]
fn test_label_keyed_string_dict_allows_rules_with_required_providers() {
    let mut t = set_up();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"load('//myinfo:myinfo.bzl', 'MyInfo')"#,
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(providers=[MyInfo]),"#,
            r#"  })"#,
            r#"def _dep_impl(ctx):"#,
            r#"  return MyInfo(my_provider=5)"#,
            r#"my_dep_rule = rule(implementation = _dep_impl,"#,
            r#"  attrs = {})"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule', 'my_dep_rule')"#,
            r#"my_dep_rule(name='dep')"#,
            r#"my_rule(name='r',"#,
            r#"        label_dict={':dep': 'value'})"#,
        ],
    );
    t.invalidate_packages();
    // createRuleContext: the rule context of the configured target.
    let ct = t
        .get_configured_target(r#"//:r"#)
        .expect("configured target");
    t.get_rule_context(&ct);
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1522 StarlarkRuleContextTest.testLabelKeyedStringDictForbidsRulesMissingRequiredProviders
#[test]
fn test_label_keyed_string_dict_forbids_rules_missing_required_providers() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"MyInfo = provider()"#,
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(providers=[[MyInfo]]),"#,
            r#"  })"#,
            r#"def _dep_impl(ctx):"#,
            r#"  return"#,
            r#"my_dep_rule = rule(implementation = _dep_impl,"#,
            r#"  attrs = {})"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule', 'my_dep_rule')"#,
            r#"my_dep_rule(name='dep')"#,
            r#"my_rule(name='r',"#,
            r#"        label_dict={':dep': 'value'})"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_contains_event(r#"in label_dict attribute of my_rule rule //:r: '//:dep' does not have mandatory providers: 'MyInfo'"#);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1559 StarlarkRuleContextTest.testLabelKeyedStringDictForbidsEmptyDictWhenAllowEmptyIsFalse
#[test]
fn test_label_keyed_string_dict_forbids_empty_dict_when_allow_empty_is_false() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(allow_empty=False),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_dict={})"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_contains_event(
        r#"in label_dict attribute of my_rule rule //:r: attribute must be non empty"#,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1587 StarlarkRuleContextTest.testLabelKeyedStringDictAllowsEmptyDictWhenAllowEmptyIsTrue
#[test]
fn test_label_keyed_string_dict_allows_empty_dict_when_allow_empty_is_true() {
    let mut t = set_up();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(allow_empty=True),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_dict={})"#,
        ],
    );
    t.invalidate_packages();
    // createRuleContext: the rule context of the configured target.
    let ct = t
        .get_configured_target(r#"//:r"#)
        .expect("configured target");
    t.get_rule_context(&ct);
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1613 StarlarkRuleContextTest.testLabelListNoDuplicatesNoError
#[test]
fn test_label_list_no_duplicates_no_error() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(r#"a.txt"#, &[r#""#]);
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list': attr.label_list(allow_files=True),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_list=["a.txt"])"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1641 StarlarkRuleContextTest.testLabelListNoDuplicatesNonOverlappingSelectsNoError
#[test]
fn test_label_list_no_duplicates_non_overlapping_selects_no_error() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(r#"a.txt"#, &[r#""#]);
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list': attr.label_list(allow_files=True),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"constraint_setting(name = "cpu")"#,
            r#"constraint_value(name = "arm_cpu", constraint_setting = "cpu")"#,
            r#"my_rule(name="r","#,
            r#"  label_list = select({"#,
            r#"    ":arm_cpu": [],"#,
            r#"    "//conditions:default": ["a.txt"],"#,
            r#"  }) + select({"#,
            r#"      ":arm_cpu": ["a.txt"],"#,
            r#"      "//conditions:default": [],"#,
            r#"  }),)"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1679 StarlarkRuleContextTest.testLabelListNoDuplicatesOverlappingSelectsHasError
#[test]
fn test_label_list_no_duplicates_overlapping_selects_has_error() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(r#"a.txt"#, &[r#""#]);
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list': attr.label_list(allow_files=True),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"constraint_setting(name = "cpu")"#,
            r#"constraint_value(name = "arm_cpu", constraint_setting = "cpu")"#,
            r#"my_rule(name="r","#,
            r#"  label_list = select({"#,
            r#"    ":arm_cpu": [],"#,
            r#"    "//conditions:default": ["a.txt"],"#,
            r#"  }) + select({"#,
            r#"      ":arm_cpu": ["a.txt"],"#,
            r#"      "//conditions:default": ["a.txt"],"#,
            r#"  }),)"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_contains_event(
        r#"in label_list attribute of my_rule rule //:r: Label '//:a.txt' is duplicated"#,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1719 StarlarkRuleContextTest.testLabelListDictAllowsDuplicatesAcrossKeys
#[test]
fn test_label_list_dict_allows_duplicates_across_keys() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(r#"a.txt"#, &[r#""#]);
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=True),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_list_dict={'key1': ['a.txt'], 'key2': ['a.txt']})"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1747 StarlarkRuleContextTest.testLabelListDictForbidsDuplicatesWithinSingleKey
#[test]
fn test_label_list_dict_forbids_duplicates_within_single_key() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(r#"a.txt"#, &[r#""#]);
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=True),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_list_dict={'key': ['a.txt', 'a.txt']})"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_contains_event(
        r#"Label '//:a.txt' is duplicated in the 'label_list_dict' attribute of rule 'r'"#,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1776 StarlarkRuleContextTest.testLabelListDictAllowsDuplicatesAcrossKeysNonOverlappingSelects
#[test]
fn test_label_list_dict_allows_duplicates_across_keys_non_overlapping_selects() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(r#"a.txt"#, &[r#""#]);
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=True),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"constraint_setting(name = "cpu")"#,
            r#"constraint_value(name = "arm_cpu", constraint_setting = "cpu")"#,
            r#"my_rule(name="r","#,
            r#"  label_list_dict = select({"#,
            r#"    ":arm_cpu": {'key1': [], 'key2': ["a.txt"]},"#,
            r#"    "//conditions:default": {'key1': ["a.txt"], 'key2': []},"#,
            r#"  }),)"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1812 StarlarkRuleContextTest.testLabelListDictForbidsDuplicatesWithinSingleKeyOverlappingSelects
#[test]
fn test_label_list_dict_forbids_duplicates_within_single_key_overlapping_selects() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(r#"a.txt"#, &[r#""#]);
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=True),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"constraint_setting(name = "cpu")"#,
            r#"constraint_value(name = "arm_cpu", constraint_setting = "cpu")"#,
            r#"my_rule(name="r","#,
            r#"  label_list_dict = select({"#,
            r#"    ":arm_cpu": {'key': ["a.txt"]},"#,
            r#"    "//conditions:default": {'key': ["a.txt", "a.txt"]},"#,
            r#"  }),)"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_contains_event(
        r#"Label '//:a.txt' is duplicated in the 'label_list_dict' attribute of rule 'r'"#,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1851 StarlarkRuleContextTest.testLabelKeyedStringDictForbidsMissingAttributeWhenMandatoryIsTrue
#[test]
fn test_label_keyed_string_dict_forbids_missing_attribute_when_mandatory_is_true() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(mandatory=True),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r')"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_contains_event(
        r#"missing value for mandatory attribute 'label_dict' in 'my_rule' rule"#,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1988 StarlarkRuleContextTest.testLabelListDictAllowsFilesWhenAllowFilesIsTrue
#[test]
fn test_label_list_dict_allows_files_when_allow_files_is_true() {
    let mut t = set_up();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=True),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(r#"myfile.cc"#, &[]);
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_list_dict={'key': ['myfile.cc']})"#,
        ],
    );
    t.invalidate_packages();
    assert!(t.get_configured_target(r#"//:r"#).is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2014 StarlarkRuleContextTest.testLabelListDictAllowsFilesOfAppropriateTypes
#[test]
fn test_label_list_dict_allows_files_of_appropriate_types() {
    let mut t = set_up();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=['.cc']),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(r#"myfile.cc"#, &[]);
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_list_dict={'key': ['myfile.cc']})"#,
        ],
    );
    t.invalidate_packages();
    assert!(t.get_configured_target(r#"//:r"#).is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2040 StarlarkRuleContextTest.testLabelListDictForbidsFilesOfIncorrectTypes
#[test]
fn test_label_list_dict_forbids_files_of_incorrect_types() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=['.cc']),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(r#"myfile.cpp"#, &[]);
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_list_dict={'key': ['myfile.cpp']})"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_contains_event(r#"in label_list_dict attribute of my_rule rule //:r: source file '//:myfile.cpp' is misplaced here (expected .cc)"#);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2070 StarlarkRuleContextTest.testLabelListDictForbidsFilesWhenAllowFilesIsFalse
#[test]
fn test_label_list_dict_forbids_files_when_allow_files_is_false() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=False),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(r#"myfile.cpp"#, &[]);
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_list_dict={'key': ['myfile.cpp']})"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_contains_event(r#"in label_list_dict attribute of my_rule rule //:r: source file '//:myfile.cpp' is misplaced here (expected no files)"#);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2100 StarlarkRuleContextTest.testLabelListDictAllowsRulesWithRequiredProviders
#[test]
fn test_label_list_dict_allows_rules_with_required_providers() {
    let mut t = set_up();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"MyInfo = provider()"#,
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(providers=[MyInfo]),"#,
            r#"  })"#,
            r#"def _dep_impl(ctx):"#,
            r#"  return MyInfo(my_provider=5)"#,
            r#"my_dep_rule = rule(implementation = _dep_impl,)"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule', 'my_dep_rule')"#,
            r#"my_dep_rule(name='dep')"#,
            r#"my_rule(name='r',"#,
            r#"        label_list_dict={'key': [':dep']})"#,
        ],
    );
    t.invalidate_packages();
    assert!(t.get_configured_target(r#"//:r"#).is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2132 StarlarkRuleContextTest.testLabelListDictForbidsRulesMissingRequiredProviders
#[test]
fn test_label_list_dict_forbids_rules_missing_required_providers() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"MyInfo = provider()"#,
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(providers=[[MyInfo]]),"#,
            r#"  })"#,
            r#"def _dep_impl(ctx):"#,
            r#"  return"#,
            r#"my_dep_rule = rule(implementation = _dep_impl,)"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule', 'my_dep_rule')"#,
            r#"my_dep_rule(name='dep')"#,
            r#"my_rule(name='r',"#,
            r#"        label_list_dict={'key': [':dep']})"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_contains_event(r#"in label_list_dict attribute of my_rule rule //:r: '//:dep' does not have mandatory providers: 'MyInfo'"#);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2168 StarlarkRuleContextTest.testLabelListDictForbidsEmptyDictWhenAllowEmptyIsFalse
#[test]
fn test_label_list_dict_forbids_empty_dict_when_allow_empty_is_false() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_empty=False),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_list_dict={})"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_contains_event(
        r#"in label_list_dict attribute of my_rule rule //:r: attribute must be non empty"#,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2196 StarlarkRuleContextTest.testLabelListDictAllowsEmptyDictWhenAllowEmptyIsTrue
#[test]
fn test_label_list_dict_allows_empty_dict_when_allow_empty_is_true() {
    let mut t = set_up();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_empty=True),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_list_dict={})"#,
        ],
    );
    t.invalidate_packages();
    assert!(t.get_configured_target(r#"//:r"#).is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2221 StarlarkRuleContextTest.testLabelListDictForbidsMissingAttributeWhenMandatoryIsTrue
#[test]
fn test_label_list_dict_forbids_missing_attribute_when_mandatory_is_true() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule(implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(mandatory=True),"#,
            r#"  })"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r')"#,
        ],
    );
    t.invalidate_packages();
    t.get_configured_target(r#"//:r"#);
    t.assert_contains_event(
        r#"missing value for mandatory attribute 'label_list_dict' in 'my_rule' rule"#,
    );
}

/// `assertThrows(AssertionError.class, () -> getConfiguredTarget(label))`: the fail-fast handler
/// rejects the first error event (Blaze's fixture panics with it), whose text is returned.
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4085 StarlarkRuleContextTest.writeExecGroups
fn write_exec_groups(t: &mut BuildViewTestCase) {
    create_toolchains(t);
    create_platforms(t);
    t.scratch.file(
        r#"something/defs.bzl"#,
        &[
            r#"result = provider()"#,
            r#"def _impl(ctx):"#,
            r#"  exec_groups = ctx.exec_groups"#,
            r#"  toolchain = ctx.exec_groups['dragonfruit'].toolchains['//rule:toolchain_type']"#,
            r#"  return [result(toolchain_value = toolchain.value,"#,
            r#"    exec_groups = exec_groups,)]"#,
            r#"use_exec_groups = rule(implementation = _impl,"#,
            r#"  exec_groups = {"#,
            r#"    'dragonfruit': exec_group(toolchains = ['//rule:toolchain_type']),"#,
            r#"  },)"#,
        ],
    );
    t.scratch.file(
        r#"something/BUILD"#,
        &[
            r#"load('//something:defs.bzl', 'use_exec_groups')"#,
            r#"use_exec_groups(name = 'nectarine')"#,
        ],
    );
    t.use_configuration(&[
        r#"--extra_toolchains=//toolchain:foo_toolchain,//toolchain:bar_toolchain"#,
        r#"--platforms=//platform:platform_1"#,
    ]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3905 StarlarkRuleContextTest.createToolchains
fn create_toolchains(t: &mut BuildViewTestCase) {
    t.scratch.file(
        r#"rule/test_toolchain.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"    value = ctx.attr.value"#,
            r#"    toolchain = platform_common.ToolchainInfo(value = value)"#,
            r#"    return [toolchain]"#,
            r#"test_toolchain = rule(implementation = _impl,"#,
            r#"    attrs = {'value': attr.string()},)"#,
        ],
    );
    t.scratch.file(
        r#"rule/test_rule.bzl"#,
        &[
            r#"result = provider()"#,
            r#"def _impl(ctx):"#,
            r#"    toolchain = ctx.toolchains['//rule:toolchain_type']"#,
            r#"    return [result(value_from_toolchain = toolchain.value,)]"#,
            r#"test_rule = rule(implementation = _impl,"#,
            r#"    toolchains = ['//rule:toolchain_type'],)"#,
        ],
    );
    t.scratch.file(
        r#"rule/BUILD"#,
        &[
            r#"exports_files(['test_toolchain/bzl', 'test_rule.bzl'])"#,
            r#"toolchain_type(name = 'toolchain_type')"#,
        ],
    );
    t.scratch.file(
        r#"toolchain/BUILD"#,
        &[
            r#"load('//rule:test_toolchain.bzl', 'test_toolchain')"#,
            r#"test_toolchain(name = 'foo',"#,
            r#"    value = 'foo',)"#,
            r#"toolchain(name = 'foo_toolchain',"#,
            r#"    toolchain_type = '//rule:toolchain_type',"#,
            r#"    target_compatible_with = ['//platform:constraint_1'],"#,
            r#"    toolchain = ':foo',)"#,
            r#"test_toolchain(name = 'bar',"#,
            r#"    value = 'bar',)"#,
            r#"toolchain(name = 'bar_toolchain',"#,
            r#"    toolchain_type = '//rule:toolchain_type',"#,
            r#"    target_compatible_with = ['//platform:constraint_2'],"#,
            r#"    toolchain = ':bar',)"#,
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3965 StarlarkRuleContextTest.createPlatforms
fn create_platforms(t: &mut BuildViewTestCase) {
    t.scratch.overwrite_file(
        r#"platform/BUILD"#,
        &[
            r#"constraint_setting(name = 'setting')"#,
            r#"constraint_value(name = 'constraint_1',"#,
            r#"    constraint_setting = ':setting',)"#,
            r#"constraint_value(name = 'constraint_2',"#,
            r#"    constraint_setting = ':setting',)"#,
            r#"platform(name = 'platform_1',"#,
            r#"    constraint_values = [':constraint_1'],)"#,
            r#"platform(name = 'platform_2',"#,
            r#"    constraint_values = [':constraint_2'],)"#,
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2708 StarlarkRuleContextTest.runfiles_incompatibleTransitiveFilesOrder
#[test]
fn runfiles_incompatible_transitive_files_order() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/rule.bzl"#,
        &[
            r#"def _bad_runfiles_impl(ctx):"#,
            r#"  ctx.runfiles(transitive_files = depset(order = 'preorder'))"#,
            r#"bad_runfiles = rule(implementation = _bad_runfiles_impl)"#,
        ],
    );
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load(':rule.bzl', 'bad_runfiles')"#,
            r#"bad_runfiles(name = 'test')"#,
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target(r#"//test:test"#).is_none());
    t.assert_contains_event(
        r#"Error in runfiles: order 'preorder' is invalid for transitive_files"#,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2729 StarlarkRuleContextTest.runfiles_failOnRunfilesTreeInFiles
#[test]
fn runfiles_fail_on_runfiles_tree_in_files() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  internal_output_group = ctx.attr.bin[OutputGroupInfo]._hidden_top_level_INTERNAL_"#,
            r#"  ctx.runfiles(files = internal_output_group.to_list())"#,
            r#"bad_runfiles = rule(implementation = _impl,"#,
            r#"  attrs = {'bin' : attr.label()})"#
        ],
    );
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")"#,
            r#"load(':rule.bzl', 'bad_runfiles')"#,
            r#"cc_binary(name = 'bin')"#,
            r#"bad_runfiles(name = 'test', bin = ':bin')"#,
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target(r#"//test:test"#).is_none());
    t.assert_contains_event(
        r#"Error in runfiles: could not add all 'files': unexpected runfiles tree artifact"#,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3110 StarlarkRuleContextTest.testInvalidMnemonic
#[test]
fn test_invalid_mnemonic() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  out = ctx.actions.declare_file('f')"#,
            r#"  ctx.actions.run_shell(outputs=[out], command='false', mnemonic='@@@')"#,
            r#"r = rule(implementation = _impl)"#,
        ],
    );
    t.scratch.file(
        r#"test/BUILD"#,
        &[r#"load('//test:rule.bzl', 'r')"#, r#"r(name = 'target')"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target(r#"//test:target"#);
    t.assert_contains_event(
        r#"mnemonic must only contain letters and/or digits, and have non-zero length, was: "@@@""#,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3882 StarlarkRuleContextTest.testBuildSettingValue_nonBuildSettingRule
#[test]
fn test_build_setting_value_non_build_setting_rule() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  foo = ctx.build_setting_value"#,
            r#"  return []"#,
            r#"non_build_setting = rule(implementation = _impl)"#,
        ],
    );
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load('//test:rule.bzl', 'non_build_setting')"#,
            r#"non_build_setting(name = 'my_non_build_setting')"#,
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target(r#"//test:my_non_build_setting"#);
    t.assert_contains_event(r#"attempting to access 'build_setting_value' of non-build setting //test:my_non_build_setting"#);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4371 StarlarkRuleContextTest.testNoToolchainContext_toolchainTypesEmpty
#[test]
fn test_no_toolchain_context_toolchain_types_empty() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load(':rule.bzl', 'sample_setting')"#,
            r#"toolchain_type(name = 'toolchain_type')"#,
            r#"sample_setting(name = 'test',"#,
            r#"    build_setting_default = True,)"#,
        ],
    );
    t.scratch.file(
        r#"test/rule.bzl"#,
        &[
            r#"def _sample_impl(ctx):"#,
            r#"    if ctx.toolchains.toolchain_types():"#,
            r#"        fail('Toolchain context should be empty')"#,
            r#"sample_setting = rule(implementation = _sample_impl,"#,
            r#"    build_setting = config.bool(flag = True),)"#,
        ],
    );
    t.get_configured_target(r#"//test:test"#);
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4586 StarlarkRuleContextTest.testTemplateExpansionComputedSubstitutionDuplicateKeys
#[test]
fn test_template_expansion_computed_substitution_duplicate_keys() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/rules.bzl"#,
        &[
            r#"def _undertest_impl(ctx):"#,
            r#"  template_dict = ctx.actions.template_dict()"#,
            r#"  template_dict.add('a', '1')"#,
            r#"  template_dict.add('a', '2')"#,
            r#"  ctx.actions.expand_template(output=ctx.outputs.out,"#,
            r#"                              template=ctx.file.template,"#,
            r#"                              computed_substitutions=template_dict,)"#,
            r#"undertest_rule = rule(implementation = _undertest_impl,"#,
            r#"  outputs = {'out': '%{name}.txt'},"#,
            r#"  attrs = {'template': attr.label(allow_single_file=True),},)"#,
        ],
    );
    t.scratch.file(r#"test/template.txt"#, &[]);
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load(':rules.bzl', 'undertest_rule')"#,
            r#"undertest_rule(name = 'undertest',"#,
            r#"    template = ':template.txt',)"#,
        ],
    );
    t.check_error_for_label(
        r#"//test:undertest"#,
        r#"Error in expand_template: Multiple entries with same key: a"#,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3322 StarlarkRuleContextTest.testArgsMapEachFunctionMustBeGlobal
#[test]
fn test_args_map_each_function_must_be_global() {
    let mut t = set_up();
    t.scratch.file(
        r#"p/inc.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  ctx.actions.args().add_all([], map_each=lambda x: x)  # error"#,
            r#"r = rule(implementation=_impl)"#,
        ],
    );
    t.scratch
        .file(r#"p/BUILD"#, &[r#"load('inc.bzl', 'r')"#, r#"r(name='r')"#]);
    let ex = assert_fail_fast(&mut t, r#"//p:r"#);
    let expected = t.ws(r#"map_each function (declared at /workspace/p/inc.bzl:2:43) must be declared by a top-level def statement"#);
    assert!(ex.contains(&expected), "{}", ex);
    t.scratch.file(
        r#"q/inc.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  def id(x): return x"#,
            r#"  ctx.actions.args().add_all([], map_each=id)  # error"#,
            r#"r = rule(implementation=_impl)"#,
        ],
    );
    t.scratch
        .file(r#"q/BUILD"#, &[r#"load('inc.bzl', 'r')"#, r#"r(name='r')"#]);
    let ex = assert_fail_fast(&mut t, r#"//q:r"#);
    let expected = t.ws(r#"map_each function (declared at /workspace/q/inc.bzl:2:7) must be declared by a top-level def statement"#);
    assert!(ex.contains(&expected), "{}", ex);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4202 StarlarkRuleContextTest.testInvalidExecGroup
#[test]
fn test_invalid_exec_group() {
    let mut t = set_up();
    write_exec_groups(&mut t);
    t.scratch.overwrite_file(
        r#"something/defs.bzl"#,
        &[
            r#"result = provider()"#,
            r#"def _impl(ctx):"#,
            r#"  exec_groups = ctx.exec_groups"#,
            r#"  toolchain = ctx.exec_groups['unknown_fruit']"#,
            r#"  return []"#,
            r#"use_exec_groups = rule(implementation = _impl,"#,
            r#"  exec_groups = {"#,
            r#"    'dragonfruit': exec_group(toolchains = ['//rule:toolchain_type']),"#,
            r#"  },)"#,
        ],
    );
    assert_fail_fast(&mut t, r#"//something:nectarine"#);
    t.assert_contains_event(r#"unrecognized exec group 'unknown_fruit' requested. Available exec groups: [dragonfruit]"#);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4341 StarlarkRuleContextTest.testNoToolchainContext
#[test]
fn test_no_toolchain_context() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load(':rule.bzl', 'sample_setting')"#,
            r#"toolchain_type(name = 'toolchain_type')"#,
            r#"sample_setting(name = 'test',"#,
            r#"    build_setting_default = True,)"#,
        ],
    );
    t.scratch.file(
        r#"test/rule.bzl"#,
        &[
            r#"def _sample_impl(ctx):"#,
            r#"    # This should raise an error."#,
            r#"    ctx.toolchains['//:toolchain_type']"#,
            r#"    fail('Toolchain was not empty')"#,
            r#"sample_setting = rule(implementation = _sample_impl,"#,
            r#"    build_setting = config.bool(flag = True),)"#,
        ],
    );
    assert_fail_fast(&mut t, r#"//test:test"#);
    t.assert_contains_event(r#"Toolchains are not valid in this context"#);
    t.assert_does_not_contain_event(r#"Toolchain was not empty"#);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4948 StarlarkRuleContextTest.invalidDefaultValue_stringSet
#[test]
fn invalid_default_value_string_set() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/build_setting.bzl"#,
        &[
            r#"def _build_setting_impl(ctx):"#,
            r#"    return []"#,
            r#""#,
            r#"string_set_flag = rule(implementation = _build_setting_impl,"#,
            r#"    build_setting = config.string_set(flag = True),)"#,
        ],
    );
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load("//test:build_setting.bzl", "string_set_flag")"#,
            r#""#,
            r#"string_set_flag(name = "my_flag","#,
            r#"    build_setting_default = set(["v1", 123]),)"#,
        ],
    );
    assert_fail_fast(&mut t, r#"//test:my_flag"#);
    t.assert_contains_event(r#"expected value of type 'string' for element 1 of attribute 'build_setting_default' of 'string_set_flag', but got 123 (int)"#);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4978 StarlarkRuleContextTest.stringSet_repeatableWithoutFlag_fails
#[test]
fn string_set_repeatable_without_flag_fails() {
    let mut t = set_up();
    t.scratch.file(
        r#"test/build_settings.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"    return []"#,
            r#""#,
            r#"string_set_setting = rule(implementation = _impl,"#,
            r#"    build_setting = config.string_set(repeatable = True),)"#,
        ],
    );
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load("//test:build_settings.bzl", "string_set_setting")"#,
            r#""#,
            r#"string_set_setting(name = "my_flag","#,
            r#"    build_setting_default = set(["default_value"]),)"#,
        ],
    );
    assert_fail_fast(&mut t, r#"//test:my_flag"#);
    t.assert_contains_event(r#"'repeatable' can only be set for a setting with 'flag = True'"#);
}

/// `getToolchainResult(targetName)`: `value_from_toolchain` of the target's `result` provider
/// (`//rule:test_rule.bzl`).
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3989 StarlarkRuleContextTest.getToolchainResult
fn get_toolchain_result(t: &mut BuildViewTestCase, target_name: &str) -> String {
    let my_rule_target = t
        .get_configured_target(target_name)
        .expect("configured target");
    let info =
        BuildViewTestCase::get_starlark_provider(&my_rule_target, "//rule:test_rule.bzl", "result")
            .expect("result");
    let info = blaze_starlark::structs::StarlarkInfo::from_value(info.value())
        .expect("ClassCastException: StructImpl");
    info.get_field("value_from_toolchain")
        .and_then(|v| v.unpack_str().map(str::to_owned))
        .expect("ClassCastException: String")
}

/// `(boolean) info.getValue("has_constraint")` of `//demo`'s `result` provider.
fn has_constraint(t: &mut BuildViewTestCase) -> bool {
    let my_rule_target = t
        .get_configured_target("//demo")
        .expect("configured target");
    let info =
        BuildViewTestCase::get_starlark_provider(&my_rule_target, "//demo:test_rule.bzl", "result")
            .expect("result");
    let info = blaze_starlark::structs::StarlarkInfo::from_value(info.value())
        .expect("ClassCastException: StructImpl");
    info.get_field("has_constraint")
        .and_then(|v| v.unpack_bool())
        .expect("ClassCastException: Boolean")
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4002 StarlarkRuleContextTest.testToolchains
#[test]
fn test_toolchains() {
    let mut t = set_up();
    create_toolchains(&mut t);
    create_platforms(&mut t);
    t.scratch.file(
        "demo/BUILD",
        &[
            "load('//rule:test_rule.bzl', 'test_rule')",
            "test_rule(",
            "    name = 'demo',",
            ")",
        ],
    );
    t.use_configuration(&[
        "--extra_toolchains=//toolchain:foo_toolchain,//toolchain:bar_toolchain",
        "--platforms=//platform:platform_1",
    ]);
    let value = get_toolchain_result(&mut t, "//demo");
    assert_eq!(value, "foo");

    // Re-test with the other platform.
    t.use_configuration(&[
        "--extra_toolchains=//toolchain:foo_toolchain,//toolchain:bar_toolchain",
        "--platforms=//platform:platform_2",
    ]);
    let value = get_toolchain_result(&mut t, "//demo");
    assert_eq!(value, "bar");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4029 StarlarkRuleContextTest.testTargetPlatformHasConstraint
#[test]
fn test_target_platform_has_constraint() {
    let mut t = set_up();
    create_platforms(&mut t);
    t.scratch.file(
        "demo/test_rule.bzl",
        &[
            "result = provider()",
            "def _impl(ctx):",
            "    constraint = ctx.attr._constraint[platform_common.ConstraintValueInfo]",
            "    has_constraint = ctx.target_platform_has_constraint(constraint)",
            "    return [result(",
            "        has_constraint = has_constraint,",
            "    )]",
            "test_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "        '_constraint': attr.label(default = '//platform:constraint_1'),",
            "    },",
            ")",
        ],
    );
    t.scratch.file(
        "demo/BUILD",
        &[
            "load(':test_rule.bzl', 'test_rule')",
            "test_rule(",
            "    name = 'demo',",
            ")",
        ],
    );
    t.use_configuration(&["--platforms=//platform:platform_1"]);
    assert!(has_constraint(&mut t));

    // Re-test with the other platform.
    t.use_configuration(&["--platforms=//platform:platform_2"]);
    assert!(!has_constraint(&mut t));
}

/// The `something/defs.bzl` of the exec group error tests, with `group` as the exec group
/// that the implementation reads and `declared` as the one the rule declares.
fn exec_group_defs(group: &str, declared: &str) -> Vec<String> {
    vec![
        "result = provider()".to_owned(),
        "def _impl(ctx):".to_owned(),
        "  exec_groups = ctx.exec_groups".to_owned(),
        format!("  toolchain = ctx.exec_groups['{group}']"),
        "  return []".to_owned(),
        "use_exec_groups = rule(".to_owned(),
        "  implementation = _impl,".to_owned(),
        "  exec_groups = {".to_owned(),
        format!("    '{declared}': exec_group(toolchains = ['//rule:toolchain_type']),"),
        "  },".to_owned(),
        ")".to_owned(),
    ]
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4227 StarlarkRuleContextTest.testCannotAccessDefaultGroupViaExecGroups
#[test]
fn test_cannot_access_default_group_via_exec_groups() {
    let mut t = set_up();
    write_exec_groups(&mut t);
    let default_exec_group_name =
        blaze_packages::rule_class::declared_exec_group::DEFAULT_EXEC_GROUP_NAME;
    let lines = exec_group_defs(default_exec_group_name, "dragonfruit");
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    t.scratch.overwrite_file("something/defs.bzl", &lines);
    assert_fail_fast(&mut t, "//something:nectarine");
    t.assert_contains_event(&format!(
        "unrecognized exec group '{default_exec_group_name}' requested. Available exec groups: \
         [dragonfruit]"
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4252 StarlarkRuleContextTest.testInvalidExecGroupName
#[test]
fn test_invalid_exec_group_name() {
    let mut t = set_up();
    write_exec_groups(&mut t);
    let bad_name = "1bad-stuff-name";
    let lines = exec_group_defs(bad_name, bad_name);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    t.scratch.overwrite_file("something/defs.bzl", &lines);
    assert_fail_fast(&mut t, "//something:nectarine");
    t.assert_contains_event(&format!(
        "Exec group name '{bad_name}' is not a valid name."
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3711 StarlarkRuleContextTest.writeIntFlagBuildSettingFiles
fn write_int_flag_build_setting_files(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "test/build_setting.bzl",
        &[
            "BuildSettingInfo = provider(fields = ['name', 'value'])",
            "def _impl(ctx):",
            "  return [BuildSettingInfo(name = ctx.attr.name, value = ctx.build_setting_value)]",
            "",
            "int_flag = rule(",
            "  implementation = _impl,",
            "  build_setting = config.int(flag = True),",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:build_setting.bzl', 'int_flag')",
            "int_flag(name = 'int_flag', build_setting_default = 42)",
        ],
    );
}

/// `buildSettingInfo.getValue("value")` of the target's `BuildSettingInfo` (from
/// `build_setting.bzl` of the target's package), applied to `f`.
fn with_build_setting_value<R>(
    t: &mut BuildViewTestCase,
    label: &str,
    f: impl FnOnce(starlark::values::Value) -> R,
) -> R {
    let build_setting = t.get_configured_target(label).expect("configured target");
    let bzl = format!(
        "//{}:build_setting.bzl",
        build_setting
            .get_label()
            .get_package_identifier()
            .get_package_fragment()
    );
    let info = BuildViewTestCase::get_starlark_provider(&build_setting, &bzl, "BuildSettingInfo")
        .expect("BuildSettingInfo");
    let info = blaze_starlark::structs::StarlarkInfo::from_value(info.value())
        .expect("ClassCastException: StructImpl");
    f(info.get_field("value").expect("value"))
}

/// `(List<String>) getValue("value")`, sorted (Truth's `containsExactly` ignores the order).
fn build_setting_list(t: &mut BuildViewTestCase, label: &str) -> Vec<String> {
    with_build_setting_value(t, label, |v| {
        // isInstanceOf(List.class)
        let list = starlark::values::list::ListRef::from_value(v).expect("isInstanceOf(List)");
        let mut items: Vec<String> = list
            .iter()
            .map(|x| x.unpack_str().expect("String").to_owned())
            .collect();
        items.sort();
        items
    })
}

fn sorted(items: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = items.iter().map(|s| s.to_string()).collect();
    v.sort();
    v
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3733 StarlarkRuleContextTest.testBuildSettingValue_explicitlySet
#[test]
fn test_build_setting_value_explicitly_set() {
    let mut t = set_up();
    write_int_flag_build_setting_files(&mut t);
    t.use_configuration(&["--//test:int_flag=24"]);
    let value = with_build_setting_value(&mut t, "//test:int_flag", |v| v.unpack_i32());
    assert_eq!(value, Some(24));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3749 StarlarkRuleContextTest.testBuildSettingValue_defaultFallback
#[test]
fn test_build_setting_value_default_fallback() {
    let mut t = set_up();
    write_int_flag_build_setting_files(&mut t);
    let value = with_build_setting_value(&mut t, "//test:int_flag", |v| v.unpack_i32());
    assert_eq!(value, Some(42));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3765 StarlarkRuleContextTest.testBuildSettingValue_allowMultipleSetting
#[test]
fn test_build_setting_value_allow_multiple_setting() {
    let mut t = set_up();
    t.scratch.file(
        "test/build_setting.bzl",
        &[
            "BuildSettingInfo = provider(fields = ['name', 'value'])",
            "def _impl(ctx):",
            "  return [BuildSettingInfo(name = ctx.attr.name, value = ctx.build_setting_value)]",
            "",
            "string_flag = rule(",
            "  implementation = _impl,",
            "  build_setting = config.string(flag = True, allow_multiple = True),",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:build_setting.bzl', 'string_flag')",
            "string_flag(name = 'string_flag', build_setting_default = 'some-value')",
        ],
    );
    // from default
    assert_eq!(
        build_setting_list(&mut t, "//test:string_flag"),
        sorted(&["some-value"])
    );
    // Set multiple times
    t.use_configuration(&[
        "--//test:string_flag=some-other-value",
        "--//test:string_flag=some-other-other-value",
    ]);
    assert_eq!(
        build_setting_list(&mut t, "//test:string_flag"),
        sorted(&["some-other-value", "some-other-other-value"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3815 StarlarkRuleContextTest.testBuildSettingValue_isRepeatedSetting
#[test]
fn test_build_setting_value_is_repeated_setting() {
    let mut t = set_up();
    t.scratch.file(
        "test/build_setting.bzl",
        &[
            "BuildSettingInfo = provider(fields = ['name', 'value'])",
            "def _impl(ctx):",
            "  return [BuildSettingInfo(name = ctx.attr.name, value = ctx.build_setting_value)]",
            "",
            "string_list_flag = rule(",
            "  implementation = _impl,",
            "  build_setting = config.string_list(flag = True, repeatable = True),",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:build_setting.bzl', 'string_list_flag')",
            "string_list_flag(name = 'string_list_flag', build_setting_default = ['some-value'])",
        ],
    );
    // from default
    assert_eq!(
        build_setting_list(&mut t, "//test:string_list_flag"),
        sorted(&["some-value"])
    );
    // Set multiple times
    t.use_configuration(&[
        "--//test:string_list_flag=some-other-value",
        "--//test:string_list_flag=some-other-other-value",
    ]);
    assert_eq!(
        build_setting_list(&mut t, "//test:string_list_flag"),
        sorted(&["some-other-value", "some-other-other-value"])
    );
    // No splitting on comma.
    t.use_configuration(&[
        "--//test:string_list_flag=a,b,c",
        "--//test:string_list_flag=a",
        "--//test:string_list_flag=b,c",
    ]);
    assert_eq!(
        build_setting_list(&mut t, "//test:string_list_flag"),
        sorted(&["a,b,c", "a", "b,c"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3686 StarlarkRuleContextTest.testMapAttributeOrdering
#[test]
fn test_map_attribute_ordering() {
    let mut t = set_up();
    t.scratch.file(
        "a/a.bzl",
        &[
            "key_provider = provider(fields=['keys'])",
            "def _impl(ctx):",
            "  return [key_provider(keys=ctx.attr.value.keys())]",
            "a = rule(implementation=_impl, attrs={'value': attr.string_dict()})",
        ],
    );
    t.scratch.file(
        "a/BUILD",
        &[
            "load(':a.bzl', 'a')",
            "a(name='a', value={'c': 'c', 'b': 'b', 'a': 'a', 'f': 'f', 'e': 'e', 'd': 'd'})",
        ],
    );
    let a = t.get_configured_target("//a").expect("configured target");
    let key_info = BuildViewTestCase::get_starlark_provider(&a, "//a:a.bzl", "key_provider")
        .expect("key_provider");
    let key_info = blaze_starlark::structs::StarlarkInfo::from_value(key_info.value())
        .expect("ClassCastException: StarlarkInfo");
    let keys = key_info.get_field("keys").expect("keys");
    let keys: Vec<String> = starlark::values::list::ListRef::from_value(keys)
        .expect("ClassCastException: Sequence")
        .iter()
        .map(|k| k.unpack_str().expect("String").to_owned())
        .collect();
    // containsExactly(...).inOrder()
    assert_eq!(keys, ["c", "b", "a", "f", "e", "d"]);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:5083 StarlarkRuleContextTest.testPackageRelativeLabel
#[test]
fn test_package_relative_label() {
    let mut t = set_up();
    t.scratch.file("rules/BUILD", &[]);
    t.scratch.file(
        "rules/rules.bzl",
        &[
            "MyProvider = provider()",
            "",
            "def _impl(ctx):",
            "    return MyProvider(result = ctx.package_relative_label(\":some_target\"))",
            "",
            "my_rule = rule(",
            "  implementation = _impl,",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(\"//rules:rules.bzl\", \"my_rule\")",
            "",
            "my_rule(",
            "    name = \"my_target\",",
            ")",
        ],
    );
    let my_target = t
        .get_configured_target("//test:my_target")
        .expect("configured target");
    let info =
        BuildViewTestCase::get_starlark_provider(&my_target, "//rules:rules.bzl", "MyProvider")
            .expect("MyProvider");
    let info = blaze_starlark::structs::StarlarkInfo::from_value(info.value())
        .expect("ClassCastException: StarlarkInfo");
    let result = info
        .get_field("result")
        .and_then(|v| {
            starlark::values::ValueLike::downcast_ref::<blaze_starlark::label::LabelValue>(v)
                .map(|l| l.0.to_string())
        })
        .expect("ClassCastException: Label");
    assert_eq!(result, "//test:some_target");
}
