//! Oracle cases for the views of `native.existing_rule` / `native.existing_rules` (Java's
//! `Map` views of a rule's attributes) in the interpreter's `==`, `in`, `json.encode` and
//! attribute conversion: interpreter patches 0069 and 0075 (third_party/starlark-rust/
//! PATCHES.md). The cases need a package (`native.existing_rule`), so they cannot live with
//! the plain interpreter cases of crates/starlark_conformance/tests/data/interp.
//!
//! Expected values are the oracle's (Bazel 9.3.2, `bazel query //<pkg>:all`, the DEBUG lines and
//! the ERROR line of the package). Cases q32-q34 were recorded in the run of patch 0069
//! (rules3.bzl, `m32`-`m34`); q75 for patch 0075 on 2026-12-02. Each case below is the same
//! macro called from `test/BUILD` after `genrule(name = "x", outs = ["x.txt"], cmd = "true",
//! tags = ["a"])`.

use crate::tests::package_loading_test_case::PackageLoadingTestCase;

/// Loads package `test` with the genrule `x` and the macro `m` of `inc.bzl` (whose body is
/// `body`) called on it.
fn load_case(body: &[&str]) -> crate::tests::package_loading_test_case::LoadedPackage {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "test/BUILD",
        &[
            "load(\":inc.bzl\", \"m\")",
            "genrule(name = \"x\", outs = [\"x.txt\"], cmd = \"true\", tags = [\"a\"])",
            "m(\"x\")",
        ],
    );
    let mut lines = vec!["def m(name):"];
    lines.extend_from_slice(body);
    t.scratch_file("test/inc.bzl", &lines);
    t.get_package("test")
}

// q32 (patch 0069, review P1-1): `dict == view` compares entries (Java `Dict.equals` with a
// `Map`); `view == dict` is false (the view's own equals).
#[test]
fn q32_dict_equals_existing_rule_view() {
    let pkg = load_case(&[
        "    r = native.existing_rule(name)",
        "    d = dict(r)",
        "    print(\"R32\", dict(r) == r, r == dict(r), dict(r) != r, [d] == [r], (d,) == (r,), {\"name\": name} == r,",
        "          d == native.existing_rule(name), r == r)",
    ]);
    assert_eq!(
        pkg.debug_events(),
        vec!["R32 True False False True True False True True"]
    );
}

/// `json.encode(native.existing_rule("x"))` on the oracle.
const X_JSON: &str = r#"{"aspect_hints":[],"cmd":"true","cmd_bash":"","cmd_bat":"","cmd_ps":"","compatible_with":[],"distribs":[],"exec_compatible_with":[],"exec_group_compatible_with":{},"exec_properties":{},"executable":false,"features":[],"generator_function":"","generator_location":"","generator_name":"","heuristic_label_expansion":false,"kind":"genrule","local":false,"message":"","name":"x","output_licenses":[],"output_to_bindir":false,"outs":[":x.txt"],"restricted_to":[],"srcs":[],"stamp":0,"tags":["a"],"target_compatible_with":[],"toolchains":[],"tools":[],"transitive_configs":[],"visibility":[]}"#;

/// `json.encode_indent({"k": r}, indent = "  ")` on the oracle.
const X_INDENTED: &str = r#"{
  "k": {
    "aspect_hints": [],
    "cmd": "true",
    "cmd_bash": "",
    "cmd_bat": "",
    "cmd_ps": "",
    "compatible_with": [],
    "distribs": [],
    "exec_compatible_with": [],
    "exec_group_compatible_with": {},
    "exec_properties": {},
    "executable": false,
    "features": [],
    "generator_function": "",
    "generator_location": "",
    "generator_name": "",
    "heuristic_label_expansion": false,
    "kind": "genrule",
    "local": false,
    "message": "",
    "name": "x",
    "output_licenses": [],
    "output_to_bindir": false,
    "outs": [
      ":x.txt"
    ],
    "restricted_to": [],
    "srcs": [],
    "stamp": 0,
    "tags": [
      "a"
    ],
    "target_compatible_with": [],
    "toolchains": [],
    "tools": [],
    "transitive_configs": [],
    "visibility": []
  }
}"#;

// q33 (patch 0069, review P1-2): `json.encode` of a view, nested in a list and a struct, of
// `existing_rules()`, and `json.encode_indent`.
#[test]
fn q33_json_encode_existing_rule_view() {
    let pkg = load_case(&[
        "    r = native.existing_rule(name)",
        "    print(\"R33\", json.encode(r))",
        "    print(\"R33b\", json.encode([r, struct(v = r)]))",
        "    print(\"R33c\", json.encode_indent({\"k\": r}, indent = \"  \"))",
        "    print(\"R33d\", json.encode(native.existing_rules()))",
    ]);
    assert_eq!(
        pkg.debug_events(),
        vec![
            format!("R33 {X_JSON}"),
            format!("R33b [{X_JSON},{{\"v\":{X_JSON}}}]"),
            format!("R33c {X_INDENTED}"),
            format!("R33d {{\"x\":{X_JSON}}}"),
        ]
    );
}

// q34 (patch 0069, review P1-3): a view as an attribute value: a list attribute takes its keys;
// a dict attribute converts its entries (and fails on the first value that is not a string).
#[test]
fn q34_existing_rule_view_as_attribute_value() {
    let pkg = load_case(&[
        "    r = native.existing_rule(name)",
        "    native.genrule(name = \"y\", outs = [\"y.txt\"], cmd = \"true\", tags = r)",
        "    print(\"R34\", native.existing_rule(\"y\")[\"tags\"])",
        "    native.genrule(name = \"z\", outs = [\"z.txt\"], cmd = \"true\", exec_properties = r)",
    ]);
    assert_eq!(
        pkg.debug_events(),
        vec![
            "R34 (\"aspect_hints\", \"cmd\", \"cmd_bash\", \"cmd_bat\", \"cmd_ps\", \"compatible_with\", \"distribs\", \"exec_compatible_with\", \"exec_group_compatible_with\", \"exec_properties\", \"executable\", \"features\", \"generator_function\", \"generator_location\", \"generator_name\", \"heuristic_label_expansion\", \"kind\", \"local\", \"message\", \"name\", \"output_licenses\", \"output_to_bindir\", \"outs\", \"restricted_to\", \"srcs\", \"stamp\", \"tags\", \"target_compatible_with\", \"toolchains\", \"tools\", \"transitive_configs\", \"visibility\")"
        ]
    );
    assert!(pkg.package.contains_errors());
    assert_eq!(
        pkg.error_events(),
        vec![
            "//test:z: expected value of type 'string' for dict value element, but got () (tuple)"
        ]
    );
}

// q75 (patch 0075, review R2-1): `x in list` / `x in tuple` compare `x.equals(elem)`, the left
// operand first: Java's `Sequence.containsKey` is `List.contains(key)`, whose `indexOf` calls
// `key.equals(element)` (net/starlark/java/eval/Sequence.java:57).
#[test]
fn q75_in_compares_left_operand_first() {
    let pkg = load_case(&[
        "    r = native.existing_rule(name)",
        "    d = dict(r)",
        "    print(r in [d], d in [r], r in (d,), d in (r,))",
    ]);
    assert_eq!(pkg.debug_events(), vec!["False True False True"]);
}
