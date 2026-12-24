//! Blaze-only tests of the hashability of `ctx.outputs` (`Outputs`), an aspect's `ctx.rule`
//! (`rule_attributes`) and a subrule's `ctx` (`subrule_ctx`), live and closed. At the pin no Java
//! test covers these cases; the expected outcomes and texts are the oracle's (Bazel 9.3.2), from
//! the series in `~/.cache/blaze/work/ea-8/probes/hash/RESULTS.md` (sha256 d41ac9dc, runs 2 and 3), whose
//! workspace files `ws/h/defs.bzl` (sha256 ce1baa76) and `ws/h/BUILD` (sha256 34ced471) are
//! copied below unchanged. The oracle printed "CASE <name> ok" for each allowed case and failed
//! with these errors:
//!
//! - `//h:c2`: "unhashable type: 'Outputs'"
//! - `//h:c6`: "unhashable type: 'subrule_ctx'"
//! - `//h:c10`: "depset elements must not be mutable values"
//! - `//h:c11_dict`: "unhashable type: 'rule_attributes'"
//! - `//h:c11_set`: "unhashable type: 'rule_attributes'"
//! - `//h:c11_depset`: "depset elements must not be mutable values"
//!
//! The Java lines: StarlarkValue.java:104 `checkHashable` and Depset.java:125 `checkElement` ask
//! `isImmutable`, which is StarlarkRuleContext.java:375 (`Outputs`, the rule context's),
//! StarlarkAttributesCollection.java:170 (the rule context's) and StarlarkSubrule.java:430
//! (`SubruleContext`); StarlarkRuleContext.java:586 is the rule context's.

use crate::testing::BuildViewTestCase;

/// `probes/hash/ws/h/defs.bzl`.
const DEFS_BZL: &str = r##"# HASH probe (ea-8): hashability of rule_attributes, Outputs and subrule_ctx, live and closed.
CarryInfo = provider(fields = ["outs", "attr", "sctx"])

def _carry_impl(ctx):
    return [CarryInfo(outs = ctx.outputs, attr = ctx.attr, sctx = _ret_sub())]

def _ret_sub_impl(ctx):
    return ctx

_ret_sub = subrule(implementation = _ret_sub_impl)

carry = rule(implementation = _carry_impl, subrules = [_ret_sub])

# c1: closed values from a dependency as dict keys.
def _closed_keys_impl(ctx):
    c = ctx.attr.dep[CarryInfo]
    d = {c.outs: 1}
    print("CASE c1_outputs_closed_dict_key ok")
    d = {c.attr: 1}
    print("CASE c1_attr_closed_dict_key ok")
    d = {c.sctx: 1}
    print("CASE c1_subrule_ctx_closed_dict_key ok")
    s = depset([c.outs])
    print("CASE c1_outputs_closed_depset ok")
    s = depset([c.sctx])
    print("CASE c1_subrule_ctx_closed_depset ok")
    return []

closed_keys = rule(implementation = _closed_keys_impl, attrs = {"dep": attr.label()})

# c2: live ctx.outputs as a dict key.
def _outputs_live_impl(ctx):
    d = {ctx.outputs: 1}
    print("CASE c2_outputs_live ok")
    return []

outputs_live = rule(implementation = _outputs_live_impl)

# c3: live ctx.attr as a dict key.
def _attr_live_impl(ctx):
    d = {ctx.attr: 1}
    print("CASE c3_attr_live ok")
    return []

attr_live = rule(implementation = _attr_live_impl)

# c4: an aspect's ctx.rule.attr as a set element.
def _asp_impl(target, ctx):
    s = set([ctx.rule.attr])
    print("CASE c4_aspect_rule_attr_set ok")
    return []

_asp = aspect(implementation = _asp_impl)

def _with_aspect_impl(ctx):
    return []

with_aspect = rule(implementation = _with_aspect_impl, attrs = {"dep": attr.label(aspects = [_asp])})

def _plain_impl(ctx):
    return []

plain = rule(implementation = _plain_impl)

# c5: a subrule's ctx returned to the rule, then a dict key.
def _sub_returned_impl(ctx):
    sctx = _ret_sub()
    d = {sctx: 1}
    print("CASE c5_subrule_ctx_returned ok")
    return []

sub_returned = rule(implementation = _sub_returned_impl, subrules = [_ret_sub])

# c6: a subrule's own ctx as a dict key while the subrule runs.
def _live_sub_impl(ctx):
    d = {ctx: 1}
    print("CASE c6_subrule_ctx_live ok")
    return None

_live_sub = subrule(implementation = _live_sub_impl)

def _sub_live_impl(ctx):
    _live_sub()
    return []

sub_live = rule(implementation = _sub_live_impl, subrules = [_live_sub])

# c7/c8: the rule's ctx.attr inside a subrule (rule ctx locked) as a dict key and a depset element.
def _attr_in_sub_impl(ctx, a, what):
    if what == "dict":
        d = {a: 1}
        print("CASE c7_attr_in_subrule_dict_key ok")
    else:
        s = depset([a])
        print("CASE c8_attr_in_subrule_depset ok")
    return None

_attr_in_sub = subrule(implementation = _attr_in_sub_impl)

def _attr_in_sub_rule_impl(ctx):
    _attr_in_sub(ctx.attr, ctx.attr.what)
    return []

attr_in_sub = rule(
    implementation = _attr_in_sub_rule_impl,
    attrs = {"what": attr.string()},
    subrules = [_attr_in_sub],
)

# c9: live ctx.attr as a depset element.
def _depset_live_impl(ctx):
    s = depset([ctx.attr])
    print("CASE c9_attr_live_depset ok")
    return []

depset_live = rule(implementation = _depset_live_impl)

# c10: live ctx.outputs as a depset element.
def _depset_outputs_live_impl(ctx):
    s = depset([ctx.outputs])
    print("CASE c10_outputs_live_depset ok")
    return []

depset_outputs_live = rule(implementation = _depset_outputs_live_impl)

# c11: an aspect's ctx.rule (rule_attributes) while the aspect runs: dict key, set element, depset.
RuleInfo = provider(fields = ["rule"])

def _rule_live_asp_impl(target, ctx):
    what = ctx.attr._what
    if what == "dict":
        d = {ctx.rule: 1}
        print("CASE c11_aspect_rule_live_dict_key ok")
    elif what == "set":
        s = set([ctx.rule])
        print("CASE c11_aspect_rule_live_set ok")
    elif what == "depset":
        s = depset([ctx.rule])
        print("CASE c11_aspect_rule_live_depset ok")
    return [RuleInfo(rule = ctx.rule)]

def _mk_asp(what):
    return aspect(implementation = _rule_live_asp_impl, attrs = {"_what": attr.string(default = what)})

_asp_dict = _mk_asp("dict")
_asp_set = _mk_asp("set")
_asp_depset = _mk_asp("depset")
_asp_carry = _mk_asp("none")

def _rule_asp_impl(ctx):
    return []

rule_asp_dict = rule(implementation = _rule_asp_impl, attrs = {"dep": attr.label(aspects = [_asp_dict])})
rule_asp_set = rule(implementation = _rule_asp_impl, attrs = {"dep": attr.label(aspects = [_asp_set])})
rule_asp_depset = rule(implementation = _rule_asp_impl, attrs = {"dep": attr.label(aspects = [_asp_depset])})

# c12: an aspect's ctx.rule carried out of the aspect (closed): dict key, set element, depset.
def _rule_closed_impl(ctx):
    r = ctx.attr.dep[RuleInfo].rule
    d = {r: 1}
    print("CASE c12_aspect_rule_closed_dict_key ok")
    s = set([r])
    print("CASE c12_aspect_rule_closed_set ok")
    s = depset([r])
    print("CASE c12_aspect_rule_closed_depset ok")
    return []

rule_closed = rule(implementation = _rule_closed_impl, attrs = {"dep": attr.label(aspects = [_asp_carry])})

# c13: the rule's ctx.outputs inside a subrule (rule ctx locked): dict key and depset.
def _outs_in_sub_impl(ctx, o):
    d = {o: 1}
    print("CASE c13_outputs_in_subrule_dict_key ok")
    s = depset([o])
    print("CASE c13_outputs_in_subrule_depset ok")
    return None

_outs_in_sub = subrule(implementation = _outs_in_sub_impl)

def _outs_in_sub_rule_impl(ctx):
    _outs_in_sub(ctx.outputs)
    return []

outs_in_sub = rule(implementation = _outs_in_sub_rule_impl, subrules = [_outs_in_sub])

# c14: a whole ctx carried out in a provider (closed): dict key and depset element.
CtxInfo = provider(fields = ["ctx"])

def _carry_ctx_impl(ctx):
    return [CtxInfo(ctx = ctx)]

carry_ctx = rule(implementation = _carry_ctx_impl)

def _ctx_closed_impl(ctx):
    c = ctx.attr.dep[CtxInfo].ctx
    d = {c: 1}
    print("CASE c14_ctx_closed_dict_key ok")
    s = depset([c])
    print("CASE c14_ctx_closed_depset ok")
    return []

ctx_closed = rule(implementation = _ctx_closed_impl, attrs = {"dep": attr.label()})

# Toolchain user for the tcc cases (an optional toolchain type, so registered toolchains are read).
def _tc_user_impl(ctx):
    return []

tc_user = rule(
    implementation = _tc_user_impl,
    toolchains = [config_common.toolchain_type("//tc:type", mandatory = False)],
)
"##;

/// `probes/hash/ws/h/BUILD`.
const BUILD: &str = r##"load(":defs.bzl", "carry_ctx", "ctx_closed", "outs_in_sub", "rule_asp_depset", "rule_asp_dict", "rule_asp_set", "rule_closed", "attr_in_sub", "attr_live", "carry", "closed_keys", "depset_live", "depset_outputs_live", "outputs_live", "plain", "sub_live", "sub_returned", "with_aspect")

carry(name = "carried")
closed_keys(name = "c1", dep = ":carried")
outputs_live(name = "c2")
attr_live(name = "c3")
plain(name = "p")
with_aspect(name = "c4", dep = ":p")
sub_returned(name = "c5")
sub_live(name = "c6")
attr_in_sub(name = "c7", what = "dict")
attr_in_sub(name = "c8", what = "depset")
depset_live(name = "c9")
depset_outputs_live(name = "c10")
rule_asp_dict(name = "c11_dict", dep = ":p")
rule_asp_set(name = "c11_set", dep = ":p")
rule_asp_depset(name = "c11_depset", dep = ":p")
rule_closed(name = "c12", dep = ":p")
outs_in_sub(name = "c13")
carry_ctx(name = "carried_ctx")
ctx_closed(name = "c14", dep = ":carried_ctx")
"##;

fn set_up() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
    t.scratch.file("h/defs.bzl", &[DEFS_BZL]);
    t.scratch.file("h/BUILD", &[BUILD]);
    t
}

/// The oracle analysed `//h:<target>` and printed "CASE <case> ok" for each case.
fn assert_allowed(target: &str, cases: &[&str]) {
    let mut t = set_up();
    let label = format!("//h:{target}");
    assert!(t.get_configured_target(&label).is_some(), "{label}");
    for case in cases {
        t.assert_contains_event(&format!("CASE {case} ok"));
    }
}

/// The oracle failed `//h:<target>` with `message` before printing "CASE <case> ok".
fn assert_refused(target: &str, message: &str, case: &str) {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    let label = format!("//h:{target}");
    assert!(t.get_configured_target(&label).is_none(), "{label}");
    t.assert_contains_event(message);
    t.assert_does_not_contain_event(&format!("CASE {case} ok"));
}

#[test]
fn blaze_only_closed_values_from_a_provider_are_hashable_and_depset_elements() {
    assert_allowed(
        "c1",
        &[
            "c1_outputs_closed_dict_key",
            "c1_attr_closed_dict_key",
            "c1_subrule_ctx_closed_dict_key",
            "c1_outputs_closed_depset",
            "c1_subrule_ctx_closed_depset",
        ],
    );
}

#[test]
fn blaze_only_live_ctx_attr_is_a_dict_key() {
    assert_allowed("c3", &["c3_attr_live"]);
}

#[test]
fn blaze_only_aspect_rule_attr_is_a_set_element() {
    assert_allowed("c4", &["c4_aspect_rule_attr_set"]);
}

#[test]
fn blaze_only_subrule_ctx_returned_to_the_rule_is_a_dict_key() {
    assert_allowed("c5", &["c5_subrule_ctx_returned"]);
}

#[test]
fn blaze_only_ctx_attr_inside_a_subrule_is_a_dict_key() {
    assert_allowed("c7", &["c7_attr_in_subrule_dict_key"]);
}

#[test]
fn blaze_only_ctx_attr_inside_a_subrule_is_a_depset_element() {
    assert_allowed("c8", &["c8_attr_in_subrule_depset"]);
}

#[test]
fn blaze_only_live_ctx_attr_is_a_depset_element() {
    assert_allowed("c9", &["c9_attr_live_depset"]);
}

#[test]
fn blaze_only_closed_aspect_ctx_rule_is_hashable_and_a_depset_element() {
    assert_allowed(
        "c12",
        &[
            "c12_aspect_rule_closed_dict_key",
            "c12_aspect_rule_closed_set",
            "c12_aspect_rule_closed_depset",
        ],
    );
}

#[test]
fn blaze_only_ctx_outputs_inside_a_subrule_is_hashable_and_a_depset_element() {
    assert_allowed(
        "c13",
        &[
            "c13_outputs_in_subrule_dict_key",
            "c13_outputs_in_subrule_depset",
        ],
    );
}

#[test]
fn blaze_only_closed_ctx_from_a_provider_is_hashable_and_a_depset_element() {
    assert_allowed("c14", &["c14_ctx_closed_dict_key", "c14_ctx_closed_depset"]);
}

#[test]
fn blaze_only_live_ctx_outputs_is_unhashable() {
    assert_refused("c2", "unhashable type: 'Outputs'", "c2_outputs_live");
}

#[test]
fn blaze_only_live_subrule_ctx_is_unhashable() {
    assert_refused(
        "c6",
        "unhashable type: 'subrule_ctx'",
        "c6_subrule_ctx_live",
    );
}

#[test]
fn blaze_only_live_ctx_outputs_is_not_a_depset_element() {
    assert_refused(
        "c10",
        "depset elements must not be mutable values",
        "c10_outputs_live_depset",
    );
}

#[test]
fn blaze_only_live_aspect_ctx_rule_is_unhashable() {
    assert_refused(
        "c11_dict",
        "unhashable type: 'rule_attributes'",
        "c11_aspect_rule_live_dict_key",
    );
}

#[test]
fn blaze_only_live_aspect_ctx_rule_is_not_a_set_element() {
    assert_refused(
        "c11_set",
        "unhashable type: 'rule_attributes'",
        "c11_aspect_rule_live_set",
    );
}

#[test]
fn blaze_only_live_aspect_ctx_rule_is_not_a_depset_element() {
    assert_refused(
        "c11_depset",
        "depset elements must not be mutable values",
        "c11_aspect_rule_live_depset",
    );
}
