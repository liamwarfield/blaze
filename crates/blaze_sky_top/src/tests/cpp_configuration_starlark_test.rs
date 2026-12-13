//! Port of `src/test/java/com/google/devtools/build/lib/rules/cpp/CppConfigurationStarlarkTest.java`
//! (C++ fragments in Starlark; a `BuildViewTestCase`).

use crate::testing::BuildViewTestCase;

/// `writeRuleReturning(path, lib, target, returns)`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppConfigurationStarlarkTest.java:137 CppConfigurationStarlarkTest.writeRuleReturning
fn write_rule_returning_in(
    t: &mut BuildViewTestCase,
    path: &str,
    lib: &str,
    target: &str,
    returns: &str,
) {
    let result = format!("    result = {returns}");
    t.scratch.file(
        &format!("{path}/{lib}"),
        &[
            "Info = provider()",
            "def _impl(ctx):",
            "  return Info(",
            &result,
            "  )",
            "foo = rule(implementation=_impl, fragments = ['cpp'])",
        ],
    );
    t.scratch.append_file(
        &format!("{path}/BUILD"),
        &[
            &format!("load(':{lib}', 'foo')"),
            &format!("foo(name='{target}')"),
        ],
    );
}

/// `writeRuleReturning(returns)`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppConfigurationStarlarkTest.java:133 CppConfigurationStarlarkTest.writeRuleReturning
fn write_rule_returning(t: &mut BuildViewTestCase, returns: &str) {
    write_rule_returning_in(t, "foo", "lib.bzl", "bar", returns);
}

/// `getResult(type)`: the `result` field of the `Info` provider of `//foo:bar`, passed to `f`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppConfigurationStarlarkTest.java:151 CppConfigurationStarlarkTest.getResult
fn get_result<R>(t: &mut BuildViewTestCase, f: impl FnOnce(starlark::values::Value) -> R) -> R {
    let target = t
        .get_configured_target("//foo:bar")
        .expect("the configured target");
    let info = t
        .get_starlark_provider_by_symbol(&target, "Info")
        .expect("the Info provider");
    let info = blaze_starlark::structs::StarlarkInfo::from_value(info.value())
        .expect("ClassCastException: StarlarkInfo");
    f(info.get_field("result").expect("result"))
}

/// `getResult(Sequence.class)` as strings.
fn get_string_sequence_result(t: &mut BuildViewTestCase) -> Vec<String> {
    get_result(t, |v| {
        let list =
            starlark::values::list::ListRef::from_value(v).expect("ClassCastException: Sequence");
        list.iter()
            .map(|e| e.unpack_str().expect("a string").to_string())
            .collect()
    })
}

/// `assertThrows(AssertionError.class, () -> getConfiguredTarget(label))`: the fail-fast
/// handler's message.
fn assert_fail_fast(t: &mut BuildViewTestCase, label: &str) -> String {
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        t.get_configured_target(label);
    }))
    .expect_err("expected an AssertionError (an error event with the fail-fast handler)");
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

/// `assertBlockedFeature(e, feature)`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppConfigurationStarlarkTest.java:98 CppConfigurationStarlarkTest.assertBlockedFeature
fn assert_blocked_feature(e: &str, feature: &str) {
    let expected = format!("cannot use private API (feature '{feature}' in CppConfiguration)");
    assert!(e.contains(&expected), "{e}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppConfigurationStarlarkTest.java:32 CppConfigurationStarlarkTest.testMinimumOsVersion
#[test]
fn test_minimum_os_version() {
    let mut t = BuildViewTestCase::new();
    t.use_configuration(&["--minimum_os_version=-wololoo"]);
    write_rule_returning(&mut t, "ctx.fragments.cpp.minimum_os_version()");

    let result = get_result(&mut t, |v| v.unpack_str().map(str::to_string));
    assert_eq!(result.as_deref(), Some("-wololoo"));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppConfigurationStarlarkTest.java:41 CppConfigurationStarlarkTest.testNullMinimumOsVersion
#[test]
fn test_null_minimum_os_version() {
    let mut t = BuildViewTestCase::new();
    write_rule_returning(&mut t, "ctx.fragments.cpp.minimum_os_version()");

    // isInstanceOf(NoneType.class)
    assert!(get_result(&mut t, |v| v.is_none()));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppConfigurationStarlarkTest.java:49 CppConfigurationStarlarkTest.testCopts
#[test]
fn test_copts() {
    let mut t = BuildViewTestCase::new();
    write_rule_returning(&mut t, "ctx.fragments.cpp.copts");
    t.use_configuration(&["--copt=-wololoo"]);

    // containsExactly("-wololoo")
    assert_eq!(get_string_sequence_result(&mut t), ["-wololoo"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppConfigurationStarlarkTest.java:59 CppConfigurationStarlarkTest.testCxxopts
#[test]
fn test_cxxopts() {
    let mut t = BuildViewTestCase::new();
    write_rule_returning(&mut t, "ctx.fragments.cpp.cxxopts");
    t.use_configuration(&["--cxxopt=-wololoo"]);

    // containsExactly("-wololoo")
    assert_eq!(get_string_sequence_result(&mut t), ["-wololoo"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppConfigurationStarlarkTest.java:69 CppConfigurationStarlarkTest.testConlyopts
#[test]
fn test_conlyopts() {
    let mut t = BuildViewTestCase::new();
    write_rule_returning(&mut t, "ctx.fragments.cpp.conlyopts");
    t.use_configuration(&["--conlyopt=-wololoo"]);

    // containsExactly("-wololoo")
    assert_eq!(get_string_sequence_result(&mut t), ["-wololoo"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppConfigurationStarlarkTest.java:79 CppConfigurationStarlarkTest.testObjcopts
#[test]
fn test_objcopts() {
    let mut t = BuildViewTestCase::new();
    write_rule_returning(&mut t, "ctx.fragments.cpp.objccopts");
    t.use_configuration(&["--objccopt=-wololoo"]);

    // containsExactly("-wololoo")
    assert_eq!(get_string_sequence_result(&mut t), ["-wololoo"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppConfigurationStarlarkTest.java:89 CppConfigurationStarlarkTest.testLinkopts
#[test]
fn test_linkopts() {
    let mut t = BuildViewTestCase::new();
    write_rule_returning(&mut t, "ctx.fragments.cpp.linkopts");
    t.use_configuration(&["--linkopt=-wololoo"]);

    // containsExactly("-wololoo")
    assert_eq!(get_string_sequence_result(&mut t), ["-wololoo"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppConfigurationStarlarkTest.java:106 CppConfigurationStarlarkTest.testExpandedApiBlocked
#[test]
fn test_expanded_api_blocked() {
    let mut t = BuildViewTestCase::new();
    write_rule_returning_in(
        &mut t,
        "foo",
        "pic.bzl",
        "pic",
        "ctx.fragments.cpp.force_pic()",
    );
    write_rule_returning_in(
        &mut t,
        "foo",
        "lcov.bzl",
        "lcov",
        "ctx.fragments.cpp.generate_llvm_lcov()",
    );
    write_rule_returning_in(
        &mut t,
        "foo",
        "fdo.bzl",
        "fdo",
        "ctx.fragments.cpp.fdo_instrument()",
    );
    write_rule_returning_in(
        &mut t,
        "foo",
        "hdr_deps.bzl",
        "hdr_deps",
        "ctx.fragments.cpp.process_headers_in_dependencies()",
    );
    write_rule_returning_in(
        &mut t,
        "foo",
        "save.bzl",
        "save",
        "ctx.fragments.cpp.save_feature_state()",
    );
    write_rule_returning_in(
        &mut t,
        "foo",
        "fission.bzl",
        "fission",
        "ctx.fragments.cpp.fission_active_for_current_compilation_mode()",
    );
    let e = assert_fail_fast(&mut t, "//foo:pic");
    assert_blocked_feature(&e, "force_pic");
    let e = assert_fail_fast(&mut t, "//foo:lcov");
    assert_blocked_feature(&e, "generate_llvm_lcov");
    let e = assert_fail_fast(&mut t, "//foo:fdo");
    assert_blocked_feature(&e, "fdo_instrument");
    let e = assert_fail_fast(&mut t, "//foo:hdr_deps");
    assert!(e.contains("cannot use private API"), "{e}");
    let e = assert_fail_fast(&mut t, "//foo:save");
    assert!(e.contains("cannot use private API"), "{e}");
    let e = assert_fail_fast(&mut t, "//foo:fission");
    assert!(e.contains("cannot use private API"), "{e}");
}
