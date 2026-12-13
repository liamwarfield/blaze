//! The value a transition stores for a list build setting, as `ctx.build_setting_value` reads it.
//!
//! `StarlarkTransition.validate` (StarlarkTransition.java:170-205) keeps the raw object a
//! transition returns and converts it only to compare it with the default
//! (`validateAndCheckIfAtDefault`, :225); `Type.ListType.convert` (Type.java:734-737) takes any
//! `Iterable` and a `Depset`; `StarlarkRuleContext.getBuildSettingValue` (:738) hands the stored
//! object back through `Starlark.fromJava` unchanged.
//!
//! No Java test covers it. The expectation is the oracle's (Bazel 9.3.2, 2026-12-13, the patch
//! owner's probe): `bazel build --nobuild -k //a10:all` with the files below, the five DEBUG
//! lines recorded in `~/.cache/blaze/work/debugger-fix/probe-pa/a10.txt` (workspace
//! `probe-pa/ws/a10`), exit 0. With the `A10S` print added, the oracle prints `same=True` for
//! each case: `~/.cache/blaze/work/config-cluster/a10-probe/oracle2.err` (script `run2.sh`).

use crate::testing::BuildViewTestCase;

/// The files of `probe-pa/ws/a10`, with one more print (two reads of the value are equal; a
/// depset compares by the identity of its node, Depset.java:559).
fn write_files(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "a10/defs.bzl",
        &[
            "def _flag_impl(ctx):",
            "    v = ctx.build_setting_value",
            "    print(\"A10 %s type=%s repr=%r\" % (ctx.label.name, type(v), v))",
            "    print(\"A10S %s same=%s\" % (ctx.label.name, ctx.build_setting_value == ctx.build_setting_value))",
            "    return []",
            "",
            "slf = rule(implementation = _flag_impl, build_setting = config.string_list(flag = True))",
            "",
            "VALUES = {",
            "    \"dict\": {\"x\": 1, \"y\": 2},",
            "    \"set\": set([\"x\", \"y\"]),",
            "    \"depset\": depset([\"x\", \"y\"]),",
            "    \"tuple\": (\"x\", \"y\"),",
            "    \"list\": [\"x\", \"y\"],",
            "}",
            "",
            "def _tr_all_impl(settings, attr):",
            "    out = {\"//a10:f_\" + k: [] for k in VALUES}",
            "    out[\"//a10:f_\" + attr.case] = VALUES[attr.case]",
            "    return out",
            "",
            "tr_all = transition(",
            "    implementation = _tr_all_impl,",
            "    inputs = [],",
            "    outputs = [\"//a10:f_\" + k for k in VALUES],",
            ")",
            "",
            "def _r_impl(ctx):",
            "    return []",
            "",
            "r = rule(",
            "    implementation = _r_impl,",
            "    attrs = {",
            "        \"case\": attr.string(),",
            "        \"dep\": attr.label(cfg = tr_all),",
            "    },",
            ")",
        ],
    );
    t.scratch.file(
        "a10/BUILD",
        &[
            "load(\":defs.bzl\", \"VALUES\", \"r\", \"slf\")",
            "",
            "[slf(name = \"f_\" + k, build_setting_default = []) for k in VALUES]",
            "",
            "[r(name = \"r_\" + k, case = k, dep = \":f_\" + k) for k in VALUES]",
        ],
    );
}

/// The oracle's five DEBUG lines (a10.txt): the flag holds the object the transition returned.
const ORACLE_LINES: &[(&str, &str)] = &[
    (
        "depset",
        "A10 f_depset type=depset repr=depset([\"x\", \"y\"])",
    ),
    ("set", "A10 f_set type=set repr=set([\"x\", \"y\"])"),
    ("dict", "A10 f_dict type=dict repr={\"x\": 1, \"y\": 2}"),
    ("tuple", "A10 f_tuple type=tuple repr=(\"x\", \"y\")"),
    ("list", "A10 f_list type=list repr=[\"x\", \"y\"]"),
];

#[test]
fn list_build_setting_keeps_the_object_a_transition_returned() {
    let mut t = BuildViewTestCase::new();
    write_files(&mut t);
    for (case, line) in ORACLE_LINES {
        let label = format!("//a10:r_{case}");
        t.get_configured_target(&label)
            .unwrap_or_else(|| panic!("{label} is not analyzed (the oracle analyzes it)"));
        t.assert_contains_event(line);
        t.assert_contains_event(&format!("A10S f_{case} same=True"));
    }
}

/// An allow-multiple setting: Java checks `newValue instanceof List` (StarlarkTransition.java:240),
/// which a `RangeList` is and a `Dict` is not, then converts each element with the setting's own
/// label as `what`; a list setting converts the elements of a range as `element i of`. Oracle
/// (Bazel 9.3.2, 2026-12-13, `build --nobuild -k` of the four `r_` targets below):
/// `~/.cache/blaze/work/config-cluster/a10-probe/oracle.err` (script `run.sh` there).
#[test]
fn allow_multiple_setting_takes_a_range_as_a_list() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a10b/defs.bzl",
        &[
            "def _flag_impl(ctx):",
            "    v = ctx.build_setting_value",
            "    print(\"A10B %s type=%s repr=%r\" % (ctx.label.name, type(v), v))",
            "    return []",
            "",
            "sam = rule(implementation = _flag_impl, build_setting = config.string(flag = True, allow_multiple = True))",
            "slf = rule(implementation = _flag_impl, build_setting = config.string_list(flag = True))",
            "",
            "VALUES = {",
            "    \"am_range\": range(2),",
            "    \"am_dict\": {\"x\": 1},",
            "    \"am_srange\": range(0),",
            "    \"sl_range\": range(2),",
            "}",
            "",
            "def _tr_impl(settings, attr):",
            "    out = {\"//a10b:\" + k: ([] if k.startswith(\"sl\") else [\"a\"]) for k in VALUES}",
            "    out[\"//a10b:\" + attr.case] = VALUES[attr.case]",
            "    return out",
            "",
            "tr = transition(implementation = _tr_impl, inputs = [], outputs = [\"//a10b:\" + k for k in VALUES])",
            "",
            "def _r_impl(ctx):",
            "    return []",
            "",
            "r = rule(implementation = _r_impl, attrs = {\"case\": attr.string(), \"dep\": attr.label(cfg = tr)})",
        ],
    );
    t.scratch.file(
        "a10b/BUILD",
        &[
            "load(\":defs.bzl\", \"VALUES\", \"r\", \"sam\", \"slf\")",
            "",
            "[sam(name = k, build_setting_default = \"d\") for k in VALUES if k.startswith(\"am\")]",
            "",
            "[slf(name = k, build_setting_default = []) for k in VALUES if k.startswith(\"sl\")]",
            "",
            "[r(name = \"r_\" + k, case = k, dep = \":\" + k) for k in VALUES]",
        ],
    );
    t.get_configured_target("//a10b:r_am_srange")
        .expect("//a10b:r_am_srange is analyzed (the oracle analyzes it)");
    t.assert_contains_event("A10B am_srange type=range repr=range(0, 0)");
    t.remove_fail_fast_handler();
    for (case, message) in [
        (
            "am_range",
            "expected value of type 'string' for //a10b:am_range, but got 0 (int)",
        ),
        (
            "sl_range",
            "expected value of type 'string' for element 0 of //a10b:sl_range, but got 0 (int)",
        ),
        (
            "am_dict",
            "'//a10b:am_dict' allows multiple values and must be set in transition using a starlark \
             list instead of single value '{\"x\": 1}'",
        ),
    ] {
        let label = format!("//a10b:r_{case}");
        assert!(
            t.get_configured_target(&label).is_none(),
            "{label} fails on the oracle"
        );
        t.assert_contains_event(message);
    }
}
