//! Port of NativeExistingRulesTest (tests for the `native.existing_rule` and
//! `native.existing_rules` functions) on the PACKAGE harness.
//!
//! Java: src/test/java/com/google/devtools/build/lib/packages/NativeExistingRulesTest.java.
//!
//! Most of the Java tests capture Starlark values through a test-only bzl toplevel
//! (`test.save(name, value)`, a `TestStarlarkBuiltin` added to the rule class provider) and
//! assert on them in Java; several also load `@rules_cc`. The harness cannot add a toplevel to
//! Bazel's rule class provider and has no external repositories, so those tests are ignored
//! below. The three ported tests assert on loading errors only: Java's
//! `getConfiguredTarget("//test:BUILD")` returning null becomes "the package is in error".

use crate::tests::package_loading_test_case::{PackageLoadingTestCase, assert_contains_event};
use crate::tests::test_starlark_builtin::{Saved, SavedValue, s};

// Java: NativeExistingRulesTest.existingRule_returnsImmutableObject
#[test]
fn existing_rule_returns_immutable_object() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("test/BUILD", &["load(\"inc.bzl\", \"f\")", "", "f()"]);
    t.scratch_file(
        "test/inc.bzl",
        &[
            "def f():",
            "    native.config_setting(name = \"x\", define_values = {\"key\": \"value\"})",
            "    r = native.existing_rule(\"x\")",
            "    r[\"no_such_attribute\"] = 123",
        ],
    ); // mutate the view

    let events = t.load_failure_events("test"); // mutation fails
    assert_contains_event(
        &events,
        "can only assign an element in a dictionary or a list",
    );
}

// Java: NativeExistingRulesTest.existingRules_returnsImmutableObject
#[test]
fn existing_rules_returns_immutable_object() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("test/BUILD", &["load(\"inc.bzl\", \"f\")", "", "f()"]);
    t.scratch_file(
        "test/inc.bzl",
        &[
            "def f():",
            "    native.config_setting(name = \"x\", define_values = {\"key\": \"value\"})",
            "    rs = native.existing_rules()",
            "    rs[\"no_such_rule\"] = {\"name\": \"no_such_rule\", \"kind\": \"config_setting\"}",
        ],
    ); // mutate

    let events = t.load_failure_events("test"); // mutation fails
    assert_contains_event(
        &events,
        "can only assign an element in a dictionary or a list",
    );
}

// Java: NativeExistingRulesTest.existingRules_returnsDeeplyImmutableView
#[test]
fn existing_rules_returns_deeply_immutable_view() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("test/BUILD", &["load(\"inc.bzl\", \"f\")", "", "f()"]);
    t.scratch_file(
        "test/inc.bzl",
        &[
            "def f():",
            "    native.config_setting(name = \"x\", define_values = {\"key\": \"value\"})",
            "    rs = native.existing_rules()",
            "    rs[\"x\"][\"define_values\"][\"key\"] = 123",
        ],
    ); // mutate an attribute value within the view

    let events = t.load_failure_events("test");
    assert_contains_event(&events, "trying to mutate a frozen dict value");
}

/// `Starlark.toIterable(getSaved(name))`.
fn iterable(saved: &Saved, name: &str) -> Vec<SavedValue> {
    saved
        .lock()
        .get(name)
        .unwrap_or_else(|| panic!("nothing saved as {name:?}"))
        .to_iterable()
}

/// `getSaved(name)`.
fn get_saved(saved: &Saved, name: &str) -> SavedValue {
    saved
        .lock()
        .get(name)
        .cloned()
        .unwrap_or_else(|| panic!("nothing saved as {name:?}"))
}

/// Truth `containsAtLeast(expected...)`.
fn assert_contains_at_least(actual: &[SavedValue], expected: &[SavedValue]) {
    for e in expected {
        assert!(actual.contains(e), "{e:?} not in {actual:?}");
    }
}

/// Truth `containsExactly(expected...)` (any order).
fn assert_contains_exactly(actual: &[SavedValue], expected: &[SavedValue]) {
    assert_eq!(actual.len(), expected.len(), "{actual:?} vs {expected:?}");
    assert_contains_at_least(actual, expected);
}

fn str_dict(entries: &[(&str, &str)]) -> SavedValue {
    SavedValue::Dict(entries.iter().map(|(k, v)| (s(k), s(v))).collect())
}

fn label(l: &str) -> SavedValue {
    SavedValue::Label(blaze_cmdline::Label::parse_canonical_unchecked(l))
}

// Java: NativeExistingRulesTest.existingRule_handlesSelectWithNoneValues_forLabelValuedAttributes
#[test]
fn existing_rule_handles_select_with_none_values_for_label_valued_attributes() {
    let (t, saved) = PackageLoadingTestCase::with_test_starlark_builtin();
    t.scratch_file("test/starlark/BUILD", &[]);
    t.scratch_file(
        "test/starlark/rulestr.bzl",
        &[
            "def save_dep(rule_name):",
            "    r = native.existing_rule(rule_name)",
            "    test.save(\"dep\", r[\"dep\"])",
            "",
            "def _impl(ctx):",
            "    pass",
            "",
            "my_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "        \"dep\": attr.label(),",
            "    },",
            ")",
        ],
    );
    t.scratch_file(
        "test/getrule/BUILD",
        &[
            "load(\"//test/starlark:rulestr.bzl\", \"my_rule\", \"save_dep\")",
            "",
            "# Needed to avoid select() being eliminated as trivial.",
            "config_setting(",
            "    name = \"config\",",
            "    values = {\"define\": \"pi=3\"},",
            ")",
            "",
            "my_rule(",
            "    name = \"x\",",
            "    dep = select({",
            "        \":config\": None,",
            "        \"//conditions:default\": None,",
            "    }),",
            ")",
            "",
            "save_dep(\"x\")",
        ],
    );

    // Parse the BUILD file, to make sure select() makes it out of native.existing_rule().
    let pkg = t.get_package_without_errors("test/getrule");
    let _ = pkg.target("x");

    let mut dictionary = vec![
        (label("//test/getrule:config"), SavedValue::None),
        (label("//conditions:default"), SavedValue::None),
    ];
    dictionary.sort_by_key(|(k, _)| format!("{k:?}"));
    assert_eq!(
        get_saved(&saved, "dep"),
        SavedValue::SelectorList {
            type_name: "NoneType".to_owned(),
            elements: vec![SavedValue::SelectorValue {
                dictionary,
                type_name: "NoneType".to_owned(),
                no_match_error: String::new(),
            }],
        }
    );
}

// Java: NativeExistingRulesTest.existingRules_findsRulesAndAttributes
#[test]
fn existing_rules_finds_rules_and_attributes() {
    let (t, saved) = PackageLoadingTestCase::with_test_starlark_builtin();
    t.scratch_file("test/BUILD", &[]);
    t.scratch_file("test/starlark/BUILD", &[]);
    t.scratch_file(
        "test/starlark/rulestr.bzl",
        &[
            "def rule_dict(name):",
            "    return native.existing_rule(name)",
            "",
            "def rules_dict():",
            "    return native.existing_rules()",
            "",
            "def nop(ctx):",
            "    pass",
            "",
            "nop_rule = rule(attrs = {\"x\": attr.label()}, implementation = nop)",
            "",
            "def test_save(name, value):",
            "    test.save(name, value)",
        ],
    );
    t.scratch_file(
        "test/getrule/BUILD",
        &[
            "load(\"//test/starlark:rulestr.bzl\", \"nop_rule\", \"rule_dict\", \"rules_dict\", \"test_save\")",
            "",
            "genrule(",
            "    name = \"a\",",
            "    outs = [\"a.txt\"],",
            "    cmd = \"touch $@\",",
            "    licenses = [\"notice\"],",
            "    output_to_bindir = False,",
            "    tools = [\"//test:bla\"],",
            ")",
            "",
            "nop_rule(",
            "    name = \"c\",",
            "    x = \":a\",",
            ")",
            "",
            "rlist = rules_dict()",
            "",
            "test_save(",
            "    \"all_str\",",
            "    [",
            "        rlist[\"a\"][\"kind\"],",
            "        rlist[\"a\"][\"name\"],",
            "        rlist[\"c\"][\"kind\"],",
            "        rlist[\"c\"][\"name\"],",
            "    ],",
            ")",
            "",
            "adict = rule_dict(\"a\")",
            "",
            "cdict = rule_dict(\"c\")",
            "",
            "test_save(",
            "    \"a_str\",",
            "    [",
            "        adict[\"kind\"],",
            "        adict[\"name\"],",
            "        adict[\"outs\"][0],",
            "        adict[\"tools\"][0],",
            "    ],",
            ")",
            "",
            "test_save(",
            "    \"c_str\",",
            "    [",
            "        cdict[\"kind\"],",
            "        cdict[\"name\"],",
            "        cdict[\"x\"],",
            "    ],",
            ")",
            "",
            "test_save(",
            "    \"adict.keys()\",",
            "    adict.keys(),",
            ")",
        ],
    );

    let _ = t.get_package("test/getrule");
    // containsExactly(...).inOrder()
    assert_eq!(
        iterable(&saved, "all_str"),
        vec![s("genrule"), s("a"), s("nop_rule"), s("c")]
    );
    assert_eq!(
        iterable(&saved, "a_str"),
        vec![s("genrule"), s("a"), s(":a.txt"), s("//test:bla")]
    );
    assert_eq!(
        iterable(&saved, "c_str"),
        vec![s("nop_rule"), s("c"), s(":a")]
    );
    assert_contains_at_least(
        &iterable(&saved, "adict.keys()"),
        &[
            "name",
            "visibility",
            "transitive_configs",
            "tags",
            "generator_name",
            "generator_function",
            "generator_location",
            "features",
            "compatible_with",
            "target_compatible_with",
            "restricted_to",
            "srcs",
            "tools",
            "toolchains",
            "outs",
            "cmd",
            "output_to_bindir",
            "local",
            "message",
            "executable",
            "stamp",
            "heuristic_label_expansion",
            "kind",
        ]
        .map(s),
    );
}

// Java: NativeExistingRulesTest.existingRule_ignoresHiddenAttributes
#[test]
fn existing_rule_ignores_hidden_attributes() {
    let (t, saved) = PackageLoadingTestCase::with_test_starlark_builtin();
    t.scratch_file(
        "test/inc.bzl",
        &[
            "def _check_hidden_attr_exists(ctx):",
            "    if ctx.attr._hidden_attr != \"hidden_val\":",
            "        fail('ctx.attr._hidden_attr != \"hidden_val\"')",
            "    pass",
            "",
            "my_rule = rule(",
            "    attrs = {",
            "        \"_hidden_attr\": attr.string(default = \"hidden_val\"),",
            "        \"normal_attr\": attr.string(default = \"normal_val\"),",
            "    },",
            "    implementation = _check_hidden_attr_exists,",
            ")",
            "",
            "def f():",
            "    my_rule(name = \"rulename\")",
            "    r = native.existing_rule(\"rulename\")",
            "    test.save(\"r.keys()\", r.keys())",
            "    test.save(\"r.values()\", r.values())",
            "    test.save('\"_hidden_attr\" in r', \"_hidden_attr\" in r)",
        ],
    );
    t.scratch_file("test/BUILD", &["load(\"inc.bzl\", \"f\")", "", "f()"]);

    // getConfiguredTarget("//test:rulename") is not null: the package loads without errors
    // (the implementation's check of _hidden_attr is analysis).
    let pkg = t.get_package_without_errors("test");
    let _ = pkg.target("rulename");
    let keys = iterable(&saved, "r.keys()");
    assert_contains_at_least(&keys, &[s("name"), s("kind"), s("normal_attr")]);
    assert!(!keys.contains(&s("_hidden_attr")));
    let values = iterable(&saved, "r.values()");
    assert_contains_at_least(&values, &[s("rulename"), s("my_rule"), s("normal_val")]);
    assert!(!values.contains(&s("hidden_val")));
    assert_eq!(
        get_saved(&saved, "\"_hidden_attr\" in r"),
        SavedValue::Bool(false)
    );
}

// Java: NativeExistingRulesTest.existingRule_returnsDictLikeObject
#[test]
fn existing_rule_returns_dict_like_object() {
    let (t, saved) = PackageLoadingTestCase::with_test_starlark_builtin();
    t.scratch_file("test/BUILD", &["load(\"inc.bzl\", \"f\")", "", "f()"]);
    t.scratch_file(
        "test/inc.bzl",
        &[
            "def f():",
            "    native.config_setting(name = \"x\", define_values = {\"key\": \"value\"})",
            "    r = native.existing_rule(\"x\")",
            "    print(\"r == %s\" % repr(r))",
            "    test.save(\"[key for key in r]\", [key for key in r])",
            "    test.save(\"list(r)\", list(r))",
            "    test.save(\"r.keys()\", r.keys())",
            "    test.save(\"r.values()\", r.values())",
            "    test.save(\"r.items()\", r.items())",
            "    test.save(\"r['define_values']\", r[\"define_values\"])",
            "    test.save(\"r.get('define_values', 123)\", r.get(\"define_values\", 123))",
            "    test.save(\"r.get('invalid_attr', 123)\", r.get(\"invalid_attr\", 123))",
            "    test.save(\"'define_values' in r\", \"define_values\" in r)",
            "    test.save(\"'invalid_attr' in r\", \"invalid_attr\" in r)",
        ],
    );

    let expected_define_values = str_dict(&[("key", "value")]);
    t.get_package_without_errors("test"); // no error
    let names = [s("define_values"), s("name"), s("kind")];
    assert_contains_at_least(&iterable(&saved, "[key for key in r]"), &names);
    assert_contains_at_least(&iterable(&saved, "list(r)"), &names);
    assert_contains_at_least(&iterable(&saved, "r.keys()"), &names);
    assert_contains_at_least(
        &iterable(&saved, "r.values()"),
        &[expected_define_values.clone(), s("x"), s("config_setting")],
    );
    assert_contains_at_least(
        &iterable(&saved, "r.items()"),
        &[
            SavedValue::Tuple(vec![s("define_values"), expected_define_values.clone()]),
            SavedValue::Tuple(vec![s("name"), s("x")]),
            SavedValue::Tuple(vec![s("kind"), s("config_setting")]),
        ],
    );
    assert_eq!(
        get_saved(&saved, "r['define_values']"),
        expected_define_values
    );
    assert_eq!(
        get_saved(&saved, "r.get('define_values', 123)"),
        expected_define_values
    );
    assert_eq!(
        get_saved(&saved, "r.get('invalid_attr', 123)"),
        SavedValue::Int(123)
    );
    assert_eq!(
        get_saved(&saved, "'define_values' in r"),
        SavedValue::Bool(true)
    );
    assert_eq!(
        get_saved(&saved, "'invalid_attr' in r"),
        SavedValue::Bool(false)
    );
}

// Java: NativeExistingRulesTest.existingRules_returnsDictLikeObject
#[test]
fn existing_rules_returns_dict_like_object() {
    let (t, saved) = PackageLoadingTestCase::with_test_starlark_builtin();
    t.scratch_file("test/BUILD", &["load(\"inc.bzl\", \"f\")", "", "f()"]);
    t.scratch_file(
        "test/inc.bzl",
        &[
            "def f():",
            "  native.config_setting(name='x', define_values={'key_x': 'value_x'})",
            "  native.config_setting(name='y', define_values={'key_y': 'value_y'})",
            "  rs = native.existing_rules()",
            "  print('rs == %s' % repr(rs))",
            "  test.save('[key for key in rs]', [key for key in rs])",
            "  test.save('list(rs)', list(rs))",
            "  test.save('rs.keys()', rs.keys())",
            "  test.save(\"[v['name'] for v in rs.values()]\", [v['name'] for v in rs.values()])",
            "  test.save(\"[(i[0], i[1]['name']) for i in rs.items()]\", [(i[0], i[1]['name']) for i in rs.items()])",
            "  test.save(\"rs['x']['define_values']\", rs['x']['define_values'])",
            "  test.save(\"rs.get('x', {'name': 'z'})['name']\", rs.get('x', {'name': 'z'})['name'])",
            "  test.save(\"rs.get('invalid_rule', {'name': 'invalid_rule'})\", rs.get('invalid_rule', {'name': 'invalid_rule'}))",
            "  test.save(\"'x' in rs\", 'x' in rs)",
            "  test.save(\"'invalid_rule' in rs\", 'invalid_rule' in rs)",
        ],
    );

    t.get_package_without_errors("test"); // no error
    let xy = [s("x"), s("y")];
    assert_contains_exactly(&iterable(&saved, "[key for key in rs]"), &xy);
    assert_contains_exactly(&iterable(&saved, "list(rs)"), &xy);
    assert_contains_exactly(&iterable(&saved, "rs.keys()"), &xy);
    assert_contains_exactly(&iterable(&saved, "[v['name'] for v in rs.values()]"), &xy);
    assert_contains_exactly(
        &iterable(&saved, "[(i[0], i[1]['name']) for i in rs.items()]"),
        &[
            SavedValue::Tuple(vec![s("x"), s("x")]),
            SavedValue::Tuple(vec![s("y"), s("y")]),
        ],
    );
    assert_eq!(
        get_saved(&saved, "rs['x']['define_values']"),
        str_dict(&[("key_x", "value_x")])
    );
    assert_eq!(
        get_saved(&saved, "rs.get('x', {'name': 'z'})['name']"),
        s("x")
    );
    assert_eq!(
        get_saved(&saved, "rs.get('invalid_rule', {'name': 'invalid_rule'})"),
        str_dict(&[("name", "invalid_rule")])
    );
    assert_eq!(get_saved(&saved, "'x' in rs"), SavedValue::Bool(true));
    assert_eq!(
        get_saved(&saved, "'invalid_rule' in rs"),
        SavedValue::Bool(false)
    );
}

// Java: NativeExistingRulesTest.existingRules_returnsSnapshotOfOnlyRulesInstantiatedUpToThatPoint
#[test]
fn existing_rules_returns_snapshot_of_only_rules_instantiated_up_to_that_point() {
    let (t, saved) = PackageLoadingTestCase::with_test_starlark_builtin();
    t.scratch_file("test/BUILD", &["load(\"inc.bzl\", \"f\")", "", "f()"]);
    t.scratch_file(
        "test/inc.bzl",
        &[
            "def f():",
            "    native.config_setting(name = \"x\", define_values = {\"key_x\": \"value_x\"})",
            "    rs1 = native.existing_rules()",
            "    native.config_setting(name = \"y\", define_values = {\"key_y\": \"value_y\"})",
            "    rs2 = native.existing_rules()",
            "    native.config_setting(name = \"z\", define_values = {\"key_z\": \"value_z\"})",
            "    rs3 = native.existing_rules()",
            "    test.save(\"rs1.keys()\", rs1.keys())",
            "    test.save(\"rs2.keys()\", rs2.keys())",
            "    test.save(\"rs3.keys()\", rs3.keys())",
        ],
    );

    t.get_package_without_errors("test"); // no error
    assert_contains_exactly(&iterable(&saved, "rs1.keys()"), &[s("x")]);
    assert_contains_exactly(&iterable(&saved, "rs2.keys()"), &[s("x"), s("y")]);
    assert_contains_exactly(&iterable(&saved, "rs3.keys()"), &[s("x"), s("y"), s("z")]);
}

/// `assertThat(map).containsAtLeast(k1, v1, k2, v2, ...)`.
fn assert_map_contains_at_least(actual: &[(String, SavedValue)], expected: &[(&str, SavedValue)]) {
    for (k, v) in expected {
        assert!(
            actual.iter().any(|(ak, av)| ak == k && av == v),
            "({k:?}, {v:?}) not in {actual:?}"
        );
    }
}

// Java: NativeExistingRulesTest.existingRule_encodesToJson
#[test]
fn existing_rule_encodes_to_json() {
    let (t, saved) = PackageLoadingTestCase::with_test_starlark_builtin();
    // We need a Starlark rule - native rules can have attribute values that the json encoder
    // doesn't handle.
    t.scratch_file(
        "test/test.bzl",
        &[
            "def _dummy_impl(ctx):",
            "    pass",
            "",
            "test_library = rule(",
            "    implementation = _dummy_impl,",
            "    attrs = {\"srcs\": attr.label_list(allow_files = True)},",
            ")",
            "",
            "# TODO(b/249397668): simplifying this to `json_encode = json.encode` etc. causes a",
            "# NoCodecException. Need to investigate.",
            "def json_encode(value):",
            "    return json.encode(value)",
            "",
            "def json_decode(text):",
            "    return json.decode(text)",
            "",
            "def save(name, object):",
            "    test.save(name, object)",
        ],
    );
    t.scratch_file(
        "test/BUILD",
        &[
            "load(\"//test:test.bzl\", \"json_decode\", \"json_encode\", \"save\", \"test_library\")",
            "",
            "test_library(",
            "    name = \"foo\",",
            "    srcs = [\"foo.cc\"],",
            ")",
            "",
            "save(",
            "    \"foo\",",
            "    json_decode(json_encode(existing_rule(\"foo\"))),",
            ")",
        ],
    );
    t.scratch_file("test/foo.cc", &[]);
    let _ = t.get_package("test");
    // We test a subset of attributes after an encode-decode round trip because the rule also has
    // default attributes with default values, which will get encoded to json and which will change
    // whenever default attributes get introduced, making string comparison of encoded json fragile.
    let json_round_trip_value = get_saved(&saved, "foo").as_dict();
    assert_map_contains_at_least(
        &json_round_trip_value,
        &[
            ("name", s("foo")),
            ("kind", s("test_library")),
            ("srcs", SavedValue::List(vec![s(":foo.cc")])),
        ],
    );
}

// Java: NativeExistingRulesTest.existingRules_encodeToJson
#[test]
fn existing_rules_encode_to_json() {
    let (t, saved) = PackageLoadingTestCase::with_test_starlark_builtin();
    // We need a Starlark rule - native rules can have attribute values that the json encoder
    // doesn't handle.
    t.scratch_file(
        "test/test.bzl",
        &[
            "def _dummy_impl(ctx):",
            "    pass",
            "",
            "test_library = rule(",
            "    implementation = _dummy_impl,",
            "    attrs = {\"srcs\": attr.label_list(allow_files = True)},",
            ")",
            "",
            "# TODO(b/249397668): simplifying this to `json_encode = json.encode` etc. causes a",
            "# NoCodecException. Need to investigate.",
            "def json_encode(value):",
            "    return json.encode(value)",
            "",
            "def json_decode(text):",
            "    return json.decode(text)",
            "",
            "def save(name, object):",
            "    test.save(name, object)",
        ],
    );
    t.scratch_file(
        "test/BUILD",
        &[
            "load(\"//test:test.bzl\", \"json_decode\", \"json_encode\", \"save\", \"test_library\")",
            "",
            "test_library(",
            "    name = \"foo\",",
            "    srcs = [\"foo.cc\"],",
            ")",
            "",
            "test_library(",
            "    name = \"bar\",",
            "    srcs = [\"bar.cc\"],",
            ")",
            "",
            "save(",
            "    \"rules\",",
            "    json_decode(json_encode(existing_rules())),",
            ")",
        ],
    );
    t.scratch_file("test/foo.cc", &[]);
    let _ = t.get_package("test");
    let json_round_trip_rules_value = get_saved(&saved, "rules").as_dict();
    let keys: Vec<&str> = json_round_trip_rules_value
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(keys.len(), 2, "{keys:?}");
    assert!(keys.contains(&"foo") && keys.contains(&"bar"), "{keys:?}");
    let rule = |name: &str| {
        json_round_trip_rules_value
            .iter()
            .find(|(k, _)| k == name)
            .unwrap()
            .1
            .as_dict()
    };
    assert_map_contains_at_least(
        &rule("foo"),
        &[
            ("name", s("foo")),
            ("kind", s("test_library")),
            ("srcs", SavedValue::List(vec![s(":foo.cc")])),
        ],
    );
    assert_map_contains_at_least(
        &rule("bar"),
        &[
            ("name", s("bar")),
            ("kind", s("test_library")),
            ("srcs", SavedValue::List(vec![s(":bar.cc")])),
        ],
    );
}

// Java: NativeExistingRulesTest.existingRule_roundTripThroughRule
#[test]
fn existing_rule_round_trip_through_rule() {
    let (t, saved) = PackageLoadingTestCase::with_test_starlark_builtin();
    // Verify that the set of native attributes captured by native.existing_rule() are
    // round-trippable (e.g. we don't attempt to capture computed defaults, etc.), with the
    // exception of name/kind pseudo-attributes, and restricted_to/visibility which have special
    // semantics.
    t.scratch_file(
        "test/macros.bzl",
        &[
            "def lib(name, **kwargs):",
            "    native.filegroup(name=name, **kwargs)",
            "",
            "def get_round_trippable_attrs(r):",
            "    return {",
            "        k: v",
            "        for k, v in native.existing_rule(r).items()",
            "        if k not in (\"name\", \"kind\", \"restricted_to\", \"visibility\")",
            "    }",
            "",
            "def copy(name, src):",
            "    src_attrs = get_round_trippable_attrs(src)",
            "    test.save(\"src_attrs\", src_attrs)",
            "    native.filegroup(name = name, **src_attrs)",
            "    test.save(\"copy_attrs\", get_round_trippable_attrs(name))",
        ],
    );
    t.scratch_file(
        "test/BUILD",
        &[
            "load(\":macros.bzl\", \"lib\", \"copy\")",
            "lib(name = \"a\", srcs = [\"BUILD\"])",
            "copy(name = \"b\", src = \"a\")",
        ],
    );
    let _ = t.get_package_without_errors("test");
    let mut src_attrs = get_saved(&saved, "src_attrs").as_dict();
    let mut copy_attrs = get_saved(&saved, "copy_attrs").as_dict();
    // containsExactlyElementsIn: the same entries in any order.
    src_attrs.sort_by(|a, b| a.0.cmp(&b.0));
    copy_attrs.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(copy_attrs, src_attrs);
}

macro_rules! ignored {
    ($($name:ident: $reason:literal,)*) => {
        $(
            #[test]
            #[ignore = $reason]
            fn $name() {}
        )*
    };
}

ignored! {
    existing_rule_handles_select: "loads @rules_cc//cc:cc_library.bzl and sets cc_library's srcs: needs the @rules_cc repository in the scratch workspace (the harness has no external repositories)",
    existing_rule_returns_none: "loads @rules_cc//cc:cc_library.bzl: needs the @rules_cc repository in the scratch workspace (the harness has no external repositories)",
    existing_rule_round_trips_select: "asserts on values captured by the test-only bzl toplevel test.save (Java TestStarlarkBuiltin added to the rule class provider), and loads @rules_cc; the harness has neither",
    existing_rule_label_stringification: "asserts on a value captured by the test-only bzl toplevel test.save (Java TestStarlarkBuiltin added to the rule class provider), and loads @rules_cc; the harness has neither",
    existing_rule_as_dict_argument: "asserts on values captured by the test-only bzl toplevel test.save (Java TestStarlarkBuiltin added to the rule class provider), and loads @rules_cc; the harness has neither",
    existing_rule_as_dict_update_argument: "asserts on values captured by the test-only bzl toplevel test.save (Java TestStarlarkBuiltin added to the rule class provider), and loads @rules_cc; the harness has neither",
    existing_rule_unionable_with_dict: "asserts on values captured by the test-only bzl toplevel test.save (Java TestStarlarkBuiltin added to the rule class provider), and loads @rules_cc; the harness has neither",
    existing_rule_as_kwargs: "asserts on values captured by the test-only bzl toplevel test.save (Java TestStarlarkBuiltin added to the rule class provider), and loads @rules_cc; the harness has neither",
}
