//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java`
//! (a `BuildViewTestCase`): Starlark builtins injection, through `StarlarkBuiltinsFunction`,
//! `BzlLoadFunction` and package loading.
//!
//! The three native rules that read or call `exported_to_java` symbols (`SANDWICH_RULE`,
//! `SANDWICH_LOGIC_RULE`, `SANDWICH_CTX_RULE`) and their five tests are dead at the pin (see the
//! comment in their place below).
//! The inlining subclass (`BuiltinsInjectionTestWithInlining`) does not apply: bzl inlining has
//! no caller in Bazel's product (docs/not-ported.md).
//! The three `builtinsCanSeeFlags_*` tests are ported in
//! `blaze_packages::builtins::builtins_internal_module`.

use blaze_packages::builtins::EnvEntry;
use blaze_packages::builtins::env::{Guard, freeze_value};
use blaze_sky_top::testing::BuildViewTestCase;
use blaze_sky_top::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, MockRule, TestRuleClassProvider,
};
use indexmap::IndexMap;

/// A simple dummy rule that doesn't do anything.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:70 BuiltinsInjectionTest.OVERRIDABLE_RULE
fn overridable_rule() -> MockRule {
    MockRule::new(|| MockRule::define("overridable_rule", Vec::new()))
}

fn string_value(s: &'static str) -> starlark::values::OwnedFrozenValue {
    freeze_value(move |m| m.heap().alloc(s))
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:216 BuiltinsInjectionTest.createRuleClassProvider
fn create_rule_class_provider() -> blaze_sky_top::rule_class_providers::RuleClassProviders {
    // A bare-bones provider: nothing here may depend on production builtins code, since
    // --experimental_builtins_bzl_path is overwritten.
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    TestRuleClassProvider::add_minimal_rules(&mut builder);
    // Mock symbols to override.
    builder
        .add_rule_definition(overridable_rule())
        .add_bzl_toplevel(
            "overridable_symbol",
            EnvEntry::plain(string_value("original_value")),
        )
        .add_bzl_toplevel(
            "flag_guarded_symbol",
            // The same flag that guards the production _builtins_dummy symbol.
            EnvEntry::guarded(
                string_value("original_value"),
                Guard::WhenExperimentalFlagIsTrue {
                    flag: "experimental_builtins_dummy",
                    get: |s| s.experimental_builtins_dummy,
                },
            ),
        )
        .add_starlark_builtins_internal(
            "internal_symbol",
            EnvEntry::plain(string_value("internal_value")),
        );
    builder.build()
}

/// The test case with the class's overrides of `getDefaultsForConfiguration`, `getAnalysisMock`,
/// `initializeMockClient`, `createRuleClassProvider` and `getDefaultBuildLanguageOptions`, then
/// its `@Before`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:240 BuiltinsInjectionTest.setUp
fn new_test() -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:191 BuiltinsInjectionTest.initializeMockClient
    // (analysisMock.setupMockClient ran in BuildViewTestCase::new.) A trivial platform:
    t.mock_tools_config.create(
        "minimal_buildenv/platforms/BUILD",
        &["platform(name = 'default')"],
    );
    // The no-op exec transition:
    t.scratch.overwrite_file("pkg2/BUILD", &[""]);
    t.scratch.file(
        "pkg2/dummy_exec_platforms.bzl",
        &[
            "# Since this isn't in builtins, use `transition`, not `exec_transition`",
            "# This is fine, since this is a no-op and doesn't use any of the features that exec",
            "# transitions are allowed to use.",
            "noop_exec_transition = transition(",
            "    implementation = lambda settings, attr: {",
            "        '//command_line_option:is exec configuration': True,",
            "    },",
            "    inputs = [],",
            "    outputs = ['//command_line_option:is exec configuration'],",
            ")",
        ],
    );

    // The harness creates the configuration at once, at each of the calls below that makes a
    // new executor (Java: once, when the executor is built after initializeMockClient). So
    // the files come first; then the options that name them (without them the empty
    // builtin modules leave the default host platform `@platforms//host` unresolved); then
    // the builtin modules (the default ones are local path overrides, whose
    // `local_repository` the minimal provider's environment cannot define); then the
    // provider.
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:245 BuiltinsInjectionTest.getDefaultBuildLanguageOptions
    // The configuration loads the exec transition from a .bzl file; without an empty builtins
    // path, BzlLoadFunction would try to resolve the builtins path and exports.bzl, which fails.
    let mut defaults = t.get_default_build_language_options();
    defaults.push("--experimental_builtins_bzl_path=".to_owned());
    let defaults: Vec<&str> = defaults.iter().map(String::as_str).collect();
    t.set_default_build_language_options(&defaults);

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:167 BuiltinsInjectionTest.getDefaultsForConfiguration
    // Not BuildViewTestCase's extra options, which the minimal provider lacks; a trivial host
    // platform, and a no-op in place of the standard exec transition (which is in builtins).
    t.set_defaults_for_configuration(&[
        "--host_platform=//minimal_buildenv/platforms:default",
        "--platforms=//minimal_buildenv/platforms:default",
        "--experimental_exec_config=//pkg2:dummy_exec_platforms.bzl%noop_exec_transition",
    ]);

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:180 BuiltinsInjectionTest.getAnalysisMock
    t.set_builtin_modules(|_| IndexMap::new());

    t.use_rule_class_provider(create_rule_class_provider());

    set_build_language_options_with_builtins_staging(&mut t, &[]);
    t
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:258 BuiltinsInjectionTest.setBuildLanguageOptionsWithBuiltinsStaging
fn set_build_language_options_with_builtins_staging(t: &mut BuildViewTestCase, options: &[&str]) {
    let mut new_options = vec!["--experimental_builtins_bzl_path=tools/builtins_staging"];
    new_options.extend_from_slice(options);
    t.set_build_language_options(&new_options);
}

/// Writes an exports.bzl file with the given content, in the builtins location.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:270 BuiltinsInjectionTest.writeExportsBzl
fn write_exports_bzl(t: &mut BuildViewTestCase, lines: &[&str]) {
    t.scratch
        .overwrite_file("tools/builtins_staging/exports.bzl", lines);
    // Builtins have changed: the cache must be reset to re-load them.
    t.invalidate_packages_also_configs(/* also_configs= */ false);
}

/// Writes a pkg/dummy.bzl file with the given content, for use with [`write_pkg_build`]. The bzl
/// prints a marker phrase when it finishes evaluating, and has a dummy symbol for the BUILD file
/// to load.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:283 BuiltinsInjectionTest.writePkgBzl
fn write_pkg_bzl(t: &mut BuildViewTestCase, lines: &[&str]) {
    let mut modified_lines = lines.to_vec();
    modified_lines.push("dummy_symbol = None");
    modified_lines.push("print('dummy.bzl evaluation completed')");
    t.scratch.overwrite_file("pkg/dummy.bzl", &modified_lines);
}

/// Writes a pkg/BUILD file with the given content, for use with [`write_pkg_bzl`]. The BUILD
/// file loads dummy.bzl.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:297 BuiltinsInjectionTest.writePkgBuild
fn write_pkg_build(t: &mut BuildViewTestCase, lines: &[&str]) {
    let mut modified_lines = lines.to_vec();
    modified_lines.insert(0, "load(':dummy.bzl', 'dummy_symbol')");
    t.scratch.overwrite_file("pkg/BUILD", &modified_lines);
}

/// Builds `//pkg` and asserts success, including that the marker print() event occurs.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:304 BuiltinsInjectionTest.buildAndAssertSuccess
fn build_and_assert_success(t: &mut BuildViewTestCase) {
    let result = t.get_configured_target("//pkg:BUILD");
    t.assert_contains_event("dummy.bzl evaluation completed");
    assert!(result.is_some(), "FAILED: //pkg:BUILD is null");
}

/// Builds `//pkg:BUILD` and asserts on the absence of the marker print() event.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:313 BuiltinsInjectionTest.buildAndAssertFailure
fn build_and_assert_failure(t: &mut BuildViewTestCase) {
    t.remove_fail_fast_handler();
    let result = t.get_configured_target("//pkg:BUILD");
    t.assert_does_not_contain_event("dummy.bzl evaluation completed");
    assert!(result.is_none(), "Loading of //pkg succeeded unexpectedly");
}

/// `assertThat(ev.getMessage()).contains(part)`.
fn assert_message_contains(t: &BuildViewTestCase, event: &str, part: &str) {
    let ev = t.assert_contains_event(event);
    let message = ev.get_message();
    assert!(
        message.contains(part),
        "FAILED: {message:?} does not contain {part:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:321 BuiltinsInjectionTest.basicFunctionality
#[test]
fn basic_functionality() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "exported_toplevels = {'overridable_symbol': 'new_value'}",
            "exported_rules = {'overridable_rule': 'new_rule'}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(
        &mut t,
        &["print('In BUILD: overridable_rule :: %s' % overridable_rule)"],
    );
    write_pkg_bzl(
        &mut t,
        &[
            "print('In bzl: overridable_symbol :: %s' % overridable_symbol)",
            "print('In bzl: overridable_rule :: %s' % native.overridable_rule)",
        ],
    );

    build_and_assert_success(&mut t);
    t.assert_contains_event("In bzl: overridable_symbol :: new_value");
    t.assert_contains_event("In bzl: overridable_rule :: new_rule");
    t.assert_contains_event("In BUILD: overridable_rule :: new_rule");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:338 BuiltinsInjectionTest.injectedBzlToplevelsAreNotVisibleToBuild
#[test]
fn injected_bzl_toplevels_are_not_visible_to_build() {
    let mut t = new_test();
    // The bzl toplevel symbols aren't toplevels for BUILD files; injecting them must not change
    // that.
    write_exports_bzl(
        &mut t,
        &[
            "exported_toplevels = {'overridable_symbol': 'new_value'}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &["overridable_symbol"]);
    write_pkg_bzl(&mut t, &[]);

    build_and_assert_failure(&mut t);
    t.assert_contains_event("name 'overridable_symbol' is not defined");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:353 BuiltinsInjectionTest.builtinsCanLoadFromBuiltins
#[test]
fn builtins_can_load_from_builtins() {
    let mut t = new_test();
    // Files loaded with different kinds of label syntax; each reads `_builtins` to show it is
    // loaded as a builtins bzl.
    t.scratch.file(
        "tools/builtins_staging/absolute.bzl",
        &["_builtins", "a = \"A\""],
    );
    t.scratch.file(
        "tools/builtins_staging/repo_relative.bzl",
        &["_builtins", "b = \"B\""],
    );
    t.scratch.file(
        "tools/builtins_staging/subdir/pkg_relative1.bzl",
        &[
            "# Do a relative load within a load, to show it's relative to the (pseudo) package, i.e. the",
            "# root, and not relative to the file. That is, we specify 'subdir/pkg_relative2.bzl', not",
            "# just 'pkg_relative2.bzl'.",
            "load(\"subdir/pkg_relative2.bzl\", \"c2\")",
            "",
            "_builtins",
            "c = c2",
        ],
    );
    t.scratch.file(
        "tools/builtins_staging/subdir/pkg_relative2.bzl",
        &["_builtins", "c2 = \"C\""],
    );

    // A file in the main repo whose package path coincides with a file in the builtins
    // pseudo-repo, to show that the right one is taken.
    t.scratch.file("BUILD", &[]);
    t.scratch.file("repo_relative.bzl", &[]);

    write_exports_bzl(
        &mut t,
        &[
            "load('@_builtins//:absolute.bzl', 'a')",
            // The default repo is @_builtins, not the main repo.
            "load('//:repo_relative.bzl', 'b')",
            // Relative to the (pseudo) package, which is the repo root.
            "load('subdir/pkg_relative1.bzl', 'c')",
            "exported_toplevels = {'overridable_symbol': a + b + c}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(
        &mut t,
        &["print('overridable_symbol :: %s' % overridable_symbol)"],
    );

    build_and_assert_success(&mut t);
    t.assert_contains_event("overridable_symbol :: ABC");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:406 BuiltinsInjectionTest.otherBzlsCannotLoadFromBuiltins_apparent
#[test]
fn other_bzls_cannot_load_from_builtins_apparent() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "exported_toplevels = {}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(
        &mut t,
        &["load('@_builtins//:exports.bzl', 'exported_toplevels')"],
    );

    build_and_assert_failure(&mut t);
    t.assert_contains_event("No repository visible as '@_builtins' from");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:419 BuiltinsInjectionTest.otherBzlsCannotLoadFromBuiltins_canonical
#[test]
fn other_bzls_cannot_load_from_builtins_canonical() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "exported_toplevels = {}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(
        &mut t,
        &["load('@@_builtins//:exports.bzl', 'exported_toplevels')"],
    );

    build_and_assert_failure(&mut t);
    t.assert_contains_event("The repository '@@_builtins' could not be resolved");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:432 BuiltinsInjectionTest.builtinsCannotLoadFromNonBuiltins
#[test]
fn builtins_cannot_load_from_non_builtins() {
    let mut t = new_test();
    t.scratch.file("BUILD", &[]);
    t.scratch.file(
        "a_user_written.bzl",
        &["toplevels = {'overridable_symbol': 'new_value'}"],
    );
    write_exports_bzl(
        &mut t,
        &[
            // @// names the main repo; otherwise the load would be relative to the @_builtins
            // pseudo-repo.
            "load('@//:a_user_written.bzl', 'toplevels')",
            "exported_toplevels = toplevels",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(&mut t, &[]);

    build_and_assert_failure(&mut t);
    t.assert_contains_event(
        "in load statement: .bzl files in @_builtins cannot load from outside of @_builtins",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:453 BuiltinsInjectionTest.builtinsCannotLoadWithMisplacedColon
#[test]
fn builtins_cannot_load_with_misplaced_colon() {
    let mut t = new_test();
    t.scratch.file(
        "tools/builtins_staging/subdir/helper.bzl",
        &["toplevels = {'overridable_symbol': 'new_value'}"],
    );
    write_exports_bzl(
        &mut t,
        &[
            // Should have been loaded as //:subdir/helper.bzl.
            "load('//subdir:helper.bzl', 'toplevels')",
            "exported_toplevels = toplevels",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(&mut t, &[]);

    build_and_assert_failure(&mut t);
    t.assert_contains_event("@_builtins cannot have subpackages");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:470 BuiltinsInjectionTest.errorInEvaluatingBuiltinsTransitiveDependency
#[test]
fn error_in_evaluating_builtins_transitive_dependency() {
    let mut t = new_test();
    // A deep Starlark error in the @_builtins pseudo-repo itself: the stack trace must be
    // informative for errors in dependencies of exports.bzl.
    t.scratch.file(
        "tools/builtins_staging/helper.bzl",
        &["toplevels = {'overridable_symbol': 1//0}  # <-- dynamic error"],
    );
    write_exports_bzl(
        &mut t,
        &[
            "load('@_builtins//:helper.bzl', 'toplevels')",
            "exported_toplevels = toplevels",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(&mut t, &[]);

    build_and_assert_failure(&mut t);
    t.assert_contains_event(&t.ws(
        "File \"/workspace/tools/builtins_staging/helper.bzl\", line 1, column 37, in <toplevel>",
    ));
    t.assert_contains_event("Error: integer division by zero");

    // Only the parts of the message before and after the module name: the module named depends
    // on whether the test environment has a prelude file.
    assert_message_contains(
        &t,
        "Internal error while loading Starlark builtins",
        &t.ws("Failed to load builtins sources: \
             at /workspace/tools/builtins_staging/exports.bzl:1:6: \
             initialization of module 'helper.bzl' (internal) failed"),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:502 BuiltinsInjectionTest.errorInProcessingExports
#[test]
fn error_in_processing_exports() {
    let mut t = new_test();
    // An error in the symbols exported by exports.bzl, with no Starlark error in the builtins
    // files themselves.
    write_exports_bzl(
        &mut t,
        &[
            "exported_toplevels = None", // should be dict
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(&mut t, &[]);

    build_and_assert_failure(&mut t);

    assert_message_contains(
        &t,
        "Internal error while loading Starlark builtins",
        "Failed to apply declared builtins: \
         got NoneType for 'exported_toplevels dict', want dict",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:525 BuiltinsInjectionTest.injectionDisabledByFlag
#[test]
fn injection_disabled_by_flag() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "exported_toplevels = {'overridable_symbol': 'new_value'}",
            "exported_rules = {'overridable_rule': 'new_rule'}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(
        &mut t,
        &["print('In BUILD: overridable_rule :: %s' % overridable_rule)"],
    );
    write_pkg_bzl(
        &mut t,
        &[
            "print('In bzl: overridable_symbol :: %s' % overridable_symbol)",
            "print('In bzl: overridable_rule :: %s' % native.overridable_rule)",
        ],
    );
    t.set_build_language_options(&["--experimental_builtins_bzl_path="]);

    build_and_assert_success(&mut t);
    t.assert_contains_event("In bzl: overridable_symbol :: original_value");
    t.assert_contains_event("In bzl: overridable_rule :: <built-in rule overridable_rule>");
    t.assert_contains_event("In BUILD: overridable_rule :: <built-in rule overridable_rule>");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:544 BuiltinsInjectionTest.exportsBzlMayBeInErrorWhenInjectionIsDisabled
#[test]
fn exports_bzl_may_be_in_error_when_injection_is_disabled() {
    let mut t = new_test();
    write_exports_bzl(&mut t, &["PARSE ERROR"]);
    write_pkg_build(
        &mut t,
        &["print('In BUILD: overridable_rule :: %s' % overridable_rule)"],
    );
    write_pkg_bzl(
        &mut t,
        &[
            "print('In bzl: overridable_symbol :: %s' % overridable_symbol)",
            "print('In bzl: overridable_rule :: %s' % native.overridable_rule)",
        ],
    );
    t.set_build_language_options(&["--experimental_builtins_bzl_path="]);

    build_and_assert_success(&mut t);
    t.assert_contains_event("In bzl: overridable_symbol :: original_value");
    t.assert_contains_event("In bzl: overridable_rule :: <built-in rule overridable_rule>");
    t.assert_contains_event("In BUILD: overridable_rule :: <built-in rule overridable_rule>");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:560 BuiltinsInjectionTest.builtinsCanSeeOriginalNativeToplevels
#[test]
fn builtins_can_see_original_native_toplevels() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "print('In builtins: overridable_symbol :: %s' % _builtins.toplevel.overridable_symbol)",
            "exported_toplevels = {'overridable_symbol': 'new_value'}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(
        &mut t,
        &["print('In bzl: overridable_symbol :: %s' % overridable_symbol)"],
    );

    build_and_assert_success(&mut t);
    t.assert_contains_event("In builtins: overridable_symbol :: original_value");
    t.assert_contains_event("In bzl: overridable_symbol :: new_value");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:575 BuiltinsInjectionTest.builtinsCanSeeOriginalNativeRules
#[test]
fn builtins_can_see_original_native_rules() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "print('In builtins: overridable_rule :: %s' % _builtins.native.overridable_rule)",
            "exported_toplevels = {}",
            "exported_rules = {'overridable_rule': 'new_rule'}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(
        &mut t,
        &["print('In bzl: overridable_rule :: %s' % native.overridable_rule)"],
    );

    build_and_assert_success(&mut t);
    t.assert_contains_event("In builtins: overridable_rule :: <built-in rule overridable_rule>");
    t.assert_contains_event("In bzl: overridable_rule :: new_rule");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:590 BuiltinsInjectionTest.builtinsCanSeeBuiltinsInternalSymbol
#[test]
fn builtins_can_see_builtins_internal_symbol() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "print('internal_symbol :: %s' % _builtins.internal.internal_symbol)",
            "exported_toplevels = {}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(&mut t, &[]);

    build_and_assert_success(&mut t);
    t.assert_contains_event("internal_symbol :: internal_value");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:604 BuiltinsInjectionTest.otherBzlsCannotSeeBuiltinsInternalSymbol
#[test]
fn other_bzls_cannot_see_builtins_internal_symbol() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "exported_toplevels = {}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(&mut t, &["internal_symbol"]);

    build_and_assert_failure(&mut t);
    t.assert_contains_event("name 'internal_symbol' is not defined");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:667 BuiltinsInjectionTest.flagGuardedSymbol_canExportEvenWhenDisabled
#[test]
fn flag_guarded_symbol_can_export_even_when_disabled() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "exported_toplevels = {'flag_guarded_symbol': 'overridden value'}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(&mut t, &[]);

    // --experimental_builtins_dummy is false by default.
    build_and_assert_success(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:680 BuiltinsInjectionTest.flagGuardedSymbol_cannotUseWhenDisabledEvenIfInjected
#[test]
fn flag_guarded_symbol_cannot_use_when_disabled_even_if_injected() {
    let mut t = new_test();
    // Flag guarding applies at name resolution, before builtins injection.
    write_exports_bzl(
        &mut t,
        &[
            "exported_toplevels = {'flag_guarded_symbol': 'overridden value'}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(
        &mut t,
        &["print('flag_guarded_symbol :: %s' % flag_guarded_symbol)"],
    );

    build_and_assert_failure(&mut t);
    t.assert_contains_event("flag_guarded_symbol is experimental");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:695 BuiltinsInjectionTest.flagGuardedSymbol_injectedValueIsSeenWhenFlagIsEnabled
#[test]
fn flag_guarded_symbol_injected_value_is_seen_when_flag_is_enabled() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "exported_toplevels = {'flag_guarded_symbol': 'overridden value'}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(
        &mut t,
        &["print('flag_guarded_symbol :: %s' % flag_guarded_symbol)"],
    );

    set_build_language_options_with_builtins_staging(
        &mut t,
        &["--experimental_builtins_dummy=true"],
    );
    build_and_assert_success(&mut t);
    t.assert_contains_event("flag_guarded_symbol :: overridden value");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:709 BuiltinsInjectionTest.flagGuardedSymbol_unconditionallyAccessibleToBuiltins
#[test]
fn flag_guarded_symbol_unconditionally_accessible_to_builtins() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "print('flag_guarded_symbol :: %s' % _builtins.toplevel.flag_guarded_symbol)",
            "exported_toplevels = {}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(&mut t, &[]);

    build_and_assert_success(&mut t);
    t.assert_contains_event("flag_guarded_symbol :: original_value");
}

// Not ported, dead at the pin (docs/not-ported.md, paragraph "Added on 2026-12-23, 06:52"):
// BuiltinsInjectionTest.nativeRulesCanUseSymbolsFromBuiltins (:723),
// BuiltinsInjectionTest.nativeRuleFailsToFindUnknownBuiltin (:737),
// BuiltinsInjectionTest.nativeRulesCanCallFunctionsDefinedInBuiltins (:754),
// BuiltinsInjectionTest.nativeRulesCanPassCtxToBuiltinsDefinedHelpers (:777) and
// BuiltinsInjectionTest.nativeRulesCanDisplayUsefulStarlarkStackTrace (:796), with the native rules
// SANDWICH_RULE, SANDWICH_LOGIC_RULE and SANDWICH_CTX_RULE (:78, :101, :136). They test
// RuleContext.getStarlarkDefinedBuiltin and RuleContext.callStarlarkOrThrowRuleError, which have
// no caller under src/main or src/tools at the pin.

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:820 BuiltinsInjectionTest.perSymbolInjectionOverride
#[test]
fn per_symbol_injection_override() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "exported_toplevels = {'-overridable_symbol': 'new_value'}",
            "exported_rules = {'-overridable_rule': 'new_rule'}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(
        &mut t,
        &["print('In BUILD: overridable_rule :: %s' % overridable_rule)"],
    );
    write_pkg_bzl(
        &mut t,
        &[
            "print('In bzl: overridable_symbol :: %s' % overridable_symbol)",
            "print('In bzl: overridable_rule :: %s' % native.overridable_rule)",
        ],
    );

    set_build_language_options_with_builtins_staging(
        &mut t,
        &["--experimental_builtins_injection_override=+overridable_symbol,+overridable_rule"],
    );
    build_and_assert_success(&mut t);
    t.assert_contains_event("In bzl: overridable_symbol :: new_value");
    t.assert_contains_event("In bzl: overridable_rule :: new_rule");
    t.assert_contains_event("In BUILD: overridable_rule :: new_rule");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:839 BuiltinsInjectionTest.perSymbolInjectionOverride_lastOccurrenceWins
#[test]
fn per_symbol_injection_override_last_occurrence_wins() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "exported_toplevels = {'-overridable_symbol': 'new_value'}",
            "exported_rules = {'-overridable_rule': 'new_rule'}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(
        &mut t,
        &[
            "print('In bzl: overridable_symbol :: %s' % overridable_symbol)",
            "print('In bzl: overridable_rule :: %s' % native.overridable_rule)",
        ],
    );

    // The last use of a name decides between +name and -name; the flag also accumulates, so a
    // second list does not clear the first.
    set_build_language_options_with_builtins_staging(
        &mut t,
        &[
            "--experimental_builtins_injection_override=\
             +overridable_rule,+overridable_symbol,-overridable_symbol",
            "--experimental_builtins_injection_override=+overridable_symbol",
        ],
    );
    build_and_assert_success(&mut t);
    t.assert_contains_event("In bzl: overridable_symbol :: new_value");
    t.assert_contains_event("In bzl: overridable_rule :: new_rule");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:861 BuiltinsInjectionTest.perSymbolInjectionOverride_invalidOverrideItem
#[test]
fn per_symbol_injection_override_invalid_override_item() {
    let mut t = new_test();
    write_exports_bzl(
        &mut t,
        &[
            "exported_toplevels = {}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    write_pkg_build(&mut t, &[]);
    write_pkg_bzl(&mut t, &[]);

    set_build_language_options_with_builtins_staging(
        &mut t,
        &["--experimental_builtins_injection_override=foo"],
    );
    build_and_assert_failure(&mut t);
    t.assert_contains_event("Invalid injection override item: 'foo'");
}
