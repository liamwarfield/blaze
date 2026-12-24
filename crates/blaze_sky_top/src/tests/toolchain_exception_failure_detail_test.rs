//! Blaze-only end-to-end tests of the failure detail of an analysis that fails in toolchain
//! resolution: `ToolchainException.getDetailedExitCode` (ToolchainException.java:51-61, the
//! cause's code when the cause is a `DetailedException`) and its override
//! `InvalidExecutionPlatformLabelException.getDetailedExitCode`
//! (RegisteredExecutionPlatformsFunction.java:276), through `BuildView.update`'s
//! `ViewCreationFailedException`. At the pin no Java test checks these codes; the expected
//! messages and codes are the oracle's (Bazel 9.3.2), from the failure_detail of BuildFinished in
//! `~/.cache/blaze/work/ea-8/probes/hash/RESULTS.md` (sha256 d41ac9dc, run 2: cases iep,
//! iep-extra-parse, tcc-module-parse, tcc-extra-parse, tcc-module-nopkg). The workspace files
//! are the probe's, copied unchanged: `ws/test/BUILD` (sha256 f1f31021), `ws/tc/BUILD`
//! (sha256 de393489), `ws/h/defs.bzl` (sha256 ce1baa76) and `ws/h/BUILD`
//! (sha256 34ced471); run 2 had the earlier h/defs.bzl and h/BUILD (b1663958, cf54546d),
//! which differ only by run 3's case c14, not read by these cases. The oracle's exit code (1)
//! is the command's, outside this harness.

use blaze_protos::failure_details::failure_detail::Category;
use blaze_protos::failure_details::{analysis, package_loading, target_patterns};

use crate::testing::{BuildViewTestCase, UpdateError};

/// `probes/hash/ws/test/BUILD`.
const TEST_BUILD: &str = r##"genrule(
    name = "g",
    srcs = [],
    outs = ["g.out"],
    cmd = "echo hi > $@",
)
"##;

/// `probes/hash/ws/tc/BUILD`.
const TC_BUILD: &str = r##"load("//h:defs.bzl", "tc_user")

toolchain_type(name = "type")

tc_user(name = "user")
"##;

/// `probes/hash/ws/h/defs.bzl`.
const H_DEFS_BZL: &str = r##"# HASH probe (ea-8): hashability of rule_attributes, Outputs and subrule_ctx, live and closed.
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
const H_BUILD: &str = r##"load(":defs.bzl", "carry_ctx", "ctx_closed", "outs_in_sub", "rule_asp_depset", "rule_asp_dict", "rule_asp_set", "rule_closed", "attr_in_sub", "attr_live", "carry", "closed_keys", "depset_live", "depset_outputs_live", "outputs_live", "plain", "sub_live", "sub_returned", "with_aspect")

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

/// The probe's workspace with `module` as MODULE.bazel (the probe's runner writes one per case)
/// and `flags` as the command's options.
fn set_up(module: &[&str], flags: &[&str]) -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    t.scratch.file("test/BUILD", &[TEST_BUILD]);
    t.scratch.file("tc/BUILD", &[TC_BUILD]);
    t.scratch.file("h/defs.bzl", &[H_DEFS_BZL]);
    t.scratch.file("h/BUILD", &[H_BUILD]);
    if !module.is_empty() {
        t.rewrite_module_dot_bazel(module);
    }
    if !flags.is_empty() {
        t.use_configuration(flags);
    }
    t.remove_fail_fast_handler();
    t
}

/// The failure detail's message and category of the `ViewCreationFailedException` of analysing
/// `target`. The exception's own message is the oracle's ERROR line, `Analysis of target
/// '<target>' failed; build aborted`, in each case's log under `probes/hash/oracle`: iep.log
/// (sha256 df31baa0) line 2, iep-extra-parse.log (c0152c60) line 3, tcc-module-parse.log
/// (8ab9f55a) line 2, tcc-extra-parse.log (2b1cc23d) line 3 and tcc-module-nopkg.log
/// (712a093a) line 4.
fn failure(t: &mut BuildViewTestCase, target: &str) -> (String, Option<Category>) {
    match t.update_targets(
        &[target],
        &[],
        /* keep_going= */ false,
        /* loading_phase_threads= */ 1,
    ) {
        Err(UpdateError::ViewCreationFailed {
            message,
            failure_detail,
        }) => {
            assert_eq!(
                message,
                format!("Analysis of target '{target}' failed; build aborted")
            );
            (failure_detail.message, failure_detail.category)
        }
        Err(e) => panic!("not a ViewCreationFailedException: {e}"),
        Ok(_) => panic!("the analysis of {target} succeeded"),
    }
}

fn analysis_code(category: Option<Category>) -> Option<i32> {
    match category {
        Some(Category::Analysis(a)) => Some(a.code),
        _ => None,
    }
}

/// Oracle case iep: `register_execution_platforms("//test:bad_exec_platform_label")`, build
/// `//test:g`: analysis.code INVALID_EXECUTION_PLATFORM. The message ends with the workspace's
/// `test/BUILD` path.
/// Checks `InvalidExecutionPlatformLabelException.getDetailedExitCode`
/// (RegisteredExecutionPlatformsFunction.java:276).
#[test]
fn blaze_only_a_missing_registered_execution_platform_has_its_own_analysis_code() {
    let mut t = set_up(
        &["register_execution_platforms(\"//test:bad_exec_platform_label\")\n"],
        &[],
    );
    let (message, category) = failure(&mut t, "//test:g");
    let prefix = "Analysis of target '//test:g' failed; build aborted: invalid registered \
                  execution platform '//test:bad_exec_platform_label': no such target \
                  '//test:bad_exec_platform_label': target 'bad_exec_platform_label' not \
                  declared in package 'test' defined by ";
    assert!(
        message.starts_with(prefix) && message.ends_with("/test/BUILD"),
        "{message}"
    );
    assert_eq!(
        analysis_code(category),
        Some(analysis::Code::InvalidExecutionPlatform as i32)
    );
}

/// Oracle case iep-extra-parse: `--extra_execution_platforms=//foo:bar:baz`, build `//test:g`.
/// Checks `InvalidExecutionPlatformLabelException.getDetailedExitCode`
/// (RegisteredExecutionPlatformsFunction.java:276).
#[test]
fn blaze_only_an_extra_execution_platform_that_does_not_parse_has_its_own_analysis_code() {
    let mut t = set_up(&[], &["--extra_execution_platforms=//foo:bar:baz"]);
    let (message, category) = failure(&mut t, "//test:g");
    assert_eq!(
        message,
        "Analysis of target '//test:g' failed; build aborted: invalid registered execution \
         platform '//foo:bar:baz': invalid target name 'bar:baz': target names may not contain ':'"
    );
    assert_eq!(
        analysis_code(category),
        Some(analysis::Code::InvalidExecutionPlatform as i32)
    );
}

/// The tcc cases' message and code for `//foo:bar:baz`: targetPatterns.code LABEL_SYNTAX_ERROR.
fn assert_label_syntax_error(t: &mut BuildViewTestCase) {
    let (message, category) = failure(t, "//tc:user");
    assert_eq!(
        message,
        "Analysis of target '//tc:user' failed; build aborted: invalid target name 'bar:baz': \
         target names may not contain ':'"
    );
    match category {
        Some(Category::TargetPatterns(c)) => {
            assert_eq!(c.code, target_patterns::Code::LabelSyntaxError as i32)
        }
        other => panic!("not a TargetPatterns failure: {other:?}"),
    }
}

/// Oracle case tcc-module-parse: `register_toolchains("//foo:bar:baz")`, build `//tc:user` (an
/// optional toolchain type, so the registered toolchains are read).
/// Checks `ToolchainException.getDetailedExitCode` (ToolchainException.java:51).
#[test]
fn blaze_only_a_registered_toolchain_that_does_not_parse_keeps_the_target_patterns_code() {
    let mut t = set_up(&["register_toolchains(\"//foo:bar:baz\")\n"], &[]);
    assert_label_syntax_error(&mut t);
}

/// Oracle case tcc-extra-parse: `--extra_toolchains=//foo:bar:baz`, build `//tc:user`.
/// Checks `ToolchainException.getDetailedExitCode` (ToolchainException.java:51).
#[test]
fn blaze_only_an_extra_toolchain_that_does_not_parse_keeps_the_target_patterns_code() {
    let mut t = set_up(&[], &["--extra_toolchains=//foo:bar:baz"]);
    assert_label_syntax_error(&mut t);
}

/// Oracle case tcc-module-nopkg: `register_toolchains("//nosuchpkg:all")`, build `//tc:user`:
/// packageLoading.code BUILD_FILE_MISSING.
/// Checks `ToolchainException.getDetailedExitCode` (ToolchainException.java:51).
#[test]
fn blaze_only_a_registered_toolchain_pattern_without_a_package_keeps_the_package_loading_code() {
    let mut t = set_up(&["register_toolchains(\"//nosuchpkg:all\")\n"], &[]);
    let (message, category) = failure(&mut t, "//tc:user");
    assert_eq!(
        message,
        "Analysis of target '//tc:user' failed; build aborted: BUILD file not found in any of \
         the following directories. Add a BUILD file to a directory to mark it as a package.\n \
         - nosuchpkg"
    );
    match category {
        Some(Category::PackageLoading(c)) => {
            assert_eq!(c.code, package_loading::Code::BuildFileMissing as i32)
        }
        other => panic!("not a PackageLoading failure: {other:?}"),
    }
}
