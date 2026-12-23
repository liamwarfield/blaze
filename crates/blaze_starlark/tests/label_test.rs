//! The Label value and `Label()` (cmdline/Label.java Starlark methods,
//! StarlarkRuleClassFunctions.label).

mod common;

use common::eval_expr;
use common::exec_err;

#[test]
fn constructor_and_attributes() {
    assert_eq!(eval_expr("Label('//a/b:c').name"), Ok(r#""c""#.into()));
    assert_eq!(eval_expr("Label('//a/b:c').package"), Ok(r#""a/b""#.into()));
    assert_eq!(eval_expr("Label(':c').package"), Ok(r#""pkg""#.into()));
    assert_eq!(
        eval_expr("Label('@foo//x').repo_name"),
        Ok(r#""foo+""#.into())
    );
    assert_eq!(
        eval_expr("Label('@foo//x').workspace_root"),
        Ok(r#""external/foo+""#.into())
    );
    assert_eq!(
        eval_expr("Label('//a:b').same_package_label('d')"),
        Ok(r#"Label("//a:d")"#.into())
    );
    assert_eq!(
        eval_expr("Label('//a:b').relative(':e')"),
        Ok(r#"Label("//a:e")"#.into())
    );
    assert_eq!(
        eval_expr("Label(Label('//a:b'))"),
        Ok(r#"Label("//a:b")"#.into())
    );
}

#[test]
fn repr_str_equality() {
    assert_eq!(
        eval_expr("repr(Label('//a:b'))"),
        Ok(r#""Label(\"//a:b\")""#.into())
    );
    assert_eq!(eval_expr("str(Label('//a:b'))"), Ok(r#""@@//a:b""#.into()));
    assert_eq!(
        eval_expr("Label('//a:b') == Label('//a:b')"),
        Ok("True".into())
    );
    assert_eq!(eval_expr("type(Label('//a:b'))"), Ok(r#""Label""#.into()));
    assert_eq!(
        eval_expr("sorted([Label('//b:a'), Label('//a:b')])"),
        Ok(r#"[Label("//a:b"), Label("//b:a")]"#.into())
    );
    assert_eq!(
        eval_expr("len(dict([(Label('//a:b'), 1), (Label('//a:b'), 2)]))"),
        Ok("1".into())
    );
}

#[test]
fn invalid_label() {
    let e = exec_err("x = Label('//a:b:c')").unwrap_err();
    assert!(e.starts_with("invalid label in Label(): "), "{e}");
}

/// starlark-rust patch 0011: `%s` and `"{}".format` use `str`, as Bazel does.
#[test]
fn patch_0011_percent_s_uses_str() {
    assert_eq!(
        eval_expr("'%s' % Label('//a:b')"),
        Ok(r#""@@//a:b""#.into())
    );
    assert_eq!(
        eval_expr("'x=%s' % Label('//a:b')"),
        Ok(r#""x=@@//a:b""#.into())
    );
    assert_eq!(
        eval_expr("'{}'.format(Label('//a:b'))"),
        Ok(r#""@@//a:b""#.into())
    );
    assert_eq!(
        eval_expr("'%r' % Label('//a:b')"),
        Ok(r#""Label(\"//a:b\")""#.into())
    );
}

// Java: src/test/java/com/google/devtools/build/lib/cmdline/LabelTest.java:462 LabelTest.starlarkStrAndRepr
// (moved here from blaze_cmdline's label_test.rs: the Label's Starlark value lives in this crate).
// Outside an evaluation `str` uses the default of
// --incompatible_unambiguous_label_stringification (true), as StarlarkSemantics.DEFAULT.
#[test]
fn starlark_str_and_repr() {
    use blaze_starlark::label::LabelValue;
    use starlark::environment::Module;
    Module::with_temp_heap(|module| {
        let label = module.heap().alloc(LabelValue(
            blaze_cmdline::Label::parse_canonical("//x").unwrap(),
        ));
        assert_eq!(label.to_str(), "@@//x:x");
        assert_eq!(label.to_repr(), "Label(\"//x:x\")");

        let label = module.heap().alloc(LabelValue(
            blaze_cmdline::Label::parse_canonical("@hello//x").unwrap(),
        ));
        assert_eq!(label.to_str(), "@@hello//x:x");
        assert_eq!(label.to_repr(), "Label(\"@@hello//x:x\")");
        starlark::Result::Ok(())
    })
    .unwrap();
}

// The members of Label with `enableOnlyWithFlag = INCOMPATIBLE_ENABLE_DEPRECATED_LABEL_APIS`
// (Label.java:389 workspace_root, :551 workspace_name, :626 relative). Java leaves them out of
// the class's members when the flag is off (CallUtils.java:137), so `dir`, `hasattr`, `getattr`
// and attribute access treat them as missing (Starlark.java:1015). Expected values: the oracle
// (Bazel 9.3.2, load-time prints of a .bzl under `query`, probe
// ~/.cache/blaze/work/debugger-fix/lb1o/probe.sh, 2026-12-23). The pin's own tests of the flag
// are StarlarkIntegrationTest.testWorkspaceRootDisabledWithoutDeprecatedLabelApis (:211) and
// testRepoRootEnabledWithoutDeprecatedLabelApis (:236), in blaze_sky_top's port of that class.

fn exec_with_deprecated_label_apis(
    enabled: bool,
    src: &str,
) -> Result<starlark::environment::FrozenModule, String> {
    let semantics = blaze_starlark::StarlarkSemantics {
        incompatible_enable_deprecated_label_apis: enabled,
        ..blaze_starlark::StarlarkSemantics::default()
    };
    common::exec_with(src, semantics, blaze_starlark::loader::LoadMap::new())
        .0
        .map_err(|e| e.message)
}

#[test]
fn blaze_only_deprecated_label_apis_off_hides_the_three_members() {
    let m = exec_with_deprecated_label_apis(
        false,
        r#"
L = Label("//x:y")
d = dir(L)
h = [hasattr(L, "workspace_root"), hasattr(L, "workspace_name"), hasattr(L, "relative"), hasattr(L, "repo_root"), hasattr(L, "repo_name")]
g = getattr(L, "workspace_root", "DEF")
"#,
    )
    .unwrap();
    assert_eq!(
        common::global_repr(&m, "d"),
        r#"["name", "package", "repo_name", "repo_root", "same_package_label"]"#
    );
    assert_eq!(
        common::global_repr(&m, "h"),
        "[False, False, False, True, True]"
    );
    assert_eq!(common::global_repr(&m, "g"), r#""DEF""#);
}

#[test]
fn blaze_only_deprecated_label_apis_off_member_errors() {
    for (src, member) in [
        (r#"X = Label("//x:y").workspace_root"#, "workspace_root"),
        (r#"X = Label("//x:y").workspace_name"#, "workspace_name"),
        (r#"X = Label("//x:y").relative(":z")"#, "relative"),
        (r#"X = getattr(Label("//x:y"), "relative")"#, "relative"),
    ] {
        assert_eq!(
            exec_with_deprecated_label_apis(false, src).map(|_| ()),
            Err(format!("'Label' value has no field or method '{member}'")),
            "{src}"
        );
    }
}

#[test]
fn blaze_only_deprecated_label_apis_on_keeps_the_default_path() {
    let m = exec_with_deprecated_label_apis(
        true,
        r#"
L = Label("@@foo//x:y")
d = dir(L)
h = [hasattr(L, "workspace_root"), hasattr(L, "workspace_name"), hasattr(L, "relative"), hasattr(L, "repo_root"), hasattr(L, "repo_name")]
v = [L.workspace_root, L.workspace_name, str(L.relative(":z"))]
"#,
    )
    .unwrap();
    assert_eq!(
        common::global_repr(&m, "d"),
        r#"["name", "package", "relative", "repo_name", "repo_root", "same_package_label", "workspace_name", "workspace_root"]"#
    );
    assert_eq!(
        common::global_repr(&m, "h"),
        "[True, True, True, True, True]"
    );
    assert_eq!(
        common::global_repr(&m, "v"),
        r#"["external/foo", "foo", "@@foo//x:z"]"#
    );
}
