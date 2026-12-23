//! Blaze-only tests of the identity of providers created during analysis: two targets of one
//! rule each call `provider()` in their implementation. At the pin no Java test covers this case;
//! the expected values follow the Java lines below.
//!
//! - RuleContext.java:231: a rule context's symbol generator is keyed by its action owner symbol
//!   (the target's `ActionLookupKey`), and RuleContext.java:981 gives it to the analysis thread.
//! - SymbolGenerator.java:137-144: two tokens are equal when owner and index are, so the
//!   providers of two targets (two keys) differ; StarlarkProvider.java:516 compares unexported
//!   providers by token, and StructImpl.java:106 compares instances by provider first.
//! - StarlarkProvider.java:522 and StarlarkInfoNoSchema.java:197-200: an unexported provider and
//!   its instances are not immutable, so StarlarkValue.java:119-121 refuses them as dict keys.

use blaze_starlark::structs::StarlarkInfo;

use crate::testing::BuildViewTestCase;

fn set_up() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
    t.scratch.file(
        "test/rules.bzl",
        &[r#"Out = provider(fields = ["p", "v"])

def _leaf_impl(ctx):
    P = provider()
    return [Out(p = P, v = P(x = 1))]

leaf = rule(implementation = _leaf_impl)

Result = provider(fields = ["same_provider", "same_value", "same_provider_self", "same_value_self"])

def _cmp_impl(ctx):
    a = ctx.attr.a[Out]
    b = ctx.attr.b[Out]
    return [Result(
        same_provider = a.p == b.p,
        same_value = a.v == b.v,
        same_provider_self = a.p == ctx.attr.a[Out].p,
        same_value_self = a.v == ctx.attr.a[Out].v,
    )]

cmp = rule(implementation = _cmp_impl, attrs = {"a": attr.label(), "b": attr.label()})

def _keys_impl(ctx):
    d = {ctx.attr.a[Out].v: 1, ctx.attr.b[Out].v: 2}
    return [Result(same_value = len(d))]

keys = rule(implementation = _keys_impl, attrs = {"a": attr.label(), "b": attr.label()})
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load(":rules.bzl", "cmp", "keys", "leaf")
leaf(name = "a")
leaf(name = "b")
cmp(name = "cmp", a = ":a", b = ":b")
keys(name = "keys", a = ":a", b = ":b")
"#],
    );
    t
}

fn result_field(t: &mut BuildViewTestCase, name: &str) -> bool {
    let target = t
        .get_configured_target("//test:cmp")
        .expect("the configured target");
    let result = BuildViewTestCase::get_starlark_provider(&target, "//test:rules.bzl", "Result")
        .expect("NullPointerException: no Result");
    let info = StarlarkInfo::from_value(result.value()).expect("ClassCastException: StructImpl");
    let value = info
        .get_field(name)
        .unwrap_or_else(|| panic!("no field {name}"));
    value
        .unpack_bool()
        .unwrap_or_else(|| panic!("{name} is not a bool: {value}"))
}

#[test]
fn blaze_only_providers_of_two_targets_differ() {
    let mut t = set_up();
    assert!(!result_field(&mut t, "same_provider"));
    assert!(!result_field(&mut t, "same_value"));
}

#[test]
fn blaze_only_provider_of_one_target_equals_itself() {
    let mut t = set_up();
    assert!(result_field(&mut t, "same_provider_self"));
    assert!(result_field(&mut t, "same_value_self"));
}

#[test]
fn blaze_only_instances_of_unexported_providers_are_not_dict_keys() {
    let mut t = set_up();
    t.check_error_for_label("//test:keys", "unhashable type: 'struct'");
}
