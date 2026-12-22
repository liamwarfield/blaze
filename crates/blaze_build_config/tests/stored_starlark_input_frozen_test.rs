//! Blaze-only (not a Java port): a transition that reads, as an input, a list or dict that an
//! earlier transition stored in a Starlark setting gets the frozen object (Java's
//! `Starlark.fromJava` passes a Starlark value on unchanged, and its `Mutability` closed when the
//! transition that made it returned); a native list option is copied into a mutable list.
//!
//! Expected: the oracle (Bazel 9.3.2), `build --nobuild //p:<case>` in the workspace of
//! ~/.cache/blaze/work/config-cluster/frozen-probe/run.sh (2026-12-13; out/oracle-<case>.err):
//! dict and list fail in the second transition with "trying to mutate a frozen dict value" /
//! "Error in append: trying to mutate a frozen list value" on the edge `//p:mid_<case> -|dep|->
//! //p:leaf`; native succeeds (the leaf prints `["n"]`).

use blaze_sky_top::testing::build_view_test_case::BuildViewTestCase;

fn new_test_case() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
    t.scratch.file(
        "p/defs.bzl",
        &[
            "SInfo = provider(fields = ['value'])",
            "def _setting_impl(ctx):",
            "    return [SInfo(value = ctx.build_setting_value)]",
            "string_list_setting = rule(implementation = _setting_impl, build_setting = config.string_list(flag = True))",
            "def _t1_impl(settings, attr):",
            "    if attr.case == 'dict':",
            "        return {'k': {'//p:s': {'a': 1}}}",
            "    return {'//p:s': ['a']}",
            "t1 = transition(implementation = _t1_impl, inputs = [], outputs = ['//p:s'])",
            "def _t2_impl(settings, attr):",
            "    if attr.case == 'native':",
            "        v = settings['//command_line_option:copt']",
            "        v.append('-DX')",
            "        return {'//p:s': ['n']}",
            "    v = settings['//p:s']",
            "    print('T2 READS', type(v), v)",
            "    if attr.case == 'dict':",
            "        v['z'] = 1",
            "    else:",
            "        v.append('b')",
            "    return {'//p:s': ['done']}",
            "t2 = transition(implementation = _t2_impl, inputs = ['//p:s', '//command_line_option:copt'], outputs = ['//p:s'])",
            "def _leaf_impl(ctx):",
            "    print('LEAF', ctx.attr._s[SInfo].value)",
            "    return []",
            "leaf = rule(implementation = _leaf_impl, attrs = {'_s': attr.label(default = '//p:s')})",
            "def _mid_impl(ctx):",
            "    return []",
            "mid = rule(implementation = _mid_impl, attrs = {'case': attr.string(), 'dep': attr.label(cfg = t2)})",
            "def _top_impl(ctx):",
            "    return []",
            "top = rule(implementation = _top_impl, attrs = {'case': attr.string(), 'dep': attr.label(cfg = t1)})",
        ],
    );
    t.scratch.file(
        "p/BUILD",
        &[
            "load(':defs.bzl', 'leaf', 'mid', 'string_list_setting', 'top')",
            "string_list_setting(name = 's', build_setting_default = [])",
            "leaf(name = 'leaf')",
            "[mid(name = 'mid_' + c, case = c, dep = ':leaf') for c in ['dict', 'list', 'native']]",
            "[top(name = c, case = c, dep = ':mid_' + c) for c in ['dict', 'list', 'native']]",
        ],
    );
    t
}

#[test]
fn stored_dict_input_is_frozen() {
    let mut t = new_test_case();
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//p:dict").is_none());
    t.assert_contains_event("T2 READS dict {\"a\": 1}");
    t.assert_contains_event("Error: trying to mutate a frozen dict value");
    t.assert_contains_event(
        "-|dep|-> //p:leaf: Errors encountered while applying Starlark transition",
    );
}

#[test]
fn stored_list_input_is_frozen() {
    let mut t = new_test_case();
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//p:list").is_none());
    t.assert_contains_event("T2 READS list [\"a\"]");
    t.assert_contains_event("Error in append: trying to mutate a frozen list value");
    t.assert_contains_event(
        "-|dep|-> //p:leaf: Errors encountered while applying Starlark transition",
    );
}

#[test]
fn native_list_option_input_is_mutable() {
    let mut t = new_test_case();
    assert!(t.get_configured_target("//p:native").is_some());
    t.assert_contains_event("LEAF [\"n\"]");
}
