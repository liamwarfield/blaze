//! The members of `native` in a .bzl file loaded by a BUILD file.
//!
//! Java builds `native` from three sources, in this order
//! (BazelStarlarkEnvironment.createUninjectedBuildBzlNativeBindings, BazelStarlarkEnvironment.java:252):
//! the fixed BUILD toplevels shared with `native` (StarlarkNativeModule's methods), the rule
//! functions, and the registered BUILD toplevels (ConfiguredRuleClassProvider's
//! addBuildFileToplevel calls, `package` among them: BazelRuleClassProvider.java:242 BAZEL_SETUP);
//! builtins injection then replaces the rule names that `@_builtins` exports.
//!
//! No Java test lists the whole set at the pin. The expectation is the oracle's (Bazel 9.3.2,
//! 2026-12-13): `bazel query //pkg:all` in a workspace with an empty MODULE.bazel, where
//! `pkg/BUILD` is `load(":defs.bzl", "show")` and `show()`, and `pkg/defs.bzl` prints
//! `"NATIVE=" + ",".join(sorted(dir(native)))`; the DEBUG line is recorded as
//! `~/.cache/blaze/work/query-6/np/oracle-native.txt` (58 names).

use crate::testing::BuildViewTestCase;

/// `sorted(dir(native))` on the oracle.
const ORACLE_NATIVE: &[&str] = &[
    "action_listener",
    "alias",
    "cc_binary",
    "cc_import",
    "cc_libc_top_alias",
    "cc_library",
    "cc_shared_library",
    "cc_static_library",
    "cc_test",
    "cc_toolchain",
    "cc_toolchain_alias",
    "cc_toolchain_suite",
    "config_feature_flag",
    "config_setting",
    "constraint_setting",
    "constraint_value",
    "environment",
    "existing_rule",
    "existing_rules",
    "exports_files",
    "extra_action",
    "fdo_prefetch_hints",
    "fdo_profile",
    "filegroup",
    "genquery",
    "genrule",
    "glob",
    "java_binary",
    "java_import",
    "java_library",
    "java_package_configuration",
    "java_plugin",
    "java_plugins_flag_alias",
    "java_runtime",
    "java_test",
    "java_toolchain",
    "label_flag",
    "label_setting",
    "legacy_globals",
    "memprof_profile",
    "module_name",
    "module_version",
    "objc_import",
    "objc_library",
    "package",
    "package_default_visibility",
    "package_group",
    "package_name",
    "package_relative_label",
    "platform",
    "propeller_optimize",
    "repo_name",
    "repository_name",
    "starlark_doc_extract",
    "subpackages",
    "test_suite",
    "toolchain",
    "toolchain_type",
];

#[test]
fn native_module_members_match_oracle() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/defs.bzl",
        &[
            "def show():",
            "    print(\"NATIVE=\" + \",\".join(sorted(dir(native))))",
        ],
    );
    t.scratch
        .file("pkg/BUILD", &["load(\":defs.bzl\", \"show\")", "show()"]);
    t.get_target("//pkg:BUILD").expect("package pkg loads");
    let event = t.assert_contains_event_matching("NATIVE=", |s| s.contains("NATIVE="));
    let message = event.get_message();
    let names: Vec<&str> = message
        .split_once("NATIVE=")
        .expect("NATIVE= prefix")
        .1
        .split(',')
        .collect();
    let only_blaze: Vec<&&str> = names
        .iter()
        .filter(|n| !ORACLE_NATIVE.contains(n))
        .collect();
    let only_oracle: Vec<&&str> = ORACLE_NATIVE
        .iter()
        .filter(|n| !names.contains(n))
        .collect();
    assert_eq!(
        names, ORACLE_NATIVE,
        "only on Blaze: {only_blaze:?}; only on the oracle: {only_oracle:?}"
    );
}

/// A registered BUILD toplevel and a fixed BUILD toplevel shared with `native` are each one
/// function value, reached as a BUILD global or as a member of `native`: Java builds both from
/// the same entries (BazelStarlarkEnvironment.java:252 and :297), so `glob == native.glob`
/// (BuiltinFunction has no equals of its own, so this is identity). The oracle (Bazel 9.3.2,
/// 2026-12-13, `bazel query //pkg2:all`) prints `SAME=True,True` for the case below.
#[test]
fn build_globals_and_native_members_are_one_function() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg2/defs.bzl",
        &[
            "def show(g, p):",
            "    print(\"SAME=%s,%s\" % (g == native.glob, p == native.package))",
        ],
    );
    t.scratch.file(
        "pkg2/BUILD",
        &["load(\":defs.bzl\", \"show\")", "show(glob, package)"],
    );
    t.get_target("//pkg2:BUILD").expect("package pkg2 loads");
    t.assert_contains_event("SAME=True,True");
}

/// The callable-type keys (patch 0100's `java_builtin_key`, looked up in
/// crates/blaze_starlark/src/java_callable_types.tsv by BuiltinFunction.getStarlarkType) of
/// `glob` and `package`, as BUILD globals and as members of `native`: `glob` is a method of
/// StarlarkNativeModule (`@StarlarkBuiltin(name = "native")`, added by
/// `Starlark.addMethods(bindings, new StarlarkNativeModule())`, StarlarkNativeModule.java:86),
/// registered under patch 0101's `java_receiver("native", ...)`; `package` is
/// `Starlark.addMethods(symbols, PackageCallable.INSTANCE)` (BazelRuleClassProvider.java:242),
/// registered without a receiver, so it keys as a global function (receiver "" in the table).
#[test]
fn native_functions_key_by_their_java_receiver() {
    let rule_class_provider = blaze_packages::native_rules::RuleClassProvider::create_bazel();
    let env = blaze_rules::bazel_environment::bazel_starlark_environment_with(
        &rule_class_provider,
        &blaze_repo_rules::registration::add_repository_module_toplevels,
    );
    let build = env.get_uninjected_build_env();
    let native = &env.get_uninjected_build_bzl_env()["native"].value;
    starlark::environment::Module::with_temp_heap(|module| {
        let heap = module.heap();
        for (name, receiver) in [("glob", Some("native")), ("package", None)] {
            let global = blaze_starlark::eval::frozen_into(&module, &build[name].value);
            let member = blaze_starlark::eval::frozen_into(&module, native)
                .get_attr(name, heap)
                .unwrap()
                .unwrap_or_else(|| panic!("native.{name}"));
            assert!(global.ptr_eq(member), "{name}: one value");
            let key = Some((receiver.map(str::to_owned), name.to_owned()));
            assert_eq!(
                starlark::values::function::java_builtin_key(global),
                key,
                "{name}"
            );
            assert_eq!(
                starlark::values::function::java_builtin_key(member),
                key,
                "native.{name}"
            );
        }
    });
}
