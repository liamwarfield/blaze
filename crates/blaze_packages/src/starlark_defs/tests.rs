//! Port of the .bzl-only parts of `src/test/java/.../starlark/StarlarkRuleClassFunctionsTest`.
//! Expected values come from the Java test. Tests needing BUILD loading, analysis or
//! configured targets are generated as `#[ignore]` stubs in `tests_ignored.rs`.

use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_starlark::EvalError;
use blaze_starlark::FileKind;
use blaze_starlark::Phase;
use blaze_starlark::StarlarkSemantics;
use blaze_starlark::ThreadContext;
use blaze_starlark::env::NativeRegistry;
use blaze_starlark::eval;
use blaze_starlark::loader::LoadMap;
use blaze_starlark::thread::CollectingEvents;
use starlark::environment::FrozenModule;
use starlark::values::ValueLike;

use super::attr_module::as_descriptor;
use super::rule_class_functions::rule_function_state;
use super::value_cell::resolve;
use crate::attribute::Attribute;
use crate::bzl_context::BazelModuleContext;
use crate::bzl_context::BzlInitThreadContext;
use crate::rule_class::RuleClass;
use crate::types::AttrValue;
use crate::types::FileTypeSet;
use crate::types::Type;

fn registry() -> NativeRegistry {
    let mut r = NativeRegistry::with_blaze_starlark_builtins();
    r.register(&[FileKind::Bzl], super::register_bzl_toplevels);
    r.register(
        &[FileKind::Bzl],
        super::register_rule_class_provider_bzl_toplevels,
    );
    // `select` is a global of .bzl files too (SelectorList.SelectLibrary, @GlobalMethods
    // environment BUILD and BZL, SelectorList.java:245).
    r.register(&[FileKind::Bzl], crate::build::register_select);
    r
}

/// Executes `src` as the top level of `//pkg:<file_name>` in a .bzl initialization thread.
fn exec_bzl_with(
    file_name: &str,
    src: &str,
    semantics: StarlarkSemantics,
) -> Result<FrozenModule, EvalError> {
    exec_bzl_with_events(
        file_name,
        src,
        semantics,
        Arc::new(CollectingEvents::default()),
    )
}

/// [`exec_bzl_with`] reporting the thread's events to `events`.
fn exec_bzl_with_events(
    file_name: &str,
    src: &str,
    semantics: StarlarkSemantics,
    events: Arc<CollectingEvents>,
) -> Result<FrozenModule, EvalError> {
    exec_bzl_in(registry, file_name, src, semantics, events)
}

/// [`exec_bzl_with_events`] with the predeclared symbols of `make_registry()`.
fn exec_bzl_in(
    make_registry: fn() -> NativeRegistry,
    file_name: &str,
    src: &str,
    semantics: StarlarkSemantics,
    events: Arc<CollectingEvents>,
) -> Result<FrozenModule, EvalError> {
    let file_name = file_name.to_owned();
    let src = src.to_owned();
    eval::run_on_evaluation_thread(move || {
        let label = Label::parse_canonical(&format!("//pkg:{file_name}")).unwrap();
        let mapping = blaze_cmdline::repository_mapping::EMPTY.clone();
        let module_context = Arc::new(BazelModuleContext {
            label: label.clone(),
            is_builtins: false,
            repo_mapping: mapping.clone(),
            filename: file_name.clone(),
            loads: Vec::new(),
            bzl_transitive_digest: vec![1, 2, 3],
        });
        let ctx = ThreadContext::new(Phase::BzlLoad, Arc::new(semantics.clone()), events)
            .with_file_label(label.clone())
            .with_main_repo_mapping(mapping.clone())
            .with_file_package_context(
                file_name.clone(),
                blaze_cmdline::LabelPackageContext::of(
                    label.get_package_identifier(),
                    mapping.clone(),
                ),
            )
            .with_payload(BzlInitThreadContext {
                bzl_file: label,
                transitive_digest: vec![1, 2, 3],
                bzl_visibility: None,
                tools_repository: Some(blaze_cmdline::repository_name::BAZEL_TOOLS.clone()),
                fragment_names: vec!["cpp".to_owned(), "java".to_owned(), "apple".to_owned()],
                main_repo_mapping: mapping,
            });
        let globals = make_registry().build(FileKind::Bzl, &semantics);
        eval::compile(FileKind::Bzl, &file_name, src).and_then(|c| {
            eval::exec_module_with_extra_value(
                c,
                &globals,
                &LoadMap::new(),
                &ctx,
                &Default::default(),
                // Java: the module's client data (BazelModuleContext).
                |module| {
                    module
                        .heap()
                        .alloc(crate::bzl_context::BazelModuleContextValue(
                            module_context.clone(),
                        ))
                },
            )
        })
    })
}

fn exec_bzl(file_name: &str, src: &str) -> FrozenModule {
    match exec_bzl_with(file_name, src, StarlarkSemantics::default()) {
        Ok(m) => m,
        Err(e) => panic!("{e}"),
    }
}

fn eval_error(file_name: &str, src: &str) -> String {
    match exec_bzl_with(file_name, src, StarlarkSemantics::default()) {
        Ok(_) => panic!("expected an error"),
        Err(e) => e.message,
    }
}

fn assert_error_contains(file_name: &str, expected: &str, src: &str) {
    let msg = eval_error(file_name, src);
    assert!(
        msg.contains(expected),
        "{msg:?} does not contain {expected:?}"
    );
}

/// Java `buildAttribute(name, lines...)`.
fn build_attribute(file_name: &str, name: &str, expr: &str) -> Attribute {
    let m = exec_bzl(file_name, &format!("{name} = {expr}\n"));
    let v = m.get(name).unwrap();
    as_descriptor(v.value().to_value()).unwrap().build(name)
}

/// Java `getRuleClass(name)`.
fn get_rule_class(m: &FrozenModule, name: &str) -> Arc<RuleClass> {
    let v = m.get(name).unwrap();
    rule_function_state(v.value().to_value())
        .unwrap()
        .rule_class()
        .unwrap()
        .clone()
}

#[test]
fn test_attr_with_only_type() {
    let attr = build_attribute("t1.bzl", "a1", "attr.string_list()");
    assert!(attr.starlark_defined());
    assert_eq!(attr.get_type(), Type::StringList);
}

#[test]
fn test_output_list_attr() {
    let attr = build_attribute("t2.bzl", "a1", "attr.output_list()");
    assert!(attr.starlark_defined());
    assert_eq!(attr.get_type(), Type::OutputList);
}

#[test]
fn test_int_list_attr() {
    let attr = build_attribute("t3.bzl", "a1", "attr.int_list()");
    assert!(attr.starlark_defined());
    assert_eq!(attr.get_type(), Type::IntegerList);
}

#[test]
fn test_output_attr() {
    let attr = build_attribute("t4.bzl", "a1", "attr.output()");
    assert!(attr.starlark_defined());
    assert_eq!(attr.get_type(), Type::Output);
}

#[test]
fn test_string_dict_attr() {
    let attr = build_attribute("t5.bzl", "a1", "attr.string_dict(default = {'a': 'b'})");
    assert!(attr.starlark_defined());
    assert_eq!(attr.get_type(), Type::StringDict);
}

#[test]
fn test_string_list_dict_attr() {
    let attr = build_attribute(
        "t6.bzl",
        "a1",
        "attr.string_list_dict(default = {'a': ['b', 'c']})",
    );
    assert!(attr.starlark_defined());
    assert_eq!(attr.get_type(), Type::StringListDict);
}

#[test]
fn test_attr_allowed_file_types_any_file() {
    let attr = build_attribute("t7.bzl", "a1", "attr.label_list(allow_files = True)");
    assert!(attr.starlark_defined());
    assert_eq!(
        attr.get_allowed_file_types_predicate(),
        Some(&FileTypeSet::AnyFile)
    );
}

#[test]
fn test_attr_allowed_file_types_wrong_type() {
    assert_error_contains(
        "t8.bzl",
        "got value of type 'int', want 'bool, sequence, or NoneType'",
        "attr.label_list(allow_files = 18)\n",
    );
}

#[test]
fn test_attr_name_special_characters_are_forbidden() {
    assert_error_contains(
        "t9.bzl",
        "attribute name `ab$c` is not a valid identifier",
        "def impl(ctx): return\nr = rule(impl, attrs = {'ab$c': attr.int()})\n",
    );
}

#[test]
fn test_attr_name_cannot_start_with_digit() {
    assert_error_contains(
        "t10.bzl",
        "attribute name `2_foo` is not a valid identifier",
        "def impl(ctx): return\nr = rule(impl, attrs = {'2_foo': attr.int()})\n",
    );
}

#[test]
fn test_attr_allowed_single_file_types_wrong_type() {
    assert_error_contains(
        "t11.bzl",
        "allow_single_file should be a boolean or a string list",
        "attr.label(allow_single_file = 18)\n",
    );
}

#[test]
fn test_attr_default_value_bad_type() {
    assert_error_contains(
        "t12.bzl",
        "got value of type 'int', want 'string'",
        "attr.string(default = 1)\n",
    );
}

#[test]
fn test_attr_cfg_host_disabled() {
    let semantics = StarlarkSemantics {
        incompatible_disable_starlark_host_transitions: true,
        ..StarlarkSemantics::default()
    };
    let msg = match exec_bzl_with("t13.bzl", "attr.label(cfg = 'host')\n", semantics) {
        Ok(_) => panic!("expected an error"),
        Err(e) => e.message,
    };
    assert!(msg.contains("Please use 'cfg = \"exec\"' instead"), "{msg}");
}

#[test]
fn test_attr_mandatory() {
    let attr = build_attribute("t14.bzl", "a1", "attr.string(mandatory=True)");
    assert!(attr.is_mandatory());
    assert!(!attr.is_non_empty());
}

#[test]
fn test_attr_allow_empty() {
    let attr = build_attribute("t15.bzl", "a1", "attr.string_list(allow_empty=False)");
    assert!(attr.is_non_empty());
    assert!(!attr.is_mandatory());
}

#[test]
fn test_attr_values() {
    let attr = build_attribute("t16.bzl", "a1", "attr.string(values = ['ab', 'cd'])");
    let predicate = attr.get_allowed_values().unwrap();
    assert!(predicate.apply(&AttrValue::String("ab".to_owned())));
    assert!(!predicate.apply(&AttrValue::String("xy".to_owned())));
}

#[test]
fn test_attr_int_values() {
    let attr = build_attribute("t17.bzl", "a1", "attr.int(values = [1, 2])");
    let predicate = attr.get_allowed_values().unwrap();
    assert!(predicate.apply(&AttrValue::Int(2)));
    assert!(!predicate.apply(&AttrValue::Int(3)));
}

// AP-1 (review 2026-12-03-ports-52a): `values` keeps each int as the StarlarkInt it is, of any
// size (Attribute.AllowedValueSet holds the Starlark values, StarlarkAttrModule.java:455; no
// Type.INTEGER conversion). Reason text from the oracle (server-5 probe-ap.sh, //r:bad).
#[test]
fn test_attr_int_values_of_any_size() {
    let big: num_bigint::BigInt = "99999999999999999999".parse().unwrap();
    let attr = build_attribute(
        "t17b.bzl",
        "a1",
        "attr.int(values = [1, 99999999999999999999, -99999999999999999999, 1])",
    );
    let predicate = attr.get_allowed_values().unwrap();
    assert!(predicate.apply(&AttrValue::Int(1)));
    assert!(predicate.apply(&AttrValue::WideInt(big.clone())));
    assert!(predicate.apply(&AttrValue::WideInt(-big.clone())));
    assert!(!predicate.apply(&AttrValue::Int(2)));
    assert!(!predicate.apply(&AttrValue::WideInt(big - 1)));
    assert_eq!(
        predicate.get_error_reason(&AttrValue::Int(2)),
        "has to be one of '1', '99999999999999999999', or '-99999999999999999999' instead of '2'"
    );
}

/// The `AllowedValueSet` of `attr` built from the .bzl `prelude` + `a1 = <expr>`.
fn allowed_values_of(file_name: &str, prelude: &str, expr: &str) -> Attribute {
    let m = exec_bzl(file_name, &format!("{prelude}a1 = {expr}\n"));
    let v = m.get("a1").unwrap();
    as_descriptor(v.value().to_value()).unwrap().build("a1")
}

// Elements of `values` of other types (Java keeps the Starlark values themselves,
// StarlarkAttrModule.java:455, compared with `equals`). Reasons from the oracle (server-5
// probe-av.sh, ws11, 2026-12-03): accepted, matching no string or int except a float equal to an
// int, equal elements dropped, each printed with Java's toString.
#[test]
fn test_attr_values_of_other_types() {
    let reason = |file: &str, prelude: &str, expr: &str, value: AttrValue| {
        let attr = allowed_values_of(file, prelude, expr);
        let predicate = attr.get_allowed_values().unwrap();
        assert!(!predicate.apply(&value), "{expr}");
        predicate.get_error_reason(&value)
    };
    let s = |x: &str| AttrValue::String(x.to_owned());
    assert_eq!(
        reason(
            "tv1.bzl",
            "",
            "attr.string(values = ['a', 1.5, None, [1, 'x'], (1,), {'k': 'v'}, struct(x = 1)])",
            s("b")
        ),
        "has to be one of 'a', '1.5', 'None', '[1, \"x\"]', '(1,)', '{\"k\": \"v\"}', or \
         'struct(x = 1)' instead of 'b'"
    );
    assert_eq!(
        reason("tv2.bzl", "", "attr.string(values = [None])", s("x")),
        "has to be one of 'None' instead of 'x'"
    );
    assert_eq!(
        reason(
            "tv3.bzl",
            "def _f():\n    pass\n",
            "attr.string(values = ['a', _f, len, depset([1])])",
            s("b")
        ),
        "has to be one of 'a', '_f()', 'len', or 'depset([1])' instead of 'b'"
    );
    assert_eq!(
        reason(
            "tv4.bzl",
            "",
            "attr.string(values = ['a', Label('//x:y'), [Label('//x:y')], \
             {Label('//x:y'): (1, None)}])",
            s("b")
        ),
        "has to be one of 'a', '//x:y', '[Label(\"//x:y\")]', or \
         '{Label(\"//x:y\"): (1, None)}' instead of 'b'"
    );
    assert_eq!(
        reason(
            "tv5.bzl",
            "",
            "attr.int(values = [1e20, 0.1, float('nan'), float('nan'), float('inf'), -0.0, 3])",
            AttrValue::Int(4)
        ),
        "has to be one of '1e+20', '0.1', 'nan', '+inf', '-0.0', or '3' instead of '4'"
    );
    assert_eq!(
        reason(
            "tv6.bzl",
            "",
            "attr.int(values = [2147483648.0, 1e300])",
            AttrValue::Int(1)
        ),
        "has to be one of '2147483648.0' or '1e+300' instead of '1'"
    );
    // A string never equals a float (the aspect parameter "1.5" against 1.5).
    assert_eq!(
        reason(
            "tv7.bzl",
            "",
            "attr.string(values = ['x', 1.5, None])",
            s("1.5")
        ),
        "has to be one of 'x', '1.5', or 'None' instead of '1.5'"
    );
}

// More elements of `values`, each printed with its class's toString. Reasons from the oracle
// (query-6 probe np/ws/pkg3, 2026-12-13): a range as its elements (AbstractCollection.toString),
// a select as its repr, a Starlark provider as `<provider>`, a rule as `rule(...)`, a native rule
// as `genrule(...)`, a macro as `macro(...)`, an exec_group and a toolchain_type as records.
#[test]
fn test_attr_values_java_to_string_of_more_types() {
    let reason = |file: &str, prelude: &str, expr: &str| {
        let attr = allowed_values_of(file, prelude, expr);
        let predicate = attr.get_allowed_values().unwrap();
        let value = AttrValue::String("zz".to_owned());
        assert!(!predicate.apply(&value), "{expr}");
        predicate.get_error_reason(&value)
    };
    assert_eq!(
        reason(
            "tv10.bzl",
            "P = provider()\n\
             def _impl(ctx):\n    pass\n\
             r0 = rule(implementation = _impl)\n\
             def _mimpl(name, visibility):\n    pass\n\
             m0 = macro(implementation = _mimpl)\n",
            "attr.string(values = [range(3), range(0), range(1, 7, 2), \
             select({'//conditions:default': 1}), \
             select({'//conditions:default': [1]}) + [2], P, r0, m0, 'ok'])"
        ),
        "has to be one of '[0, 1, 2]', '[]', '[1, 3, 5]', \
         'select({\"//conditions:default\": 1})', \
         'select({\"//conditions:default\": [1]}) + [2]', '<provider>', 'rule(...)', \
         'macro(...)', or 'ok' instead of 'zz'"
    );
    assert_eq!(
        reason(
            "tv11.bzl",
            "",
            "attr.string(values = [exec_group(), config_common.toolchain_type('//x:y'), 'ok'])"
        ),
        "has to be one of 'DeclaredExecGroup[toolchainTypesMap={}, execCompatibleWith=[], \
         copyFromDefault=false]', 'ToolchainTypeRequirement[toolchainType=//x:y, \
         mandatory=true, ignoreIfInvalid=false]', or 'ok' instead of 'zz'"
    );
    assert_eq!(
        reason(
            "tv12.bzl",
            "",
            "attr.string(values = [exec_group(toolchains = ['//x:y', \
             config_common.toolchain_type('//x:z', mandatory = False)], \
             exec_compatible_with = ['//c:a', '//c:b']), \
             config_common.toolchain_type('@@other//x:y', mandatory = False), 'ok'])"
        ),
        "has to be one of 'DeclaredExecGroup[toolchainTypesMap={//x:y=ToolchainTypeRequirement\
         [toolchainType=//x:y, mandatory=true, ignoreIfInvalid=false], \
         //x:z=ToolchainTypeRequirement[toolchainType=//x:z, mandatory=false, \
         ignoreIfInvalid=false]}, execCompatibleWith=[//c:a, //c:b], copyFromDefault=false]', \
         'ToolchainTypeRequirement[toolchainType=@@other//x:y, mandatory=false, \
         ignoreIfInvalid=false]', or 'ok' instead of 'zz'"
    );
}

// A float equals the int of the same value (StarlarkFloat.equals, StarlarkFloat.java:108):
// oracle `attr.int(values = [1.0, 2])` accepts n = 1, and `[1, 1.0, 2, 2]` lists '1' or '2'.
#[test]
fn test_attr_int_values_with_floats() {
    let attr = allowed_values_of("tv8.bzl", "", "attr.int(values = [1.0, 2])");
    let predicate = attr.get_allowed_values().unwrap();
    assert!(predicate.apply(&AttrValue::Int(1)));
    assert!(predicate.apply(&AttrValue::Int(2)));
    assert_eq!(
        predicate.get_error_reason(&AttrValue::Int(3)),
        "has to be one of '1.0' or '2' instead of '3'"
    );
    let attr = allowed_values_of("tv9.bzl", "", "attr.int(values = [1, 1.0, 2, 2])");
    assert_eq!(
        attr.get_allowed_values()
            .unwrap()
            .get_error_reason(&AttrValue::Int(3)),
        "has to be one of '1' or '2' instead of '3'"
    );
    // From the Java (intEqualsFloat is exact): an aspect parameter beyond 32 bits against an
    // integral float; -0.0 equals 0.
    let attr = allowed_values_of(
        "tv10.bzl",
        "",
        "attr.int(values = [1e20, 2147483648.0, -0.0, 0.5])",
    );
    let predicate = attr.get_allowed_values().unwrap();
    let big = |s: &str| AttrValue::WideInt(s.parse().unwrap());
    assert!(predicate.apply(&big("100000000000000000000")));
    assert!(predicate.apply(&big("2147483648")));
    assert!(predicate.apply(&AttrValue::Int(0)));
    assert!(!predicate.apply(&big("100000000000000000001")));
    assert!(!predicate.apply(&AttrValue::Int(1)));
}

// AP-1: an aspect parameter from --aspects_parameters (StarlarkInt.parse, any size) checked
// against `values` with big ints (StarlarkDefinedAspect.java:380). Oracle: server-5
// probe-ap.sh, `--aspects=//a:a2.bzl%asp --aspects_parameters=n=...`.
#[test]
fn aspect_int_parameter_of_any_size_in_values() {
    let m = exec_bzl(
        "ta12.bzl",
        "def _impl(target, ctx):\n  pass\n\
         a = aspect(_impl, attrs = {'n': attr.int(values = [1, 99999999999999999999, \
         -99999999999999999999])})\n",
    );
    let mut b = crate::rule_class::AspectsListBuilder::new();
    b.add_starlark_aspect(super::aspect::aspect_handle_of(&m.get("a").unwrap()).unwrap())
        .unwrap();
    let list = b.build();
    for n in [
        "99999999999999999999",
        "-99999999999999999999",
        "1",
        "0x56BC75E2D630FFFFF",
    ] {
        assert!(
            list.build_aspects(&top_level_params(&[("n", n)])).is_ok(),
            "n={n}"
        );
    }
    for n in ["2", "99999999999999999998"] {
        assert_eq!(
            list.build_aspects(&top_level_params(&[("n", n)]))
                .unwrap_err()
                .get_message(),
            format!(
                "//pkg:ta12.bzl%a: invalid value in 'n' attribute: has to be one of '1', \
                 '99999999999999999999', or '-99999999999999999999' instead of '{n}'"
            )
        );
    }
}

#[test]
fn test_rule_bad_type_for_doc() {
    assert_error_contains(
        "t18.bzl",
        "got value of type 'int', want 'string or NoneType'",
        "def impl():\n  pass\nrule(impl, doc = 1)\n",
    );
}

#[test]
fn test_rule_add_toolchain() {
    let m = exec_bzl(
        "t19.bzl",
        r#"
def impl(ctx): return None
r1 = rule(impl,
    toolchains=[
        '//test:my_toolchain_type1',
        config_common.toolchain_type('//test:my_toolchain_type2'),
        config_common.toolchain_type('//test:my_toolchain_type3', mandatory=False),
        config_common.toolchain_type('//test:my_toolchain_type4', mandatory=True),
    ],
)
"#,
    );
    let c = get_rule_class(&m, "r1");
    let mandatory = |name: &str| {
        let l = Label::parse_canonical(name).unwrap();
        c.get_toolchain_types()
            .iter()
            .find(|t| t.toolchain_type == l)
            .unwrap_or_else(|| panic!("no toolchain type {name}"))
            .mandatory
    };
    assert!(mandatory("//test:my_toolchain_type1"));
    assert!(mandatory("//test:my_toolchain_type2"));
    assert!(!mandatory("//test:my_toolchain_type3"));
    assert!(mandatory("//test:my_toolchain_type4"));
}

#[test]
fn test_create_exec_group() {
    let m = exec_bzl(
        "t20.bzl",
        r#"
group = exec_group(
  toolchains=[
    '//test:my_toolchain_type1',
    config_common.toolchain_type('//test:my_toolchain_type2'),
    config_common.toolchain_type('//test:my_toolchain_type3', mandatory=False),
    config_common.toolchain_type('//test:my_toolchain_type4', mandatory=True),
  ],
  exec_compatible_with=['//constraint:cv1', '//constraint:cv2'],
)
"#,
    );
    let v = m.get("group").unwrap();
    let group = v
        .value()
        .downcast_ref::<super::rule_class_functions::ExecGroupValue>()
        .unwrap()
        .0
        .clone();
    let t = |name: &str| {
        group
            .toolchain_type(&Label::parse_canonical(name).unwrap())
            .unwrap()
            .mandatory
    };
    assert!(t("//test:my_toolchain_type1"));
    assert!(t("//test:my_toolchain_type2"));
    assert!(!t("//test:my_toolchain_type3"));
    assert!(t("//test:my_toolchain_type4"));
    assert!(
        group
            .exec_compatible_with
            .contains(&Label::parse_canonical("//constraint:cv1").unwrap())
    );
    assert!(
        group
            .exec_compatible_with
            .contains(&Label::parse_canonical("//constraint:cv2").unwrap())
    );
}

#[test]
fn test_rule_add_execution_constraints() {
    let m = exec_bzl(
        "t21.bzl",
        r#"
def impl():
  pass
r1 = rule(
  implementation = impl,
  exec_compatible_with=['//constraint:cv1', '//constraint:cv2'],
)
"#,
    );
    let c = get_rule_class(&m, "r1");
    let got: Vec<Label> = c
        .get_execution_platform_constraints()
        .iter()
        .cloned()
        .collect();
    assert_eq!(
        got,
        vec![
            Label::parse_canonical("//constraint:cv1").unwrap(),
            Label::parse_canonical("//constraint:cv2").unwrap(),
        ]
    );
}

#[test]
fn test_export_aliased_name() {
    // When there are multiple names aliasing the same StarlarkExportable, the first one to be
    // declared should be used.
    let m = exec_bzl(
        "t22.bzl",
        r#"
def _impl(ctx): pass
d = rule(implementation = _impl)
a = d
b = d
c = d
e = d
f = d
foo = d
bar = d
baz = d
x = d
y = d
z = d
"#,
    );
    assert_eq!(get_rule_class(&m, "d").get_name(), "d");
    assert_eq!(get_rule_class(&m, "foo").get_name(), "d");
}

#[test]
fn star_the_only_aspect_arg() {
    assert_error_contains(
        "t23.bzl",
        "'*' must be the only string in 'attr_aspects' list",
        "def _impl(target, ctx):\n   pass\naspect(_impl, attr_aspects=['*', 'foo'])\n",
    );
}

#[test]
fn invalid_attr_aspects_type() {
    assert_error_contains(
        "t24.bzl",
        "'attr_aspects' got value of type 'string', want 'sequence or function'",
        "def _impl(target, ctx):\n   pass\naspect(_impl, attr_aspects='foo')\n",
    );
}

#[test]
fn aspect_attrs() {
    let m = exec_bzl(
        "t25.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(_impl, attr_aspects=['srcs', \
         'data'])\n",
    );
    let v = m.get("my_aspect").unwrap();
    let data = super::aspect::aspect_data(v.value().to_value()).unwrap();
    match &data.attribute_aspects {
        crate::aspect::AspectPropagationEdgesSupplier::FixedList(l) => {
            let l = l.get_list();
            assert_eq!(
                l.iter().cloned().collect::<Vec<_>>(),
                vec!["srcs".to_owned(), "data".to_owned()]
            )
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn aspect_provides_error() {
    assert_error_contains(
        "t26.bzl",
        "at index 1 of provides, got element of type int, want Provider",
        "def _impl(target, ctx):\n   pass\ny = provider()\nmy_aspect = aspect(_impl, provides \
         = [y, 1])\n",
    );
}

/// Blaze-specific: the implementation handle of an exported rule class resolves to the frozen
/// function once the module is frozen (see `value_cell`).
#[test]
fn rule_implementation_handle_resolves_after_freeze() {
    let m = exec_bzl(
        "t27.bzl",
        "def impl(ctx): return None\nrule1 = rule(impl)\n",
    );
    let c = get_rule_class(&m, "rule1");
    let f = resolve(c.get_configured_target_function().unwrap()).unwrap();
    assert_eq!(f.to_value().get_type(), "function");
    assert_eq!(
        c.get_rule_definition_environment_digest(),
        Some(&[1u8, 2, 3][..])
    );
    assert_eq!(
        c.get_rule_definition_environment_label(),
        Some(&Label::parse_canonical("//pkg:t27.bzl").unwrap())
    );
}

#[test]
fn test_rule_class_name_must_match_test_suffix() {
    // Java: StarlarkRuleFunction.export reports "Invalid rule class name ..." as an ERROR event
    // at the rule() call (StarlarkRuleClassFunctions.java:1931) and the file's execution goes
    // on (the statement after it runs).
    let events = Arc::new(CollectingEvents::default());
    let m = exec_bzl_with_events(
        "t28.bzl",
        "def impl(ctx): return None\nfoo = rule(impl, test = True)\nafter = 1\n",
        StarlarkSemantics::default(),
        events.clone(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(m.get("after").is_ok());
    let errors: Vec<String> = events
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| e.kind == "ERROR")
        .map(|e| e.message.clone())
        .collect();
    assert_eq!(
        errors,
        vec![
            "Invalid rule class name 'foo', test rule class names must end with '_test' and \
             other rule classes must not"
                .to_owned()
        ]
    );
}

// ---- docs/reviews/2026-11-18-loading.md S2-4: typed `default` parameters of `attr.*`

// Java: StarlarkRuleClassFunctionsTest.testFunctionAsAttrDefault
#[test]
fn test_function_as_attr_default() {
    // Late-bound attributes, which are computed during analysis as a function of the
    // configuration, are only available for attributes involving labels:
    //   attr.label
    //   attr.label_list
    //   attr.label_keyed_string_dict
    //   attr.output,
    //   attr.output_list
    exec_bzl(
        "s2_4_a.bzl",
        "def f(): pass\n\
         a = attr.label(default=f)\n\
         b = attr.label_list(default=f)\n\
         c = attr.label_keyed_string_dict(default=f)\n",
    );
    // For all other attribute types, the default value may not be a function.
    //
    // (This is a regression test for github.com/bazelbuild/bazel/issues/9463. The
    // loading-phase feature of "computed attribute defaults" is not exposed to Starlark; the bug
    // was that the @StarlarkMethod annotation was more permissive than the method declaration.)
    for (expected, expr) in [
        (
            "got value of type 'function', want 'string'",
            "attr.string(default=f)",
        ),
        (
            "got value of type 'function', want 'sequence'",
            "attr.string_list(default=f)",
        ),
        (
            "got value of type 'function', want 'int'",
            "attr.int(default=f)",
        ),
        (
            "got value of type 'function', want 'sequence'",
            "attr.int_list(default=f)",
        ),
        (
            "got value of type 'function', want 'bool'",
            "attr.bool(default=f)",
        ),
        (
            "got value of type 'function', want 'dict'",
            "attr.string_dict(default=f)",
        ),
        (
            "got value of type 'function', want 'dict'",
            "attr.string_list_dict(default=f)",
        ),
    ] {
        assert_error_contains(
            "s2_4_b.bzl",
            expected,
            &format!("def f(): pass\nx = {expr}\n"),
        );
    }
}

// Java: net/starlark/java/eval/BuiltinFunction.java:516 checkParamValue ("in call to %s(),
// parameter '%s' got value of type '%s', want '%s'"), with the allowed classes of
// StarlarkAttrModuleApi's `default` parameters joined by ParamDescriptor.java:123
// getTypeErrorMessage ("a", "a or b", "a, b, or c"; NativeComputedDefault is left out).
#[test]
fn attr_default_type_errors_name_the_function_and_the_allowed_types() {
    for (expected, expr) in [
        (
            // StarlarkAttrModuleApi.java: `StarlarkInt defaultValue`.
            "in call to int(), parameter 'default' got value of type 'function', want 'int'",
            "attr.int(default = lambda: 3)",
        ),
        (
            "in call to int(), parameter 'default' got value of type 'string', want 'int'",
            "attr.int(default = '3')",
        ),
        (
            // allowedTypes = {Sequence<String>, NativeComputedDefaultApi}.
            "in call to string_list(), parameter 'default' got value of type 'dict', want \
             'sequence'",
            "attr.string_list(default = {})",
        ),
        (
            // `Dict<?, ?> defaultValue`.
            "in call to label_list_dict(), parameter 'default' got value of type 'function', \
             want 'dict'",
            "attr.label_list_dict(default = lambda: {})",
        ),
        (
            // allowedTypes = {Sequence<Label>, StarlarkFunction}.
            "in call to label_list(), parameter 'default' got value of type 'int', want \
             'sequence or function'",
            "attr.label_list(default = 1)",
        ),
        (
            // allowedTypes = {Dict, StarlarkFunction}.
            "in call to label_keyed_string_dict(), parameter 'default' got value of type \
             'list', want 'dict or function'",
            "attr.label_keyed_string_dict(default = [])",
        ),
        (
            // allowedTypes = {Label, String, LateBoundDefaultApi, NativeComputedDefaultApi,
            // StarlarkFunction, NoneType}.
            "in call to label(), parameter 'default' got value of type 'int', want 'Label, \
             string, LateBoundDefault, function, or NoneType'",
            "attr.label(default = 1)",
        ),
    ] {
        assert_error_contains("s2_4_c.bzl", expected, &format!("x = {expr}\n"));
    }
}

// ---- docs/reviews/2026-11-18-loading.md S2-1: BuiltinRestriction allowlist entries

/// `failIfLabelOutsideAllowlist(label, repoMapping, allowlist)`: `Ok(())` or the error message.
fn allowlist_check(
    label: &str,
    repo_mapping: &blaze_cmdline::RepositoryMapping,
    allowlist: &[(&str, &str)],
) -> Result<(), String> {
    super::rule_class_functions::fail_if_label_outside_allowlist(
        &Label::parse_canonical(label).unwrap(),
        repo_mapping,
        allowlist,
    )
    .map_err(|e| e.to_string())
}

// Java: BuiltinRestriction.java:129-150 AllowlistEntry.reposMatch. For a label of the main
// repository: `allowedName.equals("") || repoMapping.get(allowedName).isMain()`.
#[test]
fn allowlist_entry_matches_the_main_repo_when_it_is_the_ruleset() {
    let main = blaze_cmdline::repository_name::MAIN.clone();
    // The root module is rules_cc: its own name maps to the main repository.
    let rules_cc_is_main = blaze_cmdline::RepositoryMapping::create(
        [("", main.clone()), ("rules_cc", main.clone())],
        main.clone(),
    );
    let other_root = blaze_cmdline::repository_mapping::EMPTY.clone();
    let allowlist = [("rules_cc", "")];

    assert_eq!(
        allowlist_check(
            "//cc/private/rules_impl:x.bzl",
            &rules_cc_is_main,
            &allowlist
        ),
        Ok(())
    );
    let err = allowlist_check("//cc/private/rules_impl:x.bzl", &other_root, &allowlist)
        .expect_err("the main repository is not rules_cc");
    // Java: BuiltinRestriction.java:203 "file '%s' cannot use private API".
    assert!(
        err.contains("file '//cc/private/rules_impl:x.bzl' cannot use private API"),
        "{err}"
    );
    // `allowedName.equals(RepositoryName.MAIN.getName())`.
    assert_eq!(
        allowlist_check(
            "//initializer_testing/builtins:b.bzl",
            &other_root,
            &[("", "initializer_testing/builtins")]
        ),
        Ok(())
    );
}

// Java: BuiltinRestriction.java:144-149: `bazel_tools` only by its own name; any other
// repository by `givenName.getName().startsWith(allowedName + "+")`.
#[test]
fn allowlist_entry_matches_canonical_repo_names_by_module_prefix() {
    let mapping = blaze_cmdline::repository_mapping::EMPTY.clone();

    assert_eq!(
        allowlist_check("@@rules_cc+//cc:x.bzl", &mapping, &[("rules_cc", "")]),
        Ok(())
    );
    assert_eq!(
        allowlist_check("@@rules_cc+1.2.3//cc:x.bzl", &mapping, &[("rules_cc", "")]),
        Ok(())
    );
    // A canonical name that is exactly the module name has no "+" after it.
    assert!(allowlist_check("@@rules_cc//cc:x.bzl", &mapping, &[("rules_cc", "")]).is_err());
    assert!(allowlist_check("@@rules_cc_extra+//cc:x.bzl", &mapping, &[("rules_cc", "")]).is_err());

    assert_eq!(
        allowlist_check(
            "@@bazel_tools//tools/build_defs/build_info:x.bzl",
            &mapping,
            &[("bazel_tools", "tools/build_defs/build_info")]
        ),
        Ok(())
    );
    // "bazel_tools+..." is not @bazel_tools, and @bazel_tools matches no other entry name.
    assert!(
        allowlist_check(
            "@@bazel_tools//tools/build_defs/build_info:x.bzl",
            &mapping,
            &[("bazel", "tools/build_defs/build_info")]
        )
        .is_err()
    );

    // Java: BuiltinRestriction.java:212 isNotAllowed: @_builtins is always allowed.
    assert_eq!(
        allowlist_check("@@_builtins//:common/cc/x.bzl", &mapping, &[]),
        Ok(())
    );
}

// Java: BuiltinRestriction.java:126 `label.getPackageFragment().startsWith(packagePrefix())`:
// PathFragment.startsWith compares whole segments.
#[test]
fn allowlist_entry_compares_packages_by_segment() {
    let mapping = blaze_cmdline::repository_mapping::EMPTY.clone();
    let allowlist = [("rules_java", "java")];

    assert_eq!(
        allowlist_check("@@rules_java+//java:x.bzl", &mapping, &allowlist),
        Ok(())
    );
    assert_eq!(
        allowlist_check(
            "@@rules_java+//java/common/rules:x.bzl",
            &mapping,
            &allowlist
        ),
        Ok(())
    );
    let err = allowlist_check("@@rules_java+//javatests/foo:x.bzl", &mapping, &allowlist)
        .expect_err("javatests is not under java");
    assert!(
        err.contains("file '@@rules_java+//javatests/foo:x.bzl' cannot use private API"),
        "{err}"
    );
}

/// A def of a frozen .bzl module prints its module's client data: `BazelModuleContext.toString`
/// is the label's canonical form (Java StarlarkFunction.java:222 `repr`, BazelModuleContext.java:133
/// `toString`, Label.java:479 `toString`, RepositoryName.java:284: "" for the main repository).
#[test]
fn function_repr_names_its_bzl_label() {
    let m = exec_bzl("defs.bzl", "def f():\n    pass\n");
    let f = m.get("f").unwrap();
    assert_eq!(f.value().to_string(), "<function f from //pkg:defs.bzl>");
}

// ---------------------------------------------------------------------------------------------
// StarlarkDefinedAspect model (packages/StarlarkDefinedAspect.java,
// AspectPropagationEdgesSupplier.java, AspectPropagationPredicate.java). The Java tests of these
// (StarlarkDefinedAspectsTest, StarlarkAspectAttrAspectsFunctionTest,
// StarlarkAspectsPropagationPredicateTest) run whole analyses; the tests below check the
// loading-level part of those with the Java tests' expected messages. The .bzl label is
// `//pkg:<file>` here where the Java tests use `//test:defs.bzl`.
// ---------------------------------------------------------------------------------------------

fn frozen_aspect(
    m: &FrozenModule,
    name: &str,
) -> &'static super::aspect::FrozenStarlarkDefinedAspect {
    let handle = super::aspect::aspect_handle_of(&m.get(name).unwrap()).unwrap();
    super::aspect::as_frozen_aspect(handle.value()).unwrap()
}

fn top_level_params(pairs: &[(&str, &str)]) -> indexmap::IndexMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

/// A context value for propagation functions (Java `StarlarkAspectPropagationContext`; the
/// functions below only print or ignore it).
fn none_context<'v>(_m: &starlark::environment::Module<'v>) -> starlark::values::Value<'v> {
    starlark::values::Value::new_none()
}

#[test]
fn aspect_definition_cached_per_parameters() {
    let m = exec_bzl(
        "ta1.bzl",
        "def _impl(target, ctx):\n  pass\n\
         p = provider()\n\
         base = aspect(_impl)\n\
         my_aspect = aspect(_impl, attr_aspects = ['deps'], attrs = {'p': \
         attr.string(values = ['a', 'b']), '_tool': attr.label(default = '//x:y')}, \
         required_providers = [p], provides = [p], fragments = ['cpp'], requires = [base])\n",
    );
    let a = frozen_aspect(&m, "my_aspect");
    assert_eq!(a.get_name(), "//pkg:ta1.bzl%my_aspect");
    assert_eq!(a.get_aspect_class().get_name(), "//pkg:ta1.bzl%my_aspect");

    let mut pa = crate::aspect::AspectParameters::builder();
    pa.add_attribute("p", "a");
    let pa = pa.build();
    let mut pb = crate::aspect::AspectParameters::builder();
    pb.add_attribute("p", "b");
    let pb = pb.build();
    let d1 = a.get_definition(&pa);
    let d2 = a.get_definition(&pa.clone());
    let d3 = a.get_definition(&pb);
    assert!(Arc::ptr_eq(&d1, &d2));
    assert!(!Arc::ptr_eq(&d1, &d3));
    assert_eq!(d1.get_name(), "//pkg:ta1.bzl%my_aspect");
    assert_eq!(
        d1.get_attributes().keys().cloned().collect::<Vec<_>>(),
        vec!["p".to_owned(), "$tool".to_owned()]
    );
    assert_eq!(
        d3.get_attributes()["p"].get_default_value(None),
        Some(AttrValue::String("b".to_owned()))
    );
    assert_eq!(
        d1.get_attribute_aspects().as_fixed_list().unwrap(),
        &indexmap::IndexSet::from(["deps".to_owned()])
    );
    assert!(!d1.get_required_providers().accepts_any());
    assert_eq!(
        d1.get_advertised_providers().get_starlark_providers().len(),
        1
    );
    assert_eq!(
        d1.get_required_aspect_classes()
            .iter()
            .map(|c| c.get_name().to_owned())
            .collect::<Vec<_>>(),
        vec!["//pkg:ta1.bzl%base".to_owned()]
    );
    assert!(
        d1.get_configuration_fragment_policy()
            .is_legal_configuration_fragment("CppConfiguration", Some("cpp"))
    );
}

/// `addAttrValue`: a parameter without `values` gets an allowed-values set of its own value.
#[test]
fn aspect_definition_add_attr_value() {
    let m = exec_bzl(
        "ta2.bzl",
        "def _impl(target, ctx):\n  pass\n\
         my_aspect = aspect(_impl, attrs = {'n': attr.int(values = [1, 2]), 'b': attr.bool()})\n",
    );
    let a = frozen_aspect(&m, "my_aspect");
    let mut p = crate::aspect::AspectParameters::builder();
    p.add_attribute("n", "2").add_attribute("b", "true");
    let d = a.get_definition(&p.build());
    assert_eq!(
        d.get_attributes()["n"].get_default_value(None),
        Some(AttrValue::Int(2))
    );
    let b = &d.get_attributes()["b"];
    assert_eq!(b.get_default_value(None), Some(AttrValue::Bool(true)));
    assert!(b.check_allowed_values());
}

#[test]
fn top_level_aspects_with_parameters_invalid_parameter_value() {
    let m = exec_bzl(
        "ta3.bzl",
        "def _aspect_a_impl(target, ctx):\n  pass\n\
         aspect_a = aspect(implementation = _aspect_a_impl, attr_aspects = ['dep'], attrs = { 'p' \
         : attr.string(values = ['p_v1', 'p_v2']) })\n",
    );
    let a = frozen_aspect(&m, "aspect_a");
    let e = a
        .extract_top_level_parameters(&top_level_params(&[("p", "p_v")]))
        .unwrap_err();
    assert_eq!(
        e.get_message(),
        "//pkg:ta3.bzl%aspect_a: invalid value in 'p' attribute: has to be one of 'p_v1' or \
         'p_v2' instead of 'p_v'"
    );
    let ok = a
        .extract_top_level_parameters(&top_level_params(&[("p", "p_v2")]))
        .unwrap();
    assert_eq!(ok.get_only_value_of_attribute("p"), "p_v2");
}

#[test]
fn top_level_aspects_with_boolean_parameter_invalid_value() {
    let m = exec_bzl(
        "ta4.bzl",
        "def _aspect_a_impl(target, ctx):\n  pass\n\
         aspect_a = aspect(implementation = _aspect_a_impl, attr_aspects = ['dep'], attrs = { 'p' \
         : attr.bool() })\n",
    );
    let a = frozen_aspect(&m, "aspect_a");
    let e = a
        .extract_top_level_parameters(&top_level_params(&[("p", "x")]))
        .unwrap_err();
    assert_eq!(
        e.get_message(),
        "//pkg:ta4.bzl%aspect_a: expected value of type 'bool' for attribute 'p' but got 'x'"
    );
    let ok = a
        .extract_top_level_parameters(&top_level_params(&[("p", "Yes")]))
        .unwrap();
    assert_eq!(ok.get_only_value_of_attribute("p"), "true");
}

#[test]
fn top_level_aspects_with_parameters_invalid_integer_parameter_value() {
    let m = exec_bzl(
        "ta5.bzl",
        "def _aspect_a_impl(target, ctx):\n  pass\n\
         aspect_a = aspect(implementation = _aspect_a_impl, attr_aspects = ['dep'], attrs = { 'p' \
         : attr.int(values = [1, 2]) })\n",
    );
    let a = frozen_aspect(&m, "aspect_a");
    let e = a
        .extract_top_level_parameters(&top_level_params(&[("p", "3")]))
        .unwrap_err();
    assert_eq!(
        e.get_message(),
        "//pkg:ta5.bzl%aspect_a: invalid value in 'p' attribute: has to be one of '1' or '2' \
         instead of '3'"
    );
    let e = a
        .extract_top_level_parameters(&top_level_params(&[("p", "x")]))
        .unwrap_err();
    assert_eq!(
        e.get_message(),
        "//pkg:ta5.bzl%aspect_a: expected value of type 'int' for attribute 'p' but got 'x'"
    );
}

#[test]
fn top_level_aspects_with_integer_parameter_use_default_value() {
    let m = exec_bzl(
        "ta6.bzl",
        "def _aspect_a_impl(target, ctx):\n  pass\n\
         aspect_a = aspect(implementation = _aspect_a_impl, attrs = { 'p' : attr.int(default = 1, \
         values = [1, 2]), '_x': attr.int(default = 5) })\n",
    );
    let a = frozen_aspect(&m, "aspect_a");
    let params = a
        .extract_top_level_parameters(&top_level_params(&[]))
        .unwrap();
    assert_eq!(params.to_string(), "{p=[1]}");
}

#[test]
fn wild_card_attr_returned_build_fails() {
    let m = exec_bzl(
        "ta7.bzl",
        "def _impl(target, ctx):\n  pass\n\
         def _propagation_attrs(ctx):\n    return ['*']\n\
         cmdline_aspect = aspect(_impl, attr_aspects = _propagation_attrs)\n",
    );
    let a = frozen_aspect(&m, "cmdline_aspect");
    let crate::aspect::AspectPropagationEdgesSupplier::Function(f) = &a.data().attribute_aspects
    else {
        panic!("expected a function supplier")
    };
    let events = blaze_events::EventCollector::new();
    let e = f.compute_list(&none_context, &events).unwrap_err();
    assert_eq!(e.message, "'*' is not allowed in 'attr_aspects' list");
}

#[test]
fn attr_aspects_function_compute_list() {
    let m = exec_bzl(
        "ta8.bzl",
        "def _impl(target, ctx):\n  pass\n\
         def _attrs(ctx):\n    print('ctx is', ctx)\n    return ['deps', '_tool']\n\
         def _bad(ctx):\n    return ('deps',)\n\
         a = aspect(_impl, attr_aspects = _attrs)\n\
         b = aspect(_impl, attr_aspects = _bad)\n",
    );
    let events = blaze_events::EventCollector::new();
    let crate::aspect::AspectPropagationEdgesSupplier::Function(f) =
        &frozen_aspect(&m, "a").data().attribute_aspects
    else {
        panic!("expected a function supplier")
    };
    assert_eq!(
        f.compute_list(&none_context, &events)
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        vec!["deps".to_owned(), "$tool".to_owned(), ":tool".to_owned()]
    );
    let printed: Vec<String> = events
        .iter()
        .map(|e| e.get_message().into_owned())
        .collect();
    assert_eq!(printed, vec!["ctx is None".to_owned()]);
    let crate::aspect::AspectPropagationEdgesSupplier::Function(f) =
        &frozen_aspect(&m, "b").data().attribute_aspects
    else {
        panic!("expected a function supplier")
    };
    assert_eq!(
        f.compute_list(&none_context, &events).unwrap_err().message,
        "Expected a list"
    );
}

#[test]
fn toolchains_aspects_function_compute_list() {
    let m = exec_bzl(
        "ta9.bzl",
        "def _impl(target, ctx):\n  pass\n\
         def _tc(ctx):\n    return [Label('//t:t')]\n\
         def _bad(ctx):\n    return ['//t:t']\n\
         a = aspect(_impl, toolchains_aspects = _tc)\n\
         b = aspect(_impl, toolchains_aspects = _bad)\n\
         c = aspect(_impl, toolchains_aspects = ['*'])\n",
    );
    let events = blaze_events::EventCollector::new();
    let crate::aspect::AspectPropagationEdgesSupplier::Function(f) =
        &frozen_aspect(&m, "a").data().toolchains_aspects
    else {
        panic!("expected a function supplier")
    };
    assert_eq!(
        f.compute_list(&none_context, &events)
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        vec![Label::parse_canonical_unchecked("//t:t")]
    );
    let crate::aspect::AspectPropagationEdgesSupplier::Function(f) =
        &frozen_aspect(&m, "b").data().toolchains_aspects
    else {
        panic!("expected a function supplier")
    };
    assert_eq!(
        f.compute_list(&none_context, &events).unwrap_err().message,
        "at index 0 of toolchains_aspects, got element of type string, want Label"
    );
    assert_eq!(
        frozen_aspect(&m, "c")
            .data()
            .toolchains_aspects
            .as_fixed_list()
            .unwrap()
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        vec![crate::aspect::ALL_TOOLCHAINS.clone()]
    );
}

#[test]
fn propagation_predicate_evaluate() {
    let m = exec_bzl(
        "ta10.bzl",
        "def _impl(target, ctx):\n  pass\n\
         def _yes(ctx):\n    return True\n\
         def _bad(ctx):\n    return 1\n\
         a = aspect(_impl, propagation_predicate = _yes)\n\
         b = aspect(_impl, propagation_predicate = _bad)\n",
    );
    let events = blaze_events::EventCollector::new();
    let a = frozen_aspect(&m, "a");
    let pred = a.data().get_propagation_predicate().unwrap();
    assert!(pred.evaluate(&none_context, &events).unwrap());
    // The definition carries the same predicate.
    let d = a.get_definition(&crate::aspect::AspectParameters::empty());
    assert_eq!(d.get_propagation_predicate(), Some(pred));
    let b = frozen_aspect(&m, "b");
    assert_eq!(
        b.data()
            .get_propagation_predicate()
            .unwrap()
            .evaluate(&none_context, &events)
            .unwrap_err()
            .message,
        "Expected a boolean"
    );
}

/// `AspectsList.getAspects(rule)` / top-level `buildAspects` through `attr.label(aspects=...)`.
#[test]
fn aspects_list_build_aspects() {
    let m = exec_bzl(
        "ta11.bzl",
        "def _impl(target, ctx):\n  pass\n\
         base = aspect(_impl)\n\
         a = aspect(_impl, attrs = {'p': attr.string(default = 'x', values = ['x', 'y'])}, \
         requires = [base])\n",
    );
    let mut b = crate::rule_class::AspectsListBuilder::new();
    b.add_starlark_aspect(super::aspect::aspect_handle_of(&m.get("a").unwrap()).unwrap())
        .unwrap();
    let list = b.build();
    assert_eq!(
        list.get_aspect_classes()
            .iter()
            .map(|c| c.get_name().to_owned())
            .collect::<Vec<_>>(),
        vec![
            "//pkg:ta11.bzl%base".to_owned(),
            "//pkg:ta11.bzl%a".to_owned()
        ]
    );
    let aspects = list
        .build_aspects(&top_level_params(&[("p", "y")]))
        .unwrap();
    assert_eq!(
        aspects.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
        vec![
            "Aspect //pkg:ta11.bzl%base".to_owned(),
            "Aspect //pkg:ta11.bzl%a[p=\"y\"]".to_owned()
        ]
    );
    assert!(aspects[1].get_definition().requires(&aspects[0]));
    assert_eq!(
        list.build_aspects(&top_level_params(&[("p", "y")]))
            .unwrap(),
        aspects
    );
    assert_eq!(
        list.validate_top_level_aspects_parameters(&top_level_params(&[("q", "1"), ("p", "x")]))
            .unwrap_err()
            .get_message(),
        "Parameters '[q]' are not parameters of any of the top-level aspects but they are \
         specified in --aspects_parameters."
    );
}

// Java: StarlarkRuleClassFunctionsTest `declared(name)`: the provider exported as `name` from the
// evaluated file.
fn declared(file_name: &str, name: &str) -> crate::rule_class::StarlarkProviderIdentifier {
    crate::rule_class::StarlarkProviderIdentifier::for_key(
        crate::rule_class::ProviderKey::Starlark {
            extension_label: Label::parse_canonical(&format!("//pkg:{file_name}")).unwrap(),
            exported_name: name.to_owned(),
        },
    )
}

fn advertised_set(
    providers: &[crate::rule_class::StarlarkProviderIdentifier],
) -> crate::rule_class::AdvertisedProviderSet {
    let mut b = crate::rule_class::AdvertisedProviderSet::builder();
    for p in providers {
        b.add_starlark(p.clone());
    }
    b.build()
}

fn fixed_attr_aspects(m: &FrozenModule, name: &str) -> Vec<String> {
    frozen_aspect(m, name)
        .data()
        .get_attribute_aspects()
        .as_fixed_list()
        .expect("FixedListSupplier")
        .iter()
        .cloned()
        .collect()
}

fn empty_definition(m: &FrozenModule, name: &str) -> Arc<crate::aspect::AspectDefinition> {
    frozen_aspect(m, name).get_definition(&crate::aspect::AspectParameters::empty())
}

// Java: StarlarkRuleClassFunctionsTest.aspectAllAttrs
#[test]
fn aspect_all_attrs() {
    let m = exec_bzl(
        "tb1.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(_impl, attr_aspects=['*'])\n",
    );
    assert_eq!(fixed_attr_aspects(&m, "my_aspect"), vec!["*".to_owned()]);
}

// Java: StarlarkRuleClassFunctionsTest.aspectEmptyAttrs
#[test]
fn aspect_empty_attrs() {
    let m = exec_bzl(
        "tb2.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(_impl, attr_aspects=[])\n",
    );
    assert!(fixed_attr_aspects(&m, "my_aspect").is_empty());
}

// Java: StarlarkRuleClassFunctionsTest.aspectDefaultAttrs
#[test]
fn aspect_default_attrs() {
    let m = exec_bzl(
        "tb3.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(_impl)\n",
    );
    assert!(fixed_attr_aspects(&m, "my_aspect").is_empty());
}

// Java: StarlarkRuleClassFunctionsTest.aspectRequiredAspectProvidersSingle
#[test]
fn aspect_required_aspect_providers_single() {
    let m = exec_bzl(
        "tb4.bzl",
        "def _impl(target, ctx):\n   pass\njava = provider()\ncc = provider()\n\
         my_aspect = aspect(_impl, required_aspect_providers=[java, cc])\n",
    );
    let d = empty_definition(&m, "my_aspect");
    let required_providers = d.get_required_providers_for_aspects();
    assert!(required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::any()));
    assert!(
        !required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::empty())
    );
    assert!(required_providers.is_satisfied_by(&advertised_set(&[
        declared("tb4.bzl", "cc"),
        declared("tb4.bzl", "java")
    ])));
    assert!(!required_providers.is_satisfied_by(&advertised_set(&[declared("tb4.bzl", "cc")])));
}

// Java: StarlarkRuleClassFunctionsTest.aspectRequiredAspectProvidersAlternatives
#[test]
fn aspect_required_aspect_providers_alternatives() {
    let m = exec_bzl(
        "tb5.bzl",
        "def _impl(target, ctx):\n   pass\njava = provider()\ncc = provider()\n\
         my_aspect = aspect(_impl, required_aspect_providers=[[java], [cc]])\n",
    );
    let d = empty_definition(&m, "my_aspect");
    let required_providers = d.get_required_providers_for_aspects();
    assert!(required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::any()));
    assert!(
        !required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::empty())
    );
    assert!(required_providers.is_satisfied_by(&advertised_set(&[declared("tb5.bzl", "java")])));
    assert!(required_providers.is_satisfied_by(&advertised_set(&[declared("tb5.bzl", "cc")])));
    assert!(!required_providers.is_satisfied_by(&advertised_set(&[declared("tb5.bzl", "prolog")])));
}

// Java: StarlarkRuleClassFunctionsTest.aspectRequiredAspectProvidersEmpty
#[test]
fn aspect_required_aspect_providers_empty() {
    let m = exec_bzl(
        "tb6.bzl",
        "def _impl(target, ctx):\n   pass\n\
         my_aspect = aspect(_impl, required_aspect_providers=[])\n",
    );
    let d = empty_definition(&m, "my_aspect");
    let required_providers = d.get_required_providers_for_aspects();
    assert!(!required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::any()));
    assert!(
        !required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::empty())
    );
}

// Java: StarlarkRuleClassFunctionsTest.aspectRequiredAspectProvidersDefault
#[test]
fn aspect_required_aspect_providers_default() {
    let m = exec_bzl(
        "tb7.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(_impl)\n",
    );
    let d = empty_definition(&m, "my_aspect");
    let required_providers = d.get_required_providers_for_aspects();
    assert!(!required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::any()));
    assert!(
        !required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::empty())
    );
}

// Java: StarlarkRuleClassFunctionsTest.aspectRequiredProvidersSingle
#[test]
fn aspect_required_providers_single() {
    let m = exec_bzl(
        "tb8.bzl",
        "def _impl(target, ctx):\n   pass\njava = provider()\ncc = provider()\n\
         my_aspect = aspect(_impl, required_providers=[java, cc])\n",
    );
    let d = empty_definition(&m, "my_aspect");
    let required_providers = d.get_required_providers();
    assert!(required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::any()));
    assert!(
        !required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::empty())
    );
    assert!(required_providers.is_satisfied_by(&advertised_set(&[
        declared("tb8.bzl", "cc"),
        declared("tb8.bzl", "java")
    ])));
    assert!(!required_providers.is_satisfied_by(&advertised_set(&[declared("tb8.bzl", "cc")])));
}

// Java: StarlarkRuleClassFunctionsTest.aspectRequiredProvidersAlternatives
#[test]
fn aspect_required_providers_alternatives() {
    let m = exec_bzl(
        "tb9.bzl",
        "def _impl(target, ctx):\n   pass\njava = provider()\ncc = provider()\n\
         my_aspect = aspect(_impl, required_providers=[[java], [cc]])\n",
    );
    let d = empty_definition(&m, "my_aspect");
    let required_providers = d.get_required_providers();
    assert!(required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::any()));
    assert!(
        !required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::empty())
    );
    assert!(required_providers.is_satisfied_by(&advertised_set(&[declared("tb9.bzl", "java")])));
    assert!(required_providers.is_satisfied_by(&advertised_set(&[declared("tb9.bzl", "cc")])));
    assert!(!required_providers.is_satisfied_by(&advertised_set(&[declared("tb9.bzl", "prolog")])));
}

// Java: StarlarkRuleClassFunctionsTest.aspectRequiredProvidersEmpty
#[test]
fn aspect_required_providers_empty() {
    let m = exec_bzl(
        "tb10.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(_impl, required_providers=[])\n",
    );
    let d = empty_definition(&m, "my_aspect");
    let required_providers = d.get_required_providers();
    assert!(required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::any()));
    assert!(required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::empty()));
}

// Java: StarlarkRuleClassFunctionsTest.aspectRequiredProvidersDefault
#[test]
fn aspect_required_providers_default() {
    let m = exec_bzl(
        "tb11.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(_impl)\n",
    );
    let d = empty_definition(&m, "my_aspect");
    let required_providers = d.get_required_providers();
    assert!(required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::any()));
    assert!(required_providers.is_satisfied_by(&crate::rule_class::AdvertisedProviderSet::empty()));
}

// Java: StarlarkRuleClassFunctionsTest.aspectProvides
#[test]
fn aspect_provides() {
    let m = exec_bzl(
        "tb12.bzl",
        "def _impl(target, ctx):\n   pass\ny = provider()\n\
         my_aspect = aspect(_impl, provides = [y])\n",
    );
    let d = empty_definition(&m, "my_aspect");
    let advertised_providers = d.get_advertised_providers();
    assert!(!advertised_providers.can_have_any_provider());
    assert_eq!(
        advertised_providers
            .get_starlark_providers()
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        vec![declared("tb12.bzl", "y")]
    );
}

// Java: StarlarkRuleClassFunctionsTest.aspectDoc
#[test]
fn aspect_doc() {
    let m = exec_bzl(
        "tb13.bzl",
        "def _impl(target, ctx):\n   pass\n\
         documented_aspect = aspect(_impl, doc='My doc string')\n\
         long_documented_aspect = aspect(\n    implementation = _impl,\n    doc='''\n           \
         My doc string\n           \n           With details''',\n)\n\
         undocumented_aspect = aspect(_impl)\n",
    );
    assert_eq!(
        frozen_aspect(&m, "documented_aspect")
            .data()
            .get_documentation(),
        Some("My doc string")
    );
    assert_eq!(
        frozen_aspect(&m, "long_documented_aspect")
            .data()
            .get_documentation(),
        Some("My doc string\n\nWith details")
    );
    assert_eq!(
        frozen_aspect(&m, "undocumented_aspect")
            .data()
            .get_documentation(),
        None
    );
}

/// Java `buildAttribute(name, lines...)` with lines before the attribute's: `prelude` (each line
/// ending in a newline) then `<name> = <expr>`.
fn build_attribute_after(file_name: &str, prelude: &str, name: &str, expr: &str) -> Attribute {
    let m = exec_bzl(file_name, &format!("{prelude}{name} = {expr}\n"));
    let v = m.get(name).unwrap();
    as_descriptor(v.value().to_value()).unwrap().build(name)
}

fn allowed_file(attr: &Attribute, filename: &str) -> bool {
    attr.get_allowed_file_types_predicate()
        .expect("allowed file types")
        .apply(filename)
}

// Java: StarlarkRuleClassFunctionsTest.testAttrEquality
// PORT: Guava's EqualsTester also compares `hashCode`; `Attribute.hashCode` is not ported (the
// skip line at `Attribute`: an Attribute is never a hash key here), so the groups are checked
// with `equals` only: each member equals every member of its group and no member of another.
#[test]
fn test_attr_equality() {
    let groups: Vec<[Attribute; 2]> = [
        ("foo", "attr.string_list(default = [])"),
        ("bar", "attr.string_list(default = [])"),
        ("bar", "attr.label_list(default = [])"),
        ("foo", "attr.string_list(default = ['hello'])"),
        (
            "foo",
            "attr.string_list(doc = 'Blah blah blah', default = [])",
        ),
        ("foo", "attr.string_list(mandatory = True, default = [])"),
        ("foo", "attr.string_list(allow_empty = False, default = [])"),
    ]
    .iter()
    .map(|(name, expr)| {
        [
            build_attribute("teq.bzl", name, expr),
            build_attribute("teq.bzl", name, expr),
        ]
    })
    .collect();
    for (i, group_i) in groups.iter().enumerate() {
        for (j, group_j) in groups.iter().enumerate() {
            for a in group_i {
                for b in group_j {
                    assert_eq!(a == b, i == j, "group {i} against group {j}");
                }
            }
        }
    }
}

// Java: StarlarkRuleClassFunctionsTest.testAttrWithList
#[test]
fn test_attr_with_list() {
    let attr = build_attribute("tx1.bzl", "a1", "attr.label_list(allow_files = ['.xml'])");
    assert!(attr.starlark_defined());
    assert!(allowed_file(&attr, "a.xml"));
    assert!(!allowed_file(&attr, "a.txt"));
    assert!(!attr.is_single_artifact());
}

// Java: StarlarkRuleClassFunctionsTest.testAttrSingleFileWithList
#[test]
fn test_attr_single_file_with_list() {
    let attr = build_attribute("tx2.bzl", "a1", "attr.label(allow_single_file = ['.xml'])");
    assert!(attr.starlark_defined());
    assert!(allowed_file(&attr, "a.xml"));
    assert!(!allowed_file(&attr, "a.txt"));
    assert!(attr.is_single_artifact());
}

// Java: StarlarkRuleClassFunctionsTest.testAttrWithProviders
#[test]
fn test_attr_with_providers() {
    let attr = build_attribute_after(
        "tx3.bzl",
        "a = provider()\nb = provider()\n",
        "a1",
        "attr.label_list(allow_files = True, providers = [a, b])",
    );
    assert!(attr.starlark_defined());
    let required = attr.get_required_providers();
    assert!(required.is_satisfied_by(&advertised_set(&[
        declared("tx3.bzl", "a"),
        declared("tx3.bzl", "b")
    ])));
    assert!(!required.is_satisfied_by(&advertised_set(&[declared("tx3.bzl", "a")])));
}

// Java: StarlarkRuleClassFunctionsTest.testAttrWithProvidersOneEmpty
#[test]
fn test_attr_with_providers_one_empty() {
    let attr = build_attribute_after(
        "tx4.bzl",
        "a = provider()\nb = provider()\n",
        "a1",
        "attr.label_list(allow_files = True, providers = [[a, b],[]])",
    );
    assert!(attr.starlark_defined());
    assert!(attr.get_required_providers().accepts_any());
}

// Java: StarlarkRuleClassFunctionsTest.testAttrWithProvidersList
#[test]
fn test_attr_with_providers_list() {
    let attr = build_attribute_after(
        "tx5.bzl",
        "a = provider()\nb = provider()\nc = provider()\n",
        "a1",
        "attr.label_list(allow_files = True, providers = [[a, b], [c]])",
    );
    assert!(attr.starlark_defined());
    let required = attr.get_required_providers();
    assert!(required.is_satisfied_by(&advertised_set(&[
        declared("tx5.bzl", "a"),
        declared("tx5.bzl", "b")
    ])));
    assert!(required.is_satisfied_by(&advertised_set(&[declared("tx5.bzl", "c")])));
    assert!(!required.is_satisfied_by(&advertised_set(&[declared("tx5.bzl", "a")])));
}

// Java: StarlarkRuleClassFunctionsTest.testAttrDefaultValue
#[test]
fn test_attr_default_value() {
    let attr = build_attribute("tx6.bzl", "a1", "attr.string(default = 'some value')");
    assert_eq!(
        attr.get_default_value_unchecked(),
        Some(&AttrValue::String("some value".to_owned()))
    );
}

// Java: StarlarkRuleClassFunctionsTest.testLabelAttrDefaultValueAsString
#[test]
fn test_label_attr_default_value_as_string() {
    let l = |s: &str| Label::parse_canonical(s).unwrap();
    let single_attr = build_attribute("tx7.bzl", "a1", "attr.label(default = '//foo:bar')");
    assert_eq!(
        single_attr.get_default_value_unchecked(),
        Some(&AttrValue::Label(l("//foo:bar")))
    );

    let list_attr = build_attribute(
        "tx8.bzl",
        "a2",
        "attr.label_list(default = ['//foo:bar', '//bar:foo'])",
    );
    assert_eq!(
        list_attr.get_default_value_unchecked(),
        Some(&AttrValue::LabelList(vec![l("//foo:bar"), l("//bar:foo")]))
    );

    let dict_attr = build_attribute(
        "tx9.bzl",
        "a3",
        "attr.label_keyed_string_dict(default = {'//foo:bar': 'my value'})",
    );
    assert_eq!(
        dict_attr.get_default_value_unchecked(),
        Some(&AttrValue::LabelKeyedStringDict(
            [(l("//foo:bar"), "my value".to_owned())]
                .into_iter()
                .collect()
        ))
    );

    let label_list_dict_attr = build_attribute(
        "tx10.bzl",
        "a4",
        "attr.label_list_dict(default = {'my': ['//foo:bar', '//bar:foo'], 'value': \
         ['//bar:foo']})",
    );
    assert_eq!(
        label_list_dict_attr.get_default_value_unchecked(),
        Some(&AttrValue::LabelListDict(
            [
                ("my".to_owned(), vec![l("//foo:bar"), l("//bar:foo")]),
                ("value".to_owned(), vec![l("//bar:foo")]),
            ]
            .into_iter()
            .collect()
        ))
    );
}

// Java: StarlarkRuleClassFunctionsTest.testAttrCfgTarget_string
#[test]
fn test_attr_cfg_target_string() {
    let attr = build_attribute(
        "tx11.bzl",
        "a1",
        "attr.label(cfg = 'target', allow_files = True)",
    );
    assert!(attr.get_transition_factory().is_no_transition());
}

// Java: StarlarkRuleClassFunctionsTest.testAttrCfgTarget_object
#[test]
fn test_attr_cfg_target_object() {
    let attr = build_attribute(
        "tx12.bzl",
        "a1",
        "attr.label(cfg = config.target(), allow_files = True)",
    );
    assert!(attr.get_transition_factory().is_no_transition());
}

// Java: StarlarkRuleClassFunctionsTest.testAttrCfgNone
#[test]
fn test_attr_cfg_none() {
    let attr = build_attribute(
        "tx13.bzl",
        "a1",
        "attr.label(cfg = config.none(), allow_files = True)",
    );
    assert!(attr.get_transition_factory().is_no_config_transition());
}

// Java: StarlarkRuleClassFunctionsTest.testAttrDoc (each value of the test parameter attrType)
#[test]
fn test_attr_doc() {
    for attr_type in [
        "bool",
        "int",
        "int_list",
        "label",
        "label_keyed_string_dict",
        "label_list",
        "label_list_dict",
        "output",
        "output_list",
        "string",
        "string_dict",
        "string_list",
        "string_list_dict",
    ] {
        let documented = build_attribute(
            "tx14.bzl",
            "documented",
            &format!("attr.{attr_type}(doc='foo')"),
        );
        assert_eq!(documented.get_doc(), Some("foo"), "{attr_type}");
        let documented_needing_dedent = build_attribute(
            "tx14.bzl",
            "documented",
            &format!("attr.{attr_type}(doc='''foo\n\n    More details.\n    ''')"),
        );
        assert_eq!(
            documented_needing_dedent.get_doc(),
            Some("foo\n\nMore details."),
            "{attr_type}"
        );
        let undocumented =
            build_attribute("tx14.bzl", "undocumented", &format!("attr.{attr_type}()"));
        assert_eq!(undocumented.get_doc(), None, "{attr_type}");
    }
}

// Java: StarlarkRuleClassFunctionsTest.testRuleDoc
#[test]
fn test_rule_doc() {
    let m = exec_bzl(
        "tr1.bzl",
        "def impl(ctx):\n    return None\n\
         documented_rule = rule(impl, doc = 'My doc string')\n\
         long_documented_rule = rule(\n    impl,\n    doc = '''Long doc\n\n             With details\n''',\n)\n\
         undocumented_rule = rule(impl)\n",
    );
    assert_eq!(
        get_rule_class(&m, "documented_rule").get_starlark_documentation(),
        Some("My doc string")
    );
    assert_eq!(
        get_rule_class(&m, "long_documented_rule").get_starlark_documentation(),
        Some("Long doc\n\nWith details")
    );
    assert_eq!(
        get_rule_class(&m, "undocumented_rule").get_starlark_documentation(),
        None
    );
}

// Java: StarlarkRuleClassFunctionsTest.testRuleAddAttribute
#[test]
fn test_rule_add_attribute() {
    let m = exec_bzl(
        "tr2.bzl",
        "def impl(ctx): return None\nr1 = rule(impl, attrs={'a1': attr.string()})\n",
    );
    let c = get_rule_class(&m, "r1");
    assert!(c.get_attribute_provider().has_attr("a1", Type::String));
}

// Java: StarlarkRuleClassFunctionsTest.testOutputToGenfiles
#[test]
fn test_output_to_genfiles() {
    let m = exec_bzl(
        "tr3.bzl",
        "def impl(ctx): pass\nr1 = rule(impl, output_to_genfiles=True)\n",
    );
    assert!(!get_rule_class(&m, "r1").outputs_to_bindir());
}

// Java: StarlarkRuleClassFunctionsTest.testRuleAddMultipleAttributes
#[test]
fn test_rule_add_multiple_attributes() {
    let m = exec_bzl(
        "tr4.bzl",
        "def impl(ctx): return None\n\
         r1 = rule(impl,\n     attrs = {\n            'a1': attr.label_list(allow_files=True),\n            'a2': attr.int()\n})\n",
    );
    let c = get_rule_class(&m, "r1");
    assert!(c.get_attribute_provider().has_attr("a1", Type::LabelList));
    assert!(c.get_attribute_provider().has_attr("a2", Type::Integer));
}

// Java: StarlarkRuleClassFunctionsTest.testRuleAttributeFlag
#[test]
fn test_rule_attribute_flag() {
    let m = exec_bzl(
        "tr5.bzl",
        "def impl(ctx): return None\nr1 = rule(impl, attrs = {'a1': attr.string(mandatory=True)})\n",
    );
    let c = get_rule_class(&m, "r1");
    assert!(
        c.get_attribute_provider()
            .get_attribute_by_name("a1")
            .is_mandatory()
    );
}

// Java: StarlarkRuleClassFunctionsTest.testRuleLabelDefaultValue
#[test]
fn test_rule_label_default_value() {
    let m = exec_bzl(
        "tr6.bzl",
        "def impl(ctx): return None\n\
         r1 = rule(impl, attrs = {'a1': attr.label(default = Label('//foo:foo'), allow_files=True)})\n",
    );
    let c = get_rule_class(&m, "r1");
    let a = c.get_attribute_provider().get_attribute_by_name("a1");
    match a.get_default_value_unchecked() {
        Some(AttrValue::Label(l)) => assert_eq!(l.to_string(), "//foo:foo"),
        other => panic!("not a Label: {other:?}"),
    }
}

// Java: StarlarkRuleClassFunctionsTest.testIntDefaultValue
#[test]
fn test_int_default_value() {
    let m = exec_bzl(
        "tr7.bzl",
        "def impl(ctx): return None\nr1 = rule(impl, attrs = {'a1': attr.int(default = 40+2)})\n",
    );
    let c = get_rule_class(&m, "r1");
    let a = c.get_attribute_provider().get_attribute_by_name("a1");
    assert_eq!(a.get_default_value_unchecked(), Some(&AttrValue::Int(42)));
}

// Java: StarlarkRuleClassFunctionsTest.testRuleInheritsBaseRuleAttributes
#[test]
fn test_rule_inherits_base_rule_attributes() {
    let m = exec_bzl("tr8.bzl", "def impl(ctx): return None\nr1 = rule(impl)\n");
    let c = get_rule_class(&m, "r1");
    let p = c.get_attribute_provider();
    assert!(p.has_attr("tags", Type::StringList));
    assert!(p.has_attr("visibility", Type::NodepLabelList));
    assert!(p.has_attr("deprecation", Type::String));
    // required for extra actions
    assert!(p.has_attr(":action_listener", Type::LabelList));
}

// Java: StarlarkRuleClassFunctionsTest.builtInAttributesAreNotStarlarkDefined
#[test]
fn built_in_attributes_are_not_starlark_defined() {
    let m = exec_bzl(
        "tr9.bzl",
        "def impl(ctx):\n  return\nr = rule(impl, attrs = {'a': attr.string(), 'b': attr.label()})\n",
    );
    let c = get_rule_class(&m, "r");
    let built_in_starlark_defined: Vec<&str> = c
        .get_attribute_provider()
        .get_attributes()
        .iter()
        .filter(|attr| !(attr.get_name() == "a" || attr.get_name() == "b"))
        .filter(|attr| attr.starlark_defined())
        .map(|attr| attr.get_name())
        .collect();
    assert!(
        built_in_starlark_defined.is_empty(),
        "{built_in_starlark_defined:?}"
    );
}

// Java: StarlarkRuleClassFunctionsTest.testImplicitArgsAttribute
#[test]
fn test_implicit_args_attribute() {
    let m = exec_bzl(
        "tr10.bzl",
        "def _impl(ctx):\n  pass\n\
         exec_rule = rule(implementation = _impl, executable = True)\n\
         non_exec_rule = rule(implementation = _impl)\n",
    );
    assert!(
        get_rule_class(&m, "exec_rule")
            .get_attribute_provider()
            .has_attr("args", Type::StringList)
    );
    assert!(
        !get_rule_class(&m, "non_exec_rule")
            .get_attribute_provider()
            .has_attr("args", Type::StringList)
    );
}

fn toolchain_mandatory(c: &RuleClass, name: &str) -> bool {
    let l = Label::parse_canonical(name).unwrap();
    c.get_toolchain_types()
        .iter()
        .find(|t| t.toolchain_type == l)
        .unwrap_or_else(|| panic!("no toolchain type {name}"))
        .mandatory
}

fn labels(names: &[&str]) -> Vec<Label> {
    names
        .iter()
        .map(|n| Label::parse_canonical(n).unwrap())
        .collect()
}

// Java: StarlarkRuleClassFunctionsTest.testRuleAddToolchain_duplicate
#[test]
fn test_rule_add_toolchain_duplicate() {
    let m = exec_bzl(
        "tr11.bzl",
        r#"
def impl(ctx): return None
r1 = rule(impl,
    toolchains=[
        '//test:my_toolchain_type1',
        config_common.toolchain_type('//test:my_toolchain_type1'),
        config_common.toolchain_type('//test:my_toolchain_type2', mandatory = False),
        config_common.toolchain_type('//test:my_toolchain_type2', mandatory = True),
        config_common.toolchain_type('//test:my_toolchain_type3', mandatory = False),
        config_common.toolchain_type('//test:my_toolchain_type3', mandatory = False),
    ],
)
"#,
    );
    let c = get_rule_class(&m, "r1");
    assert!(toolchain_mandatory(&c, "//test:my_toolchain_type1"));
    assert!(toolchain_mandatory(&c, "//test:my_toolchain_type2"));
    assert!(!toolchain_mandatory(&c, "//test:my_toolchain_type3"));
}

// Java: StarlarkRuleClassFunctionsTest.testRuleAddExecGroup (registerDummyStarlarkFunction: the
// global `impl`)
#[test]
fn test_rule_add_exec_group() {
    let m = exec_bzl(
        "tr12.bzl",
        r#"
def impl(): pass
plum = rule(
  implementation = impl,
  exec_groups = {
    'group': exec_group(
      toolchains=[
        '//test:my_toolchain_type1',
        config_common.toolchain_type('//test:my_toolchain_type2'),
        config_common.toolchain_type('//test:my_toolchain_type3', mandatory=False),
        config_common.toolchain_type('//test:my_toolchain_type4', mandatory=True),
      ],
      exec_compatible_with=['//constraint:cv1', '//constraint:cv2'],
    ),
  },
)
"#,
    );
    let plum = get_rule_class(&m, "plum");
    assert!(plum.get_toolchain_types().is_empty());
    let group = plum.get_declared_exec_groups().get("group").unwrap();
    let t = |name: &str| {
        group
            .toolchain_type(&Label::parse_canonical(name).unwrap())
            .unwrap_or_else(|| panic!("no toolchain type {name}"))
            .mandatory
    };
    assert!(t("//test:my_toolchain_type1"));
    assert!(t("//test:my_toolchain_type2"));
    assert!(!t("//test:my_toolchain_type3"));
    assert!(t("//test:my_toolchain_type4"));
    assert!(plum.get_execution_platform_constraints().is_empty());
    for cv in labels(&["//constraint:cv1", "//constraint:cv2"]) {
        assert!(group.exec_compatible_with.contains(&cv));
    }
}

// Java: StarlarkRuleClassFunctionsTest.testRuleOrderedRequirements
#[test]
fn test_rule_ordered_requirements() {
    let m = exec_bzl(
        "tr13.bzl",
        r#"
def impl(): pass
plum = rule(
  implementation = impl,
  exec_compatible_with = [
    '//constraint:cv5',
    '//constraint:cv4',
    '//constraint:cv3',
    '//constraint:cv2',
    '//constraint:cv1',
  ],
  toolchains = [
    '//test:my_toolchain_type5',
    '//test:my_toolchain_type4',
    '//test:my_toolchain_type3',
    '//test:my_toolchain_type2',
    '//test:my_toolchain_type1',
  ],
  exec_groups = {
    'group5': exec_group(
      toolchains = [
        '//test:my_toolchain_type5',
        '//test:my_toolchain_type4',
        '//test:my_toolchain_type3',
        '//test:my_toolchain_type2',
        '//test:my_toolchain_type1',
      ],
    ),
    'group4': exec_group(
      exec_compatible_with = [
        '//constraint:cv5',
        '//constraint:cv4',
        '//constraint:cv3',
        '//constraint:cv2',
        '//constraint:cv1',
      ],
    ),
    'group3': exec_group(),
    'group2': exec_group(),
    'group1': exec_group(),
  },
)
"#,
    );
    let plum = get_rule_class(&m, "plum");
    let types = labels(&[
        "//test:my_toolchain_type5",
        "//test:my_toolchain_type4",
        "//test:my_toolchain_type3",
        "//test:my_toolchain_type2",
        "//test:my_toolchain_type1",
    ]);
    let cvs = labels(&[
        "//constraint:cv5",
        "//constraint:cv4",
        "//constraint:cv3",
        "//constraint:cv2",
        "//constraint:cv1",
    ]);
    assert_eq!(
        plum.get_toolchain_types()
            .iter()
            .map(|t| t.toolchain_type.clone())
            .collect::<Vec<_>>(),
        types
    );
    assert_eq!(
        plum.get_execution_platform_constraints()
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        cvs
    );
    assert_eq!(
        plum.get_declared_exec_groups()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["group5", "group4", "group3", "group2", "group1"]
    );
    let groups = plum.get_declared_exec_groups();
    assert_eq!(
        groups["group5"]
            .toolchain_types_map
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        types
    );
    assert_eq!(
        groups["group4"]
            .exec_compatible_with
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        cvs
    );
}

// Java: StarlarkRuleClassFunctionsTest.testStructCreation
#[test]
fn test_struct_creation() {
    let m = exec_bzl("tr14.bzl", "x = struct(a = 1, b = 2)\n");
    let v = m.get("x").unwrap();
    assert!(blaze_starlark::structs::StarlarkInfo::from_value(v.value().to_value()).is_some());
}

// Java: StarlarkRuleClassFunctionsTest.testStructConcatenationFieldNames
#[test]
fn test_struct_concatenation_field_names() {
    let m = exec_bzl(
        "tr15.bzl",
        "x = struct(a = 1, b = 2)\ny = struct(c = 1, d = 2)\nz = x + y\n",
    );
    let v = m.get("z").unwrap();
    let z = blaze_starlark::structs::StarlarkInfo::from_value(v.value().to_value()).unwrap();
    let mut names: Vec<&str> = z.field_names().collect();
    names.sort();
    // containsExactly (any order).
    assert_eq!(names, vec!["a", "b", "c", "d"]);
}

/// Java `attr.build("xxx").getAspectClasses()` of the exported descriptor `a` and the aspect
/// class of the exported aspect `my_aspect`.
fn attr_aspect_classes_and_aspect(
    file_name: &str,
    src: &str,
) -> (Vec<crate::aspect::AspectClass>, crate::aspect::AspectClass) {
    let m = exec_bzl(file_name, src);
    let attr = as_descriptor(m.get("a").unwrap().value().to_value())
        .unwrap()
        .build("xxx");
    let aspect_class = crate::aspect::AspectClass::Starlark(
        frozen_aspect(&m, "my_aspect").data().get_aspect_class(),
    );
    (attr.get_aspect_classes(), aspect_class)
}

// Java: StarlarkRuleClassFunctionsTest.testLabelListWithAspects
#[test]
fn test_label_list_with_aspects() {
    let (classes, aspect) = attr_aspect_classes_and_aspect(
        "ta20.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(implementation = _impl)\n\
         a = attr.label_list(aspects = [my_aspect])\n",
    );
    assert!(classes == vec![aspect]);
}

// Java: StarlarkRuleClassFunctionsTest.testLabelWithAspects
#[test]
fn test_label_with_aspects() {
    let (classes, aspect) = attr_aspect_classes_and_aspect(
        "ta21.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(implementation = _impl)\n\
         a = attr.label(aspects = [my_aspect])\n",
    );
    assert!(classes == vec![aspect]);
}

// Java: StarlarkRuleClassFunctionsTest.testAspectExtraDeps
#[test]
fn test_aspect_extra_deps() {
    let m = exec_bzl(
        "ta22.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(_impl,\n   attrs = { '_extra_deps' : \
         attr.label(default = Label('//foo/bar:baz')) }\n)\n",
    );
    let aspect = frozen_aspect(&m, "my_aspect").data();
    let [attribute] = aspect.get_attributes() else {
        panic!("not one attribute: {:?}", aspect.get_attributes());
    };
    assert_eq!(attribute.get_name(), "$extra_deps");
    assert_eq!(
        attribute.get_default_value(None),
        Some(AttrValue::Label(
            Label::parse_canonical("//foo/bar:baz").unwrap()
        ))
    );
}

// Java: StarlarkRuleClassFunctionsTest.testAspectParameter
#[test]
fn test_aspect_parameter() {
    let m = exec_bzl(
        "ta23.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(_impl,\n   attrs = { 'param' : \
         attr.string(values=['a', 'b']) }\n)\n",
    );
    let aspect = frozen_aspect(&m, "my_aspect").data();
    let [attribute] = aspect.get_attributes() else {
        panic!("not one attribute");
    };
    assert_eq!(attribute.get_name(), "param");
}

// Java: StarlarkRuleClassFunctionsTest.testAspectParameterWithDefaultValue
#[test]
fn test_aspect_parameter_with_default_value() {
    let m = exec_bzl(
        "ta24.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(_impl,\n   attrs = { 'param' : \
         attr.string(default = 'a', values=['a', 'b']) }\n)\n",
    );
    let aspect = frozen_aspect(&m, "my_aspect").data();
    let [attribute] = aspect.get_attributes() else {
        panic!("not one attribute");
    };
    assert_eq!(attribute.get_name(), "param");
    assert_eq!(
        attribute.get_default_value_unchecked(),
        Some(&AttrValue::String("a".to_owned()))
    );
}

// Java: StarlarkRuleClassFunctionsTest.testAspectParameterNotRequireValues
#[test]
fn test_aspect_parameter_not_require_values() {
    let m = exec_bzl(
        "ta25.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(_impl,\n   attrs = { 'param' : \
         attr.string(default = 'val') }\n)\n",
    );
    let aspect = frozen_aspect(&m, "my_aspect").data();
    let [attribute] = aspect.get_attributes() else {
        panic!("not one attribute");
    };
    assert_eq!(attribute.get_name(), "param");
    assert_eq!(
        attribute.get_default_value_unchecked(),
        Some(&AttrValue::String("val".to_owned()))
    );
}

// Java: StarlarkRuleClassFunctionsTest.testAspectParameterAndExtraDeps
#[test]
fn test_aspect_parameter_and_extra_deps() {
    let m = exec_bzl(
        "ta26.bzl",
        "def _impl(target, ctx):\n   pass\nmy_aspect = aspect(_impl,\n   attrs = { 'param' : \
         attr.string(values=['a', 'b']),\n             '_extra' : attr.label(default = \
         Label('//foo/bar:baz')) }\n)\n",
    );
    let aspect = frozen_aspect(&m, "my_aspect").data();
    assert_eq!(aspect.get_attributes().len(), 2);
    assert_eq!(
        aspect
            .get_param_attributes()
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["param"]
    );
}

// Java: StarlarkRuleClassFunctionsTest.testAspectAddToolchain
#[test]
fn test_aspect_add_toolchain() {
    let m = exec_bzl(
        "ta27.bzl",
        r#"
def _impl(ctx): pass
a1 = aspect(_impl,
    toolchains=[
        '//test:my_toolchain_type1',
        config_common.toolchain_type('//test:my_toolchain_type2'),
        config_common.toolchain_type('//test:my_toolchain_type3', mandatory=False),
        config_common.toolchain_type('//test:my_toolchain_type4', mandatory=True),
    ],
)
"#,
    );
    let a = frozen_aspect(&m, "a1").data();
    let mandatory = |name: &str| {
        let l = Label::parse_canonical(name).unwrap();
        a.get_toolchain_types()
            .iter()
            .find(|t| t.toolchain_type == l)
            .unwrap_or_else(|| panic!("no toolchain type {name}"))
            .mandatory
    };
    assert!(mandatory("//test:my_toolchain_type1"));
    assert!(mandatory("//test:my_toolchain_type2"));
    assert!(!mandatory("//test:my_toolchain_type3"));
    assert!(mandatory("//test:my_toolchain_type4"));
}

/// The aspect classes of `attr.build("xxx")` for the exported descriptor `a`, and the classes of
/// the exported aspects `names`.
fn attr_aspect_classes_and_aspects(
    file_name: &str,
    src: &str,
    names: &[&str],
) -> (
    Vec<crate::aspect::AspectClass>,
    Vec<crate::aspect::AspectClass>,
) {
    let m = exec_bzl(file_name, src);
    let attr = as_descriptor(m.get("a").unwrap().value().to_value())
        .unwrap()
        .build("xxx");
    let expected = names
        .iter()
        .map(|n| {
            crate::aspect::AspectClass::Starlark(frozen_aspect(&m, n).data().get_aspect_class())
        })
        .collect();
    (attr.get_aspect_classes(), expected)
}

/// Truth's `containsExactlyElementsIn` (any order, same multiset).
fn assert_contains_exactly_elements_in(
    actual: &[crate::aspect::AspectClass],
    expected: &[crate::aspect::AspectClass],
) {
    assert_eq!(actual.len(), expected.len());
    for e in expected {
        assert!(actual.iter().any(|a| a == e));
    }
}

// Java: StarlarkRuleClassFunctionsTest.testAttrWithAspectRequiringAspects_stackOfRequiredAspects
#[test]
fn test_attr_with_aspect_requiring_aspects_stack_of_required_aspects() {
    let (actual, expected) = attr_aspect_classes_and_aspects(
        "ta28.bzl",
        "def _impl(target, ctx):\n   pass\naspect_c = aspect(implementation = _impl)\n\
         aspect_b = aspect(implementation = _impl, requires = [aspect_c])\n\
         aspect_a = aspect(implementation = _impl, requires = [aspect_b])\n\
         a = attr.label_list(aspects = [aspect_a])\n",
        &["aspect_a", "aspect_b", "aspect_c"],
    );
    assert_contains_exactly_elements_in(&actual, &expected);
}

// Java: StarlarkRuleClassFunctionsTest.testAttrWithAspectRequiringAspects_aspectRequiredByMultipleAspects
#[test]
fn test_attr_with_aspect_requiring_aspects_aspect_required_by_multiple_aspects() {
    let (actual, expected) = attr_aspect_classes_and_aspects(
        "ta29.bzl",
        "def _impl(target, ctx):\n   pass\naspect_c = aspect(implementation = _impl)\n\
         aspect_b = aspect(implementation = _impl, requires = [aspect_c])\n\
         aspect_a = aspect(implementation = _impl, requires = [aspect_c])\n\
         a = attr.label_list(aspects = [aspect_a, aspect_b])\n",
        &["aspect_a", "aspect_b", "aspect_c"],
    );
    assert_contains_exactly_elements_in(&actual, &expected);
}

// Java: StarlarkRuleClassFunctionsTest.testAttrWithAspectRequiringAspects_aspectRequiredByMultipleAspects2
#[test]
fn test_attr_with_aspect_requiring_aspects_aspect_required_by_multiple_aspects2() {
    let (actual, expected) = attr_aspect_classes_and_aspects(
        "ta30.bzl",
        "def _impl(target, ctx):\n   pass\naspect_d = aspect(implementation = _impl)\n\
         aspect_c = aspect(implementation = _impl, requires = [aspect_d])\n\
         aspect_b = aspect(implementation = _impl, requires = [aspect_d])\n\
         aspect_a = aspect(implementation = _impl, requires = [aspect_b, aspect_c])\n\
         a = attr.label_list(aspects = [aspect_a])\n",
        &["aspect_a", "aspect_b", "aspect_c", "aspect_d"],
    );
    assert_contains_exactly_elements_in(&actual, &expected);
}

// Java: StarlarkRuleClassFunctionsTest.testAttrWithAspectRequiringAspects_requireExistingAspect_passed
#[test]
fn test_attr_with_aspect_requiring_aspects_require_existing_aspect_passed() {
    let (actual, expected) = attr_aspect_classes_and_aspects(
        "ta31.bzl",
        "def _impl(target, ctx):\n   pass\naspect_b = aspect(implementation = _impl)\n\
         aspect_a = aspect(implementation = _impl, requires = [aspect_b])\n\
         a = attr.label_list(aspects = [aspect_b, aspect_a])\n",
        &["aspect_a", "aspect_b"],
    );
    assert_contains_exactly_elements_in(&actual, &expected);
}

/// `((FixedListSupplier<Label>) aspect.getToolchainsAspects()).getList()` of `my_aspect`.
fn toolchains_aspects_list(file_name: &str, src: &str) -> Vec<Label> {
    let m = exec_bzl(file_name, src);
    frozen_aspect(&m, "my_aspect")
        .data()
        .get_toolchains_aspects()
        .as_fixed_list()
        .expect("FixedListSupplier")
        .iter()
        .cloned()
        .collect()
}

// Java: StarlarkRuleClassFunctionsTest.testAspectWithValidToolchainsAspects_parsesCorrectly
#[test]
fn test_aspect_with_valid_toolchains_aspects_parses_correctly() {
    let list = toolchains_aspects_list(
        "ta32.bzl",
        "def _aspect_impl(target, ctx):\n    return []\nmy_aspect = aspect(\n    implementation = \
         _aspect_impl,\n    toolchains_aspects = [\"//toolchains:type1\", \"//toolchains:type2\", \
         \"//toolchains:type2\"]\n)\n\n",
    );
    assert_eq!(list.len(), 2);
    assert_eq!(list, labels(&["//toolchains:type1", "//toolchains:type2"]));
}

// Java: StarlarkRuleClassFunctionsTest.testAspectWithWildcardToolchainsAspects_parsesCorrectly
#[test]
fn test_aspect_with_wildcard_toolchains_aspects_parses_correctly() {
    let list = toolchains_aspects_list(
        "ta33.bzl",
        "def _aspect_impl(target, ctx):\n    return []\nmy_aspect = aspect(\n    implementation = \
         _aspect_impl,\n    toolchains_aspects = [\"*\"]\n)\n",
    );
    assert_eq!(list.len(), 1);
}

// Java: StarlarkRuleClassFunctionsTest.toolchainsAspectsDefault_emptyList
#[test]
fn toolchains_aspects_default_empty_list() {
    let list = toolchains_aspects_list(
        "ta34.bzl",
        "def _aspect_impl(target, ctx):\n    return []\nmy_aspect = aspect(\n    implementation = \
         _aspect_impl,\n)\n",
    );
    assert!(list.is_empty());
}

fn starlark_provider_key(file_name: &str, name: &str) -> crate::rule_class::ProviderKey {
    crate::rule_class::ProviderKey::Starlark {
        extension_label: Label::parse_canonical(&format!("//pkg:{file_name}")).unwrap(),
        exported_name: name.to_owned(),
    }
}

// Java: StarlarkRuleClassFunctionsTest.fancyExports
#[test]
fn fancy_exports() {
    let m = exec_bzl(
        "tf1.bzl",
        "def _impla(target, ctx): pass\np, (a, p1) = [\n   provider(),\n   [ aspect(_impla),\n     \
         provider() ]\n]\n",
    );
    let p_value = m.get("p").unwrap();
    let p = super::provider::StarlarkProvider::from_value(p_value.value().to_value()).unwrap();
    let p1_value = m.get("p1").unwrap();
    let p1 = super::provider::StarlarkProvider::from_value(p1_value.value().to_value()).unwrap();
    assert_eq!(p.get_printable_name(), "p");
    assert_eq!(p.get_key(), &starlark_provider_key("tf1.bzl", "p"));
    assert_eq!(p1.get_printable_name(), "p1");
    assert_eq!(p1.get_key(), &starlark_provider_key("tf1.bzl", "p1"));
    assert!(
        frozen_aspect(&m, "a").data().get_aspect_class()
            == crate::aspect::StarlarkAspectClass::new(
                Label::parse_canonical("//pkg:tf1.bzl").unwrap(),
                "a"
            )
    );
}

// Java: StarlarkRuleClassFunctionsTest.multipleTopLevels
#[test]
fn multiple_top_levels() {
    let m = exec_bzl("tf2.bzl", "p = provider()\np1 = p\n");
    let p_value = m.get("p").unwrap();
    let p1_value = m.get("p1").unwrap();
    assert!(
        p_value
            .value()
            .to_value()
            .equals(p1_value.value().to_value())
            .unwrap()
    );
    let p = super::provider::StarlarkProvider::from_value(p_value.value().to_value()).unwrap();
    let p1 = super::provider::StarlarkProvider::from_value(p1_value.value().to_value()).unwrap();
    assert_eq!(p.get_key(), &starlark_provider_key("tf2.bzl", "p"));
    assert_eq!(p1.get_key(), &starlark_provider_key("tf2.bzl", "p"));
}

// Java: StarlarkRuleClassFunctionsTest.testDepsetGoodCompositeItem
#[test]
fn test_depset_good_composite_item() {
    let m = exec_bzl(
        "tf3.bzl",
        "def func():\n  return depset([struct(a='a')])\ns = func()\n",
    );
    let s = m.get("s").unwrap();
    let depset = blaze_starlark::depset::Depset::from_value(s.value().to_value()).unwrap();
    let are_infos = depset
        .map_elements(|e| blaze_starlark::structs::StarlarkInfo::from_value(e).is_some())
        .unwrap();
    assert_eq!(are_infos, [true]);
}

// Java: StarlarkRuleClassFunctionsTest.extendRule_execGroups_overwritten. The relative labels
// resolve against the package of the evaluated file (`//test` in Java's harness, `//pkg` here).
#[test]
fn extend_rule_exec_groups_overwritten() {
    let m = exec_bzl(
        "te1.bzl",
        r#"
def impl(): pass
parent_test = rule(
    implementation = impl,
    test = True,
    exec_groups = {
        "parent_group": exec_group(
            exec_compatible_with=[':cv1'],
        ),
        "overridden_group": exec_group(
            exec_compatible_with=[':cv2'],
        ),
    },
)

my_test = rule(
    implementation = impl,
    parent = parent_test,
    exec_groups = {
        "test": exec_group(
            exec_compatible_with=[':cv3'],
        ),
        "child_group": exec_group(
            exec_compatible_with=[':cv4'],
        ),
        "overridden_group": exec_group(
            exec_compatible_with=[':cv5'],
        ),
    },
)
"#,
    );
    let rule_class = get_rule_class(&m, "my_test");
    let groups = rule_class.get_declared_exec_groups();
    let mut keys: Vec<&str> = groups.keys().map(String::as_str).collect();
    keys.sort();
    // containsExactly (any order).
    assert_eq!(
        keys,
        vec!["child_group", "overridden_group", "parent_group", "test"]
    );
    let has = |group: &str, cv: &str| {
        groups[group]
            .exec_compatible_with
            .contains(&Label::parse_canonical(cv).unwrap())
    };
    assert!(has("test", "//pkg:cv3"));
    assert!(has("parent_group", "//pkg:cv1"));
    assert!(has("child_group", "//pkg:cv4"));
    assert!(has("overridden_group", "//pkg:cv5"));
}

// Java: StarlarkRuleClassFunctionsTest.ruleClass (a normal rule class with a `tags` attribute).
fn rule_class_named(name: &str) -> RuleClass {
    let mut b = crate::rule_class::RuleClassBuilder::new(
        name,
        crate::rule_class::RuleClassType::Normal,
        false,
        &[],
    );
    b.factory("DummyConfiguredTargetFactory")
        .add(&crate::attribute::attr("tags", Type::StringList))
        .build()
}

// Java: StarlarkRuleClassFunctionsTest.testAttrAllowedRuleClassesSpecificRuleClasses
#[test]
fn test_attr_allowed_rule_classes_specific_rule_classes() {
    let attr = build_attribute(
        "te2.bzl",
        "a",
        "attr.label_list(allow_rules = ['java_binary'], allow_files = True)",
    );
    assert!(attr.get_allowed_rule_class_object_predicate(&rule_class_named("java_binary")));
    assert!(!attr.get_allowed_rule_class_object_predicate(&rule_class_named("genrule")));
}

/// Java's `null` AttributeMap argument: every use is a NullPointerException.
struct NullAttributeMap;

impl crate::attribute::AttributeMap for NullAttributeMap {
    fn get_label(&self) -> &Label {
        panic!("NullPointerException: AttributeMap is null")
    }
    fn has(&self, _attr_name: &str) -> bool {
        panic!("NullPointerException: AttributeMap is null")
    }
    fn has_typed(&self, _attr_name: &str, _type_: Type) -> bool {
        panic!("NullPointerException: AttributeMap is null")
    }
    fn get(&self, _attribute_name: &str, _type_: Type) -> Option<AttrValue> {
        panic!("NullPointerException: AttributeMap is null")
    }
    fn is_configurable(&self, _attribute_name: &str) -> bool {
        panic!("NullPointerException: AttributeMap is null")
    }
    fn get_attribute_names(&self) -> Vec<String> {
        panic!("NullPointerException: AttributeMap is null")
    }
    fn get_attribute_type(&self, _attr_name: &str) -> Option<Type> {
        panic!("NullPointerException: AttributeMap is null")
    }
    fn get_attribute_definition(&self, _attr_name: &str) -> Option<&Attribute> {
        panic!("NullPointerException: AttributeMap is null")
    }
    fn is_attribute_value_explicitly_specified(&self, _attribute_name: &str) -> bool {
        panic!("NullPointerException: AttributeMap is null")
    }
    fn visit_all_labels(&self, _consumer: &mut dyn FnMut(&Attribute, &Label)) {
        panic!("NullPointerException: AttributeMap is null")
    }
    fn visit_labels(&self, _attribute_name: &str, _consumer: &mut dyn FnMut(&Label)) {
        panic!("NullPointerException: AttributeMap is null")
    }
    fn visit_labels_with_filter(
        &self,
        _filter: &crate::attribute::DependencyFilter,
        _consumer: &mut dyn FnMut(&Attribute, &Label),
    ) {
        panic!("NullPointerException: AttributeMap is null")
    }
    fn get_package_args(&self) -> crate::package::PackageArgs {
        panic!("NullPointerException: AttributeMap is null")
    }
}

// Java: StarlarkRuleClassFunctionsTest.testRuleOutputs
#[test]
fn test_rule_outputs() {
    let m = exec_bzl(
        "tr16.bzl",
        "def impl(ctx): return None\nr1 = rule(impl, outputs = {'a': 'a.txt'})\n",
    );
    let c = get_rule_class(&m, "r1");
    let function = c.get_default_implicit_outputs_function();
    let events = blaze_events::StoredEventHandler::new();
    assert_eq!(
        function
            .get_implicit_outputs(&events, &NullAttributeMap)
            .unwrap(),
        vec!["a.txt".to_owned()]
    );
}

// Java: StarlarkRuleClassFunctionsTest.testSymbolicMacro_macroFunctionApi. Java's
// `ev.eval("repr(...)")` after the export are the globals `repr_exported` and
// `repr_unexported` here (computed after `exported` is exported; `s.unexported` is never
// assigned to a global, so it stays unexported).
#[test]
fn test_symbolic_macro_macro_function_api() {
    let m = exec_bzl(
        "tm1.bzl",
        r#"
def _impl(name, visibility):
    pass
exported = macro(
    implementation=_impl,
    doc = "Exported macro",
    attrs = {
        "abc": attr.int(),
        "xyz": attr.string(),
    }
)
s = struct(
    unexported = macro(
        implementation=_impl,
        doc = "Unexported macro",
        attrs = {
            "abc": attr.int(),
            "xyz": attr.string(),
        }
    ),
)
repr_exported = repr(exported)
repr_unexported = repr(s.unexported)
"#,
    );
    let exported_value = m.get("exported").unwrap();
    let exported = super::macro_function::macro_function_state(exported_value.value().to_value())
        .expect("a MacroFunction");
    let s_value = m.get("s").unwrap();
    let s = blaze_starlark::structs::StarlarkInfo::from_value(s_value.value().to_value()).unwrap();
    let unexported =
        super::macro_function::macro_function_state(s.get_field("unexported").unwrap())
            .expect("a MacroFunction");

    assert_eq!(exported.get_name(), "exported");
    assert_eq!(unexported.get_name(), "unexported macro");

    assert!(exported.is_exported());
    assert!(!unexported.is_exported());

    let global_str = |name: &str| {
        m.get(name)
            .unwrap()
            .value()
            .unpack_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(global_str("repr_exported"), "<macro exported>");
    assert_eq!(global_str("repr_unexported"), "<macro>");

    assert_eq!(exported.get_documentation(), Some("Exported macro"));
    assert_eq!(unexported.get_documentation(), Some("Unexported macro"));

    assert_eq!(
        exported.get_extension_label(),
        Some(&Label::parse_canonical("//pkg:tm1.bzl").unwrap())
    );
    assert_eq!(unexported.get_extension_label(), None);

    let macro_class = exported.get_macro_class().expect("exported");
    assert_eq!(macro_class.get_name(), "exported");
    let mut abc = crate::attribute::attr("abc", Type::Integer);
    abc.starlark_defined();
    let mut xyz = crate::attribute::attr("xyz", Type::String);
    xyz.starlark_defined();
    let expected = [
        crate::rule_class::rule_class::NAME_ATTRIBUTE.clone(),
        crate::macros::macro_class::VISIBILITY_ATTRIBUTE.clone(),
        abc.build(),
        xyz.build(),
    ];
    let actual = macro_class.get_attribute_provider().get_attributes();
    // containsExactly (any order).
    assert_eq!(actual.len(), expected.len(), "{actual:?}");
    for e in &expected {
        assert!(actual.contains(e), "missing {e:?} in {actual:?}");
    }
    assert!(unexported.get_macro_class().is_none());
}

/// A rule definition environment with a network allowlist for tests (Java
/// `ConfiguredRuleClassProvider.Builder.setNetworkAllowlistForTests`).
struct NetworkAllowlistEnv;

impl crate::native_rules::RuleDefinitionEnvironment for NetworkAllowlistEnv {
    fn get_tools_repository(&self) -> blaze_cmdline::RepositoryName {
        blaze_cmdline::repository_name::BAZEL_TOOLS.clone()
    }
    fn get_network_allowlist_for_tests(&self) -> Option<Label> {
        Some(Label::parse_canonical("//allowlists:network").unwrap())
    }
}

/// Not in the Java test classes: with a network allowlist for tests, the test base rule has
/// `Allowlist.getAttributeFromAllowlistName("external_network").value(label)`
/// (StarlarkRuleClassFunctions.java:371), whose name is the first of the allowlist's names.
#[test]
fn test_base_rule_has_the_network_allowlist_attribute() {
    let rule_class = super::rule_class_functions::get_test_base_rule(&NetworkAllowlistEnv);
    let attr = rule_class
        .get_attribute_provider()
        .get_attribute_by_name("$whitelist_external_network");
    assert_eq!(attr.get_type(), Type::Label);
    assert_eq!(
        attr.get_default_value_unchecked(),
        Some(&AttrValue::Label(
            Label::parse_canonical("//allowlists:network").unwrap()
        ))
    );
}

// StarlarkNativeAspect: a native aspect offered to .bzl files (the e2e cases are
// StarlarkDefinedAspectsTest.testAspectRequiresAspect_requireNativeAspect and
// StarlarkRuleClassFunctionsTest.testAttrWithAspectRequiringAspects_requiredNativeAspect_*, in
// blaze_sky_top). PORT: no Java counterpart for these unit tests; the expected values are the
// Java's at the cited lines.

/// A native aspect class for the tests below (its definition is never asked for).
struct TestNativeAspect;

impl crate::aspect::NativeAspectClass for TestNativeAspect {
    fn get_name(&self) -> &str {
        "TestNativeAspect"
    }

    fn get_definition(
        &self,
        _aspect_parameters: &crate::aspect::AspectParameters,
    ) -> Arc<crate::aspect::AspectDefinition> {
        unreachable!("not asked for in these tests")
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl super::aspect::StarlarkNativeAspectClass for TestNativeAspect {}

/// [`registry`] plus the global `test_native_aspect` (Java `addBzlToplevel` of a
/// `StarlarkNativeAspect`).
fn registry_with_native_aspect() -> NativeRegistry {
    fn register(builder: &mut starlark::environment::GlobalsBuilder) {
        builder.set(
            "test_native_aspect",
            super::aspect::StarlarkNativeAspect::new(Arc::new(TestNativeAspect)),
        );
    }
    let mut r = registry();
    r.register(&[FileKind::Bzl], register);
    r
}

fn exec_bzl_with_native_aspect(file_name: &str, src: &str) -> FrozenModule {
    exec_bzl_in(
        registry_with_native_aspect,
        file_name,
        src,
        StarlarkSemantics::default(),
        Arc::new(CollectingEvents::default()),
    )
    .unwrap_or_else(|e| panic!("{e}"))
}

fn module_string(m: &FrozenModule, name: &str) -> String {
    m.get(name)
        .unwrap()
        .value()
        .to_value()
        .unpack_str()
        .unwrap()
        .to_owned()
}

// Java: com/google/devtools/build/lib/packages/StarlarkNativeAspect.java:28 StarlarkNativeAspect.repr
// Java: com/google/devtools/build/lib/starlarkbuildapi/StarlarkAspectApi.java:31 StarlarkAspectApi
#[test]
fn starlark_native_aspect_repr_and_type() {
    let m = exec_bzl_with_native_aspect(
        "tn1.bzl",
        "r = repr(test_native_aspect)\nt = type(test_native_aspect)\n\
         same = test_native_aspect == test_native_aspect\n",
    );
    assert_eq!(module_string(&m, "r"), "<native aspect>");
    assert_eq!(module_string(&m, "t"), "Aspect");
    assert_eq!(
        m.get("same").unwrap().value().to_value().unpack_bool(),
        Some(true)
    );
}

// `requires` takes any StarlarkAspect, kept once (ImmutableSet.copyOf), and the definition
// requires its aspect class.
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleClassFunctions.java:1507 StarlarkRuleClassFunctions.aspect
// Java: com/google/devtools/build/lib/packages/StarlarkDefinedAspect.java:255 StarlarkDefinedAspect.getDefinition
#[test]
fn aspect_requires_a_native_aspect() {
    let m = exec_bzl_with_native_aspect(
        "tn2.bzl",
        "def _impl(target, ctx):\n  pass\n\
         base = aspect(_impl)\n\
         a = aspect(_impl, requires = [test_native_aspect, base, test_native_aspect])\n",
    );
    let data = super::aspect::aspect_data(m.get("a").unwrap().value().to_value()).unwrap();
    let required: Vec<String> = data
        .get_required_aspects()
        .iter()
        .map(|r| r.get_aspect_class().get_name().to_owned())
        .collect();
    assert_eq!(required, vec!["TestNativeAspect", "//pkg:tn2.bzl%base"]);
    let definition = data.get_definition(&crate::aspect::AspectParameters::empty());
    assert_eq!(
        definition
            .get_required_aspect_classes()
            .iter()
            .map(|c| c.get_name().to_owned())
            .collect::<Vec<_>>(),
        vec!["TestNativeAspect", "//pkg:tn2.bzl%base"]
    );
}

// `attr.label_list(aspects = [...])` takes a StarlarkNativeAspect: NativeAspectDetails with no
// requiring aspect.
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttrModule.java:506 StarlarkAttrModule.createAttribute
// Java: com/google/devtools/build/lib/packages/AspectsList.java:367 AspectsList.Builder.addAspect
#[test]
fn attr_aspects_take_a_native_aspect() {
    let m = exec_bzl_with_native_aspect(
        "tn3.bzl",
        "x = attr.label_list(aspects = [test_native_aspect])\n",
    );
    let attr = as_descriptor(m.get("x").unwrap().value().to_value())
        .unwrap()
        .build("x");
    let details = attr.get_aspects_list().get_aspect_details();
    assert_eq!(details.len(), 1);
    match &details[0] {
        crate::rule_class::AspectDetails::Native {
            aspect_class_name,
            required_by_aspect,
            parameters_extractor,
            ..
        } => {
            assert_eq!(aspect_class_name, "TestNativeAspect");
            assert_eq!(*required_by_aspect, None);
            // StarlarkNativeAspect.getDefaultParametersExtractor (StarlarkNativeAspect.java:44):
            // EMPTY_FUNCTION (:26), the class does not override it.
            assert!(*parameters_extractor == super::aspect::StarlarkNativeAspect::empty_function());
        }
        other => panic!("expected NativeAspectDetails, got {other:?}"),
    }
}

// A Starlark aspect that requires a native aspect adds the native aspect first, required by the
// Starlark aspect, from the value being built and from the frozen value.
// Java: com/google/devtools/build/lib/packages/AspectsList.java:355 AspectsList.Builder.addAspect
// Java: com/google/devtools/build/lib/packages/AspectsList.java:367 AspectsList.Builder.addAspect
#[test]
fn native_aspect_required_by_a_starlark_aspect() {
    let m = exec_bzl_with_native_aspect(
        "tn4.bzl",
        "def _impl(target, ctx):\n  pass\n\
         a = aspect(_impl, requires = [test_native_aspect])\n\
         x = attr.label_list(aspects = [a])\n",
    );
    let check = |list: &crate::rule_class::AspectsList| {
        let details = list.get_aspect_details();
        assert_eq!(
            details.iter().map(|d| d.get_name()).collect::<Vec<_>>(),
            vec!["TestNativeAspect", "//pkg:tn4.bzl%a"]
        );
        assert!(matches!(
            details[0],
            crate::rule_class::AspectDetails::Native { .. }
        ));
        assert_eq!(details[0].required_by_aspect(), Some("//pkg:tn4.bzl%a"));
        assert_eq!(details[1].required_by_aspect(), None);
    };
    let attr = as_descriptor(m.get("x").unwrap().value().to_value())
        .unwrap()
        .build("x");
    check(attr.get_aspects_list());
    let mut b = crate::rule_class::AspectsListBuilder::new();
    b.add_starlark_aspect(super::aspect::aspect_handle_of(&m.get("a").unwrap()).unwrap())
        .unwrap();
    check(&b.build());
}

// Java: StarlarkRuleClassFunctionsTest.testLabelWithStrictVisibility
// PORT: Java evaluates each expression with `Starlark.eval` in a module made by
// `Module.withPredeclaredAndData(StarlarkSemantics.DEFAULT, getFixedBzlToplevels(), clientData)`,
// on the test's thread; here each one is `r = <expr>`, executed as the top level of such a module
// (its extra value the hand-made BazelModuleContext) on a .bzl initialization thread with the
// .bzl globals of this file's `registry()`.
#[test]
fn test_label_with_strict_visibility() {
    use blaze_cmdline::PackageIdentifier;
    use blaze_cmdline::RepositoryMapping;
    use blaze_cmdline::RepositoryName;
    use blaze_vfs::PathFragment;

    let current_repo = RepositoryName::create_unvalidated("module+1.2.3");
    let other_repo = RepositoryName::create_unvalidated("dep+4.5");
    let bzl_label = Label::create_in_package(
        &PackageIdentifier::create(current_repo.clone(), PathFragment::create("lib")),
        "label.bzl",
    )
    .unwrap();
    // BazelModuleContext.create(createFakeModuleKeyForTesting(bzlLabel), mapping, "lib/label.bzl",
    // no loads, an empty digest, ...)
    let client_data = Arc::new(BazelModuleContext {
        label: bzl_label,
        is_builtins: false,
        repo_mapping: RepositoryMapping::create(
            [("my_module", current_repo.clone()), ("dep", other_repo)],
            current_repo,
        ),
        filename: "lib/label.bzl".to_owned(),
        loads: Vec::new(),
        bzl_transitive_digest: Vec::new(),
    });
    // eval(module, expr): the string value, or the EvalException's message.
    let eval = |expr: &str| -> Result<String, String> {
        let src = format!("r = {expr}\n");
        let client_data = client_data.clone();
        let m = eval::run_on_evaluation_thread(move || {
            let semantics = StarlarkSemantics::java_default();
            let ctx = ThreadContext::new(
                Phase::BzlLoad,
                Arc::new(semantics.clone()),
                Arc::new(CollectingEvents::default()),
            );
            let globals = registry().build(FileKind::Bzl, &semantics);
            eval::compile(FileKind::Bzl, "", src).and_then(|c| {
                eval::exec_module_with_extra_value(
                    c,
                    &globals,
                    &LoadMap::new(),
                    &ctx,
                    &Default::default(),
                    |module| {
                        module
                            .heap()
                            .alloc(crate::bzl_context::BazelModuleContextValue(client_data))
                    },
                )
            })
        });
        m.map(|m| {
            m.get("r")
                .unwrap()
                .value()
                .to_value()
                .unpack_str()
                .expect("a string")
                .to_owned()
        })
        .map_err(|e| e.message)
    };

    assert_eq!(
        eval("Label('//foo:bar').workspace_root").unwrap(),
        "external/module+1.2.3"
    );
    assert_eq!(
        eval("Label('@my_module//foo:bar').workspace_root").unwrap(),
        "external/module+1.2.3"
    );
    assert_eq!(
        eval("Label('@@module+1.2.3//foo:bar').workspace_root").unwrap(),
        "external/module+1.2.3"
    );
    assert_eq!(
        eval("Label('@dep//foo:bar').workspace_root").unwrap(),
        "external/dep+4.5"
    );
    assert_eq!(
        eval("Label('@@dep+4.5//foo:bar').workspace_root").unwrap(),
        "external/dep+4.5"
    );
    assert_eq!(eval("Label('@@//foo:bar').workspace_root").unwrap(), "");

    assert_eq!(
        eval("Label('//foo:bar').repo_root").unwrap(),
        "external/module+1.2.3"
    );
    assert_eq!(
        eval("Label('@my_module//foo:bar').repo_root").unwrap(),
        "external/module+1.2.3"
    );
    assert_eq!(
        eval("Label('@@module+1.2.3//foo:bar').repo_root").unwrap(),
        "external/module+1.2.3"
    );
    assert_eq!(
        eval("Label('@dep//foo:bar').repo_root").unwrap(),
        "external/dep+4.5"
    );
    assert_eq!(
        eval("Label('@@dep+4.5//foo:bar').repo_root").unwrap(),
        "external/dep+4.5"
    );
    assert_eq!(eval("Label('@@//foo:bar').repo_root").unwrap(), "");

    assert_eq!(eval("str(Label('@@//foo:bar'))").unwrap(), "@@//foo:bar");
    assert_eq!(
        eval("Label('@//foo:bar').workspace_name").unwrap_err(),
        "'workspace_name' is not allowed on invalid Label @@[unknown repo '' requested from \
         @@module+1.2.3]//foo:bar"
    );
    assert_eq!(
        eval("Label('@//foo:bar').workspace_root").unwrap_err(),
        "'workspace_root' is not allowed on invalid Label @@[unknown repo '' requested from \
         @@module+1.2.3]//foo:bar"
    );
    assert_eq!(
        eval("Label('@//foo:bar').repo_root").unwrap_err(),
        "'repo_root' is not allowed on invalid Label @@[unknown repo '' requested from \
         @@module+1.2.3]//foo:bar"
    );
}
