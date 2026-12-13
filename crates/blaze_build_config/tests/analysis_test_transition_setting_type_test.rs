//! Blaze-only (not a Java port): an analysis test's `analysis_test_transition` that sets a string
//! build setting to a struct fails at the transition's validation, before a later Starlark
//! transition reads the value. This is why `Starlark.fromJava` of a stored object without its
//! Java object is an invariant in blaze_build_config (starlark_transition.rs, invariants.tsv).
//!
//! Expected: the oracle (Bazel 9.3.2), `build --nobuild //at:t` in this workspace
//! (~/.cache/blaze/work/config-cluster/ws-oracle/at, 2026-12-04): exit 1 with "on dependency
//! edge //at:t (e722a21) -|target_under_test|-> //at:mid: expected value of type 'string' for
//! //at:flag, but got struct(x = 1) (struct)".

use blaze_sky_top::testing::build_view_test_case::BuildViewTestCase;

#[test]
fn analysis_test_transition_struct_for_string_setting_fails_validation() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "at/defs.bzl",
        &[
            "def _flag_impl(ctx):",
            "    return []",
            "sflag = rule(implementation = _flag_impl, build_setting = config.string(flag = True))",
            "def _tr_impl(settings, attr):",
            "    print('t sees %s' % repr(settings['//at:flag']))",
            "    return {'//at:flag': 'x'}",
            "tr = transition(implementation = _tr_impl, inputs = ['//at:flag'], outputs = ['//at:flag'])",
            "def _leaf_impl(ctx):",
            "    return []",
            "leaf = rule(implementation = _leaf_impl)",
            "def _mid_impl(ctx):",
            "    return []",
            "mid = rule(implementation = _mid_impl, attrs = {'dep': attr.label(cfg = tr)})",
            "att = analysis_test_transition(settings = {'//at:flag': struct(x = 1)})",
            "def _t_impl(ctx):",
            "    return [AnalysisTestResultInfo(success = True, message = '')]",
            "my_test = rule(",
            "    implementation = _t_impl,",
            "    test = True,",
            "    analysis_test = True,",
            "    attrs = {'target_under_test': attr.label(cfg = att)},",
            ")",
        ],
    );
    t.scratch.file(
        "at/BUILD",
        &[
            "load(':defs.bzl', 'leaf', 'mid', 'my_test', 'sflag')",
            "sflag(name = 'flag', build_setting_default = 'd')",
            "leaf(name = 'leaf')",
            "mid(name = 'mid', dep = ':leaf')",
            "my_test(name = 't', target_under_test = ':mid')",
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//at:t").is_none());
    t.assert_contains_event(
        "-|target_under_test|-> //at:mid: expected value of type 'string' for //at:flag, but got \
         struct(x = 1) (struct)",
    );
    // The later transition never ran on the struct.
    t.assert_does_not_contain_event("t sees struct");
}
