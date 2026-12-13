//! Port of `src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java`
//! (tests of `StarlarkRuleContext`, the `ctx` of a Starlark rule), the tests that run on the
//! `BuildViewTestCase` fixture alone.
//!
//! PORT: the Java test class adds two `MockRule`s to its rule class provider (`fake_cc_library`
//! and `testing_rule_for_mandatory_providers`, `createRuleClassProvider`); here they are Starlark
//! rules that the BUILD prelude loads ([`use_mock_rules`]); each test that uses them says what
//! that changes. `createRuleContext` + `ev` is `BuildViewTestCase::with_rule_context_eval`.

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
// PORT (mock rule): `fake_cc_library` is a Starlark rule (see `use_mock_rules`); the checked
// label error comes from loading the BUILD file, before any rule class matters.
#[test]
fn test_package_boundary_error_native_rule() {
    let mut t = set_up();
    use_mock_rules(&t, "", &["fake_cc_library"]);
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
            r#"starlark_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'srcs': attr.label_list(allow_files=True)"#,
            r#"  }"#,
            r#")"#,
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
            r#"starlark_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'srcs': attr.label_list(allow_files=True)"#,
            r#"  }"#,
            r#")"#,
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
            r#"starlark_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'srcs': attr.label_list(allow_files=True)"#,
            r#"  }"#,
            r#")"#,
            r#"def macro_starlark_rule(name, srcs=[]):"#,
            r#"  starlark_rule(name = name, srcs = srcs + ['sub/my_sub_lib.h'])"#,
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target(r#"//test:m_starlark"#);
    t.assert_contains_event(&t.ws(r#"ERROR /workspace/test/BUILD:2:20: Label '//test:sub/my_sub_lib.h' is invalid because 'test/sub' is a subpackage"#));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:521 StarlarkRuleContextTest.testPackageBoundaryError_nativeMacro
// PORT (mock rule): `fake_cc_library` is a Starlark rule, which `native` does not have, so the
// macro loads it (`native.fake_cc_library(...)` in Java; one more line at the top of macros.bzl,
// which the test does not check). The checked error is at the BUILD file's macro call.
#[test]
fn test_package_boundary_error_native_macro() {
    let mut t = set_up();
    use_mock_rules(&t, "", &["fake_cc_library"]);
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
            r#"load('@@//mock_rules:fake_cc_library.bzl', 'fake_cc_library')"#,
            r#"def macro_native_rule(name, deps=[], srcs=[]):"#,
            r#"  fake_cc_library(name = name, deps = deps, srcs = srcs)"#,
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
            r#"undertest_rule = rule("#,
            r#"    implementation = _undertest_impl,"#,
            r#"    attrs = {'out_collision': attr.output(),},"#,
            r#"    outputs = {'out_collision': '%{name}.out'},"#,
            r#")"#,
        ],
    );
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load(':rules.bzl', 'undertest_rule')"#,
            r#"undertest_rule("#,
            r#"    name = 'undertest',"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(allow_files=['.cc']),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(allow_files=False),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(providers=[MyInfo]),"#,
            r#"  }"#,
            r#")"#,
            r#"def _dep_impl(ctx):"#,
            r#"  return MyInfo(my_provider=5)"#,
            r#"my_dep_rule = rule("#,
            r#"  implementation = _dep_impl,"#,
            r#"  attrs = {}"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(providers=[[MyInfo]]),"#,
            r#"  }"#,
            r#")"#,
            r#"def _dep_impl(ctx):"#,
            r#"  return"#,
            r#"my_dep_rule = rule("#,
            r#"  implementation = _dep_impl,"#,
            r#"  attrs = {}"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(allow_empty=False),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(allow_empty=True),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list': attr.label_list(allow_files=True),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list': attr.label_list(allow_files=True),"#,
            r#"  }"#,
            r#")"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"constraint_setting(name = "cpu")"#,
            r#"constraint_value(name = "arm_cpu", constraint_setting = "cpu")"#,
            r#"my_rule("#,
            r#"  name="r","#,
            r#"  label_list = select({"#,
            r#"    ":arm_cpu": [],"#,
            r#"    "//conditions:default": ["a.txt"],"#,
            r#"  }) + select({"#,
            r#"      ":arm_cpu": ["a.txt"],"#,
            r#"      "//conditions:default": [],"#,
            r#"  }),"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list': attr.label_list(allow_files=True),"#,
            r#"  }"#,
            r#")"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"constraint_setting(name = "cpu")"#,
            r#"constraint_value(name = "arm_cpu", constraint_setting = "cpu")"#,
            r#"my_rule("#,
            r#"  name="r","#,
            r#"  label_list = select({"#,
            r#"    ":arm_cpu": [],"#,
            r#"    "//conditions:default": ["a.txt"],"#,
            r#"  }) + select({"#,
            r#"      ":arm_cpu": ["a.txt"],"#,
            r#"      "//conditions:default": ["a.txt"],"#,
            r#"  }),"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=True),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=True),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=True),"#,
            r#"  }"#,
            r#")"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"constraint_setting(name = "cpu")"#,
            r#"constraint_value(name = "arm_cpu", constraint_setting = "cpu")"#,
            r#"my_rule("#,
            r#"  name="r","#,
            r#"  label_list_dict = select({"#,
            r#"    ":arm_cpu": {'key1': [], 'key2': ["a.txt"]},"#,
            r#"    "//conditions:default": {'key1': ["a.txt"], 'key2': []},"#,
            r#"  }),"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=True),"#,
            r#"  }"#,
            r#")"#,
        ],
    );
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"constraint_setting(name = "cpu")"#,
            r#"constraint_value(name = "arm_cpu", constraint_setting = "cpu")"#,
            r#"my_rule("#,
            r#"  name="r","#,
            r#"  label_list_dict = select({"#,
            r#"    ":arm_cpu": {'key': ["a.txt"]},"#,
            r#"    "//conditions:default": {'key': ["a.txt", "a.txt"]},"#,
            r#"  }),"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(mandatory=True),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=True),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=['.cc']),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=['.cc']),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_files=False),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(providers=[MyInfo]),"#,
            r#"  }"#,
            r#")"#,
            r#"def _dep_impl(ctx):"#,
            r#"  return MyInfo(my_provider=5)"#,
            r#"my_dep_rule = rule("#,
            r#"  implementation = _dep_impl,"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(providers=[[MyInfo]]),"#,
            r#"  }"#,
            r#")"#,
            r#"def _dep_impl(ctx):"#,
            r#"  return"#,
            r#"my_dep_rule = rule("#,
            r#"  implementation = _dep_impl,"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_empty=False),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(allow_empty=True),"#,
            r#"  }"#,
            r#")"#,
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
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(mandatory=True),"#,
            r#"  }"#,
            r#")"#,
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
            r#"  return [result("#,
            r#"    toolchain_value = toolchain.value,"#,
            r#"    exec_groups = exec_groups,"#,
            r#"  )]"#,
            r#"use_exec_groups = rule("#,
            r#"  implementation = _impl,"#,
            r#"  exec_groups = {"#,
            r#"    'dragonfruit': exec_group(toolchains = ['//rule:toolchain_type']),"#,
            r#"  },"#,
            r#")"#,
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
            r#"test_toolchain = rule("#,
            r#"    implementation = _impl,"#,
            r#"    attrs = {'value': attr.string()},"#,
            r#")"#,
        ],
    );
    t.scratch.file(
        r#"rule/test_rule.bzl"#,
        &[
            r#"result = provider()"#,
            r#"def _impl(ctx):"#,
            r#"    toolchain = ctx.toolchains['//rule:toolchain_type']"#,
            r#"    return [result("#,
            r#"        value_from_toolchain = toolchain.value,"#,
            r#"    )]"#,
            r#"test_rule = rule("#,
            r#"    implementation = _impl,"#,
            r#"    toolchains = ['//rule:toolchain_type'],"#,
            r#")"#,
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
            r#"test_toolchain("#,
            r#"    name = 'foo',"#,
            r#"    value = 'foo',"#,
            r#")"#,
            r#"toolchain("#,
            r#"    name = 'foo_toolchain',"#,
            r#"    toolchain_type = '//rule:toolchain_type',"#,
            r#"    target_compatible_with = ['//platform:constraint_1'],"#,
            r#"    toolchain = ':foo',"#,
            r#")"#,
            r#"test_toolchain("#,
            r#"    name = 'bar',"#,
            r#"    value = 'bar',"#,
            r#")"#,
            r#"toolchain("#,
            r#"    name = 'bar_toolchain',"#,
            r#"    toolchain_type = '//rule:toolchain_type',"#,
            r#"    target_compatible_with = ['//platform:constraint_2'],"#,
            r#"    toolchain = ':bar',"#,
            r#")"#,
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3965 StarlarkRuleContextTest.createPlatforms
fn create_platforms(t: &mut BuildViewTestCase) {
    t.scratch.overwrite_file(
        r#"platform/BUILD"#,
        &[
            r#"constraint_setting(name = 'setting')"#,
            r#"constraint_value("#,
            r#"    name = 'constraint_1',"#,
            r#"    constraint_setting = ':setting',"#,
            r#")"#,
            r#"constraint_value("#,
            r#"    name = 'constraint_2',"#,
            r#"    constraint_setting = ':setting',"#,
            r#")"#,
            r#"platform("#,
            r#"    name = 'platform_1',"#,
            r#"    constraint_values = [':constraint_1'],"#,
            r#")"#,
            r#"platform("#,
            r#"    name = 'platform_2',"#,
            r#"    constraint_values = [':constraint_2'],"#,
            r#")"#,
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
            r#"bad_runfiles = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {'bin' : attr.label()}"#,
            r#")"#,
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
            r#"  ctx.actions.run_shell("#,
            r#"      outputs=[out], command='false', mnemonic='@@@')"#,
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
            r#"sample_setting("#,
            r#"    name = 'test',"#,
            r#"    build_setting_default = True,"#,
            r#")"#,
        ],
    );
    t.scratch.file(
        r#"test/rule.bzl"#,
        &[
            r#"def _sample_impl(ctx):"#,
            r#"    if ctx.toolchains.toolchain_types():"#,
            r#"        fail('Toolchain context should be empty')"#,
            r#"sample_setting = rule("#,
            r#"    implementation = _sample_impl,"#,
            r#"    build_setting = config.bool(flag = True),"#,
            r#")"#,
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
            r#"                              computed_substitutions=template_dict,"#,
            r#"                              )"#,
            r#"undertest_rule = rule("#,
            r#"  implementation = _undertest_impl,"#,
            r#"  outputs = {'out': '%{name}.txt'},"#,
            r#"  attrs = {'template': attr.label(allow_single_file=True),},"#,
            r#")"#,
        ],
    );
    t.scratch.file(r#"test/template.txt"#, &[]);
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load(':rules.bzl', 'undertest_rule')"#,
            r#"undertest_rule("#,
            r#"    name = 'undertest',"#,
            r#"    template = ':template.txt',"#,
            r#")"#,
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
            r#"use_exec_groups = rule("#,
            r#"  implementation = _impl,"#,
            r#"  exec_groups = {"#,
            r#"    'dragonfruit': exec_group(toolchains = ['//rule:toolchain_type']),"#,
            r#"  },"#,
            r#")"#,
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
            r#"sample_setting("#,
            r#"    name = 'test',"#,
            r#"    build_setting_default = True,"#,
            r#")"#,
        ],
    );
    t.scratch.file(
        r#"test/rule.bzl"#,
        &[
            r#"def _sample_impl(ctx):"#,
            r#"    # This should raise an error."#,
            r#"    ctx.toolchains['//:toolchain_type']"#,
            r#"    fail('Toolchain was not empty')"#,
            r#"sample_setting = rule("#,
            r#"    implementation = _sample_impl,"#,
            r#"    build_setting = config.bool(flag = True),"#,
            r#")"#,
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
            r#"string_set_flag = rule("#,
            r#"    implementation = _build_setting_impl,"#,
            r#"    build_setting = config.string_set(flag = True),"#,
            r#")"#,
        ],
    );
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load("//test:build_setting.bzl", "string_set_flag")"#,
            r#""#,
            r#"string_set_flag("#,
            r#"    name = "my_flag","#,
            r#"    build_setting_default = set(["v1", 123]),"#,
            r#")"#,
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
            r#"string_set_setting = rule("#,
            r#"    implementation = _impl,"#,
            r#"    build_setting = config.string_set(repeatable = True),"#,
            r#")"#,
        ],
    );
    t.scratch.file(
        r#"test/BUILD"#,
        &[
            r#"load("//test:build_settings.bzl", "string_set_setting")"#,
            r#""#,
            r#"string_set_setting("#,
            r#"    name = "my_flag","#,
            r#"    build_setting_default = set(["default_value"]),"#,
            r#")"#,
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

// -------------------------------------------------------------------------------------------
// Tests that evaluate Starlark against a rule context (createRuleContext + ev).

/// `assertThat(...).isInstanceOf(Artifact.class)`: the artifact of a `File` value.
fn artifact_of(v: starlark::values::Value) -> blaze_actions::Artifact {
    blaze_actions::analysis::starlark::starlark_file::artifact_from_value(v)
        .expect("ClassCastException: Artifact")
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:643 StarlarkRuleContextTest.testRuleError
#[test]
fn test_rule_error() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        ev.check_eval_error_contains("message", &["fail('message')"]);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:624 StarlarkRuleContextTest.testGetRuleAttributeBadAttributeName
#[test]
fn test_get_rule_attribute_bad_attribute_name() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        ev.check_eval_error_contains("No attribute 'bad'", &["ruleContext.attr.bad"]);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:636 StarlarkRuleContextTest.testGetLabel
#[test]
fn test_get_label() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev.eval(&["ruleContext.label"]).unwrap();
        // ((Label) result).toString(): the canonical form.
        let label =
            starlark::values::ValueLike::downcast_ref::<blaze_starlark::label::LabelValue>(result)
                .expect("ClassCastException: Label");
        assert_eq!(label.0.to_string(), "//foo:foo");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1219 StarlarkRuleContextTest.testFeatures
#[test]
fn test_features() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:cc_with_features", |ev| {
        let result = ev.eval(&["ruleContext.features"]).unwrap();
        let mut items: Vec<String> = result
            .iterate(ev.heap())
            .unwrap()
            .map(|v| v.unpack_str().unwrap().to_owned())
            .collect();
        items.sort();
        // containsExactly("f1", "f2")
        assert_eq!(items, ["f1", "f2"]);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1127 StarlarkRuleContextTest.testCheckPlaceholders
#[test]
fn test_check_placeholders() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev
            .eval(&["ruleContext.check_placeholders('%{name}', ['name'])"])
            .unwrap();
        assert_eq!(result.unpack_bool(), Some(true));
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:592 StarlarkRuleContextTest.testGetRuleAttributeListValue
#[test]
fn test_get_rule_attribute_list_value() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev.eval(&["ruleContext.attr.outs"]).unwrap();
        assert_eq!(result.length().unwrap(), 1);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1086 StarlarkRuleContextTest.testOutputs
#[test]
fn test_outputs() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:bar", |ev| {
        let result = ev.eval(&["ruleContext.outputs.outs"]).unwrap();
        let items: Vec<_> = result.iterate(ev.heap()).unwrap().collect();
        assert_eq!(items.len(), 1, "getOnlyElement");
        assert_eq!(artifact_of(items[0]).get_filename(), "d.txt");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1233 StarlarkRuleContextTest.testDeriveArtifact
#[test]
fn test_derive_artifact() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev
            .eval(&["ruleContext.actions.declare_file('a/b.txt')"])
            .unwrap();
        assert_eq!(
            artifact_of(result)
                .get_root_relative_path()
                .get_path_string(),
            "foo/a/b.txt"
        );
    });
}

/// The strings of a Starlark sequence, sorted (Truth's `containsExactly` ignores order).
fn sorted_strings<'v>(
    v: starlark::values::Value<'v>,
    heap: starlark::values::Heap<'v>,
) -> Vec<String> {
    let mut items: Vec<String> = v
        .iterate(heap)
        .expect("ClassCastException: Sequence")
        .map(|x| x.unpack_str().expect("String").to_owned())
        .collect();
    items.sort();
    items
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:630 StarlarkRuleContextTest.testGetRuleAttributeNoAspectHints
#[test]
fn test_get_rule_attribute_no_aspect_hints() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        ev.check_eval_error_contains(
            "No attribute 'aspect_hints'",
            &["ruleContext.attr.aspect_hints"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1226 StarlarkRuleContextTest.testDisabledFeatures
#[test]
fn test_disabled_features() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:cc_with_features", |ev| {
        let result = ev.eval(&["ruleContext.disabled_features"]).unwrap();
        assert_eq!(sorted_strings(result, ev.heap()), ["f3"]);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1134 StarlarkRuleContextTest.testCheckPlaceholdersBadPlaceholder
#[test]
fn test_check_placeholders_bad_placeholder() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev
            .eval(&["ruleContext.check_placeholders('%{name}', ['abc'])"])
            .unwrap();
        assert_eq!(result.unpack_bool(), Some(false));
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1251 StarlarkRuleContextTest.testDeriveTreeArtifactType
#[test]
fn test_derive_tree_artifact_type() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev
            .eval(&["type(ruleContext.actions.declare_directory('a/b'))"])
            .unwrap();
        assert_eq!(result.unpack_str(), Some("File"));
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1141 StarlarkRuleContextTest.testExpandMakeVariables
#[test]
fn test_expand_make_variables() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev
            .eval(&["ruleContext.expand_make_variables('cmd', '$(ABC)', {'ABC': 'DEF'})"])
            .unwrap();
        assert_eq!(result.unpack_str(), Some("DEF"));
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:584 StarlarkRuleContextTest.testGetRuleAttributeListType
#[test]
fn test_get_rule_attribute_list_type() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev.eval(&["ruleContext.attr.outs"]).unwrap();
        // isInstanceOf(Sequence.class)
        assert!(
            matches!(result.get_type(), "list" | "tuple"),
            "{}",
            result.get_type()
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:600 StarlarkRuleContextTest.testGetRuleAttributeListValueNoGet
#[test]
fn test_get_rule_attribute_list_value_no_get() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev.eval(&["ruleContext.attr.outs"]).unwrap();
        assert_eq!(result.length().unwrap(), 1);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:608 StarlarkRuleContextTest.testGetRuleAttributeStringTypeValue
#[test]
fn test_get_rule_attribute_string_type_value() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev.eval(&["ruleContext.attr.cmd"]).unwrap();
        assert_eq!(result.unpack_str(), Some("dummy_cmd"));
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:616 StarlarkRuleContextTest.testGetRuleAttributeStringTypeValueNoGet
#[test]
fn test_get_rule_attribute_string_type_value_no_get() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev.eval(&["ruleContext.attr.cmd"]).unwrap();
        assert_eq!(result.unpack_str(), Some("dummy_cmd"));
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1241 StarlarkRuleContextTest.testDeriveTreeArtifact
#[test]
fn test_derive_tree_artifact() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev
            .eval(&["ruleContext.actions.declare_directory('a/b')"])
            .unwrap();
        let artifact = artifact_of(result);
        assert_eq!(
            artifact.get_root_relative_path().get_path_string(),
            "foo/a/b"
        );
        assert!(artifact.is_tree_artifact());
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:574 StarlarkRuleContextTest.shouldGetPrerequisite
#[test]
fn should_get_prerequisite() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:asr", |ev| {
        let result = ev.eval(&["ruleContext.attr.srcjar"]).unwrap();
        let tic = starlark::values::ValueLike::downcast_ref::<
            blaze_analysis::configuredtargets::target_value::StarlarkTarget,
        >(result)
        .expect("ClassCastException: TransitiveInfoCollection");
        // isInstanceOf(FileConfiguredTarget.class)
        assert!(
            matches!(
                tic.target(),
                blaze_analysis::configured_target::ConfiguredTarget::InputFile(_)
                    | blaze_analysis::configured_target::ConfiguredTarget::OutputFile(_)
            ),
            "not a FileConfiguredTarget"
        );
        assert_eq!(tic.target().get_label().get_name(), "asr-src.jar");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:649 StarlarkRuleContextTest.testAttributeError
#[test]
fn test_attribute_error() {
    let mut t = set_up();
    t.with_rule_context_eval(r#"//foo:foo"#, |ev| {
        ev.check_eval_error_contains(
            r#"attribute srcs: message"#,
            &[r#"fail(attr='srcs', msg='message')"#],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1148 StarlarkRuleContextTest.testExpandMakeVariablesShell
#[test]
fn test_expand_make_variables_shell() {
    let mut t = set_up();
    t.with_rule_context_eval(r#"//foo:foo"#, |ev| {
        let result = ev
            .eval(&[r#"ruleContext.expand_make_variables('cmd', '$$ABC', {})"#])
            .unwrap();
        assert_eq!(result.unpack_str(), Some(r#"$ABC"#));
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1195 StarlarkRuleContextTest.testExpandMakeVariables_toolchain
#[test]
fn test_expand_make_variables_toolchain() {
    let mut t = set_up();
    set_up_make_var_toolchain(&mut t);
    t.with_rule_context_eval(r#"//vars:vars"#, |ev| {
        let result = ev
            .eval(&[r#"ruleContext.expand_make_variables('cmd', '$(MAKE_VAR_VALUE)', {})"#])
            .unwrap();
        assert_eq!(result.unpack_str(), Some(r#"foo"#));
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1203 StarlarkRuleContextTest.testVar_toolchain
#[test]
fn test_var_toolchain() {
    let mut t = set_up();
    set_up_make_var_toolchain(&mut t);
    t.with_rule_context_eval(r#"//vars:vars"#, |ev| {
        let result = ev.eval(&[r#"ruleContext.var['MAKE_VAR_VALUE']"#]).unwrap();
        assert_eq!(result.unpack_str(), Some(r#"foo"#));
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1372 StarlarkRuleContextTest.testLabelKeyedStringDictAllowsFilesWhenAllowFilesIsTrue
#[test]
fn test_label_keyed_string_dict_allows_files_when_allow_files_is_true() {
    let mut t = set_up();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(allow_files=True),"#,
            r#"  }"#,
            r#")"#,
        ],
    );
    t.scratch.file(r#"myfile.cc"#, &[]);
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_dict={'myfile.cc': 'value'})"#,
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1400 StarlarkRuleContextTest.testLabelKeyedStringDictAllowsFilesOfAppropriateTypes
#[test]
fn test_label_keyed_string_dict_allows_files_of_appropriate_types() {
    let mut t = set_up();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(allow_files=['.cc']),"#,
            r#"  }"#,
            r#")"#,
        ],
    );
    t.scratch.file(r#"myfile.cc"#, &[]);
    t.scratch.file(
        r#"BUILD"#,
        &[
            r#"load('//:my_rule.bzl', 'my_rule')"#,
            r#"my_rule(name='r',"#,
            r#"        label_dict={'myfile.cc': 'value'})"#,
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

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1875 StarlarkRuleContextTest.testLabelKeyedStringDictAllowsMissingAttributeWhenMandatoryIsFalse
#[test]
fn test_label_keyed_string_dict_allows_missing_attribute_when_mandatory_is_false() {
    let mut t = set_up();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_dict': attr.label_keyed_string_dict(mandatory=False),"#,
            r#"  }"#,
            r#")"#,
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
    // createRuleContext: the rule context of the configured target.
    let ct = t
        .get_configured_target(r#"//:r"#)
        .expect("configured target");
    t.get_rule_context(&ct);
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2245 StarlarkRuleContextTest.testLabelListDictAllowsMissingAttributeWhenMandatoryIsFalse
#[test]
fn test_label_list_dict_allows_missing_attribute_when_mandatory_is_false() {
    let mut t = set_up();
    t.scratch.file(
        r#"my_rule.bzl"#,
        &[
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"my_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'label_list_dict': attr.label_list_dict(mandatory=False),"#,
            r#"  }"#,
            r#")"#,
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
    // createRuleContext: the rule context of the configured target.
    let ct = t
        .get_configured_target(r#"//:r"#)
        .expect("configured target");
    t.get_rule_context(&ct);
    t.assert_no_events();
}
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1154 StarlarkRuleContextTest.setUpMakeVarToolchain
fn set_up_make_var_toolchain(t: &mut BuildViewTestCase) {
    t.scratch.file(
        r#"vars/vars.bzl"#,
        &[
            r#"def _make_var_supplier_impl(ctx):"#,
            r#"  val = ctx.attr.value"#,
            r#"  return [platform_common.TemplateVariableInfo({'MAKE_VAR_VALUE': val})]"#,
            r#"make_var_supplier = rule("#,
            r#"    implementation = _make_var_supplier_impl,"#,
            r#"    attrs = {"#,
            r#"        'value': attr.string(mandatory = True),"#,
            r#"    })"#,
            r#"def _make_var_user_impl(ctx):"#,
            r#"  return []"#,
            r#"make_var_user = rule("#,
            r#"    implementation = _make_var_user_impl,"#,
            r#")"#,
        ],
    );
    t.scratch.file(
        r#"vars/BUILD"#,
        &[
            r#"load("@rules_cc//cc/toolchains:cc_toolchain_alias.bzl", "cc_toolchain_alias")"#,
            r#"load(':vars.bzl', 'make_var_supplier', 'make_var_user')"#,
            r#"make_var_supplier(name = 'supplier', value = 'foo')"#,
            r#"cc_toolchain_alias(name = 'current_cc_toolchain')"#,
            r#"make_var_user("#,
            r#"    name = 'vars',"#,
            r#"    toolchains = [':supplier', ':current_cc_toolchain'],"#,
            r#")"#,
        ],
    );
}

// ---------------------------------------------------------------------------------------------
// The test's mock rules, as Starlark rules.
// ---------------------------------------------------------------------------------------------

/// PORT: Java's `createRuleClassProvider` adds two `MockRule`s to the rule class provider
/// (`TESTING_RULE_FOR_MANDATORY_PROVIDERS`, `FAKE_CC_LIBRARY`). Blaze's fixture uses Bazel's
/// provider, so they are Starlark rules here with the same attributes, in
/// `mock_rules/<name>.bzl`, loaded by the BUILD prelude (`//tools/build_rules:prelude_bazel`, and
/// `tools/build_rules/prelude_bazel` of an external repository, which Java's `PackageFunction`
/// loads from the package's own repository): BUILD files see them under the same names, and the
/// BUILD lines the tests check do not move. What that changes, per test, is said at each test.
/// - `testing_rule_for_mandatory_providers`: `srcs` = `attr.label_list(allow_files = True)`
///   (`allowedFileTypes(ANY_FILE)`), `deps` = `attr.label_list(allow_files = True, providers =
///   [[AInfo], [BInfo, CInfo]])` (`legacyAllowAnyFileType().mandatoryProvidersList(...)` with the
///   keys of `//test:providers.bzl`).
/// - `fake_cc_library`: `srcs` = `attr.label_list(allow_files = True)` (`legacyAllowAnyFileType`),
///   `deps` = `attr.label_list(allow_rules = ['fake_cc_library'])` (`NO_FILE`,
///   `allowedRuleClasses`); `generator_name`/`generator_function` are attributes every rule has.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:120 StarlarkRuleContextTest.TESTING_RULE_FOR_MANDATORY_PROVIDERS
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:139 StarlarkRuleContextTest.FAKE_CC_LIBRARY
fn use_mock_rules(t: &BuildViewTestCase, repo_root: &str, rules: &[&str]) {
    t.scratch.overwrite_file("mock_rules/BUILD", &[]);
    t.scratch.overwrite_file(
        "mock_rules/fake_cc_library.bzl",
        &[
            "def _impl(ctx):",
            "  return",
            "fake_cc_library = rule(",
            "  implementation = _impl,",
            "  attrs = {",
            "    'srcs': attr.label_list(allow_files = True),",
            "    'deps': attr.label_list(allow_rules = ['fake_cc_library']),",
            "  },",
            ")",
        ],
    );
    t.scratch.overwrite_file(
        "mock_rules/testing_rule_for_mandatory_providers.bzl",
        &[
            "load('@@//test:providers.bzl', 'AInfo', 'BInfo', 'CInfo')",
            "def _impl(ctx):",
            "  return",
            "testing_rule_for_mandatory_providers = rule(",
            "  implementation = _impl,",
            "  attrs = {",
            "    'srcs': attr.label_list(allow_files = True),",
            "    'deps': attr.label_list(allow_files = True,",
            "                            providers = [[AInfo], [BInfo, CInfo]]),",
            "  },",
            ")",
        ],
    );
    let loads: Vec<String> = rules
        .iter()
        .map(|r| format!("load('@@//mock_rules:{r}.bzl', '{r}')"))
        .collect();
    let loads: Vec<&str> = loads.iter().map(String::as_str).collect();
    t.scratch
        .overwrite_file(&format!("{repo_root}tools/build_rules/BUILD"), &[]);
    t.scratch.overwrite_file(
        &format!("{repo_root}tools/build_rules/prelude_bazel"),
        &loads,
    );
}

/// `assertThrows(Exception.class, () -> createRuleContext(label))`: the target does not analyze
/// (`getConfiguredTarget` returns null, and `getRuleContextForStarlark(null)` throws).
fn assert_create_rule_context_throws(t: &mut BuildViewTestCase, label: &str) {
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        t.with_rule_context_eval(label, |_| ());
    }))
    .is_err();
    assert!(failed, "createRuleContext({label}) did not throw");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:209 StarlarkRuleContextTest.setUpAttributeErrorTest
fn set_up_attribute_error_test(t: &mut BuildViewTestCase) {
    use_mock_rules(t, "", &["fake_cc_library"]);
    t.scratch.file(
        "test/BUILD",
        &[
            r#"load("@rules_java//java:defs.bzl", "java_library")"#,
            r#"load('//test:macros.bzl', 'macro_native_rule', 'macro_starlark_rule', 'starlark_rule')"#,
            r#"macro_native_rule(name = 'm_native',"#,
            r#"  deps = [':jlib'])"#,
            r#"macro_starlark_rule(name = 'm_starlark',"#,
            r#"  deps = [':jlib'])"#,
            r#"java_library(name = 'jlib',"#,
            r#"  srcs = ['bla.java'])"#,
            r#"fake_cc_library(name = 'cclib',"#,
            r#"  deps = [':jlib'])"#,
            r#"starlark_rule(name = 'skyrule',"#,
            r#"  deps = [':jlib'])"#,
        ],
    );
    // PORT: `native.fake_cc_library(...)` in Java; a Starlark rule is not in `native`, so the
    // macro loads it (one more line at the top of macros.bzl; no test checks a macros.bzl line).
    t.scratch.file(
        "test/macros.bzl",
        &[
            r#"load('@@//mock_rules:fake_cc_library.bzl', 'fake_cc_library')"#,
            r#"SomeInfo = provider()"#,
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"starlark_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'deps': attr.label_list(providers = [SomeInfo], allow_files=True)"#,
            r#"  }"#,
            r#")"#,
            r#"def macro_native_rule(name, deps):"#,
            r#"  fake_cc_library(name = name, deps = deps)"#,
            r#"def macro_starlark_rule(name, deps):"#,
            r#"  starlark_rule(name = name, deps = deps)"#,
        ],
    );
    t.remove_fail_fast_handler();
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:246 StarlarkRuleContextTest.hasCorrectLocationForRuleAttributeError_NativeRuleWithMacro
// PORT (mock rule): `fake_cc_library` is a Starlark rule called from the macro; the checked
// "misplaced here" error and the macro note are the same code for native and Starlark rules
// (`RuleContext.Builder`'s prerequisite validation, `allowedRuleClasses`).
#[test]
fn has_correct_location_for_rule_attribute_error_native_rule_with_macro() {
    let mut t = set_up();
    set_up_attribute_error_test(&mut t);
    assert_create_rule_context_throws(&mut t, "//test:m_native");
    t.assert_contains_event("misplaced here");
    t.assert_contains_event(
        ". Since this rule was created by the macro 'macro_native_rule', the error might have \
         been caused by the macro implementation",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:259 StarlarkRuleContextTest.hasCorrectLocationForRuleAttributeError_StarlarkRuleWithMacro
#[test]
fn has_correct_location_for_rule_attribute_error_starlark_rule_with_macro() {
    let mut t = set_up();
    set_up_attribute_error_test(&mut t);
    assert_create_rule_context_throws(&mut t, "//test:m_starlark");
    t.assert_contains_event(&t.ws(
        "ERROR /workspace/test/BUILD:5:20: in deps attribute of starlark_rule rule \
         //test:m_starlark: '//test:jlib' does not have mandatory providers: 'SomeInfo'. \
         Since this rule was created by the macro 'macro_starlark_rule', the error might \
         have been caused by the macro implementation",
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:271 StarlarkRuleContextTest.hasCorrectLocationForRuleAttributeError_NativeRule
// PORT (mock rule): `fake_cc_library` is a Starlark rule; see the macro case above.
#[test]
fn has_correct_location_for_rule_attribute_error_native_rule() {
    let mut t = set_up();
    set_up_attribute_error_test(&mut t);
    assert_create_rule_context_throws(&mut t, "//test:cclib");
    t.assert_contains_event("misplaced here");
    t.assert_does_not_contain_event("Since this rule was created by the macro");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:281 StarlarkRuleContextTest.hasCorrectLocationForRuleAttributeError_StarlarkRule
#[test]
fn has_correct_location_for_rule_attribute_error_starlark_rule() {
    let mut t = set_up();
    set_up_attribute_error_test(&mut t);
    assert_create_rule_context_throws(&mut t, "//test:skyrule");
    t.assert_contains_event(&t.ws(
        "ERROR /workspace/test/BUILD:11:14: in deps attribute of starlark_rule rule \
         //test:skyrule: '//test:jlib' does not have mandatory providers: 'SomeInfo'",
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:291 StarlarkRuleContextTest.testMandatoryProvidersListWithStarlark
#[test]
fn test_mandatory_providers_list_with_starlark() {
    let mut t = set_up();
    t.scratch.file(
        "test/BUILD",
        &[
            r#"load('//test:rules.bzl', 'starlark_rule', 'my_rule', 'my_other_rule')"#,
            r#"my_rule(name = 'mylib',"#,
            r#"  srcs = ['a.py'])"#,
            r#"starlark_rule(name = 'skyrule1',"#,
            r#"  deps = [':mylib'])"#,
            r#"my_other_rule(name = 'my_other_lib',"#,
            r#"  srcs = ['a.py'])"#,
            r#"starlark_rule(name = 'skyrule2',"#,
            r#"  deps = [':my_other_lib'])"#,
        ],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[
            r#"load("//test:providers.bzl", "AInfo", "BInfo", "CInfo")"#,
            r#"def _impl(ctx):"#,
            r#"  return"#,
            r#"starlark_rule = rule("#,
            r#"  implementation = _impl,"#,
            r#"  attrs = {"#,
            r#"    'deps': attr.label_list(providers = [[AInfo], [BInfo, CInfo]],"#,
            r#"    allow_files=True)"#,
            r#"  }"#,
            r#")"#,
            r#"def my_rule_impl(ctx):"#,
            r#"  return AInfo()"#,
            r#"my_rule = rule(implementation = my_rule_impl,"#,
            r#"  attrs = { 'srcs' : attr.label_list(allow_files=True)})"#,
            r#"def my_other_rule_impl(ctx):"#,
            r#"  return BInfo()"#,
            r#"my_other_rule = rule(implementation = my_other_rule_impl,"#,
            r#"  attrs = { 'srcs' : attr.label_list(allow_files=True)})"#,
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//test:skyrule1").is_some());
    assert_create_rule_context_throws(&mut t, "//test:skyrule2");
    t.assert_contains_event(&t.ws(
        "ERROR /workspace/test/BUILD:8:14: in deps attribute of starlark_rule rule \
         //test:skyrule2: '//test:my_other_lib' does not have mandatory providers: 'AInfo' or \
         'CInfo'",
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:338 StarlarkRuleContextTest.testMandatoryProvidersListWithNative
// PORT (mock rule): `testing_rule_for_mandatory_providers` is a Starlark rule, so this case checks
// the mandatory-providers list of a Starlark rule's attribute (as the case above does) rather
// than of a native rule's; the message and its location are built by the same code for both.
#[test]
fn test_mandatory_providers_list_with_native() {
    let mut t = set_up();
    use_mock_rules(&t, "", &["testing_rule_for_mandatory_providers"]);
    t.scratch.file(
        "test/BUILD",
        &[
            r#"load('//test:rules.bzl', 'my_rule', 'my_other_rule')"#,
            r#"my_rule(name = 'mylib',"#,
            r#"  srcs = ['a.py'])"#,
            r#"testing_rule_for_mandatory_providers(name = 'skyrule1',"#,
            r#"  deps = [':mylib'])"#,
            r#"my_other_rule(name = 'my_other_lib',"#,
            r#"  srcs = ['a.py'])"#,
            r#"testing_rule_for_mandatory_providers(name = 'skyrule2',"#,
            r#"  deps = [':my_other_lib'])"#,
        ],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[
            r#"load("//test:providers.bzl", "AInfo", "BInfo")"#,
            r#"def my_rule_impl(ctx):"#,
            r#"  return AInfo()"#,
            r#"my_rule = rule(implementation = my_rule_impl,"#,
            r#"  attrs = { 'srcs' : attr.label_list(allow_files=True)})"#,
            r#"def my_other_rule_impl(ctx):"#,
            r#"  return BInfo()"#,
            r#"my_other_rule = rule(implementation = my_other_rule_impl,"#,
            r#"  attrs = { 'srcs' : attr.label_list(allow_files=True)})"#,
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//test:skyrule1").is_some());
    assert_create_rule_context_throws(&mut t, "//test:skyrule2");
    t.assert_contains_event(
        &t.ws("ERROR /workspace/test/BUILD:8:37: in deps attribute of \
         testing_rule_for_mandatory_providers rule //test:skyrule2: '//test:my_other_lib' \
         does not have mandatory providers: 'AInfo' or 'CInfo'"),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:459 StarlarkRuleContextTest.testPackageBoundaryError_externalRepository_entirelyInside
// PORT (mock rule): `fake_cc_library` comes from the external repository's own prelude
// (`/r/tools/build_rules/prelude_bazel`), which loads the main repository's mock rule; the
// checked label error comes from loading `/r/BUILD`, before any rule class matters.
#[test]
fn test_package_boundary_error_external_repository_entirely_inside() {
    let mut t = set_up();
    // PORT: Java's `/r` is on the test's in-memory file system; Blaze's tests use the real one,
    // so the repository is `r` next to the workspace, in the test's own directory.
    let r = t
        .root_directory
        .get_parent_directory()
        .expect("the workspace has a parent")
        .get_child("r")
        .get_path_string()
        .to_owned();
    use_mock_rules(&t, &format!("{r}/"), &["fake_cc_library"]);
    t.scratch
        .file(&format!("{r}/MODULE.bazel"), &["module(name = 'r')"]);
    t.scratch.file(
        &format!("{r}/BUILD"),
        &[
            "fake_cc_library(name = 'cclib',",
            "  srcs = ['sub/my_sub_lib.h'])",
        ],
    );
    t.scratch.file(
        &format!("{r}/sub/BUILD"),
        &["fake_cc_library(name = 'my_sub_lib', srcs = ['my_sub_lib.h'])"],
    );
    let override_line = format!("local_path_override(module_name='r', path='{r}')");
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &["bazel_dep(name = 'r')", override_line.as_str()],
    );
    // Repository shuffling messes with toolchain labels.
    t.invalidate_packages();
    t.remove_fail_fast_handler();
    t.get_configured_target("@@r+//:cclib");
    t.assert_contains_event(
        "/external/r+/BUILD:1:16: Label '@@r+//:sub/my_sub_lib.h' is invalid because \
         '@@r+//sub' is a subpackage; perhaps you meant to put the colon here: \
         '@@r+//sub:my_sub_lib.h'?",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:551 StarlarkRuleContextTest.assertArtifactList
fn assert_artifact_list<'v>(
    result: starlark::values::Value<'v>,
    heap: starlark::values::Heap<'v>,
    artifacts: &[&str],
) {
    let result_list: Vec<_> = result
        .iterate(heap)
        .expect("ClassCastException: Sequence")
        .collect();
    assert_eq!(result_list.len(), artifacts.len());
    for (item, artifact) in result_list.into_iter().zip(artifacts) {
        assert_eq!(artifact_of(item).get_filename(), *artifact);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:543 StarlarkRuleContextTest.shouldGetPrerequisiteArtifacts
#[test]
fn should_get_prerequisite_artifacts() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev.eval(&["ruleContext.files.srcs"]).unwrap();
        assert_artifact_list(result, ev.heap(), &["a.txt", "b.img"]);
    });
}

/// `JavaInfo.getProvider(JavaSourceJarsProvider.class, target) != null`: the target has the
/// `JavaInfo` of rules_java (`JavaInfo.getJavaInfo`: the provider exported as `JavaInfo` by
/// `//java/private:java_info.bzl` of the rules_java repository), and its `source_jars` (a list)
/// and `transitive_source_jars` (a depset) make a `JavaSourceJarsProvider`
/// (`JavaSourceJarsProvider.fromStarlarkJavaInfo`).
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java:176 JavaInfo.getProvider
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaSourceJarsProvider.java:118 JavaSourceJarsProvider.fromStarlarkJavaInfo
fn java_source_jars_provider(target: &blaze_analysis::configured_target::ConfiguredTarget) -> bool {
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
        });
    let Some(java_info) = java_info else {
        return false;
    };
    let value = java_info.value();
    let Some(info) = blaze_starlark::structs::StarlarkInfo::from_value(value) else {
        return false;
    };
    let field = |name: &str| info.get_field(name).map(|v| v.get_type());
    field("source_jars") == Some("list") && field("transitive_source_jars") == Some("depset")
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:561 StarlarkRuleContextTest.shouldGetPrerequisites
#[test]
fn should_get_prerequisites() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:bar", |ev| {
        let result = ev.eval(&["ruleContext.attr.srcs"]).unwrap();
        let tic1 = result
            .iterate(ev.heap())
            .expect("ClassCastException: Sequence")
            .next()
            .expect("srcs[0]");
        let target =
            blaze_analysis::configuredtargets::target_value::StarlarkTarget::configured_target_of(
                tic1,
            )
            .expect("ClassCastException: TransitiveInfoCollection");
        // Check for a known provider.
        assert!(
            java_source_jars_provider(target),
            "JavaInfo.getProvider(JavaSourceJarsProvider.class, {})",
            target.get_label()
        );
        // Check an unimplemented provider too.
        assert!(
            blaze_analysis::configuredtargets::get_legacy(target, "not_implemented_provider")
                .is_none()
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:654 StarlarkRuleContextTest.writeToolUsingRule
fn write_tool_using_rule(t: &mut BuildViewTestCase) {
    // Write a rule with an executable implicit attribute.
    t.scratch.file(
        "a/rule.bzl",
        &[
            "def _impl(ctx):",
            "    pass",
            "sample = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "        '_tool': attr.label(",
            "            cfg = 'exec',",
            "            executable = True,",
            "            default = '//a:tool'),",
            "    }",
            ")",
        ],
    );
    // Use the rule.
    t.scratch.file(
        "a/BUILD",
        &[
            r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")"#,
            "load('rule.bzl', 'sample')",
            "cc_binary(name = 'tool')",
            "sample(name = 'sample')",
        ],
    );
}

/// `assertThat(s).matches("^(.*/)?tool(\\.exe)?$")` for the two patterns of the tests.
fn is_tool_name(s: &str, any_dir: bool) -> bool {
    let base = if any_dir {
        match s.rfind('/') {
            Some(i) => &s[i + 1..],
            None => return false,
        }
    } else {
        s
    };
    base == "tool" || base == "tool.exe"
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:683 StarlarkRuleContextTest.testGetExecutablePrerequisite
#[test]
fn test_get_executable_prerequisite() {
    let mut t = set_up();
    write_tool_using_rule(&mut t);
    t.with_rule_context_eval("//a:sample", |ev| {
        let result = ev.eval(&["ruleContext.executable._tool"]).unwrap();
        let name = artifact_of(result).get_filename().to_owned();
        assert!(is_tool_name(&name, false), "{name}");
    });
}

/// `(StarlarkAction) Iterables.getOnlyElement(actions)`.
fn only_starlark_action(
    actions: &[blaze_actions::ActionRef],
) -> &blaze_actions::analysis::actions::spawn_action::SpawnAction {
    assert_eq!(
        actions.len(),
        1,
        "getOnlyElement: {} actions",
        actions.len()
    );
    as_starlark_action(&actions[0])
}

/// `(StarlarkAction) action`.
fn as_starlark_action(
    action: &blaze_actions::ActionRef,
) -> &blaze_actions::analysis::actions::spawn_action::SpawnAction {
    let spawn = action
        .as_any()
        .downcast_ref::<blaze_actions::analysis::actions::spawn_action::SpawnAction>()
        .expect("ClassCastException: not a StarlarkAction");
    assert!(
        spawn.is_starlark_action(),
        "ClassCastException: not a StarlarkAction"
    );
    spawn
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:692 StarlarkRuleContextTest.testCreateSpawnActionArgumentsWithExecutableFilesToRunProvider
#[test]
fn test_create_spawn_action_arguments_with_executable_files_to_run_provider() {
    let mut t = set_up();
    write_tool_using_rule(&mut t);
    let ((), actions) = t.with_rule_context_eval_registering_actions("//a:sample", |ev| {
        ev.exec(&[
            "output = ruleContext.actions.declare_file(ruleContext.attr.name + '_out')",
            "ruleContext.actions.run(",
            "  outputs = [output],",
            "  arguments = ['--a','--b'],",
            "  executable = ruleContext.executable._tool)",
        ])
        .unwrap();
    });
    let action = only_starlark_action(&actions);
    let filename = action.get_command_filename().unwrap().unwrap();
    assert!(is_tool_name(&filename, true), "{filename}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:711 StarlarkRuleContextTest.testGetExecutablePrerequisite_forNativeRuleWithLabelList
#[test]
fn test_get_executable_prerequisite_for_native_rule_with_label_list() {
    // Starlark rules only support executable=True on LABEL attributes, but native rules support it
    // for LABEL_LIST as well. This became a problem when we started creating StarlarkRuleContexts
    // for native rules for builtins injection. We work around it by not populating the executable
    // field for these rules.
    let mut t = set_up();
    t.scratch.file(
        "pkg/BUILD",
        &[
            r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")"#,
            "extra_action(",
            "    name = 'foo',",
            "    cmd = 'cmd',",
            "    out_templates = ['foo.out'],",
            "    tools = [':tool1', ':tool2']  # not allowed in Starlark-defined rules",
            ")",
            "cc_binary(",
            "    name = 'tool1',",
            "    srcs = ['tool1.cc'],",
            ")",
            "cc_binary(",
            "    name = 'tool2',",
            "    srcs = ['tool2.cc'],",
            ")",
        ],
    );
    t.with_rule_context_eval("//pkg:foo", |ev| {
        let result = ev
            .eval(&["hasattr(ruleContext.executable, 'tools')"])
            .unwrap();
        assert_eq!(result.unpack_bool(), Some(false));
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:741 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithUnusedInputsList
#[test]
fn test_create_starlark_action_arguments_with_unused_inputs_list() {
    use blaze_actions::actions::action::Action;
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "ruleContext.actions.run(",
            "  inputs = ruleContext.files.srcs,",
            "  outputs = ruleContext.files.srcs,",
            "  executable = 'executable',",
            "  unused_inputs_list = ruleContext.files.srcs[0])",
        ])
        .unwrap();
    });
    let action = only_starlark_action(&actions);
    let unused = action.get_unused_inputs_list().expect("isPresent");
    assert_eq!(unused.get_filename(), "a.txt");
    assert!(action.discovers_inputs());
    assert!(!action.is_shareable());
}

/// `ResourceSet.create(memoryMb, cpuUsage, localTestCount)`.
fn resource_set(
    memory_mb: f64,
    cpu_usage: f64,
    local_test_count: i32,
) -> blaze_actions::analysis::actions::spawn_action::ResourceSet {
    blaze_actions::analysis::actions::spawn_action::ResourceSet {
        memory_mb,
        cpu_usage,
        extra_resource_usage: indexmap::IndexMap::new(),
        local_test_count,
    }
}

/// `action.getResourceSetOrBuilder().buildResourceSet(os, inputsSize)`: the builder's result, or
/// the fixed resource set (a `ResourceSet` returns itself). The error is the `ExecException`'s
/// message.
fn build_resource_set(
    action: &blaze_actions::analysis::actions::spawn_action::SpawnAction,
    os: blaze_shell::util::os::OS,
    inputs_size: i32,
) -> Result<blaze_actions::analysis::actions::spawn_action::ResourceSet, String> {
    match action.get_resource_set_builder() {
        Some(builder) => builder
            .build_resource_set(os, inputs_size)
            .map_err(|e| e.message),
        None => Ok(action.get_resource_set_or_builder().clone()),
    }
}

/// The lines of `ev.exec` in the resource-set tests: `get_resources` (`def_lines`) and one
/// `ruleContext.actions.run` with `resource_set = <resource_set>`.
fn run_with_resource_set(
    t: &mut BuildViewTestCase,
    def_lines: &[&str],
    resource_set: &str,
) -> Vec<blaze_actions::ActionRef> {
    let resource_line = format!("  resource_set = {resource_set},");
    let mut lines: Vec<&str> = def_lines.to_vec();
    lines.extend([
        "ruleContext.actions.run(",
        "  inputs = ruleContext.files.srcs,",
        "  outputs = ruleContext.files.srcs,",
        resource_line.as_str(),
        "  executable = 'executable')",
    ]);
    t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&lines).unwrap();
    })
    .1
}

const GET_RESOURCES_BY_OS: &[&str] = &[
    "def get_resources(os, inputs_size):",
    "  if os == \"osx\":",
    "    return {\"cpu\": 2., \"memory\": 350. + inputs_size * 20, \"local_test\": 2.}",
    "  return {\"cpu\": 1., \"memory\": 350. + inputs_size * 10, \"local_test\": 0.}",
];

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:761 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_success
#[test]
fn test_create_starlark_action_arguments_with_resource_set_success() {
    use blaze_shell::util::os::OS;
    let mut t = set_up();
    let actions = run_with_resource_set(&mut t, GET_RESOURCES_BY_OS, "get_resources");
    let action = only_starlark_action(&actions);
    assert_eq!(
        build_resource_set(action, OS::Linux, 2),
        Ok(resource_set(370.0, 1.0, 0))
    );
    assert_eq!(
        build_resource_set(action, OS::Darwin, 2),
        Ok(resource_set(390.0, 2.0, 2))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:787 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_noneResourceSet
#[test]
fn test_create_starlark_action_arguments_with_resource_set_none_resource_set() {
    use blaze_shell::util::os::OS;
    let mut t = set_up();
    let actions = run_with_resource_set(&mut t, GET_RESOURCES_BY_OS, "None");
    let action = only_starlark_action(&actions);
    assert_eq!(
        build_resource_set(action, OS::Linux, 2),
        Ok(resource_set(250.0, 1.0, 0))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:811 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_lambdaForbidden
#[test]
fn test_create_starlark_action_arguments_with_resource_set_lambda_forbidden() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let thrown = ev
            .exec(&[
                "ruleContext.actions.run(",
                "  inputs = ruleContext.files.srcs,",
                "  outputs = ruleContext.files.srcs,",
                "  resource_set = lambda os, inputs_size : {\"cpu\": 1., \"memory\": 1., \"local_test\": 1.} ,",
                "  executable = 'executable')",
            ])
            .expect_err("EvalException");
        assert!(
            thrown
                .message
                .contains("must be declared by a top-level def statement"),
            "{}",
            thrown.message
        );
    });
}

/// `assertThrows(ExecException.class, () -> buildResourceSet(OS.LINUX, 2))` with a message
/// containing `expected`.
fn assert_resource_set_error(actions: &[blaze_actions::ActionRef], expected: &str) {
    let action = only_starlark_action(actions);
    let thrown =
        build_resource_set(action, blaze_shell::util::os::OS::Linux, 2).expect_err("ExecException");
    assert!(thrown.contains(expected), "{thrown}");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:831 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_illegalResource
#[test]
fn test_create_starlark_action_arguments_with_resource_set_illegal_resource() {
    let mut t = set_up();
    let actions = run_with_resource_set(
        &mut t,
        &[
            "def get_resources(os, inputs_size):",
            "  return {\"cpu\": 2., \"memory\": 350., \"local_test\": 2., \"gpu\": 1.}",
        ],
        "get_resources",
    );
    assert_resource_set_error(&actions, "Illegal resource keys: (gpu)");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:856 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_defaultValue
#[test]
fn test_create_starlark_action_arguments_with_resource_set_default_value() {
    let mut t = set_up();
    let actions = run_with_resource_set(
        &mut t,
        &[
            "def get_resources(os, inputs_size):",
            "  return {\"cpu\": 2., \"local_test\": 2.}",
        ],
        "get_resources",
    );
    let action = only_starlark_action(&actions);
    assert_eq!(
        build_resource_set(action, blaze_shell::util::os::OS::Linux, 2),
        Ok(resource_set(250.0, 2.0, 2))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:878 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_intDict
#[test]
fn test_create_starlark_action_arguments_with_resource_set_int_dict() {
    let mut t = set_up();
    let actions = run_with_resource_set(
        &mut t,
        &[
            "def get_resources(os, inputs_size):",
            "  return {\"cpu\": 1, \"memory\": 2, \"local_test\": 3}",
        ],
        "get_resources",
    );
    let action = only_starlark_action(&actions);
    assert_eq!(
        build_resource_set(action, blaze_shell::util::os::OS::Linux, 0),
        Ok(resource_set(2.0, 1.0, 3))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:900 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_notDict
#[test]
fn test_create_starlark_action_arguments_with_resource_set_not_dict() {
    let mut t = set_up();
    let actions = run_with_resource_set(
        &mut t,
        &["def get_resources(os, inputs_size):", "  return \"keks\""],
        "get_resources",
    );
    assert_resource_set_error(&actions, "got string for 'resource_set', want dict");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:925 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_wrongDict
#[test]
fn test_create_starlark_action_arguments_with_resource_set_wrong_dict() {
    let mut t = set_up();
    let actions = run_with_resource_set(
        &mut t,
        &[
            "def get_resources(os, inputs_size):",
            "  return {\"cpu\": 1, \"memory\": 2, \"local_test\": \"hi\"}",
        ],
        "get_resources",
    );
    assert_resource_set_error(&actions, "Illegal resource value type for key local_test");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:950 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_incorrectSignature
#[test]
fn test_create_starlark_action_arguments_with_resource_set_incorrect_signature() {
    let mut t = set_up();
    let actions = run_with_resource_set(
        &mut t,
        &[
            "def get_resources(os):",
            "  return {\"cpu\": 1, \"memory\": 2, \"local_test\": \"hi\"}",
        ],
        "get_resources",
    );
    assert_resource_set_error(
        &actions,
        "get_resources() accepts no more than 1 positional argument but got 2",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:978 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_dict
#[test]
fn test_create_starlark_action_arguments_with_resource_set_dict() {
    use blaze_shell::util::os::OS;
    let mut t = set_up();
    let actions = run_with_resource_set(&mut t, &[], "{\"cpu\": 4, \"memory\": 512}");
    let action = only_starlark_action(&actions);
    assert_eq!(
        build_resource_set(action, OS::Linux, 0),
        Ok(resource_set(512.0, 4.0, 0))
    );
    assert_eq!(
        build_resource_set(action, OS::Darwin, 100),
        Ok(resource_set(512.0, 4.0, 0))
    );
    // PORT: not ported, `assertThat(action.getResourceSetOrBuilder()).isNotInstanceOf(
    // ResourceSet.class)` ("the action retains a compact representation rather than a full
    // ResourceSet"): Blaze's SpawnAction keeps a plain `ResourceSet` (blaze_actions
    // `spawn_action.rs`, "ResourceSet/ResourceSetOrBuilder belong to the execution layer"), so
    // the representation cannot be checked. Open item of this port.
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1002 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_dictInterned
#[test]
#[ignore = "not applicable (root, 2026-12-04, jvm): Blaze's SpawnAction keeps a plain ResourceSet, not Java's interned compact ResourceSetOrBuilder (identity of the representation)"]
fn test_create_starlark_action_arguments_with_resource_set_dict_interned() {
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "ruleContext.actions.run(",
            "  inputs = ruleContext.files.srcs,",
            "  outputs = [ruleContext.files.srcs[0]],",
            "  resource_set = {\"cpu\": 3, \"memory\": 0},",
            "  executable = 'executable')",
            "ruleContext.actions.run(",
            "  inputs = ruleContext.files.srcs,",
            "  outputs = [ruleContext.files.srcs[1]],",
            "  resource_set = {\"cpu\": 3, \"memory\": 0},",
            "  executable = 'executable')",
        ])
        .unwrap();
    });
    assert_eq!(actions.len(), 2);
    // With no memory bound and an integral CPU bound, the compact representation is interned.
    assert!(std::ptr::eq(
        as_starlark_action(&actions[0]).get_resource_set_or_builder(),
        as_starlark_action(&actions[1]).get_resource_set_or_builder()
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1029 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_dictAllKeys
#[test]
fn test_create_starlark_action_arguments_with_resource_set_dict_all_keys() {
    let mut t = set_up();
    let actions = run_with_resource_set(
        &mut t,
        &[],
        "{\"cpu\": 8, \"memory\": 1024, \"local_test\": 2}",
    );
    let action = only_starlark_action(&actions);
    assert_eq!(
        build_resource_set(action, blaze_shell::util::os::OS::Linux, 0),
        Ok(resource_set(1024.0, 8.0, 2))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1049 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_dictIllegalKeys
#[test]
fn test_create_starlark_action_arguments_with_resource_set_dict_illegal_keys() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let thrown = ev
            .exec(&[
                "ruleContext.actions.run(",
                "  inputs = ruleContext.files.srcs,",
                "  outputs = ruleContext.files.srcs,",
                "  resource_set = {\"cpu\": 4, \"gpu\": 1},",
                "  executable = 'executable')",
            ])
            .expect_err("EvalException");
        assert!(
            thrown.message.contains("Illegal resource keys: (gpu)"),
            "{}",
            thrown.message
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1067 StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithoutUnusedInputsList
#[test]
fn test_create_starlark_action_arguments_without_unused_inputs_list() {
    use blaze_actions::actions::action::Action;
    let mut t = set_up();
    let ((), actions) = t.with_rule_context_eval_registering_actions("//foo:foo", |ev| {
        ev.exec(&[
            "ruleContext.actions.run(",
            "  inputs = ruleContext.files.srcs,",
            "  outputs = ruleContext.files.srcs,",
            "  executable = 'executable',",
            "  unused_inputs_list = None)",
        ])
        .unwrap();
    });
    let action = only_starlark_action(&actions);
    assert!(action.get_unused_inputs_list().is_none());
    assert!(!action.discovers_inputs());
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1119 StarlarkRuleContextTest.testStarlarkRuleContextGetDefaultShellEnv
#[test]
fn test_starlark_rule_context_get_default_shell_env() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev
            .eval(&["ruleContext.configuration.default_shell_env"])
            .unwrap();
        // isInstanceOf(Dict.class)
        assert_eq!(result.get_type(), "dict");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1186 StarlarkRuleContextTest.testExpandMakeVariables_cc
#[test]
fn test_expand_make_variables_cc() {
    let mut t = set_up();
    set_up_make_var_toolchain(&mut t);
    t.with_rule_context_eval("//vars:vars", |ev| {
        let result = ev
            .eval(&["ruleContext.expand_make_variables('cmd', '$(CC)', {})"])
            .unwrap();
        assert!(!result.unpack_str().expect("String").is_empty());
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1210 StarlarkRuleContextTest.testConfiguration
#[test]
fn test_configuration() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev.eval(&["ruleContext.configuration"]).unwrap();
        // assertThat(ruleContext.getRuleContext().getConfiguration()).isSameInstanceAs(result)
        assert!(
            ev.is_rule_context_configuration(result),
            "ctx.configuration is not the rule context's configuration"
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1257 StarlarkRuleContextTest.testDeriveTreeArtifactNextToSibling
#[test]
fn test_derive_tree_artifact_next_to_sibling() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let artifact = artifact_of(
            ev.eval(&[
                "ruleContext.actions.declare_directory('c', sibling=ruleContext.actions.declare_directory('a/b'))",
            ])
            .unwrap(),
        );
        let fragment = artifact.get_root_relative_path();
        assert_eq!(fragment.get_path_string(), "foo/a/c");
        assert!(artifact.is_tree_artifact());
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1270 StarlarkRuleContextTest.testParamFileSuffix
#[test]
fn test_param_file_suffix() {
    let mut t = set_up();
    t.with_rule_context_eval("//foo:foo", |ev| {
        let result = ev
            .eval(&[
                "ruleContext.actions.declare_file(ruleContext.files.tools[0].basename + '.params', sibling = ruleContext.files.tools[0])",
            ])
            .unwrap();
        let fragment = artifact_of(result).get_root_relative_path();
        assert_eq!(fragment.get_path_string(), "foo/t.exe.params");
    });
}

/// `(Label) ev.eval(expr)`.
fn label_of(v: starlark::values::Value) -> blaze_cmdline::Label {
    starlark::values::ValueLike::downcast_ref::<blaze_starlark::label::LabelValue>(v)
        .expect("ClassCastException: Label")
        .0
        .clone()
}

/// The `my_rule.bzl` of the label-dict tests: one attribute `<attr_line>`.
fn write_my_rule_with_attr(t: &BuildViewTestCase, attr_line: &str) {
    t.scratch.file(
        "my_rule.bzl",
        &[
            "def _impl(ctx):",
            "  return",
            "my_rule = rule(",
            "  implementation = _impl,",
            "  attrs = {",
            attr_line,
            "  }",
            ")",
        ],
    );
}

/// The evaluations of the `label_keyed_string_dict` tests: the first key's label and value.
fn label_dict_first_entry(t: &mut BuildViewTestCase) -> (blaze_cmdline::Label, String) {
    t.invalidate_packages();
    t.with_rule_context_eval("//:r", |ev| {
        let key_label = label_of(
            ev.eval(&["ruleContext.attr.label_dict.keys()[0].label"])
                .unwrap(),
        );
        let value_string = ev
            .eval(&["ruleContext.attr.label_dict.values()[0]"])
            .unwrap()
            .unpack_str()
            .expect("String")
            .to_owned();
        (key_label, value_string)
    })
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1281 StarlarkRuleContextTest.testLabelKeyedStringDictConvertsToTargetToStringMap
#[test]
fn test_label_keyed_string_dict_converts_to_target_to_string_map() {
    let mut t = set_up();
    write_my_rule_with_attr(&t, "    'label_dict': attr.label_keyed_string_dict(),");
    t.scratch.file(
        "BUILD",
        &[
            "filegroup(name='dep')",
            "load('//:my_rule.bzl', 'my_rule')",
            "my_rule(name='r',",
            "        label_dict={':dep': 'value'})",
        ],
    );
    let (key_label, value_string) = label_dict_first_entry(&mut t);
    assert_eq!(
        key_label,
        blaze_cmdline::Label::parse_canonical("//:dep").unwrap()
    );
    assert_eq!(value_string, "value");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1311 StarlarkRuleContextTest.testLabelKeyedStringDictTranslatesAliases
#[test]
fn test_label_keyed_string_dict_translates_aliases() {
    let mut t = set_up();
    write_my_rule_with_attr(&t, "    'label_dict': attr.label_keyed_string_dict(),");
    t.scratch.file(
        "BUILD",
        &[
            "filegroup(name='dep')",
            "alias(name='alias', actual='dep')",
            "load('//:my_rule.bzl', 'my_rule')",
            "my_rule(name='r',",
            "        label_dict={':alias': 'value'})",
        ],
    );
    let (key_label, value_string) = label_dict_first_entry(&mut t);
    assert_eq!(
        key_label,
        blaze_cmdline::Label::parse_canonical("//:dep").unwrap()
    );
    assert_eq!(value_string, "value");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1342 StarlarkRuleContextTest.testLabelKeyedStringDictAcceptsDefaultValues
#[test]
fn test_label_keyed_string_dict_accepts_default_values() {
    let mut t = set_up();
    write_my_rule_with_attr(
        &t,
        "    'label_dict': attr.label_keyed_string_dict(default={Label('//:default'): 'defs'}),",
    );
    t.scratch.file(
        "BUILD",
        &[
            "filegroup(name='default')",
            "load('//:my_rule.bzl', 'my_rule')",
            "my_rule(name='r')",
        ],
    );
    let (key_label, value_string) = label_dict_first_entry(&mut t);
    assert_eq!(
        key_label,
        blaze_cmdline::Label::parse_canonical("//:default").unwrap()
    );
    assert_eq!(value_string, "defs");
}

/// The evaluations of the `label_list_dict` tests: the first key and its first value's label.
fn label_list_dict_first_entry(t: &mut BuildViewTestCase) -> (String, blaze_cmdline::Label) {
    t.invalidate_packages();
    t.with_rule_context_eval("//:r", |ev| {
        let key_string = ev
            .eval(&["ruleContext.attr.label_list_dict.keys()[0]"])
            .unwrap()
            .unpack_str()
            .expect("String")
            .to_owned();
        let value_label = label_of(
            ev.eval(&["ruleContext.attr.label_list_dict.values()[0][0].label"])
                .unwrap(),
        );
        (key_string, value_label)
    })
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1897 StarlarkRuleContextTest.testLabelListDictConvertsToStringToTargetListMap
#[test]
fn test_label_list_dict_converts_to_string_to_target_list_map() {
    let mut t = set_up();
    write_my_rule_with_attr(&t, "    'label_list_dict': attr.label_list_dict(),");
    t.scratch.file(
        "BUILD",
        &[
            "filegroup(name='dep')",
            "load('//:my_rule.bzl', 'my_rule')",
            "my_rule(name='r',",
            "        label_list_dict={'key': [':dep']})",
        ],
    );
    let (key_string, value_label) = label_list_dict_first_entry(&mut t);
    assert_eq!(key_string, "key");
    assert_eq!(
        value_label,
        blaze_cmdline::Label::parse_canonical("//:dep").unwrap()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1927 StarlarkRuleContextTest.testLabelListDictTranslatesAliases
#[test]
fn test_label_list_dict_translates_aliases() {
    let mut t = set_up();
    write_my_rule_with_attr(&t, "    'label_list_dict': attr.label_list_dict(),");
    t.scratch.file(
        "BUILD",
        &[
            "alias(name='myalias', actual=':dep')",
            "filegroup(name='dep')",
            "load('//:my_rule.bzl', 'my_rule')",
            "my_rule(name='r',",
            "        label_list_dict={'key': [':myalias']})",
        ],
    );
    let (key_string, value_label) = label_list_dict_first_entry(&mut t);
    assert_eq!(key_string, "key");
    assert_eq!(
        value_label,
        blaze_cmdline::Label::parse_canonical("//:dep").unwrap()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:1958 StarlarkRuleContextTest.testLabelListDictAcceptsDefaultValues
#[test]
fn test_label_list_dict_accepts_default_values() {
    let mut t = set_up();
    write_my_rule_with_attr(
        &t,
        "    'label_list_dict': attr.label_list_dict(default={'default': [Label('//:default')]}),",
    );
    t.scratch.file(
        "BUILD",
        &[
            "filegroup(name='default')",
            "load('//:my_rule.bzl', 'my_rule')",
            "my_rule(name='r')",
        ],
    );
    let (key_string, value_label) = label_list_dict_first_entry(&mut t);
    assert_eq!(key_string, "default");
    assert_eq!(
        value_label,
        blaze_cmdline::Label::parse_canonical("//:default").unwrap()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2266 StarlarkRuleContextTest.testLabelAttributeDefault
#[test]
fn test_label_attribute_default() {
    let mut t = set_up();
    t.scratch.file(
        "my_rule.bzl",
        &[
            "def _impl(ctx):",
            "  return",
            "my_rule = rule(",
            "  implementation = _impl,",
            "  attrs = {",
            "    'explicit_dep': attr.label(default = Label('//:dep')),",
            "    '_implicit_dep': attr.label(default = Label('//:dep')),",
            "    'explicit_dep_list': attr.label_list(default = [Label('//:dep')]),",
            "    '_implicit_dep_list': attr.label_list(default = [Label('//:dep')]),",
            "    'explicit_dep_list_dict': attr.label_list_dict(default = {'key': [Label('//:dep')]}),",
            "    '_implicit_dep_list_dict': attr.label_list_dict(default = {'key': [Label('//:dep')]}),",
            "  }",
            ")",
        ],
    );
    t.scratch.file(
        "BUILD",
        &[
            "filegroup(name='dep')",
            "load('//:my_rule.bzl', 'my_rule')",
            "my_rule(name='r')",
        ],
    );
    t.invalidate_packages();
    let dep = blaze_cmdline::Label::parse_canonical("//:dep").unwrap();
    t.with_rule_context_eval("//:r", |ev| {
        for expr in [
            "ruleContext.attr.explicit_dep.label",
            "ruleContext.attr._implicit_dep.label",
            "ruleContext.attr.explicit_dep_list[0].label",
            "ruleContext.attr._implicit_dep_list[0].label",
            "ruleContext.attr.explicit_dep_list_dict['key'][0].label",
            "ruleContext.attr._implicit_dep_list_dict['key'][0].label",
        ] {
            assert_eq!(label_of(ev.eval(&[expr]).unwrap()), dep, "{expr}");
        }
    });
}

/// The directory of a Java test's absolute scratch path `/<name>` (an external repository).
/// PORT: Java's absolute paths are on the test's in-memory file system; Blaze's tests use the
/// real one, so `/<name>` is `<name>` next to the workspace, in the test's own directory.
fn outside_workspace(t: &BuildViewTestCase, name: &str) -> String {
    t.root_directory
        .get_parent_directory()
        .expect("the workspace has a parent")
        .get_child(name)
        .get_path_string()
        .to_owned()
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2307 StarlarkRuleContextTest.testRelativeLabelInExternalRepository
#[test]
fn test_relative_label_in_external_repository() {
    let mut t = set_up();
    t.scratch.file(
        "external_rule.bzl",
        &[
            "def _impl(ctx):",
            "  return",
            "external_rule = rule(",
            "  implementation = _impl,",
            "  attrs = {",
            "    'internal_dep': attr.label(default = Label('//:dep'))",
            "  }",
            ")",
        ],
    );
    t.scratch.file("BUILD", &["filegroup(name='dep')"]);
    let r = outside_workspace(&t, "r");
    t.scratch
        .file(&format!("{r}/MODULE.bazel"), &["module(name='r')"]);
    t.scratch.file(
        &format!("{r}/a/BUILD"),
        &[
            "load('@@//:external_rule.bzl', 'external_rule')",
            "external_rule(name='r')",
        ],
    );
    let override_line = format!("local_path_override(module_name='r', path='{r}')");
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &["bazel_dep(name='r')", override_line.as_str()],
    );
    // Repository shuffling messes with toolchain labels.
    t.invalidate_packages();
    t.with_rule_context_eval("@@r+//a:r", |ev| {
        let dep_label = label_of(ev.eval(&["ruleContext.attr.internal_dep.label"]).unwrap());
        assert_eq!(
            dep_label,
            blaze_cmdline::Label::parse_canonical("//:dep").unwrap()
        );
    });
}

/// `(Sequence) v` of strings, in order.
fn string_list<'v>(
    v: starlark::values::Value<'v>,
    heap: starlark::values::Heap<'v>,
) -> Vec<String> {
    v.iterate(heap)
        .expect("ClassCastException: Sequence")
        .map(|x| x.unpack_str().expect("String").to_owned())
        .collect()
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2342 StarlarkRuleContextTest.testAccessingRunfiles
#[test]
fn test_accessing_runfiles() {
    let mut t = set_up();
    t.scratch.file("test/a.py", &[]);
    t.scratch.file("test/b.py", &[]);
    t.scratch.file("test/__init__.py", &[]);
    t.scratch.file(
        "test/rule.bzl",
        &[
            "def _impl(ctx):",
            "  return",
            "starlark_rule = rule(",
            "  implementation = _impl,",
            "  attrs = {",
            "    'dep': attr.label(),",
            "  },",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:rule.bzl', 'starlark_rule')",
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "foo_binary(name = 'lib', srcs = ['lib.py', 'lib2.py'])",
            "starlark_rule(name = 'foo', dep = ':lib')",
            "foo_binary(name = 'lib_with_init', srcs = ['lib_with_init.py', 'lib2.py', '__init__.py'])",
            "starlark_rule(name = 'foo_with_init', dep = ':lib_with_init')",
        ],
    );
    t.with_rule_context_eval("//test:foo", |ev| {
        let filenames = ev
            .eval(&[
                "[f.short_path for f in ruleContext.attr.dep.default_runfiles.files.to_list()]",
            ])
            .unwrap();
        let filenames_list = string_list(filenames, ev.heap());
        for expected in ["test/lib.py", "test/lib2.py"] {
            assert!(
                filenames_list.iter().any(|f| f == expected),
                "{filenames_list:?} lacks {expected}"
            );
        }
    });
    t.with_rule_context_eval("//test:foo_with_init", |ev| {
        let no_empty_filenames = ev
            .eval(&["ruleContext.attr.dep.default_runfiles.empty_filenames.to_list()"])
            .unwrap();
        assert!(string_list(no_empty_filenames, ev.heap()).is_empty());
    });
}

/// `[s.<field> for s in ruleContext.attr.data[0].data_runfiles.<kind>.to_list()]`.
fn data_runfiles_symlinks(
    ev: &mut blaze_analysis::starlark::testing::RuleContextEval,
    kind: &str,
    field: &str,
) -> Vec<String> {
    let expr =
        format!("[s.{field} for s in ruleContext.attr.data[0].data_runfiles.{kind}.to_list()]");
    let v = ev.eval(&[&expr]).unwrap();
    string_list(v, ev.heap())
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2383 StarlarkRuleContextTest.testAccessingRunfilesSymlinks
#[test]
fn test_accessing_runfiles_symlinks() {
    let mut t = set_up();
    t.scratch.file("test/a.py", &[]);
    t.scratch.file("test/b.py", &[]);
    t.scratch.file(
        "test/rule.bzl",
        &[
            "def symlink_impl(ctx):",
            "  symlinks = {",
            "    'symlink_' + f.short_path: f",
            "    for f in ctx.files.symlink",
            "  }",
            "  return DefaultInfo(",
            "    runfiles = ctx.runfiles(",
            "      symlinks=symlinks,",
            "    )",
            "  )",
            "symlink_rule = rule(",
            "  implementation = symlink_impl,",
            "  attrs = {",
            "    'symlink': attr.label(allow_files=True),",
            "  },",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:rule.bzl', 'symlink_rule')",
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "symlink_rule(name = 'lib_with_symlink', symlink = ':a.py')",
            "foo_binary(",
            "  name = 'test_with_symlink',",
            "  srcs = ['test/b.py'],",
            "  data = [':lib_with_symlink'],",
            ")",
        ],
    );
    t.with_rule_context_eval("//test:test_with_symlink", |ev| {
        assert_eq!(
            data_runfiles_symlinks(ev, "symlinks", "path"),
            ["symlink_test/a.py"]
        );
        assert_eq!(
            data_runfiles_symlinks(ev, "symlinks", "target_file.short_path"),
            ["test/a.py"]
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2434 StarlarkRuleContextTest.testAccessingRunfilesRootSymlinks
#[test]
fn test_accessing_runfiles_root_symlinks() {
    let mut t = set_up();
    t.scratch.file("test/a.py", &[]);
    t.scratch.file("test/b.py", &[]);
    t.scratch.file(
        "test/rule.bzl",
        &[
            "def root_symlink_impl(ctx):",
            "  root_symlinks = {",
            "    'root_symlink_' + f.short_path: f",
            "    for f in ctx.files.root_symlink",
            "  }",
            "  return DefaultInfo(",
            "    runfiles = ctx.runfiles(",
            "      root_symlinks=root_symlinks,",
            "    )",
            "  )",
            "root_symlink_rule = rule(",
            "  implementation = root_symlink_impl,",
            "  attrs = {",
            "    'root_symlink': attr.label(allow_files=True)",
            "  },",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:rule.bzl', 'root_symlink_rule')",
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "root_symlink_rule(name = 'lib_with_root_symlink', root_symlink = ':a.py')",
            "foo_binary(",
            "  name = 'test_with_root_symlink',",
            "  srcs = ['test/b.py'],",
            "  data = [':lib_with_root_symlink'],",
            ")",
        ],
    );
    t.with_rule_context_eval("//test:test_with_root_symlink", |ev| {
        assert_eq!(
            data_runfiles_symlinks(ev, "root_symlinks", "path"),
            ["root_symlink_test/a.py"]
        );
        assert_eq!(
            data_runfiles_symlinks(ev, "root_symlinks", "target_file.short_path"),
            ["test/a.py"]
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2485 StarlarkRuleContextTest.testForwardingDefaultInfoRetainsDataRunfiles
#[test]
fn test_forwarding_default_info_retains_data_runfiles() {
    let mut t = set_up();
    t.scratch.file(
        "bar/rules.bzl",
        &[
            "def _forward_default_info_impl(ctx):",
            "    return [",
            "        ctx.attr.target[DefaultInfo],",
            "    ]",
            "forward_default_info = rule(",
            "    implementation = _forward_default_info_impl,",
            "    attrs = {",
            "        'target': attr.label(",
            "            mandatory = True,",
            "        ),",
            "    },",
            ")",
        ],
    );
    t.scratch.file("bar/i_am_a_runfile", &[]);
    t.scratch.file(
        "bar/BUILD",
        &[
            r#"load("@rules_java//java:defs.bzl", "java_library")"#,
            "load(':rules.bzl', 'forward_default_info')",
            "java_library(",
            "    name = 'lib',",
            "    data = ['i_am_a_runfile'],",
            ")",
            "forward_default_info(",
            "    name = 'forwarded_lib',",
            "    target = ':lib',",
            ")",
        ],
    );
    let native_target = t.get_configured_target("//bar:lib").unwrap();
    let native_runfiles = crate::testing::get_data_runfiles(&native_target)
        .get_all_artifacts()
        .to_list();
    let forwarded_target = t.get_configured_target("//bar:forwarded_lib").unwrap();
    let forwarded_runfiles = crate::testing::get_data_runfiles(&forwarded_target)
        .get_all_artifacts()
        .to_list();
    assert_eq!(forwarded_runfiles, native_runfiles);
    assert_eq!(forwarded_runfiles.len(), 1);
    assert_eq!(
        forwarded_runfiles[0].get_path().get_base_name(),
        "i_am_a_runfile"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2531 StarlarkRuleContextTest.testAccessingRunfilesSymlinksAsDepsets
#[test]
fn test_accessing_runfiles_symlinks_as_depsets() {
    // Prepare rule using ctx.runfiles() with `symlinks`/`root_symlinks` kwargs.
    let mut t = set_up();
    t.scratch.file("test/a.py", &[]);
    t.scratch.file("test/b.py", &[]);
    t.scratch.file(
        "test/rule.bzl",
        &[
            "def symlink_impl(ctx):",
            "  symlinks = {",
            "    'symlink_' + f.short_path: f",
            "    for f in ctx.files.symlink",
            "  }",
            "  root_symlinks = {",
            "    'root_symlink_' + f.short_path: f",
            "    for f in ctx.files.symlink",
            "  }",
            "  runfiles_from_dict = ctx.runfiles(",
            "    symlinks=symlinks,",
            "    root_symlinks=root_symlinks,",
            "  )",
            "  runfiles_from_depset = ctx.runfiles(",
            "    symlinks = runfiles_from_dict.symlinks,",
            "    root_symlinks = runfiles_from_dict.root_symlinks,",
            "  )",
            "",
            "  return DefaultInfo(runfiles = runfiles_from_depset,)",
            "symlink_rule = rule(",
            "  implementation = symlink_impl,",
            "  attrs = {",
            "    'symlink': attr.label(allow_files=True),",
            "  },",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:rule.bzl', 'symlink_rule')",
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "symlink_rule(name = 'lib_with_symlink', symlink = ':a.py')",
            "foo_binary(",
            "  name = 'test_with_symlink',",
            "  srcs = ['test/b.py'],",
            "  data = [':lib_with_symlink'],",
            ")",
        ],
    );
    t.with_rule_context_eval("//test:test_with_symlink", |ev| {
        // Evaluate path expression for runfiles symlinks.
        let symlink_paths = data_runfiles_symlinks(ev, "symlinks", "path");
        let root_symlink_paths = data_runfiles_symlinks(ev, "root_symlinks", "path");
        // Confirm expected runfiles symlink behavior in returned sequences.
        assert_eq!(symlink_paths, ["symlink_test/a.py"]);
        assert_eq!(
            data_runfiles_symlinks(ev, "symlinks", "target_file.short_path"),
            ["test/a.py"]
        );
        assert_eq!(root_symlink_paths, ["root_symlink_test/a.py"]);
        assert_eq!(
            data_runfiles_symlinks(ev, "root_symlinks", "target_file.short_path"),
            ["test/a.py"]
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2608 StarlarkRuleContextTest.runfiles_merge
#[test]
fn runfiles_merge() {
    let mut t = set_up();
    t.scratch.file("test/a.py", &[]);
    t.scratch.file("test/b.py", &[]);
    t.scratch.file("test/other.py", &[]);
    t.scratch.file(
        "test/rule.bzl",
        &[
            "def symlink_merge_impl(ctx):",
            "  runfiles = ctx.runfiles(symlinks = {",
            "    'symlink_' + ctx.file.symlink.short_path: ctx.file.symlink",
            "  })",
            "  if ctx.attr.dep:",
            "    runfiles = runfiles.merge(ctx.attr.dep[DefaultInfo].default_runfiles)",
            "  return DefaultInfo(",
            "    runfiles = runfiles",
            "  )",
            "symlink_merge_rule = rule(",
            "  implementation = symlink_merge_impl,",
            "  attrs = {",
            "    'symlink': attr.label(allow_single_file=True),",
            "    'dep': attr.label(),",
            "  },",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:rule.bzl', 'symlink_merge_rule')",
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "symlink_merge_rule(name = 'lib_a', symlink = ':a.py', dep = 'lib_b')",
            "symlink_merge_rule(name = 'lib_b', symlink = ':b.py')",
            "foo_binary(",
            "  name = 'test',",
            "  srcs = ['test/other.py'],",
            "  data = [':lib_a'],",
            ")",
        ],
    );
    t.with_rule_context_eval("//test:test", |ev| {
        assert_eq!(
            data_runfiles_symlinks(ev, "symlinks", "path"),
            ["symlink_test/a.py", "symlink_test/b.py"]
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2656 StarlarkRuleContextTest.runfiles_mergeAll
#[test]
fn runfiles_merge_all() {
    let mut t = set_up();
    t.scratch.file("test/a.py", &[]);
    t.scratch.file("test/b.py", &[]);
    t.scratch.file("test/c.py", &[]);
    t.scratch.file("test/other.py", &[]);
    t.scratch.file(
        "test/rule.bzl",
        &[
            "def symlink_merge_all_impl(ctx):",
            "  runfiles = ctx.runfiles(symlinks = {",
            "    'symlink_' + ctx.file.symlink.short_path: ctx.file.symlink",
            "  })",
            "  if ctx.attr.deps:",
            "    runfiles = runfiles.merge_all([dep[DefaultInfo].default_runfiles",
            "                                   for dep in ctx.attr.deps])",
            "  return DefaultInfo(",
            "    runfiles = runfiles",
            "  )",
            "symlink_merge_all_rule = rule(",
            "  implementation = symlink_merge_all_impl,",
            "  attrs = {",
            "    'symlink': attr.label(allow_single_file=True),",
            "    'deps': attr.label_list(),",
            "  },",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:rule.bzl', 'symlink_merge_all_rule')",
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "symlink_merge_all_rule(name = 'lib_a', symlink = ':a.py', deps = [':lib_b', ':lib_c'])",
            "symlink_merge_all_rule(name = 'lib_b', symlink = ':b.py')",
            "symlink_merge_all_rule(name = 'lib_c', symlink = ':c.py')",
            "foo_binary(",
            "  name = 'test',",
            "  srcs = ['test/other.py'],",
            "  data = [':lib_a'],",
            ")",
        ],
    );
    t.with_rule_context_eval("//test:test", |ev| {
        assert_eq!(
            data_runfiles_symlinks(ev, "symlinks", "path"),
            [
                "symlink_test/a.py",
                "symlink_test/b.py",
                "symlink_test/c.py"
            ]
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2756 StarlarkRuleContextTest.testExternalShortPath
#[test]
fn test_external_short_path() {
    let mut t = set_up();
    let bar = outside_workspace(&t, "bar");
    t.scratch
        .file(&format!("{bar}/MODULE.bazel"), &["module(name='foo')"]);
    t.scratch.file(&format!("{bar}/bar.txt"), &[]);
    t.scratch
        .file(&format!("{bar}/BUILD"), &["exports_files(['bar.txt'])"]);
    let override_line = format!("local_path_override(module_name='foo', path='{bar}')");
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &["bazel_dep(name='foo')", override_line.as_str()],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "genrule(",
            "    name = 'lib',",
            "    srcs = ['@foo//:bar.txt'],",
            "    cmd = 'echo $(SRCS) $@',",
            "    outs = ['lib.out'],",
            "    executable = 1,",
            ")",
        ],
    );
    t.invalidate_packages();
    t.with_rule_context_eval("//test:lib", |ev| {
        let filename = ev
            .eval(&["ruleContext.files.srcs[0].short_path"])
            .unwrap()
            .unpack_str()
            .expect("String")
            .to_owned();
        assert_eq!(filename, "../foo+/bar.txt");
    });
}

/// `getSimpleUnderTestDefinition(withStarlarkTestable, actionLines)`: one string of lines, as
/// Java's `linesAsString` builds it (each line followed by a newline).
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2797 StarlarkRuleContextTest.getSimpleUnderTestDefinition
fn simple_under_test_definition(with_starlark_testable: bool, action_lines: &[&str]) -> String {
    let lines = [
        // TODO(b/153667498): Just passing fail to map_each parameter of Args.add_all does not work.
        "def fail_with_message(s):".to_owned(),
        "    fail(s)".to_owned(),
        String::new(),
        "def _undertest_impl(ctx):".to_owned(),
        "  out = ctx.outputs.out".to_owned(),
        format!("  {}", action_lines.join("\n  ")),
        "undertest_rule = rule(".to_owned(),
        "  implementation = _undertest_impl,".to_owned(),
        "  outputs = {'out': '%{name}.txt'},".to_owned(),
        if with_starlark_testable {
            "  _skylark_testable = True,".to_owned()
        } else {
            String::new()
        },
        ")".to_owned(),
    ];
    lines_as_string(&lines)
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2784 StarlarkRuleContextTest.linesAsString
fn lines_as_string<S: AsRef<str>>(lines: &[S]) -> String {
    let mut builder = String::new();
    for line in lines {
        builder.push_str(line.as_ref());
        builder.push('\n');
    }
    builder
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2821 StarlarkRuleContextTest.testingRuleDefinition
fn testing_rule_definition() -> String {
    lines_as_string(&[
        "def _testing_impl(ctx):",
        "  pass",
        "testing_rule = rule(",
        "  implementation = _testing_impl,",
        "  attrs = {'dep': attr.label()},",
        ")",
    ])
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2830 StarlarkRuleContextTest.simpleBuildDefinition
fn simple_build_definition() -> String {
    lines_as_string(&[
        "load(':rules.bzl', 'undertest_rule', 'testing_rule')",
        "undertest_rule(",
        "    name = 'undertest',",
        ")",
        "testing_rule(",
        "    name = 'testing',",
        "    dep = ':undertest',",
        ")",
    ])
}

/// `scratch.file("test/rules.bzl", getSimpleUnderTestDefinition(actionLines),
/// testingRuleDefinition)` and `scratch.file("test/BUILD", simpleBuildDefinition)`.
fn write_simple_under_test(
    t: &BuildViewTestCase,
    with_starlark_testable: bool,
    action_lines: &[&str],
) {
    let rules = simple_under_test_definition(with_starlark_testable, action_lines);
    let testing = testing_rule_definition();
    t.scratch.file("test/rules.bzl", &[&rules, &testing]);
    t.scratch.file("test/BUILD", &[&simple_build_definition()]);
}

/// `ev.update("file", ev.eval("ruleContext.attr.dep[DefaultInfo].files.to_list()[0]"))` and
/// `ev.update("action", ev.eval("ruleContext.attr.dep[Actions].by_file[file]"))`.
fn bind_dep_file_and_action(ev: &mut blaze_analysis::starlark::testing::RuleContextEval) {
    let file = ev
        .eval(&["ruleContext.attr.dep[DefaultInfo].files.to_list()[0]"])
        .unwrap();
    ev.update("file", file);
    let action = ev
        .eval(&["ruleContext.attr.dep[Actions].by_file[file]"])
        .unwrap();
    ev.update("action", action);
}

/// `ev.eval(expr)` as a string (`assertThat(ev.eval(expr)).isEqualTo("...")`).
fn eval_str(ev: &mut blaze_analysis::starlark::testing::RuleContextEval, expr: &str) -> String {
    let v = ev.eval(&[expr]).unwrap();
    v.unpack_str()
        .unwrap_or_else(|| panic!("{expr}: not a String but {}", v.get_type()))
        .to_owned()
}

/// `assertThat(v).isInstanceOf(ActionAnalysisMetadata.class)`: the action of an `Action` value.
fn action_of(v: starlark::values::Value) -> blaze_actions::ActionRef {
    blaze_analysis::starlark::starlark_action::StarlarkAction::action_of(v)
        .expect("ClassCastException: ActionAnalysisMetadata")
        .clone()
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2841 StarlarkRuleContextTest.testDependencyActionsProvider
#[test]
fn test_dependency_actions_provider() {
    let mut t = set_up();
    write_simple_under_test(
        &t,
        true,
        &["ctx.actions.run_shell(outputs=[out], command='echo foo123 > ' + out.path)"],
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        let provider = ev.eval(&["ruleContext.attr.dep[Actions]"]).unwrap();
        // isInstanceOf(StructImpl.class), getProvider() == ActionsProvider.INSTANCE
        let info = blaze_starlark::structs::StarlarkInfo::from_value(provider)
            .expect("ClassCastException: StructImpl");
        let actions_provider = ev.eval(&["Actions"]).unwrap();
        assert!(info.provider().equals(actions_provider).unwrap());
        ev.update("actions", provider);
        let mapping = ev.eval(&["actions.by_file"]).unwrap();
        let mapping =
            starlark::values::dict::DictRef::from_value(mapping).expect("ClassCastException: Dict");
        assert_eq!(mapping.len(), 1);
        drop(mapping);
        let file = ev
            .eval(&["ruleContext.attr.dep[DefaultInfo].files.to_list()[0]"])
            .unwrap();
        ev.update("file", file);
        let action_unchecked = ev.eval(&["actions.by_file[file]"]).unwrap();
        action_of(action_unchecked);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2864 StarlarkRuleContextTest.testNoAccessToDependencyActionsWithoutStarlarkTest
#[test]
fn test_no_access_to_dependency_actions_without_starlark_test() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    write_simple_under_test(
        &t,
        false,
        &["ctx.actions.run_shell(outputs=[out], command='echo foo123 > ' + out.path)"],
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        let e = ev
            .eval(&["ruleContext.attr.dep[Actions]"])
            .expect_err("Exception");
        assert!(
            e.message.contains(
                "<target //test:undertest> (rule 'undertest_rule') doesn't contain declared \
                 provider 'Actions'"
            ),
            "{}",
            e.message
        );
    });
}

/// `ev.update("AInfo", StarlarkProvider.builder(Location.BUILTIN).buildExported(A_KEY))`: a
/// provider with the key of `AInfo` of `//test:providers.bzl`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:100 StarlarkRuleContextTest.A_KEY
fn bind_a_info(ev: &mut blaze_analysis::starlark::testing::RuleContextEval) {
    use blaze_packages::starlark_defs::provider::StarlarkProviderBuilder;
    let provider = StarlarkProviderBuilder::<starlark::values::Value>::new(
        blaze_starlark::Location::builtin(),
    )
    .build_exported(blaze_packages::rule_class::ProviderKey::Starlark {
        extension_label: blaze_cmdline::Label::parse_canonical("//test:providers.bzl").unwrap(),
        exported_name: "AInfo".to_owned(),
    });
    let provider = ev.heap().alloc(provider);
    ev.update("AInfo", provider);
}

/// `ev.eval(a)` equals `ev.eval(b)` (`assertThat(ev.eval(a)).isEqualTo(ev.eval(b))`).
fn assert_eval_equal(
    ev: &mut blaze_analysis::starlark::testing::RuleContextEval,
    a: &str,
    b: &str,
) {
    let x = ev.eval(&[a]).unwrap();
    let y = ev.eval(&[b]).unwrap();
    assert!(
        x.equals(y).unwrap(),
        "{a} = {} != {b} = {}",
        x.to_repr(),
        y.to_repr()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2884 StarlarkRuleContextTest.testAbstractActionInterface
#[test]
fn test_abstract_action_interface() {
    let mut t = set_up();
    t.set_build_language_options(&["--incompatible_no_rule_outputs_param=false"]);
    let testing = testing_rule_definition();
    t.scratch.file(
        "test/rules.bzl",
        &[
            "load('//test:providers.bzl', 'AInfo')",
            "def _undertest_impl(ctx):",
            "  out1 = ctx.outputs.out1",
            "  out2 = ctx.outputs.out2",
            "  ctx.actions.write(output=out1, content='foo123')",
            "  ctx.actions.run_shell(outputs=[out2], inputs=[out1],",
            "                        command='cp ' + out1.path + ' ' + out2.path)",
            "  return AInfo(out1=out1, out2=out2)",
            "undertest_rule = rule(",
            "  implementation = _undertest_impl,",
            "  outputs = {'out1': '%{name}1.txt',",
            "             'out2': '%{name}2.txt'},",
            "  _skylark_testable = True,",
            ")",
            &testing,
        ],
    );
    t.scratch.file("test/BUILD", &[&simple_build_definition()]);
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_a_info(ev);
        for (name, expr) in [
            ("file1", "ruleContext.attr.dep[AInfo].out1"),
            ("file2", "ruleContext.attr.dep[AInfo].out2"),
            ("action1", "ruleContext.attr.dep[Actions].by_file[file1]"),
            ("action2", "ruleContext.attr.dep[Actions].by_file[file2]"),
        ] {
            let v = ev.eval(&[expr]).unwrap();
            ev.update(name, v);
        }
        assert_eq!(ev.eval(&["action1.inputs"]).unwrap().get_type(), "depset");
        assert_eq!(ev.eval(&["action1.outputs"]).unwrap().get_type(), "depset");

        assert!(ev.eval(&["action1.argv"]).unwrap().is_none());
        assert!(ev.eval(&["action2.content"]).unwrap().is_none());
        assert!(ev.eval(&["action1.substitutions"]).unwrap().is_none());

        assert_eval_equal(ev, "action1.inputs.to_list()", "[]");
        assert_eval_equal(ev, "action1.outputs.to_list()", "[file1]");
        assert_eval_equal(ev, "action2.inputs.to_list()", "[file1]");
        assert_eval_equal(ev, "action2.outputs.to_list()", "[file2]");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2929 StarlarkRuleContextTest.testCreatedActions
#[test]
fn test_created_actions() {
    let mut t = set_up();
    t.set_build_language_options(&["--incompatible_no_rule_outputs_param=false"]);
    // createRuleContext() gives us the context for a rule upon entry into its analysis function.
    // But we need to inspect the result of calling created_actions() after the rule context has
    // been modified by creating actions. So we'll call created_actions() from within the analysis
    // function and pass it along as a provider.
    let testing = testing_rule_definition();
    t.scratch.file(
        "test/rules.bzl",
        &[
            "load('//test:providers.bzl', 'AInfo')",
            "def _undertest_impl(ctx):",
            "  out1 = ctx.outputs.out1",
            "  out2 = ctx.outputs.out2",
            "  ctx.actions.run_shell(outputs=[out1], command='echo foo123 > ' + out1.path,",
            "                        mnemonic='foo')",
            "  v = ctx.created_actions().by_file",
            "  ctx.actions.run_shell(outputs=[out2], command='echo bar123 > ' + out2.path)",
            "  return AInfo(v=v, out1=out1, out2=out2)",
            "undertest_rule = rule(",
            "  implementation = _undertest_impl,",
            "  outputs = {'out1': '%{name}1.txt',",
            "             'out2': '%{name}2.txt'},",
            "  _skylark_testable = True,",
            ")",
            &testing,
        ],
    );
    t.scratch.file("test/BUILD", &[&simple_build_definition()]);
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_a_info(ev);
        let map_unchecked = ev.eval(&["ruleContext.attr.dep[AInfo].v"]).unwrap();
        let map = starlark::values::dict::DictRef::from_value(map_unchecked)
            .expect("ClassCastException: Dict");
        // Should only have the first action because created_actions() was called
        // before the second action was created.
        let file = ev.eval(&["ruleContext.attr.dep[AInfo].out1"]).unwrap();
        assert_eq!(map.len(), 1);
        let action_unchecked = map.get(file).unwrap().expect("containsKey(file)");
        assert_eq!(action_of(action_unchecked).get_mnemonic(), "foo");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2972 StarlarkRuleContextTest.testNoAccessToCreatedActionsWithoutStarlarkTest
#[test]
fn test_no_access_to_created_actions_without_starlark_test() {
    let mut t = set_up();
    let rules = simple_under_test_definition(
        false,
        &["ctx.actions.run_shell(outputs=[out], command='echo foo123 > ' + out.path)"],
    );
    t.scratch.file("test/rules.bzl", &[&rules]);
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':rules.bzl', 'undertest_rule')",
            "undertest_rule(",
            "    name = 'undertest',",
            ")",
        ],
    );
    t.with_rule_context_eval("//test:undertest", |ev| {
        let result = ev.eval(&["ruleContext.created_actions()"]).unwrap();
        assert!(result.is_none());
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:2993 StarlarkRuleContextTest.testSpawnActionInterface
#[test]
fn test_spawn_action_interface() {
    let mut t = set_up();
    write_simple_under_test(
        &t,
        true,
        &["ctx.actions.run_shell(outputs=[out], command='echo foo123 > ' + out.path)"],
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        assert_eq!(eval_str(ev, "type(action)"), "Action");
        let argv_unchecked = ev.eval(&["action.argv"]).unwrap();
        // isInstanceOf(StarlarkList.class), hasSize(3), isImmutable()
        assert_eq!(argv_unchecked.get_type(), "list");
        assert_eq!(string_list(argv_unchecked, ev.heap()).len(), 3);
        assert_eq!(
            blaze_starlark::list::list_is_immutable(argv_unchecked),
            Some(true)
        );
        let result = ev
            .eval(&["action.argv[2].startswith('echo foo123')"])
            .unwrap();
        assert_eq!(result.unpack_bool(), Some(true));
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3017 StarlarkRuleContextTest.testRunShellUsesHelperScriptForLongCommand
#[test]
fn test_run_shell_uses_helper_script_for_long_command() {
    let mut t = set_up();
    t.set_build_language_options(&["--incompatible_no_rule_outputs_param=false"]);
    // createRuleContext() gives us the context for a rule upon entry into its analysis function.
    // But we need to inspect the result of calling created_actions() after the rule context has
    // been modified by creating actions. So we'll call created_actions() from within the analysis
    // function and pass it along as a provider.
    let testing = testing_rule_definition();
    t.scratch.file(
        "test/rules.bzl",
        &[
            "load('//test:providers.bzl', 'AInfo')",
            "def _undertest_impl(ctx):",
            "  out1 = ctx.outputs.out1",
            "  out2 = ctx.outputs.out2",
            "  out3 = ctx.outputs.out3",
            "  ctx.actions.run_shell(outputs=[out1],",
            "                        command='( %s ; ) > $1' % (",
            "                            ' ; '.join(['echo xxx%d' % i for i in range(0, 7000)])),",
            "                        mnemonic='mnemonic1',",
            "                        arguments=[out1.path])",
            "  ctx.actions.run_shell(outputs=[out2],",
            "                        command='echo foo > ' + out2.path,",
            "                        mnemonic='mnemonic2')",
            "  ctx.actions.run_shell(outputs=[out3],",
            "                        command='( %s ; ) > $1' % (",
            "                            ' ; '.join(['echo yyy%d' % i for i in range(0, 7000)])),",
            "                        mnemonic='mnemonic3',",
            "                        arguments=[out3.path])",
            "  v = ctx.created_actions().by_file",
            "  return AInfo(v=v, out1=out1, out2=out2, out3=out3)",
            "",
            "undertest_rule = rule(",
            "    implementation=_undertest_impl,",
            "    outputs={'out1': '%{name}1.txt',",
            "             'out2': '%{name}2.txt',",
            "             'out3': '%{name}3.txt'},",
            "    _skylark_testable = True,",
            ")",
            &testing,
        ],
    );
    t.scratch.file("test/BUILD", &[&simple_build_definition()]);
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_a_info(ev);
        let map_unchecked = ev.eval(&["ruleContext.attr.dep[AInfo].v"]).unwrap();
        let map = starlark::values::dict::DictRef::from_value(map_unchecked)
            .expect("ClassCastException: Dict");
        let out1 = ev.eval(&["ruleContext.attr.dep[AInfo].out1"]).unwrap();
        let out2 = ev.eval(&["ruleContext.attr.dep[AInfo].out2"]).unwrap();
        let out3 = ev.eval(&["ruleContext.attr.dep[AInfo].out3"]).unwrap();
        // 5 actions in total: 3 SpawnActions and 2 FileWriteActions for the two long commands.
        assert_eq!(map.len(), 5);
        let spawn_action1 = action_of(map.get(out1).unwrap().expect("containsKey(out1)"));
        let spawn_action2 = action_of(map.get(out2).unwrap().expect("containsKey(out2)"));
        let spawn_action3 = action_of(map.get(out3).unwrap().expect("containsKey(out3)"));
        assert_eq!(spawn_action1.get_mnemonic(), "mnemonic1");
        assert_eq!(spawn_action2.get_mnemonic(), "mnemonic2");
        assert_eq!(spawn_action3.get_mnemonic(), "mnemonic3");
        let only = |inputs: std::sync::Arc<Vec<blaze_actions::Artifact>>, name: &str| {
            let matching: Vec<_> = inputs
                .iter()
                .filter(|a| a.get_filename() == name)
                .cloned()
                .collect();
            assert_eq!(matching.len(), 1, "getOnlyElement: {name}");
            matching.into_iter().next().unwrap()
        };
        let helper1 = only(spawn_action1.get_inputs().to_list(), "undertest.run_shell_0.sh");
        assert!(
            spawn_action2
                .get_inputs()
                .to_list()
                .iter()
                .all(|a| !a.get_filename().contains("run_shell_"))
        );
        let helper3 = only(spawn_action3.get_inputs().to_list(), "undertest.run_shell_2.sh");
        // map.containsKey(helper): the File values of the helper scripts.
        let file_key = |helper: &blaze_actions::Artifact| {
            map.iter()
                .find(|(k, _)| {
                    blaze_actions::analysis::starlark::starlark_file::artifact_from_value(*k)
                        .is_some_and(|a| a == *helper)
                })
                .map(|(_, v)| v)
                .expect("containsKey(helper)")
        };
        let action4 = action_of(file_key(&helper1));
        let action5 = action_of(file_key(&helper3));
        let contents = |a: &blaze_actions::ActionRef| {
            a.as_any()
                .downcast_ref::<blaze_actions::analysis::actions::file_write_action::FileWriteAction>()
                .expect("ClassCastException: FileWriteAction")
                .get_file_contents()
        };
        assert!(contents(&action4).contains("echo xxx6999 ;"));
        assert!(contents(&action5).contains("echo yyy6999 ;"));
    });
}

/// The `action.content` checks of the file-write tests: a string equal to `expected`.
fn assert_content(ev: &mut blaze_analysis::starlark::testing::RuleContextEval, expected: &str) {
    let content_unchecked = ev.eval(&["action.content"]).unwrap();
    assert_eq!(content_unchecked.unpack_str(), Some(expected));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3133 StarlarkRuleContextTest.testFileWriteActionInterface
#[test]
fn test_file_write_action_interface() {
    let mut t = set_up();
    write_simple_under_test(
        &t,
        true,
        &["ctx.actions.write(output=out, content='foo123')"],
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        assert_eq!(eval_str(ev, "type(action)"), "Action");
        assert_eq!(eval_str(ev, "action.mnemonic"), "FileWrite");
        assert_content(ev, "foo123");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3153 StarlarkRuleContextTest.testFileWriteActionInterfaceWithCustomMnemonic
#[test]
fn test_file_write_action_interface_with_custom_mnemonic() {
    let mut t = set_up();
    write_simple_under_test(
        &t,
        true,
        &["ctx.actions.write(output=out, content='foo123', mnemonic='MyWrite')"],
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        assert_eq!(eval_str(ev, "type(action)"), "Action");
        assert_eq!(eval_str(ev, "action.mnemonic"), "MyWrite");
        assert_content(ev, "foo123");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3174 StarlarkRuleContextTest.testFileWriteActionInterfaceWithArgs
#[test]
fn test_file_write_action_interface_with_args() {
    let mut t = set_up();
    write_simple_under_test(
        &t,
        true,
        &[
            "args = ctx.actions.args()",
            "args.add('foo123')",
            "ctx.actions.write(output=out, content=args)",
        ],
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        assert_eq!(eval_str(ev, "type(action)"), "Action");
        assert_eq!(eval_str(ev, "action.mnemonic"), "FileWrite");
        // Args content ends the file with a newline
        assert_content(ev, "foo123\n");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3198 StarlarkRuleContextTest.testFileWriteActionInterfaceWithArgsAndCustomMnemonic
#[test]
fn test_file_write_action_interface_with_args_and_custom_mnemonic() {
    let mut t = set_up();
    write_simple_under_test(
        &t,
        true,
        &[
            "args = ctx.actions.args()",
            "args.add('foo123')",
            "ctx.actions.write(output=out, content=args, mnemonic='MyWrite')",
        ],
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        assert_eq!(eval_str(ev, "type(action)"), "Action");
        assert_eq!(eval_str(ev, "action.mnemonic"), "MyWrite");
        // Args content ends the file with a newline
        assert_content(ev, "foo123\n");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3222 StarlarkRuleContextTest.testFileWriteActionInterfaceWithArgsAndSupportsPathMapping
#[test]
fn test_file_write_action_interface_with_args_and_supports_path_mapping() {
    let mut t = set_up();
    t.use_configuration(&["--experimental_output_paths=strip"]);
    write_simple_under_test(
        &t,
        true,
        &[
            "args = ctx.actions.args()",
            "args.add('foo123')",
            "ctx.actions.write(output=out, content=args, execution_requirements={'supports-path-mapping': ''})",
        ],
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        let action = action_of(ev.eval(&["action"]).unwrap());
        assert_eq!(eval_str(ev, "type(action)"), "Action");
        assert_eq!(
            action
                .get_execution_info()
                .get("supports-path-mapping")
                .map(String::as_str),
            Some("")
        );
        // Args content ends the file with a newline
        assert_content(ev, "foo123\n");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3249 StarlarkRuleContextTest.testFileWriteActionInterfaceWithArgsContainingTreeArtifact
#[test]
fn test_file_write_action_interface_with_args_containing_tree_artifact() {
    let mut t = set_up();
    write_simple_under_test(
        &t,
        true,
        &[
            "directory = ctx.actions.declare_directory('dir')",
            "ctx.actions.run_shell(",
            "    outputs = [directory],",
            "    command = 'mkdir {out}'",
            ")",
            "args = ctx.actions.args()",
            "args.add_all([directory])",
            "ctx.actions.write(output=out, content=args)",
        ],
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        assert_eq!(eval_str(ev, "type(action)"), "Action");
        // If the Args contain a directory File that needs to be expanded, the contents are not
        // known at analysis time.
        assert!(ev.eval(&["action.content"]).unwrap().is_none());
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3277 StarlarkRuleContextTest.testFileWriteActionInterfaceWithArgsExpansionError
#[test]
fn test_file_write_action_interface_with_args_expansion_error() {
    let mut t = set_up();
    write_simple_under_test(
        &t,
        true,
        &[
            "args = ctx.actions.args()",
            "args.add_all(['args expansion error message'], map_each = fail_with_message)",
            "ctx.actions.write(output=out, content=args)",
        ],
    );
    let expected_frame =
        t.ws("File \"/workspace/test/rules.bzl\", line 2, column 9, in fail_with_message");
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        assert_eq!(eval_str(ev, "type(action)"), "Action");
        // If there's a failure when expanding Args, that error message is propagated.
        let e = ev
            .eval(&["action.content"])
            .expect_err("Should be an error expanding action.content");
        // stack=[fail_with_message@rules.bzl:2, fail@<builtin>]
        assert!(
            e.message.contains("Error expanding command line:"),
            "{}",
            e.message
        );
        assert!(e.message.contains(&expected_frame), "{}", e.message);
        assert!(
            e.message
                .contains("Error in fail: args expansion error message"),
            "{}",
            e.message
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3367 StarlarkRuleContextTest.testArgsMapEachFunctionAllowClosure
#[test]
fn test_args_map_each_function_allow_closure() {
    // lambda
    let mut t = set_up();
    write_simple_under_test(
        &t,
        true,
        &[
            "def local_fn(x): return 'local:%s' % x",
            "args = ctx.actions.args()",
            "args.add_all(['a', 'b'], allow_closure=True, map_each=lambda x: 'lambda:%s' % x)",
            "args.add_joined(['c', 'd'], join_with=';', allow_closure=True, map_each=local_fn)",
            "args.set_param_file_format('multiline')",
            "ctx.actions.write(output=out, content=args)",
        ],
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        // Args content ends the file with a newline
        assert_content(ev, "lambda:a\nlambda:b\nlocal:c;local:d\n");
    });
}

/// The `PathMapper` of `testArgsMapEachWithPathMapper`: drops the second segment of an exec
/// path (`execPath.subFragment(0, 1).getRelative(execPath.subFragment(2))`).
struct StripConfig;

impl blaze_actions::actions::path_mapper::PathMapper for StripConfig {
    fn map(&self, exec_path: &blaze_vfs::PathFragment) -> blaze_vfs::PathFragment {
        exec_path
            .sub_fragment(0, 1)
            .get_relative(&exec_path.sub_fragment_from(2))
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3392 StarlarkRuleContextTest.testArgsMapEachWithPathMapper
// PORT: Java builds the unfrozen `Args` (`((Args) result).build(...)`) and runs `map_each` when
// `arguments(null, stripConfig)` reads it. Blaze runs the `map_each` of an unfrozen `Args` when it
// builds it (no path mapper is known then; declared deviation of `ctx.created_actions()`, response
// file 2026-12-03), so the test freezes the module first and builds the frozen `Args`, whose
// `map_each` runs at `arguments`, with the path mapper, as Java's does.
#[test]
fn test_args_map_each_with_path_mapper() {
    let mut t = set_up();
    write_simple_under_test(&t, true, &["ctx.actions.write(out, '')"]);
    let ((), module) = t.with_rule_context_eval_frozen("//test:testing", |ev| {
        let file1 = ev
            .eval(&["ruleContext.actions.declare_file('file1')"])
            .unwrap();
        ev.update("file1", file1);
        let file2 = ev
            .eval(&["ruleContext.actions.declare_file('dir/file2')"])
            .unwrap();
        ev.update("file2", file2);
        let result = ev
            .eval(&[concat!(
                "ruleContext.actions.args().add_all(",
                "  [file1, file2],",
                "  allow_closure=True,",
                "  map_each=lambda f: 'file:%s:%s:%s:%s:%s' % (",
                // Verify that mapped roots are comparable.
                "        f.path, f.dirname, f.root.path, type(f.root), f.root <= f.root)",
                ")"
            )])
            .unwrap();
        assert!(blaze_actions::analysis::starlark::args::is_args(result));
        ev.update("result", result);
    });
    let result = module.get("result").expect("result");
    let args = blaze_actions::analysis::starlark::args::build_args(&result, &mut || {
        blaze_cmdline::repository_mapping::EMPTY.clone()
    })
    .unwrap();
    let out = "bazel-out";
    assert_eq!(
        args.command_line
            .arguments_with(None, &StripConfig)
            .unwrap(),
        [
            format!("file:{out}/bin/test/file1:{out}/bin/test:{out}/bin:mapped_root:True"),
            format!("file:{out}/bin/test/dir/file2:{out}/bin/test/dir:{out}/bin:mapped_root:True"),
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3428 StarlarkRuleContextTest.testTemplateExpansionActionInterface
#[test]
fn test_template_expansion_action_interface() {
    let mut t = set_up();
    let testing = testing_rule_definition();
    t.scratch.file(
        "test/rules.bzl",
        &[
            "def _undertest_impl(ctx):",
            "  out = ctx.outputs.out",
            "  ctx.actions.expand_template(output=out,",
            "                              template=ctx.file.template, substitutions={'a': 'b'})",
            "undertest_rule = rule(",
            "  implementation = _undertest_impl,",
            "  outputs = {'out': '%{name}.txt'},",
            "  attrs = {'template': attr.label(allow_single_file=True)},",
            "  _skylark_testable = True,",
            ")",
            &testing,
        ],
    );
    t.scratch.file("test/template.txt", &["aaaaa", "bcdef"]);
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':rules.bzl', 'undertest_rule', 'testing_rule')",
            "undertest_rule(",
            "    name = 'undertest',",
            "    template = ':template.txt',",
            ")",
            "testing_rule(",
            "    name = 'testing',",
            "    dep = ':undertest',",
            ")",
        ],
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        assert_eq!(eval_str(ev, "type(action)"), "Action");
        assert_content(ev, "bbbbb\nbcdef\n");
        let substitutions_unchecked = ev.eval(&["action.substitutions"]).unwrap();
        assert_eq!(substitutions_unchecked.get_type(), "dict");
        assert_eval_equal(ev, "action.substitutions", "{'a': 'b'}");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3473 StarlarkRuleContextTest.setUpCoverageInstrumentedTest
fn set_up_coverage_instrumented_test(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "test/BUILD",
        &[
            r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")"#,
            "cc_library(",
            "  name = 'foo',",
            "  srcs = ['foo.cc'],",
            "  deps = [':bar'],",
            ")",
            "cc_library(",
            "  name = 'bar',",
            "  srcs = ['bar.cc'],",
            ")",
        ],
    );
}

/// The coverage tests: `ev.eval(expr)` with `options` for the rule context of `label`.
fn coverage_instrumented(options: &[&str], label: &str, expr: &str) -> Option<bool> {
    let mut t = set_up();
    set_up_coverage_instrumented_test(&mut t);
    t.use_configuration(options);
    t.with_rule_context_eval(label, |ev| ev.eval(&[expr]).unwrap().unpack_bool())
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3490 StarlarkRuleContextTest.testCoverageInstrumentedCoverageDisabled
#[test]
fn test_coverage_instrumented_coverage_disabled() {
    let result = coverage_instrumented(
        &["--nocollect_code_coverage", "--instrumentation_filter=."],
        "//test:foo",
        "ruleContext.coverage_instrumented()",
    );
    assert_eq!(result, Some(false));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3500 StarlarkRuleContextTest.testCoverageInstrumentedFalseForSourceFileLabel
#[test]
fn test_coverage_instrumented_false_for_source_file_label() {
    let result = coverage_instrumented(
        &["--collect_code_coverage", "--instrumentation_filter=."],
        "//test:foo",
        "ruleContext.coverage_instrumented(ruleContext.attr.srcs[0])",
    );
    assert_eq!(result, Some(false));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3509 StarlarkRuleContextTest.testCoverageInstrumentedDoesNotMatchFilter
#[test]
fn test_coverage_instrumented_does_not_match_filter() {
    let result = coverage_instrumented(
        &["--collect_code_coverage", "--instrumentation_filter=:foo"],
        "//test:bar",
        "ruleContext.coverage_instrumented()",
    );
    assert_eq!(result, Some(false));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3518 StarlarkRuleContextTest.testCoverageInstrumentedMatchesFilter
#[test]
fn test_coverage_instrumented_matches_filter() {
    let result = coverage_instrumented(
        &["--collect_code_coverage", "--instrumentation_filter=:foo"],
        "//test:foo",
        "ruleContext.coverage_instrumented()",
    );
    assert_eq!(result, Some(true));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3527 StarlarkRuleContextTest.testCoverageInstrumentedDoesNotMatchFilterNonDefaultLabel
#[test]
fn test_coverage_instrumented_does_not_match_filter_non_default_label() {
    // //test:bar does not match :foo, though //test:foo would.
    let result = coverage_instrumented(
        &["--collect_code_coverage", "--instrumentation_filter=:foo"],
        "//test:foo",
        "ruleContext.coverage_instrumented(ruleContext.attr.deps[0])",
    );
    assert_eq!(result, Some(false));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3537 StarlarkRuleContextTest.testCoverageInstrumentedMatchesFilterNonDefaultLabel
#[test]
fn test_coverage_instrumented_matches_filter_non_default_label() {
    // //test:bar does match :bar, though //test:foo would not.
    let result = coverage_instrumented(
        &["--collect_code_coverage", "--instrumentation_filter=:bar"],
        "//test:foo",
        "ruleContext.coverage_instrumented(ruleContext.attr.deps[0])",
    );
    assert_eq!(result, Some(true));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3548 StarlarkRuleContextTest.CTX_ATTRIBUTES
const CTX_ATTRIBUTES: &[&str] = &[
    "attr",
    "split_attr",
    "executable",
    "file",
    "files",
    "workspace_name",
    "label",
    "fragments",
    "configuration",
    "coverage_instrumented(dep)",
    "features",
    "bin_dir",
    "genfiles_dir",
    "outputs",
    "rule",
    "aspect_ids",
    "var",
    "tokenize('foo')",
    "actions.declare_file('foo.txt')",
    "actions.declare_file('foo.txt', sibling = file)",
    "actions.declare_directory('foo.txt')",
    "actions.declare_directory('foo.txt', sibling = file)",
    "actions.do_nothing(mnemonic = 'foo', inputs = [file])",
    "actions.expand_template(template = file, output = file, substitutions = {})",
    "actions.run(executable = file, outputs = [file])",
    "actions.run_shell(command = 'foo', outputs = [file])",
    "actions.write(file, 'foo')",
    "check_placeholders('foo', [])",
    "build_file_path",
    "runfiles()",
    "resolve_command(command = 'foo')",
    "resolve_tools()",
];

/// `Iterables.get(Splitter.on('(').split(attribute), 0)`.
fn attribute_name(attribute: &str) -> &str {
    attribute.split('(').next().unwrap()
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3583 StarlarkRuleContextTest.testFrozenRuleContextHasInaccessibleAttributes
#[test]
fn test_frozen_rule_context_has_inaccessible_attributes() {
    let mut t = set_up();
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:rules.bzl', 'main_rule', 'dep_rule')",
            "dep_rule(name = 'dep')",
            "main_rule(name = 'main', deps = [':dep'])",
        ],
    );
    t.scratch.file("test/rules.bzl", &[]);
    for attribute in CTX_ATTRIBUTES {
        let access = format!("  foo = dep[MyInfo].dep_ctx.{attribute}");
        t.scratch.overwrite_file(
            "test/rules.bzl",
            &[
                "load('//myinfo:myinfo.bzl', 'MyInfo')",
                "def _main_impl(ctx):",
                "  dep = ctx.attr.deps[0]",
                "  file = ctx.outputs.file",
                &access,
                "main_rule = rule(",
                "  implementation = _main_impl,",
                "  attrs = {",
                "    'deps': attr.label_list()",
                "  },",
                "  outputs = {'file': 'output.txt'},",
                ")",
                "def _dep_impl(ctx):",
                "  return MyInfo(dep_ctx = ctx)",
                "dep_rule = rule(implementation = _dep_impl)",
            ],
        );
        // initializeSkyframeExecutor(): a fresh executor.
        t.invalidate_packages();
        let e = assert_fail_fast(&mut t, "//test:main");
        let expected = format!(
            "cannot access field or method '{}' of rule context for '//test:dep' outside of its \
             own rule implementation function",
            attribute_name(attribute)
        );
        assert!(
            e.contains(&expected),
            "Should have been unable to access dep_ctx.{attribute}: {e}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:3628 StarlarkRuleContextTest.testFrozenRuleContextForAspectsHasInaccessibleAttributes
#[test]
fn test_frozen_rule_context_for_aspects_has_inaccessible_attributes() {
    let mut t = set_up();
    let mut attributes: Vec<&str> = CTX_ATTRIBUTES.to_vec();
    attributes.extend([
        "rule.attr",
        "rule.executable",
        "rule.file",
        "rule.files",
        "rule.kind",
    ]);
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:rules.bzl', 'my_rule')",
            "my_rule(name = 'dep')",
            "my_rule(name = 'mid', deps = [':dep'])",
            "my_rule(name = 'main', deps = [':mid'])",
        ],
    );
    t.scratch.file("test/rules.bzl", &[]);
    for attribute in attributes {
        let access = format!(
            "    foo = dep[MyInfo].{}{attribute}",
            if attribute.starts_with("rule.") {
                ""
            } else {
                "ctx."
            }
        );
        t.scratch.overwrite_file(
            "test/rules.bzl",
            &[
                "MyInfo = provider()",
                "def _rule_impl(ctx):",
                "  pass",
                "def _aspect_impl(target, ctx):",
                "  if ctx.rule.attr.deps:",
                "    dep = ctx.rule.attr.deps[0]",
                "    file = ctx.actions.declare_file('file.txt')",
                &access,
                "  return MyInfo(ctx = ctx, rule=ctx.rule)",
                "MyAspect = aspect(implementation=_aspect_impl)",
                "my_rule = rule(",
                "  implementation = _rule_impl,",
                "  attrs = {",
                "    'deps': attr.label_list(aspects = [MyAspect])",
                "  },",
                ")",
            ],
        );
        t.remove_fail_fast_handler();
        t.invalidate_packages();
        t.get_configured_target("//test:main");
        // Typical value of e.getMessage():
        //
        // ERROR /workspace/test/BUILD:3:8: \
        //   in //test:rules.bzl%MyAspect aspect on my_rule rule //test:mid:
        // Traceback (most recent call last):
        //        File "/workspace/test/BUILD", line 3, column 8, in //test:rules.bzl%MyAspect
        //        File "/workspace/test/rules.bzl", line 7, column 18, in _aspect_impl
        // Error: cannot access field or method 'attr' of rule context for '//test:dep' \
        // outside of its own rule implementation function
        t.assert_contains_event(&format!(
            "cannot access field or method '{}' of rule context for '//test:dep' outside of its \
             own rule implementation function",
            attribute_name(attribute)
        ));
    }
}

/// The `result` provider of `//something:nectarine` and its exec groups' toolchain contexts
/// (`getToolchainCollectionForTesting()`), as the two exec group tests read them.
fn nectarine_exec_groups(
    t: &mut BuildViewTestCase,
) -> (
    Option<String>,
    blaze_analysis::toolchains::ToolchainCollection<
        blaze_analysis::toolchains::ResolvedToolchainContext,
    >,
) {
    let target = t
        .get_configured_target("//something:nectarine")
        .expect("configured target");
    let info = BuildViewTestCase::get_starlark_provider(&target, "//something:defs.bzl", "result")
        .expect("result");
    let info = blaze_starlark::structs::StarlarkInfo::from_value(info.value())
        .expect("ClassCastException: StructImpl");
    let toolchain_value = info
        .get_field("toolchain_value")
        .and_then(|v| v.unpack_str().map(str::to_owned));
    let exec_groups = info.get_field("exec_groups").expect("exec_groups");
    let collection = starlark::values::ValueLike::downcast_ref::<
        blaze_analysis::starlark::starlark_toolchain_context::StarlarkExecGroupCollection,
    >(exec_groups)
    .expect("isInstanceOf(StarlarkExecGroupCollection)")
    .get_toolchain_collection_for_testing()
    .expect("a rule's exec group collection")
    .clone();
    (toolchain_value, collection)
}

/// `assertThat(toolchainContexts.keySet()).containsExactly(names)`, the default group's
/// `toolchainTypes()` empty, and the `resolvedToolchainLabels()` of `groups` exactly
/// `//toolchain:foo`.
fn assert_exec_group_contexts(
    contexts: &blaze_analysis::toolchains::ToolchainCollection<
        blaze_analysis::toolchains::ResolvedToolchainContext,
    >,
    names: &[&str],
    groups: &[&str],
) {
    use blaze_analysis::toolchains::toolchain_context::ToolchainContext;
    use blaze_packages::rule_class::declared_exec_group::DEFAULT_EXEC_GROUP_NAME;
    let map = contexts.context_map();
    let mut keys: Vec<&str> = map.keys().map(String::as_str).collect();
    keys.sort();
    let mut expected: Vec<&str> = names.to_vec();
    expected.sort();
    assert_eq!(keys, expected);
    assert!(map[DEFAULT_EXEC_GROUP_NAME].toolchain_types().is_empty());
    for group in groups {
        assert_eq!(
            map[*group].resolved_toolchain_labels(),
            [blaze_cmdline::Label::parse_canonical("//toolchain:foo").unwrap()],
            "{group}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4117 StarlarkRuleContextTest.testExecGroup_toolchain
#[test]
fn test_exec_group_toolchain() {
    use blaze_packages::rule_class::declared_exec_group::DEFAULT_EXEC_GROUP_NAME;
    let mut t = set_up();
    write_exec_groups(&mut t);
    let (toolchain_value, contexts) = nectarine_exec_groups(&mut t);
    assert_eq!(toolchain_value.as_deref(), Some("foo"));
    assert_exec_group_contexts(
        &contexts,
        &[DEFAULT_EXEC_GROUP_NAME, "dragonfruit"],
        &["dragonfruit"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4142 StarlarkRuleContextTest.testExecGroup_duplicateToolchainType
#[test]
fn test_exec_group_duplicate_toolchain_type() {
    use blaze_packages::rule_class::declared_exec_group::DEFAULT_EXEC_GROUP_NAME;
    let mut t = set_up();
    create_toolchains(&mut t);
    create_platforms(&mut t);
    t.scratch.file(
        "something/defs.bzl",
        &[
            "result = provider()",
            "def _impl(ctx):",
            "  exec_groups = ctx.exec_groups",
            "  toolchain = ctx.exec_groups['dragonfruit'].toolchains['//rule:toolchain_type']",
            "  return [result(",
            "    toolchain_value = toolchain.value,",
            "    exec_groups = exec_groups,",
            "  )]",
            "use_exec_groups = rule(",
            "  implementation = _impl,",
            "  exec_groups = {",
            "    'dragonfruit': exec_group(toolchains = ['//rule:toolchain_type']),",
            "    'passionfruit': exec_group(",
            "      toolchains = ['//rule:toolchain_type'],",
            "      exec_compatible_with = ['//something:extra'],",
            "    ),",
            "  },",
            ")",
        ],
    );
    t.scratch.file(
        "something/BUILD",
        &[
            "constraint_setting(name = 'setting', default_constraint_value = ':extra')",
            "constraint_value(name = 'extra', constraint_setting = ':setting')",
            "load('//something:defs.bzl', 'use_exec_groups')",
            "use_exec_groups(name = 'nectarine')",
        ],
    );
    t.use_configuration(&[
        "--extra_toolchains=//toolchain:foo_toolchain,//toolchain:bar_toolchain",
        "--platforms=//platform:platform_1",
    ]);
    let (toolchain_value, contexts) = nectarine_exec_groups(&mut t);
    assert_eq!(toolchain_value.as_deref(), Some("foo"));
    assert_exec_group_contexts(
        &contexts,
        &[DEFAULT_EXEC_GROUP_NAME, "dragonfruit", "passionfruit"],
        &["dragonfruit", "passionfruit"],
    );
}

/// The `@foo` repository of the build_file_path tests (`/foo` in Java, see
/// [`outside_workspace`]).
fn write_foo_repository(t: &mut BuildViewTestCase) {
    let foo = outside_workspace(t, "foo");
    t.scratch
        .file(&format!("{foo}/MODULE.bazel"), &["module(name='foo')"]);
    t.scratch.file(
        &format!("{foo}/bar/BUILD"),
        &["genrule(name = 'baz', cmd = 'dummy_cmd', outs = ['a.txt'])"],
    );
    let override_line = format!("local_path_override(module_name='foo', path='{foo}')");
    t.scratch.overwrite_file(
        "MODULE.bazel",
        &["bazel_dep(name='foo')", override_line.as_str()],
    );
    t.invalidate_packages();
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4274 StarlarkRuleContextTest.testBuildFilePath
#[test]
fn test_build_file_path() {
    let mut t = set_up();
    write_foo_repository(&mut t);
    t.with_rule_context_eval("@@foo+//bar:baz", |ev| {
        assert_eq!(eval_str(ev, "ruleContext.build_file_path"), "bar/BUILD");
        // The reason `build_file_path` should be deprecated. It's just another trivial knob on
        // `ctx`. The results are always the same as `ctx.label.package + '/BUILD'`
        assert_eq!(
            eval_str(ev, "ruleContext.label.package + '/BUILD'"),
            "bar/BUILD"
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4296 StarlarkRuleContextTest.testStopExportingBuildFilePath
#[test]
fn test_stop_exporting_build_file_path() {
    let mut t = set_up();
    write_foo_repository(&mut t);
    t.set_build_language_options(&["--incompatible_stop_exporting_build_file_path"]);
    t.with_rule_context_eval("@@foo+//bar:baz", |ev| {
        let eval_exception = ev
            .eval(&["ruleContext.build_file_path"])
            .expect_err("EvalException");
        assert_eq!(
            eval_exception.message,
            "Use ctx.label.package + '/BUILD' instead of ctx.build_file_path.\nUse \
             --incompatible_stop_exporting_build_file_path=false to temporarily disable this \
             check."
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4321 StarlarkRuleContextTest.testDisallowCtxResolveTools
#[test]
fn test_disallow_ctx_resolve_tools() {
    let mut t = set_up();
    t.scratch.file(
        "pkg/BUILD",
        &["genrule(name = 'foo', cmd = 'dummy_cmd', outs = ['a.txt'])"],
    );
    t.set_build_language_options(&["--incompatible_disallow_ctx_resolve_tools"]);
    t.with_rule_context_eval("//pkg:foo", |ev| {
        let eval_exception = ev
            .eval(&["ruleContext.resolve_tools()"])
            .expect_err("EvalException");
        assert_eq!(
            eval_exception.message,
            "Pass an executable or tools argument to ctx.actions.run or ctx.actions.run_shell \
             instead of calling ctx.resolve_tools.\nUse \
             --noincompatible_disallow_ctx_resolve_tools to temporarily disable this check."
        );
    });
}

/// The files of the computed-substitution tests: `test/rules.bzl` (`rule_lines`, then
/// `testingRuleDefinition`), the template's lines and `test/BUILD` with `srcs` when given.
fn write_computed_substitution_test(
    t: &BuildViewTestCase,
    rule_lines: &[&str],
    template_lines: &[&str],
    srcs: Option<&str>,
) {
    let testing = testing_rule_definition();
    let mut lines: Vec<&str> = rule_lines.to_vec();
    lines.push(&testing);
    t.scratch.file("test/rules.bzl", &lines);
    t.scratch.file("test/template.txt", template_lines);
    let srcs_line = srcs.map(|s| format!("    srcs = {s},"));
    let mut build = vec![
        "load(':rules.bzl', 'undertest_rule', 'testing_rule')",
        "undertest_rule(",
        "    name = 'undertest',",
        "    template = ':template.txt',",
    ];
    if let Some(l) = &srcs_line {
        build.push(l);
    }
    build.extend([
        ")",
        "testing_rule(",
        "    name = 'testing',",
        "    dep = ':undertest',",
        ")",
    ]);
    t.scratch.file("test/BUILD", &build);
}

/// The `undertest_rule` definition lines of the computed-substitution tests after
/// `_undertest_impl`: `attrs` with `template` (and `srcs` when `with_srcs`).
fn undertest_rule_lines(with_srcs: bool) -> Vec<&'static str> {
    let mut lines = vec![
        "undertest_rule = rule(",
        "  implementation = _undertest_impl,",
        "  outputs = {'out': '%{name}.txt'},",
    ];
    if with_srcs {
        lines.extend([
            "  attrs = {'template': attr.label(allow_single_file=True),",
            "           'srcs':attr.label_list(allow_files=True)",
            "           },",
        ]);
    } else {
        lines.push("  attrs = {'template': attr.label(allow_single_file=True),},");
    }
    lines.extend(["  _skylark_testable = True,", ")"]);
    lines
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4398 StarlarkRuleContextTest.testTemplateExpansionComputedSubstitution
#[test]
fn test_template_expansion_computed_substitution() {
    let mut t = set_up();
    let mut rule_lines = vec![
        "def _artifact_to_basename(file):",
        "  return file.basename if file.basename != 'ignored.txt' else None",
        "",
        "def _undertest_impl(ctx):",
        "  template_dict = ctx.actions.template_dict()",
        "  template_dict.add('a', 'X')",
        "  template_dict.add_joined('td_files_key', depset(ctx.files.srcs),",
        "                           map_each = _artifact_to_basename,",
        "                           join_with = '%%',",
        "                           format_joined = 'header/%s/footer',",
        "                          )",
        "  ctx.actions.expand_template(output=ctx.outputs.out,",
        "                              template=ctx.file.template,",
        "                              substitutions={'b': 'Y'},",
        "                              computed_substitutions=template_dict,",
        "                              )",
    ];
    rule_lines.extend(undertest_rule_lines(true));
    write_computed_substitution_test(
        &t,
        &rule_lines,
        &["aaaaa", "bbb-pqr", "td_files_key"],
        Some("['foo.txt', 'bar.txt', 'baz.txt', 'ignored.txt']"),
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        assert_eq!(eval_str(ev, "type(action)"), "Action");
        assert_content(
            ev,
            "XXXXX\nYYY-pqr\nheader/foo.txt%%bar.txt%%baz.txt/footer\n",
        );
        let substitutions_unchecked = ev.eval(&["action.substitutions"]).unwrap();
        assert_eq!(substitutions_unchecked.get_type(), "dict");
        assert_eval_equal(
            ev,
            "action.substitutions",
            "{'a': 'X', 'b': 'Y', 'td_files_key': 'header/foo.txt%%bar.txt%%baz.txt/footer'}",
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4464 StarlarkRuleContextTest.testTemplateExpansionComputedSubstitutionWithUniquify
#[test]
fn test_template_expansion_computed_substitution_with_uniquify() {
    let mut t = set_up();
    let mut rule_lines = vec![
        "def _artifact_to_extension(file):",
        "  return file.extension",
        "",
        "def _undertest_impl(ctx):",
        "  template_dict = ctx.actions.template_dict()",
        "  template_dict.add_joined('exts', depset(ctx.files.srcs),",
        "                           map_each = _artifact_to_extension,",
        "                           uniquify = True,",
        "                           join_with = '%%',",
        "                          )",
        "  ctx.actions.expand_template(output=ctx.outputs.out,",
        "                              template=ctx.file.template,",
        "                              computed_substitutions=template_dict,",
        "                              )",
    ];
    rule_lines.extend(undertest_rule_lines(true));
    write_computed_substitution_test(
        &t,
        &rule_lines,
        &["exts", "exts"],
        Some("['foo.txt', 'bar.log', 'baz.txt', 'bak.exe', 'far.sh', 'boo.sh']"),
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        assert_eq!(eval_str(ev, "type(action)"), "Action");
        assert_content(ev, "txt%%log%%exe%%sh\ntxt%%log%%exe%%sh\n");
        let substitutions_unchecked = ev.eval(&["action.substitutions"]).unwrap();
        assert_eq!(substitutions_unchecked.get_type(), "dict");
        assert_eval_equal(ev, "action.substitutions", "{'exts': 'txt%%log%%exe%%sh'}");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4522 StarlarkRuleContextTest.testTemplateExpansionComputedSubstitutionWithUniquifyAndListMapEach
#[test]
fn test_template_expansion_computed_substitution_with_uniquify_and_list_map_each() {
    let mut t = set_up();
    let mut rule_lines = vec![
        "def _artifact_to_extension(file):",
        "  if file.extension == 'sh':",
        "    return [file.extension]",
        "  return [file.extension, '.' + file.extension]",
        "",
        "def _undertest_impl(ctx):",
        "  template_dict = ctx.actions.template_dict()",
        "  template_dict.add_joined('exts', depset(ctx.files.srcs),",
        "                           map_each = _artifact_to_extension,",
        "                           uniquify = True,",
        "                           join_with = '%%',",
        "                          )",
        "  ctx.actions.expand_template(output=ctx.outputs.out,",
        "                              template=ctx.file.template,",
        "                              computed_substitutions=template_dict,",
        "                              )",
    ];
    rule_lines.extend(undertest_rule_lines(true));
    write_computed_substitution_test(
        &t,
        &rule_lines,
        &["exts", "exts"],
        Some("['foo.txt', 'bar.log', 'baz.txt', 'bak.exe', 'far.sh', 'boo.sh']"),
    );
    t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        assert_eq!(eval_str(ev, "type(action)"), "Action");
        assert_content(
            ev,
            "txt%%.txt%%log%%.log%%exe%%.exe%%sh\ntxt%%.txt%%log%%.log%%exe%%.exe%%sh\n",
        );
        let substitutions_unchecked = ev.eval(&["action.substitutions"]).unwrap();
        assert_eq!(substitutions_unchecked.get_type(), "dict");
        assert_eval_equal(
            ev,
            "action.substitutions",
            "{'exts': 'txt%%.txt%%log%%.log%%exe%%.exe%%sh'}",
        );
    });
}

/// The computed-substitution tests whose `action.content` fails: `map_fn_lines` define the
/// function, `key` and `map_each` are the `add_joined` arguments; the `EvalException` message
/// must equal `expected` (`/workspace` is the test's workspace).
fn computed_substitution_content_error(
    map_fn_lines: &[&str],
    key: &str,
    map_each: &str,
    template_lines: &[&str],
    expected: &str,
) {
    let mut t = set_up();
    let add_joined = format!("  template_dict.add_joined('{key}', depset(ctx.files.template),");
    let map_each_line = format!("                           map_each = {map_each},");
    let mut rule_lines: Vec<&str> = map_fn_lines.to_vec();
    rule_lines.extend([
        "",
        "def _undertest_impl(ctx):",
        "  template_dict = ctx.actions.template_dict()",
        &add_joined,
        &map_each_line,
        "                           join_with = '')",
        "  ctx.actions.expand_template(output=ctx.outputs.out,",
        "                              template=ctx.file.template,",
        "                              computed_substitutions=template_dict,",
        "                              )",
    ]);
    rule_lines.extend(undertest_rule_lines(false));
    write_computed_substitution_test(&t, &rule_lines, template_lines, None);
    let expected = t.ws(expected);
    let message = t.with_rule_context_eval("//test:testing", |ev| {
        bind_dep_file_and_action(ev);
        ev.eval(&["action.content"])
            .expect_err("EvalException")
            .message
    });
    assert_eq!(message, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4618 StarlarkRuleContextTest.testTemplateExpansionComputedSubstitutionNoParamMapEach
#[test]
fn test_template_expansion_computed_substitution_no_param_map_each() {
    computed_substitution_content_error(
        &["def no_args_func():", "  return 'magic-string'"],
        "%the_key%",
        "no_args_func",
        &["%the_key%"],
        "no_args_func() does not accept positional arguments, but got 1",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4667 StarlarkRuleContextTest.testTemplateExpansionComputedSubstitutionTwoParamMapEach
#[test]
fn test_template_expansion_computed_substitution_two_param_map_each() {
    computed_substitution_content_error(
        &["def two_args_func(arg1, arg2):", "  return 'magic-string'"],
        "%the_key%",
        "two_args_func",
        &["%the_key%"],
        "two_args_func() missing 1 required positional argument: arg2",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4716 StarlarkRuleContextTest.testTemplateExpansionComputedSubstitutionMapEachBadReturnType
#[test]
fn test_template_expansion_computed_substitution_map_each_bad_return_type() {
    computed_substitution_content_error(
        &["def file_to_owner_label(file):", "  return file.owner"],
        "%files%",
        "file_to_owner_label",
        &[],
        "Function provided to map_each must return string, None, or list of strings, but \
             returned type Label for key '%files%' and value: \
             File:[/workspace[source]]test/template.txt",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4768 StarlarkRuleContextTest.testTemplateExpansionComputedSubstitutionMapEachBadListReturnType
#[test]
fn test_template_expansion_computed_substitution_map_each_bad_list_return_type() {
    computed_substitution_content_error(
        &["def file_to_owner_label(file):", "  return [file.owner]"],
        "%files%",
        "file_to_owner_label",
        &[],
        "Function provided to map_each must return string, None, or list of strings, but \
             returned list containing element '//test:template.txt' of type Label for key \
             '%files%' and value: File:[/workspace[source]]test/template.txt",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4820 StarlarkRuleContextTest.testTemplateExpansionComputedSubstitutionMapEachMustBeTopLevel
#[test]
fn test_template_expansion_computed_substitution_map_each_must_be_top_level() {
    let mut t = set_up();
    let mut rule_lines = vec![
        "def _undertest_impl(ctx):",
        "",
        "  def file_to_shortpath(file):",
        "    return file.short_path",
        "",
        "  template_dict = ctx.actions.template_dict()",
        "  template_dict.add_joined('%files%', depset(ctx.files.template),",
        "                           map_each = file_to_shortpath,",
        "                           join_with = '')",
        "  ctx.actions.expand_template(output=ctx.outputs.out,",
        "                              template=ctx.file.template,",
        "                              computed_substitutions=template_dict,",
        "                              )",
    ];
    rule_lines.extend(undertest_rule_lines(false));
    write_computed_substitution_test(&t, &rule_lines, &[], None);
    t.check_error_for_label(
        "//test:testing",
        "must be declared by a top-level def statement",
    );
}

/// `transformFile_correctActionGenerated` with `apiMethod`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4862 StarlarkRuleContextTest.transformFile_correctActionGenerated
fn transform_file_correct_action_generated(api_method: &str) {
    let volatile_and_execute_unconditionally = api_method == "ctx.actions.transform_version_file";
    let mut t = set_up();
    let call = format!(
        "  output = {api_method}(transform_func = t, template = ctx.file.template, \
         output_file_name = 'buildinfo.h')"
    );
    let testing = testing_rule_definition();
    t.scratch.file(
        "test/rules.bzl",
        &[
            "def t(d):",
            " r = {}",
            " r['{NAME}'] = d['name'] + '_foo'",
            " r['{CLIENT}'] = d['client'] + '_c'",
            " return r",
            "def _buildinfo_impl(ctx):",
            &call,
            "  return DefaultInfo(files = depset([output]))",
            "buildinfo_rule = rule(",
            "  implementation = _buildinfo_impl,",
            "  attrs = {'template': attr.label(allow_single_file=True)},",
            ")",
            &testing,
        ],
    );
    t.scratch.file(
        "test/template.txt",
        &["#define NAME {NAME}", "#define CLIENT {CLIENT}"],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':rules.bzl', 'buildinfo_rule')",
            "buildinfo_rule(",
            "    name = 'generating_target',",
            "    template = ':template.txt',",
            ")",
        ],
    );
    let build_info = t
        .get_configured_target("//test:generating_target")
        .expect("configured target");
    let build_info_artifact = crate::testing::get_files_to_build(&build_info)
        .get_singleton()
        .clone();
    let build_info_action = t
        .get_generating_action(&build_info_artifact)
        .expect("generating action");
    assert!(
        build_info_action
            .as_any()
            .downcast_ref::<blaze_actions::analysis::actions::build_info_file_write_action::BuildInfoFileWriteAction>()
            .is_some(),
        "ClassCastException: BuildInfoFileWriteAction"
    );
    assert_eq!(build_info_artifact.get_filename(), "buildinfo.h");
    assert_eq!(
        build_info_artifact.is_constant_metadata(),
        volatile_and_execute_unconditionally
    );
    assert_eq!(build_info_action.get_mnemonic(), "TranslateBuildInfo");
    assert_eq!(
        build_info_action.execute_unconditionally(),
        volatile_and_execute_unconditionally
    );
    assert_eq!(
        build_info_action.is_volatile(),
        volatile_and_execute_unconditionally
    );
    let inputs = build_info_action.get_inputs().to_list();
    assert!(
        t.artifacts_to_strings(inputs.iter())
            .contains("src test/template.txt")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4862 StarlarkRuleContextTest.transformFile_correctActionGenerated
#[test]
fn transform_file_correct_action_generated_transform_info_file() {
    transform_file_correct_action_generated("ctx.actions.transform_info_file");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4862 StarlarkRuleContextTest.transformFile_correctActionGenerated
#[test]
fn transform_file_correct_action_generated_transform_version_file() {
    transform_file_correct_action_generated("ctx.actions.transform_version_file");
}

/// `transformFile_cannotBeAccessedOutsideOfAllowlist` with `apiMethod`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4914 StarlarkRuleContextTest.transformFile_cannotBeAccessedOutsideOfAllowlist
fn transform_file_cannot_be_accessed_outside_of_allowlist(api_method: &str) {
    let mut t = set_up();
    let call = format!(
        "  output = {api_method}(transform_func = t, template = ctx.file.template, \
         output_file_name = 'buildinfo.h')"
    );
    let testing = testing_rule_definition();
    t.scratch.file(
        "some_dir/rules.bzl",
        &[
            "def t(d):",
            " pass",
            "def _buildinfo_impl(ctx):",
            &call,
            "  return DefaultInfo(files = depset([output]))",
            "buildinfo_rule = rule(",
            "  implementation = _buildinfo_impl,",
            "  attrs = {'template': attr.label(allow_single_file=True)},",
            ")",
            &testing,
        ],
    );
    t.scratch.file("some_dir/template.txt", &[""]);
    t.check_error(
        "some_dir",
        "generating_target",
        "file '//some_dir:rules.bzl' cannot use private API",
        &[
            "load(':rules.bzl', 'buildinfo_rule')",
            "buildinfo_rule(",
            "    name = 'generating_target',",
            "    template = ':template.txt',",
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4914 StarlarkRuleContextTest.transformFile_cannotBeAccessedOutsideOfAllowlist
#[test]
fn transform_file_cannot_be_accessed_outside_of_allowlist_transform_version_file() {
    transform_file_cannot_be_accessed_outside_of_allowlist("ctx.actions.transform_version_file");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:4914 StarlarkRuleContextTest.transformFile_cannotBeAccessedOutsideOfAllowlist
#[test]
fn transform_file_cannot_be_accessed_outside_of_allowlist_transform_info_file() {
    transform_file_cannot_be_accessed_outside_of_allowlist("ctx.actions.transform_info_file");
}

/// `testStringSetFlag(defaultValue, repeatable, cmdValue, expectedValue)`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:5023 StarlarkRuleContextTest.testStringSetFlag
fn string_set_flag(
    default_value: &[&str],
    repeatable: bool,
    cmd_value: Option<&[&str]>,
    expected_value: &[&str],
) {
    use std::collections::BTreeSet;
    let mut t = set_up();
    let bzl = format!(
        r#"BuildSettingInfo = provider(fields = ['name', 'value'])
def _impl(ctx):
  if type(ctx.build_setting_value) != "set":
    fail("expected value of type 'set(string)' for attribute 'build_setting_value', but got {{}}".format(type(ctx.build_setting_value)))
  return [BuildSettingInfo(name = ctx.attr.name, value = ctx.build_setting_value)]

string_set_flag = rule(
  implementation = _impl,
  build_setting = config.string_set(flag = True, repeatable = {}),
)
"#,
        if repeatable { "True" } else { "False" }
    );
    t.scratch.file("test/build_setting.bzl", &[&bzl]);
    let defaults: Vec<String> = default_value.iter().map(|v| format!("'{v}'")).collect();
    let build = format!(
        r#"load('//test:build_setting.bzl', 'string_set_flag')
string_set_flag(
    name = "my_flag",
    build_setting_default = set([{}]),
)
"#,
        defaults.join(",")
    );
    t.scratch.file("test/BUILD", &[&build]);
    if let Some(cmd_value) = cmd_value {
        let flags: Vec<String> = cmd_value
            .iter()
            .map(|v| format!("--//test:my_flag={v}"))
            .collect();
        let flags: Vec<&str> = flags.iter().map(String::as_str).collect();
        t.use_configuration(&flags);
    }
    let expected: BTreeSet<String> = expected_value.iter().map(|s| s.to_string()).collect();
    let value = with_build_setting_value(&mut t, "//test:my_flag", |v| {
        // isInstanceOf(Set.class)
        let set = starlark::values::set::SetRef::from_value(v).expect("isInstanceOf(Set)");
        set.iter()
            .map(|x| x.unpack_str().expect("String").to_owned())
            .collect::<BTreeSet<String>>()
    });
    assert_eq!(value, expected);

    let build_setting = t.get_configured_target("//test:my_flag").unwrap();
    let build_setting_provider = build_setting
        .get_provider::<blaze_analysis::config::build_setting_provider::BuildSettingProvider>()
        .expect("BuildSettingProvider");
    match build_setting_provider.get_default_value() {
        Some(blaze_packages::types::attr_value::AttrValue::StringSet(set)) => {
            let defaults: BTreeSet<String> = default_value.iter().map(|s| s.to_string()).collect();
            assert_eq!(set.iter().cloned().collect::<BTreeSet<_>>(), defaults);
        }
        other => panic!("default value is not a Set: {other:?}"),
    }
    assert_eq!(
        build_setting_provider.get_type(),
        blaze_packages::types::Type::StringSet
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:5023 StarlarkRuleContextTest.testStringSetFlag
// Only default value is set.
#[test]
fn test_string_set_flag_only_default() {
    string_set_flag(
        &["v2", "v1", "v1", "v3", "v2", "v3", "v4"],
        false,
        None,
        &["v1", "v2", "v3", "v4"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:5023 StarlarkRuleContextTest.testStringSetFlag
// Not repeatable, flag value is not the same as the default.
#[test]
fn test_string_set_flag_not_repeatable_not_default() {
    string_set_flag(
        &["default"],
        false,
        Some(&["v1,v4,v3,v2,v3,v1,v4,v1"]),
        &["v1", "v2", "v3", "v4"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:5023 StarlarkRuleContextTest.testStringSetFlag
// Repeatable, flag value is not the same as the default.
#[test]
fn test_string_set_flag_repeatable_not_default() {
    string_set_flag(
        &["default"],
        true,
        Some(&["v2", "v2", "v1", "v3", "v4", "v1"]),
        &["v1", "v2", "v3", "v4"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:5023 StarlarkRuleContextTest.testStringSetFlag
// Not repeatable, flag value is the same as the default.
#[test]
fn test_string_set_flag_not_repeatable_same_as_default() {
    string_set_flag(
        &["v2", "v1", "v1", "v3", "v2", "v3", "v4"],
        false,
        Some(&["v1,v4,v3,v2,v3,v1,v4,v1"]),
        &["v1", "v2", "v3", "v4"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:5023 StarlarkRuleContextTest.testStringSetFlag
// Repeatable, flag value is the same as the default.
#[test]
fn test_string_set_flag_repeatable_same_as_default() {
    string_set_flag(
        &["v2", "v1", "v1", "v3", "v2", "v3", "v4"],
        true,
        Some(&["v2", "v2", "v1", "v3", "v4", "v1"]),
        &["v1", "v2", "v3", "v4"],
    );
}

// -------------------------------------------------------------------------------------------
// `ctx.files` as the struct Java holds (review F-1, 2026-12-12).
//
// PORT: no Java test. Blaze keeps `ctx.files` lazily (performance, d52c52e1); Java's value is a
// `StarlarkInfoWithMessage` of `StructProvider.STRUCT` whose values are
// `StarlarkList.lazyImmutable` lists (StarlarkAttributesCollection.java:403-406, :460). The
// expected texts come from the oracle (bazel 9.3.2), recorded in
// ~/.cache/blaze/work/ea-8/probe-f1/out.txt.

fn ctx_files_case(case: &str) -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    t.remove_fail_fast_handler();
    t.scratch.file("test/a.txt", &[""]);
    t.scratch.file("test/b.txt", &[""]);
    t.scratch.file(
        "test/defs.bzl",
        &[
            "def _check(cond, what):",
            "    if not cond:",
            "        fail('mismatch: ' + what)",
            "def _impl(ctx):",
            "    f = ctx.files",
            "    s = struct(**{k: getattr(f, k) for k in dir(f)})",
            "    c = ctx.attr.case",
            "    if c == 'eq':",
            "        _check(s == f, 's == f')",
            "        _check(f == s, 'f == s')",
            "        _check(f == f, 'f == f')",
            "        _check(f != struct(srcs = ctx.files.srcs), 'f != struct(srcs)')",
            "        _check(struct(srcs = ctx.files.srcs) != f, 'struct(srcs) != f')",
            "        _check(type(f) == 'struct', 'type')",
            "        _check(dir(f) == dir(s) and 'srcs' in dir(f), 'dir')",
            "        _check(repr(f) == repr(s), 'repr')",
            "        _check(str(f) == str(s), 'str')",
            "        _check('srcs = [<source file test/a.txt>, <source file test/b.txt>]' in repr(f), 'repr srcs')",
            "        _check({f: 1}[s] == 1 and {s: 2}[f] == 2, 'hash')",
            "        _check((f + struct(x = 1)) == (struct(x = 1) + f), 'plus')",
            "        _check(dir(struct(x = 1) + f) == sorted(dir(f) + ['x']), 'plus dir')",
            "    elif c == 'json':",
        "        _check(json.encode(f) == json.encode(s), 'json == json')",
        "        _check(json.encode(ctx.files.srcs) == '[{\"path\":\"test/a.txt\",\"root\":\"\",\"short_path\":\"test/a.txt\"},{\"path\":\"test/b.txt\",\"root\":\"\",\"short_path\":\"test/b.txt\"}]', 'json')",
            "    elif c == 'plus_l':",
            "        f + struct(srcs = [])",
            "    elif c == 'plus_r':",
            "        struct(srcs = []) + f",
            "    elif c == 'plus_other':",
            "        _P(x = 1) + f",
            "    elif c == 'to_json':",
            "        f.to_json()",
            "    elif c == 'proto':",
            "        proto.encode_text(f)",
            "    elif c == 'ret':",
            "        return f",
            "    return []",
            "_P = provider(fields = ['x'])",
            "probe = rule(implementation = _impl,",
            "    attrs = {'srcs': attr.label_list(allow_files = True), 'case': attr.string()})",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':defs.bzl', 'probe')",
            &format!("probe(name = 'p', srcs = ['a.txt', 'b.txt'], case = '{case}')"),
        ],
    );
    t.get_configured_target("//test:p");
    t
}

// Java: com/google/devtools/build/lib/packages/StructImpl.java:97 StructImpl.equals
#[test]
fn ctx_files_equals_hash_repr_dir_type_json_as_struct() {
    let t = ctx_files_case("eq");
    t.assert_no_events();
}

// Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:223 StarlarkInfoNoSchema.binaryOp
// Java: net/starlark/java/lib/json/Json.java:220 Json.Encoder.encode (a Structure)
#[test]
fn ctx_files_json_encode() {
    ctx_files_case("json").assert_no_events();
}

// Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:223 StarlarkInfoNoSchema.binaryOp
#[test]
fn ctx_files_plus_struct_duplicate_field() {
    let t = ctx_files_case("plus_l");
    t.assert_contains_event("Error: cannot add struct instances with common field 'srcs'");
}

// Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:223 StarlarkInfoNoSchema.binaryOp
#[test]
fn struct_plus_ctx_files_duplicate_field() {
    let t = ctx_files_case("plus_r");
    t.assert_contains_event("Error: cannot add struct instances with common field 'srcs'");
}

// Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:223 StarlarkInfoNoSchema.binaryOp
#[test]
fn provider_instance_plus_ctx_files() {
    let t = ctx_files_case("plus_other");
    t.assert_contains_event(
        "Error: Cannot use '+' operator on instances of different providers (_P and struct)",
    );
}

// Java: com/google/devtools/build/lib/packages/StarlarkInfoWithMessage.java:51 StarlarkInfoWithMessage.getErrorMessageForUnknownField
#[test]
fn ctx_files_has_no_to_json() {
    let t = ctx_files_case("to_json");
    t.assert_contains_event(
        "Error: No attribute 'to_json' in files. Make sure there is a label or label_list type \
         attribute with this name\nAvailable attributes: ",
    );
}

// Java: com/google/devtools/build/lib/packages/Proto.java:194 Proto.TextEncoder.fieldElement
#[test]
fn ctx_files_proto_encode_text() {
    let t = ctx_files_case("proto");
    t.assert_contains_event(
        "Error in encode_text: in struct field .srcs: at list index 0: got File, want string, \
         int, float, bool, or struct",
    );
}

// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleConfiguredTargetUtil.java:331 StarlarkRuleConfiguredTargetUtil.infoError
#[test]
fn returning_ctx_files_is_returning_a_struct() {
    let t = ctx_files_case("ret");
    t.assert_contains_event(
        "<builtin>: Returning a struct from a rule implementation function is deprecated.",
    );
}

/// A rule whose implementation returns `ret` (a struct Starlark code did not create with
/// `struct(...)`).
fn returned_struct_case(ret: &str) -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    t.remove_fail_fast_handler();
    t.scratch.file(
        "test/defs.bzl",
        &[
            "def _impl(ctx):",
            &format!("    return {ret}"),
            "probe = rule(implementation = _impl)",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &["load(':defs.bzl', 'probe')", "probe(name = 'p')"],
    );
    t.get_configured_target("//test:p");
    t
}

// `ctx.attr` is a StarlarkInfoWithMessage created at Location.BUILTIN.
// PORT: no Java test. The expected text comes from the oracle (bazel 9.3.2),
// ~/.cache/blaze/work/debugger-fix/probe-pa/a9a.txt.
// Java: com/google/devtools/build/lib/packages/StarlarkInfoWithMessage.java:86 StarlarkInfoWithMessage.createWithCustomMessage
#[test]
fn returning_ctx_attr_is_returning_a_builtin_struct() {
    let t = returned_struct_case("ctx.attr");
    t.assert_contains_event(
        "<builtin>: Returning a struct from a rule implementation function is deprecated.",
    );
}

// The sum of two structs is created at Location.BUILTIN.
// PORT: no Java test. The expected text comes from the oracle (bazel 9.3.2),
// ~/.cache/blaze/work/debugger-fix/probe-pa/a9b.txt.
// Java: com/google/devtools/build/lib/packages/StarlarkInfoNoSchema.java:279 StarlarkInfoNoSchema.plus
#[test]
fn returning_a_struct_sum_is_returning_a_builtin_struct() {
    let t = returned_struct_case("struct(a = 1) + struct(b = 2)");
    t.assert_contains_event(
        "<builtin>: Returning a struct from a rule implementation function is deprecated.",
    );
}

// -------------------------------------------------------------------------------------------
// Java's `Structure` implementers at a builtin that declares a `Structure` parameter
// (`proto.encode_text`, Proto.java:107) and at `json.encode` (Json.java:221).
//
// PORT: no Java test. The expected texts come from the oracle (bazel 9.3.2), recorded in
// ~/.cache/blaze/work/ea-8/probe-f1/out-structure.txt; a success case checks the encoding in
// Starlark (`fail` on a mismatch).

fn structure_case(case: &str) -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    t.remove_fail_fast_handler();
    t.scratch.file(
        "test/defs.bzl",
        &[
            "def _dep_impl(ctx):",
            "    return [OutputGroupInfo(g = depset())]",
            "dep = rule(implementation = _dep_impl)",
            "def _enc(x, c):",
            "    return proto.encode_text(x) if c.startswith('p') else json.encode(x)",
            "def _check(got, want):",
            "    if got != want:",
            "        fail('got %r, want %r' % (got, want))",
            "def _sub_impl(ctx, c):",
            "    return _enc(ctx.fragments, c)",
            "_sub = subrule(implementation = _sub_impl)",
            "def _impl(ctx):",
            "    c = ctx.attr.case",
            "    k = c[1:]",
            "    if k == 'outputs':",
            "        ctx.actions.write(ctx.outputs.out, '')",
            "        got = _enc(ctx.outputs, c)",
            "        _check(got, '{\"out\":' + json.encode(ctx.outputs.out) + '}')",
            "    elif k == 'outputsempty':",
            "        _check(_enc(ctx.outputs, c), '' if c == 'poutputsempty' else '{}')",
            "    elif k == 'fragments':",
            "        _enc(ctx.fragments, c)",
            "    elif k == 'target':",
            "        _enc(ctx.attr.dep, c)",
            "    elif k == 'alias':",
            "        _enc(ctx.attr.al, c)",
            "    elif k == 'ogi':",
            "        got = _enc(ctx.attr.dep[OutputGroupInfo], c)",
            "        _check(got, '[\"_hidden_top_level_INTERNAL_\",\"g\"]')",
            "    elif k == 'ogiempty':",
            "        _check(_enc(OutputGroupInfo(), c), '' if c == 'pogiempty' else '[]')",
            "    elif k == 'toolchaininfo':",
            "        got = _enc(platform_common.ToolchainInfo(x = 1), c)",
            "        _check(got, 'x: 1\\n' if c == 'ptoolchaininfo' else '{\"x\":1}')",
            "    elif k == 'subfrag':",
            "        _check(_sub(c), '' if c == 'psubfrag' else '{}')",
            "    return []",
            "_ATTRS = {'case': attr.string(), 'dep': attr.label(), 'al': attr.label()}",
            "probe = rule(implementation = _impl, attrs = _ATTRS, subrules = [_sub])",
            "probe_out = rule(implementation = _impl, attrs = _ATTRS,",
            "    outputs = {'out': '%{name}.out'})",
        ],
    );
    let kind = if case.ends_with("outputs") {
        "probe_out"
    } else {
        "probe"
    };
    t.scratch.file(
        "test/BUILD",
        &[
            "load(':defs.bzl', 'dep', 'probe', 'probe_out')",
            "dep(name = 'd')",
            "alias(name = 'a', actual = ':d')",
            &format!("{kind}(name = '{case}', case = '{case}', dep = ':d', al = ':a')"),
        ],
    );
    t.get_configured_target(&format!("//test:{case}"));
    t
}

// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleContext.java:353 StarlarkRuleContext.Outputs
#[test]
fn structure_ctx_outputs_proto_encode_text() {
    let t = structure_case("poutputs");
    t.assert_contains_event(
        "Error in encode_text: in Outputs field .out: got File, want string, int, float, bool, \
         or struct",
    );
}

// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleContext.java:353 StarlarkRuleContext.Outputs
#[test]
fn structure_ctx_outputs_json_encode() {
    structure_case("joutputs").assert_no_events();
}

// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleContext.java:353 StarlarkRuleContext.Outputs
#[test]
fn structure_empty_ctx_outputs_encode() {
    structure_case("poutputsempty").assert_no_events();
    structure_case("joutputsempty").assert_no_events();
}

// Java: com/google/devtools/build/lib/analysis/FragmentCollection.java:25 FragmentCollection
#[test]
fn structure_ctx_fragments_proto_encode_text() {
    let t = structure_case("pfragments");
    t.assert_contains_event(
        "Error in encode_text: in fragments field .android: probe has to declare 'android' \
         as a required fragment in order to access it. Please update the 'fragments' argument of \
         the rule definition (for example: fragments = [\"android\"])",
    );
}

// Java: com/google/devtools/build/lib/analysis/FragmentCollection.java:25 FragmentCollection
#[test]
fn structure_ctx_fragments_json_encode() {
    let t = structure_case("jfragments");
    t.assert_contains_event(
        "Error in encode: in fragments field .android: probe has to declare 'android' as a \
         required fragment in order to access it. Please update the 'fragments' argument of the \
         rule definition (for example: fragments = [\"android\"])",
    );
}

// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkSubrule.java:562 StarlarkSubrule.SubruleFragmentCollection
#[test]
fn structure_subrule_fragments_encode() {
    structure_case("psubfrag").assert_no_events();
    structure_case("jsubfrag").assert_no_events();
}

// Java: com/google/devtools/build/lib/analysis/ConfiguredTarget.java:39 ConfiguredTarget
#[test]
fn structure_target_proto_encode_text() {
    let t = structure_case("ptarget");
    t.assert_contains_event(
        "Error in encode_text: in Target field .data_runfiles: got runfiles, want string, int, \
         float, bool, or struct",
    );
}

// Java: com/google/devtools/build/lib/analysis/ConfiguredTarget.java:39 ConfiguredTarget
#[test]
fn structure_target_json_encode() {
    let t = structure_case("jtarget");
    t.assert_contains_event(
        "Error in encode: in Target field .data_runfiles: cannot encode runfiles as JSON",
    );
}

// Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:72 AliasConfiguredTarget
#[test]
fn structure_alias_target_proto_encode_text() {
    let t = structure_case("palias");
    t.assert_contains_event(
        "Error in encode_text: in Target field .data_runfiles: got runfiles, want string, int, \
         float, bool, or struct",
    );
}

// Java: com/google/devtools/build/lib/rules/AliasConfiguredTarget.java:72 AliasConfiguredTarget
#[test]
fn structure_alias_target_json_encode() {
    let t = structure_case("jalias");
    t.assert_contains_event(
        "Error in encode: in Target field .data_runfiles: cannot encode runfiles as JSON",
    );
}

// Java: com/google/devtools/build/lib/analysis/OutputGroupInfo.java:75 OutputGroupInfo
#[test]
fn structure_output_group_info_proto_encode_text() {
    let t = structure_case("pogi");
    t.assert_contains_event(
        "Error in encode_text: in OutputGroupInfo field ._hidden_top_level_INTERNAL_: got depset, \
         want string, int, float, bool, or struct",
    );
    structure_case("pogiempty").assert_no_events();
}

// Java: com/google/devtools/build/lib/analysis/OutputGroupInfo.java:75 OutputGroupInfo
// (a `StarlarkIterable`, which `Json.encode` checks before `Structure`)
#[test]
fn structure_output_group_info_json_encode() {
    structure_case("jogi").assert_no_events();
    structure_case("jogiempty").assert_no_events();
}

// Java: com/google/devtools/build/lib/analysis/platform/ToolchainInfo.java:41 ToolchainInfo
#[test]
fn structure_toolchain_info_encode() {
    structure_case("ptoolchaininfo").assert_no_events();
    structure_case("jtoolchaininfo").assert_no_events();
}
