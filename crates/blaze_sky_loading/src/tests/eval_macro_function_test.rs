//! Ports of EvalMacroFunctionTest and PackagePieceTest (lazy symbolic macro expansion).
//!
//! Java: src/test/java/com/google/devtools/build/lib/skyframe/EvalMacroFunctionTest.java and
//! src/test/java/com/google/devtools/build/lib/packages/PackagePieceTest.java. Java's workspace
//! is `/workspace`; expected texts use `PackageLoadingTestCase::workspace_path`.

use std::sync::Arc;

use blaze_cmdline::{Label, PackageIdentifier, repository_mapping};
use blaze_events::StoredEventHandler;
use blaze_packages::attribute::attr;
use blaze_packages::exceptions::NoSuchPackageException;
use blaze_packages::macros::{MacroClass, MacroClassBuilder, MacroInstance};
use blaze_packages::package::package_overhead_estimator::NOOP_ESTIMATOR;
use blaze_packages::package::rule_factory::BuildLangTypedAttributeValuesMap;
use blaze_packages::package::{
    MacroFrame, PackageLimits, PackagePiece, PackagePieceIdentifier,
    PackagePieceIdentifierForBuildFile, PackagePieceIdentifierForMacro, PackageSettings,
    Packageoid, TargetDefinitionContext,
};
use blaze_packages::rule_class::{RuleClass, RuleClassBuilder, RuleClassType, StarlarkCallable};
use blaze_packages::target::{Rule, RuleOrMacroInstance, Target};
use blaze_packages::types::{AttrValue, Type};
use blaze_skyframe::{EvaluationResult, SkyKey};
use blaze_vfs::{
    DigestHashFunction, FileSystemRef, InMemoryFileSystem, Path, PathFragment, Root, RootedPath,
};
use indexmap::IndexMap;
use starlark::environment::{Globals, Module};
use starlark::eval::Evaluator;
use starlark::syntax::{AstModule, Dialect};
use starlark::values::{OwnedFrozenValue, Value};

use crate::package_pieces::{EvalMacroKey, NoSuchMacroInstanceException};
use crate::test_util::evaluate;
use crate::tests::package_loading_test_case::{PackageLoadingTestCase, assert_contains_event};

// Java: EvalMacroFunctionTest.getBuildFileKey
fn get_build_file_key(pkg: &str) -> PackagePieceIdentifierForBuildFile {
    PackagePieceIdentifierForBuildFile::new(PackageIdentifier::create_in_main_repo_str(pkg))
}

// Java: EvalMacroFunctionTest.getMacroKey
fn get_macro_key(pkg: &str, macro_instances: &[&str]) -> PackagePieceIdentifierForMacro {
    assert!(!macro_instances.is_empty());
    let build_file_key = get_build_file_key(pkg);
    let mut macro_key: Option<PackagePieceIdentifierForMacro> = None;
    for macro_instance in macro_instances {
        let parent = match macro_key.take() {
            Some(k) => PackagePieceIdentifier::ForMacro(k),
            None => PackagePieceIdentifier::ForBuildFile(build_file_key.clone()),
        };
        macro_key = Some(PackagePieceIdentifierForMacro::new(
            build_file_key.get_package_identifier().clone(),
            parent,
            (*macro_instance).to_owned(),
        ));
    }
    macro_key.unwrap()
}

// Java: EvalMacroFunctionTest.evaluate
fn eval(
    t: &PackageLoadingTestCase,
    key: &PackagePieceIdentifierForMacro,
) -> (EvaluationResult, Vec<blaze_events::Event>) {
    let evaluator = t.setup.evaluator();
    let events = Arc::new(StoredEventHandler::new());
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(EvalMacroKey(key.clone()))],
        false,
        events.clone(),
    );
    (result, events.get_events())
}

// Java: EvalMacroFunctionTest.getPackagePiece
fn get_package_piece(
    t: &PackageLoadingTestCase,
    pkg: &str,
    macro_instances: &[&str],
) -> (Arc<PackagePiece>, Vec<blaze_events::Event>) {
    let key = get_macro_key(pkg, macro_instances);
    let (result, events) = eval(t, &key);
    assert!(!result.has_error(), "{result:?}");
    let value = result
        .get(&EvalMacroKey(key.clone()))
        .expect("the piece")
        .for_macro
        .clone();
    assert_eq!(
        value.get_identifier(),
        PackagePieceIdentifier::ForMacro(key)
    );
    (value, events)
}

// Java: EvalMacroFunctionTest.getPackagePieceWithoutErrors
fn get_package_piece_without_errors(
    t: &PackageLoadingTestCase,
    pkg: &str,
    macro_instances: &[&str],
) -> Arc<PackagePiece> {
    let (value, events) = get_package_piece(t, pkg, macro_instances);
    assert!(
        !value.contains_errors(),
        "{:?}",
        events.iter().map(|e| e.to_string()).collect::<Vec<_>>()
    );
    value
}

/// Java `getExceptionForPackagePiece`: the error's message.
fn get_exception_message_for_package_piece<E: std::error::Error + 'static>(
    t: &PackageLoadingTestCase,
    pkg: &str,
    macro_instances: &[&str],
) -> String {
    let key = get_macro_key(pkg, macro_instances);
    let (result, _) = eval(t, &key);
    assert!(result.has_error());
    let error = result
        .get_error(&SkyKey::new(EvalMacroKey(key)))
        .expect("an error");
    let exception = error
        .exception_as::<E>()
        .unwrap_or_else(|| panic!("expected {}, got {:?}", std::any::type_name::<E>(), error));
    exception.to_string()
}

fn string_list_attr(target: &Target, attr: &str) -> Vec<String> {
    let rule = target.as_rule().expect("a rule");
    match rule.get_attr(attr) {
        Some(AttrValue::StringList(l)) => l,
        other => panic!("{attr}: {other:?}"),
    }
}

// Java: EvalMacroFunctionTest.validMacro
#[test]
fn valid_macro() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/my_macro.bzl",
        &[
            "def _impl(name, visibility):",
            "    native.filegroup(name = name, visibility = visibility)",
            "my_macro = macro(implementation = _impl)",
        ],
    );
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":my_macro.bzl\", \"my_macro\")",
            "my_macro(name = \"foo\")",
        ],
    );
    let for_macro = get_package_piece_without_errors(&t, "pkg", &["foo"]);
    assert!(for_macro.get_targets().contains_key("foo"));
}

// Java: EvalMacroFunctionTest.validNestedMacro (suffix '' and '_inner')
#[test]
fn valid_nested_macro() {
    for suffix in ["", "_inner"] {
        let t = PackageLoadingTestCase::new();
        t.scratch_file(
            "pkg/inner_macro.bzl",
            &[
                "def _impl(name, visibility):",
                "    native.filegroup(name = name, visibility = visibility)",
                "inner_macro = macro(implementation = _impl)",
            ],
        );
        let line = format!("    inner_macro(name = name + \"{suffix}\", visibility = visibility)");
        t.scratch_file(
            "pkg/outer_macro.bzl",
            &[
                "load(\":inner_macro.bzl\", \"inner_macro\")",
                "",
                "def _impl(name, visibility):",
                &line,
                "outer_macro = macro(implementation = _impl)",
            ],
        );
        t.scratch_file(
            "pkg/BUILD",
            &[
                "load(\":outer_macro.bzl\", \"outer_macro\")",
                "outer_macro(name = \"foo\")",
            ],
        );
        let inner_macro_instance_name = format!("foo{suffix}");
        let for_inner_macro =
            get_package_piece_without_errors(&t, "pkg", &["foo", &inner_macro_instance_name]);
        assert!(
            for_inner_macro
                .get_targets()
                .contains_key(&inner_macro_instance_name)
        );
        let for_outer_macro = get_package_piece_without_errors(&t, "pkg", &["foo"]);
        // PORT: Java asserts the same instance across two evaluations of one Skyframe graph; each
        // evaluation here is from scratch, so the macro instances are compared by id and class.
        let a = for_outer_macro
            .get_macro_by_name(&inner_macro_instance_name)
            .expect("the inner macro");
        let b = for_inner_macro
            .get_evaluated_macro()
            .expect("evaluated macro");
        assert_eq!(a.get_id(), b.get_id());
        assert_eq!(
            a.get_macro_class().get_name(),
            b.get_macro_class().get_name()
        );
    }
}

// Java: EvalMacroFunctionTest.innerAndSiblingMacros_notExpandedUnlessRequested
#[test]
fn inner_and_sibling_macros_not_expanded_unless_requested() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/inner_macro.bzl",
        &[
            "def _impl(name, visibility):",
            "    fail(\"This will fail if the inner macro is expanded\")",
            "inner_macro = macro(implementation = _impl)",
        ],
    );
    t.scratch_file(
        "pkg/sibling_macro.bzl",
        &[
            "def _impl(name, visibility):",
            "    fail(\"This will fail if the sibling macro is expanded\")",
            "sibling_macro = macro(implementation = _impl)",
        ],
    );
    t.scratch_file(
        "pkg/outer_macro.bzl",
        &[
            "load(\":inner_macro.bzl\", \"inner_macro\")",
            "",
            "def _impl(name, visibility):",
            "    inner_macro(name = name + \"_inner\", visibility = visibility)",
            "outer_macro = macro(implementation = _impl)",
        ],
    );
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":sibling_macro.bzl\", \"sibling_macro\")",
            "load(\":outer_macro.bzl\", \"outer_macro\")",
            "sibling_macro(name = \"bar\")",
            "outer_macro(name = \"foo\")",
        ],
    );
    // getPackagePieceWithoutErrors("pkg", "foo") on the test's one executor.
    let evaluator = t.setup.evaluator();
    let foo_key = SkyKey::new(EvalMacroKey(get_macro_key("pkg", &["foo"])));
    let result = evaluate(
        &evaluator,
        vec![foo_key.clone()],
        false,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(!result.has_error(), "{result:?}");

    let sibling_piece_exception =
        crate::tests::package_loading_test_case::get_done_sky_value_for_introspection(
            &evaluator,
            &SkyKey::new(EvalMacroKey(get_macro_key("pkg", &["bar"]))),
        )
        .expect_err("FailureToRetrieveIntrospectedValueException");
    assert!(
        sibling_piece_exception.contains(
            "<PackagePieceIdentifier.ForMacro name=//pkg:bar \
             declared_in=<PackagePieceIdentifier.ForBuildFile pkg=//pkg>> not found"
        ),
        "{sibling_piece_exception}"
    );
    let inner_piece_exception =
        crate::tests::package_loading_test_case::get_done_sky_value_for_introspection(
            &evaluator,
            &SkyKey::new(EvalMacroKey(get_macro_key("pkg", &["foo", "foo_inner"]))),
        )
        .expect_err("FailureToRetrieveIntrospectedValueException");
    assert!(
        inner_piece_exception.contains(
            "<PackagePieceIdentifier.ForMacro name=//pkg:foo_inner \
             declared_in=<PackagePieceIdentifier.ForMacro name=//pkg:foo \
             declared_in=<PackagePieceIdentifier.ForBuildFile pkg=//pkg>>> not found"
        ),
        "{inner_piece_exception}"
    );
}

// Java: EvalMacroFunctionTest.buildFileChange_prunedAtMacroInstance
#[test]
fn build_file_change_pruned_at_macro_instance() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/my_macro.bzl",
        &[
            "def _impl(name, visibility):",
            "    native.filegroup(name = name, visibility = visibility)",
            "my_macro = macro(implementation = _impl)",
        ],
    );
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":my_macro.bzl\", \"my_macro\")",
            "my_macro(name = \"foo\")",
        ],
    );
    // Java's test keeps one SkyframeExecutor; the harness's `evaluator()` makes a new graph per
    // call, so the test keeps one.
    let evaluator = t.setup.evaluator();
    let key = get_macro_key("pkg", &["foo"]);
    let piece = || {
        let events = Arc::new(StoredEventHandler::new());
        let result = evaluate(
            &evaluator,
            vec![SkyKey::new(EvalMacroKey(key.clone()))],
            false,
            events.clone(),
        );
        assert!(!result.has_error(), "{result:?}");
        let value = result
            .get(&EvalMacroKey(key.clone()))
            .expect("the piece")
            .for_macro
            .clone();
        assert!(
            !value.contains_errors(),
            "{:?}",
            events
                .get_events()
                .iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
        );
        value
    };
    let package_piece_before_update = piece();

    // Edit and invalidate BUILD file. Note that for change pruning to work, the edit must preserve
    // line numbers in the macro call stack.
    // TODO(https://github.com/bazelbuild/bazel/issues/26128): relax this requirement.
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":my_macro.bzl\", \"my_macro\")",
            "my_macro(name = \"foo\")",
            "filegroup(name = \"unrelated\")",
        ],
    );
    crate::tests::package_loading_test_case::invalidate_files_under_path_for_testing(
        &evaluator,
        &["pkg/BUILD"],
        &blaze_vfs::Root::from_path(t.setup.workspace().clone()),
    );

    // PackagePieceValue.ForMacro is a NotComparableSkyValue; if we get back the same instance after
    // update, it means all of the PackagePieceValue's deps were either change-pruned or unchanged.
    assert!(Arc::ptr_eq(&piece(), &package_piece_before_update));
}

// Java: EvalMacroFunctionTest.maxComputationSteps_enforced
#[test]
fn max_computation_steps_enforced() {
    let mut t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/my_macro.bzl",
        &[
            "def _impl(name, visibility):",
            "    # exceed max_computation_steps",
            "    for i in range(1000):",
            "        pass",
            "    native.filegroup(name = name, visibility = visibility)",
            "",
            "my_macro = macro(implementation = _impl)",
        ],
    );
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":my_macro.bzl\", \"my_macro\")",
            "my_macro(name = \"foo\")",
        ],
    );
    t.set_build_language_options(&["--max_computation_steps=100"]); // sufficient for BUILD but not my_macro
    let message = get_exception_message_for_package_piece::<
        blaze_packages::package::NoSuchPackagePieceException,
    >(&t, "pkg", &["foo"]);
    // containsMatch("symbolic macro evaluation took 1\\d{3} computation steps, but
    // --max_computation_steps=100")
    let prefix = "symbolic macro evaluation took 1";
    let suffix = " computation steps, but --max_computation_steps=100";
    let matched = message.match_indices(prefix).any(|(i, _)| {
        let rest = &message[i + prefix.len()..];
        rest.len() >= 3
            && rest.as_bytes()[..3].iter().all(u8::is_ascii_digit)
            && rest[3..].starts_with(suffix)
    });
    assert!(matched, "{message}");
}

// Java: EvalMacroFunctionTest.noBuildFile_failsCleanly
#[test]
fn no_build_file_fails_cleanly() {
    let t = PackageLoadingTestCase::new();
    let message = get_exception_message_for_package_piece::<NoSuchPackageException>(
        &t,
        "no_such_pkg",
        &["foo"],
    );
    assert!(
        message.contains("no such package 'no_such_pkg': BUILD file not found"),
        "{message}"
    );
}

// Java: EvalMacroFunctionTest.badBuildFile_failsCleanly
#[test]
fn bad_build_file_fails_cleanly() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/my_macro.bzl",
        &[
            "def _impl(name, visibility):",
            "    native.filegroup(name = name, visibility = visibility)",
            "my_macro = macro(implementation = _impl)",
        ],
    );
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":my_macro.bzl\", \"my_macro\")",
            "load(\":bad_load.bzl\", \"bad_value\")",
            "my_macro(name = \"foo\")",
        ],
    );
    let message =
        get_exception_message_for_package_piece::<NoSuchPackageException>(&t, "pkg", &["foo"]);
    assert!(
        message.contains("cannot load '//pkg:bad_load.bzl': no such file"),
        "{message}"
    );
}

// Java: EvalMacroFunctionTest.noMacroInstance_failsCleanly
#[test]
fn no_macro_instance_fails_cleanly() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/my_macro.bzl",
        &[
            "def _impl(name, visibility):",
            "    native.filegroup(name = name, visibility = visibility)",
            "my_macro = macro(implementation = _impl)",
        ],
    );
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":my_macro.bzl\", \"my_macro\")",
            "my_macro(name = \"foo\")",
        ],
    );
    let message = get_exception_message_for_package_piece::<NoSuchMacroInstanceException>(
        &t,
        "pkg",
        &["no_such_name"],
    );
    assert!(
        message.contains("Macro instance 'no_such_name' not found in top-level package piece"),
        "{message}"
    );
}

// Java: EvalMacroFunctionTest.badMacroImplementation_producesPackagePieceWithErrors
#[test]
fn bad_macro_implementation_produces_package_piece_with_errors() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/my_macro.bzl",
        &[
            "def _impl(name, visibility):",
            "    native.filegroup(name = name, visibility = visibility)",
            "    fail(\"fail fail fail\")",
            "my_macro = macro(implementation = _impl)",
        ],
    );
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":my_macro.bzl\", \"my_macro\")",
            "my_macro(name = \"foo\")",
        ],
    );
    let (for_macro, events) = get_package_piece(&t, "pkg", &["foo"]);
    assert!(for_macro.contains_errors());
    assert!(
        for_macro
            .get_target("foo")
            .unwrap()
            .as_rule()
            .unwrap()
            .contains_errors()
    );
    let bzl = t.workspace_path("pkg/my_macro.bzl");
    let build = t.workspace_path("pkg/BUILD");
    assert_contains_event(
        &events,
        &format!(
            "ERROR {bzl}:3:9: Traceback (most recent call last):\n\
             \tFile \"{build}\", line 2, column 9, in <toplevel>\n\
             \t\tmy_macro(name = \"foo\")\n\
             \tFile \"{bzl}\", line 4, column 1, in my_macro\n\
             \t\tmy_macro = macro(implementation = _impl)\n\
             \tFile \"{bzl}\", line 3, column 9, in _impl\n\
             \t\tfail(\"fail fail fail\")\n\
             Error in fail: fail fail fail"
        ),
    );
}

// Java: EvalMacroFunctionTest.finalizers_seeNonFinalizerDefinedRulesOrderedByName
#[test]
fn finalizers_see_non_finalizer_defined_rules_ordered_by_name() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/my_finalizer.bzl",
        &[
            "# Dummy rule used to save native.existing_rules() keys in a string list attribute.",
            "_existing_rules_saver = rule(",
            "    implementation = lambda ctx: [],",
            "    attrs = {\"existing_rules\": attr.string_list()},",
            ")",
            "",
            "def _impl(name, visibility):",
            "    _existing_rules_saver(name = name, existing_rules = list(native.existing_rules()))",
            "my_finalizer = macro(implementation = _impl, finalizer = True)",
        ],
    );
    t.scratch_file(
        "pkg/other_macro.bzl",
        &[
            "def _other_inner_macro_impl(name, visibility):",
            "    native.filegroup(name = name, visibility = visibility)",
            "other_inner_macro = macro(implementation = _other_inner_macro_impl)",
            "",
            "def _other_macro_impl(name, visibility):",
            "    other_inner_macro(name = name + \"_c_inner\", visibility = visibility)",
            "    native.filegroup(name = name + \"_b\", visibility = visibility)",
            "    other_inner_macro(name = name + \"_a_inner\", visibility = visibility)",
            "other_macro = macro(implementation = _other_macro_impl)",
        ],
    );
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":my_finalizer.bzl\", \"my_finalizer\")",
            "load(\":other_macro.bzl\", \"other_macro\")",
            "my_finalizer(name = \"finalize\")",
            "other_macro(name = \"macro_declared\")",
            "filegroup(name = \"a_top_level\")",
            "filegroup(name = \"z_top_level\")",
        ],
    );
    let finalizer_piece = get_package_piece_without_errors(&t, "pkg", &["finalize"]);
    let existing_rules = string_list_attr(
        finalizer_piece.get_target("finalize").unwrap(),
        "existing_rules",
    );
    assert_eq!(
        existing_rules,
        vec![
            // Ordered by name.
            "a_top_level",
            "macro_declared_a_inner",
            "macro_declared_b",
            "macro_declared_c_inner",
            "z_top_level",
        ]
    );
}

// Java: EvalMacroFunctionTest.finalizers_doNotSeeFinalizerDefinedTargets
#[test]
fn finalizers_do_not_see_finalizer_defined_targets() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/my_finalizer.bzl",
        &[
            "# Dummy rule used to save native.existing_rules() keys in a string list attribute.",
            "_existing_rules_saver = rule(",
            "    implementation = lambda ctx: [],",
            "    attrs = {\"existing_rules\": attr.string_list()},",
            ")",
            "",
            "def _impl(name, visibility):",
            "    native.filegroup(name = name + \"_dummy_rule\")",
            "    _existing_rules_saver(name = name, existing_rules = list(native.existing_rules()))",
            "my_finalizer = macro(implementation = _impl, finalizer = True)",
        ],
    );
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":my_finalizer.bzl\", \"my_finalizer\")",
            "my_finalizer(name = \"finalize\")",
            "my_finalizer(name = \"other_finalize\")",
        ],
    );
    let finalizer_piece = get_package_piece_without_errors(&t, "pkg", &["finalize"]);
    assert!(
        string_list_attr(
            finalizer_piece.get_target("finalize").unwrap(),
            "existing_rules"
        )
        .is_empty()
    );
    let other_finalizer_piece = get_package_piece_without_errors(&t, "pkg", &["other_finalize"]);
    assert!(
        string_list_attr(
            other_finalizer_piece.get_target("other_finalize").unwrap(),
            "existing_rules"
        )
        .is_empty()
    );
}

/// Java `assertContainsEventsInOrder`.
fn assert_contains_events_in_order(events: &[blaze_events::Event], expected: &[&str]) {
    let strings: Vec<String> = events.iter().map(|e| e.to_string()).collect();
    let mut i = 0;
    for s in &strings {
        if i < expected.len() && s.contains(expected[i]) {
            i += 1;
        }
    }
    assert_eq!(
        i,
        expected.len(),
        "events in order {expected:#?}; got {strings:#?}"
    );
}

// Java: EvalMacroFunctionTest.finalizers_notEvaluated_ifNonFinalizerPackagePieceInError
#[test]
fn finalizers_not_evaluated_if_non_finalizer_package_piece_in_error() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/my_finalizer.bzl",
        &[
            "def _impl(name, visibility):",
            "    native.filegroup(name = name + \"_saw_rules\", srcs = native.existing_rules())",
            "my_finalizer = macro(implementation = _impl, finalizer = True)",
        ],
    );
    t.scratch_file(
        "pkg/fail_macro.bzl",
        &[
            "def _impl(name, visibility):",
            "    native.filegroup(name = name, visibility = visibility)",
            "    fail(\"fail fail fail\")",
            "",
            "fail_macro = macro(implementation = _impl)",
        ],
    );
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":fail_macro.bzl\", \"fail_macro\")",
            "load(\":my_finalizer.bzl\", \"my_finalizer\")",
            "my_finalizer(name = \"finalize\")",
            "filegroup(name = \"top_level_rule\")",
            "fail_macro(name = \"failing_macro\")",
        ],
    );
    let (finalizer_piece, events) = get_package_piece(&t, "pkg", &["finalize"]);
    assert!(finalizer_piece.contains_errors());
    assert!(finalizer_piece.get_targets().is_empty());
    let message = finalizer_piece
        .get_failure_detail()
        .expect("a failure detail")
        .message
        .clone();
    assert!(
        message.contains(
            "cannot compute package piece for finalizer macro //pkg:finalize defined by \
             //pkg:my_finalizer.bzl%my_finalizer: error in package piece for macro \
             //pkg:failing_macro defined by //pkg:fail_macro.bzl%fail_macro"
        ),
        "{message}"
    );
    assert!(
        get_package_piece(&t, "pkg", &["failing_macro"])
            .0
            .contains_errors()
    );
    let build = t.workspace_path("pkg/BUILD");
    let bzl = t.workspace_path("pkg/fail_macro.bzl");
    assert_contains_events_in_order(
        &events,
        &[
            &format!(
                "Traceback (most recent call last):\n\
                 \tFile \"{build}\", line 5, column 11, in <toplevel>\n\
                 \t\tfail_macro(name = \"failing_macro\")\n\
                 \tFile \"{bzl}\", line 5, column 1, in fail_macro\n\
                 \t\tfail_macro = macro(implementation = _impl)\n\
                 \tFile \"{bzl}\", line 3, column 9, in _impl\n\
                 \t\tfail(\"fail fail fail\")\n\
                 Error in fail: fail fail fail"
            ),
            "cannot compute package piece for finalizer macro //pkg:finalize defined by \
             //pkg:my_finalizer.bzl%my_finalizer",
        ],
    );
}

// Java: EvalMacroFunctionTest.finalizers_notEvaluated_ifNameConflictBetweenNonFinalizerPackagePieces
#[test]
fn finalizers_not_evaluated_if_name_conflict_between_non_finalizer_package_pieces() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/my_finalizer.bzl",
        &[
            "def _impl(name, visibility):",
            "    native.filegroup(name = name + \"_saw_rules\", srcs = native.existing_rules())",
            "my_finalizer = macro(implementation = _impl, finalizer = True)",
        ],
    );
    t.scratch_file(
        "pkg/name_conflict_macro.bzl",
        &[
            "def _impl(name, suffix, visibility):",
            "    native.filegroup(name = name + suffix, visibility = visibility)",
            "",
            "name_conflict_macro = macro(",
            "    implementation = _impl,",
            "    attrs = {\"suffix\": attr.string(configurable = False)},",
            ")",
        ],
    );
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":my_finalizer.bzl\", \"my_finalizer\")",
            "load(\":name_conflict_macro.bzl\", \"name_conflict_macro\")",
            "my_finalizer(name = \"finalize\")",
            "filegroup(name = \"top_level_rule\")",
            "name_conflict_macro(name = \"top\", suffix = \"_level_rule\")",
        ],
    );
    let (finalizer_piece, events) = get_package_piece(&t, "pkg", &["finalize"]);
    assert!(finalizer_piece.contains_errors());
    assert!(finalizer_piece.get_targets().is_empty());
    let message = finalizer_piece
        .get_failure_detail()
        .expect("a failure detail")
        .message
        .clone();
    assert!(
        message.contains(
            "cannot compute package piece for finalizer macro //pkg:finalize defined by \
             //pkg:my_finalizer.bzl%my_finalizer: filegroup rule 'top_level_rule' conflicts \
             with existing filegroup rule"
        ),
        "{message}"
    );
    // Note that individual non-finalizer package pieces are not in error - the conflict is in
    // the NonFinalizerPackagePiecesValue.
    get_package_piece_without_errors(&t, "pkg", &["top"]);
    let build = t.workspace_path("pkg/BUILD");
    let bzl = t.workspace_path("pkg/name_conflict_macro.bzl");
    assert_contains_events_in_order(
        &events,
        &[
            &format!(
                "Traceback (most recent call last):\n\
                 \tFile \"{build}\", line 5, column 20, in <toplevel>\n\
                 \t\tname_conflict_macro(name = \"top\", suffix = \"_level_rule\")\n\
                 \tFile \"{bzl}\", line 4, column 1, in name_conflict_macro\n\
                 \t\tname_conflict_macro = macro(\n\
                 \tFile \"{bzl}\", line 2, column 21, in _impl\n\
                 \t\tnative.filegroup(name = name + suffix, visibility = visibility)\n\
                 Error: filegroup rule 'top_level_rule' conflicts with existing filegroup rule, \
                 defined at {build}:4:10"
            ),
            "cannot compute package piece for finalizer macro //pkg:finalize defined by \
             //pkg:my_finalizer.bzl%my_finalizer",
        ],
    );
}

// Java: PackagePieceTest.identifier_equality
#[test]
fn identifier_equality() {
    let pkg = || PackageIdentifier::create_in_main_repo_str("test_pkg");
    let build =
        || PackagePieceIdentifier::ForBuildFile(PackagePieceIdentifierForBuildFile::new(pkg()));
    let foo = || {
        PackagePieceIdentifier::ForMacro(PackagePieceIdentifierForMacro::new(
            pkg(),
            build(),
            "foo".to_owned(),
        ))
    };
    let foo_bar = || {
        PackagePieceIdentifier::ForMacro(PackagePieceIdentifierForMacro::new(
            pkg(),
            foo(),
            "foo_bar".to_owned(),
        ))
    };
    let other_repo = PackagePieceIdentifier::ForBuildFile(PackagePieceIdentifierForBuildFile::new(
        PackageIdentifier::parse("@repo//test_pkg").unwrap(),
    ));
    crate::tests::equals_tester(&[
        vec![build(), build()],
        vec![other_repo],
        vec![foo(), foo()],
        vec![foo_bar(), foo_bar()],
    ]);
}

// ---- PackagePieceTest's piece-builder tests (fixtures of PackagePieceTest.java:63-81, 229-318)

/// The test's macro implementations (Java `PackagePieceTest.setUp`): `noop_impl` and
/// `fail_impl` of a frozen module. The owned values keep the module's heap alive.
// PORT: Java evaluates with `StarlarkGlobalsImpl.getUtilToplevels()`; the two functions use
// only `fail`, which starlark-rust's standard globals have.
// Java: src/test/java/com/google/devtools/build/lib/packages/PackagePieceTest.java:81 PackagePieceTest.setUp
struct PackagePieceTestSetUp {
    noop_macro_implementation: OwnedFrozenValue,
    fail_macro_implementation: OwnedFrozenValue,
}

fn package_piece_test_set_up() -> PackagePieceTestSetUp {
    let frozen = Module::with_temp_heap(|module| {
        let ast = AstModule::parse(
            "PackagePieceTest.bzl",
            "def noop_impl(name, visibility, **kwargs):\n    pass\n\n\
             def fail_impl(name, visibility, **kwargs):\n    fail(\"always fails\")\n"
                .to_owned(),
            &Dialect::Extended,
        )
        .expect("parses");
        let globals = Globals::standard();
        let mut eval = Evaluator::new(&module);
        eval.eval_module(ast, &globals).expect("evaluates");
        drop(eval);
        module.freeze().expect("freezes")
    });
    PackagePieceTestSetUp {
        noop_macro_implementation: frozen.get("noop_impl").expect("noop_impl"),
        fail_macro_implementation: frozen.get("fail_impl").expect("fail_impl"),
    }
}

fn callable(v: &OwnedFrozenValue) -> StarlarkCallable {
    StarlarkCallable::of_owned(v.value().unpack_frozen().expect("frozen"), v)
}

/// Java `FAKE_BZL_LABEL`.
// Java: src/test/java/com/google/devtools/build/lib/packages/PackagePieceTest.java:75 PackagePieceTest.FAKE_BZL_LABEL
fn fake_bzl_label() -> Label {
    Label::parse_canonical_unchecked("//fake:fake.bzl")
}

/// Java `FAUX_TEST_CLASS`.
// PORT: Java sets a Mockito mock as the configured target function; the test's noop function
// stands in (it is never called).
// Java: src/test/java/com/google/devtools/build/lib/packages/PackagePieceTest.java:63 PackagePieceTest.FAUX_TEST_CLASS
fn faux_test_class(set_up: &PackagePieceTestSetUp) -> Arc<RuleClass> {
    Arc::new(
        RuleClassBuilder::new("faux_test", RuleClassType::Test, false, &[])
            .add(attr("tags", Type::StringList).nonconfigurable("tags aren't"))
            .add(attr("size", Type::String).nonconfigurable("size isn't"))
            .add(&attr("timeout", Type::String))
            .add(&attr("flaky", Type::Boolean))
            .add(&attr("shard_count", Type::Integer))
            .add(&attr("local", Type::Boolean))
            .set_configured_target_function(callable(&set_up.noop_macro_implementation))
            .build(),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/packages/PackagePieceTest.java:229 PackagePieceTest.minimalBuildFilePieceBuilder
fn minimal_build_file_piece_builder(name: &str) -> TargetDefinitionContext {
    let pkg_id = PackageIdentifier::create_in_main_repo_str(name);
    let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    let mut builder = TargetDefinitionContext::new_package_piece_for_build_file_builder(
        PackageSettings::default(),
        PackagePieceIdentifierForBuildFile::new(pkg_id),
        /* filename= */
        RootedPath::to_rooted_path(
            Root::from_path(Path::create_from_str("/irrelevantRoot", &fs)),
            &PathFragment::create(&format!("{name}/BUILD")),
        ),
        "workspace".to_owned(),
        /* associated_module_name= */ None,
        /* associated_module_version= */ None,
        /* no_implicit_file_export= */ true,
        // StarlarkSemantics.DEFAULT: the key is "+incompatible_simplify_..." (default true,
        // BuildLanguageOptions.java:1159).
        /* simplify_unconditional_selects_in_rule_attrs= */
        true,
        /* repository_mapping= */ repository_mapping::EMPTY.clone(),
        // PORT: Java passes null (never read here); the empty mapping stands in.
        /* main_repository_mapping= */
        repository_mapping::EMPTY.clone(),
        NOOP_ESTIMATOR.clone(),
        /* generator_map= */ None,
        /* config_setting_visibility_policy= */ None,
        /* globber= */ None,
        /* enable_name_conflict_checking= */ true,
        /* track_full_macro_information= */ false,
        PackageLimits::default(),
    );
    builder.set_loads_from_modules(Vec::new());
    builder
}

// Java: src/test/java/com/google/devtools/build/lib/packages/PackagePieceTest.java:256 PackagePieceTest.minimalMacroPieceBuilder
fn minimal_macro_piece_builder(
    macro_: Arc<MacroInstance>,
    parent_identifier: PackagePieceIdentifier,
    piece_for_build_file: &PackagePiece,
) -> TargetDefinitionContext {
    TargetDefinitionContext::new_package_piece_for_macro_builder(
        piece_for_build_file.get_metadata().clone(),
        piece_for_build_file.get_declarations().clone(),
        macro_,
        parent_identifier,
        /* simplify_unconditional_selects_in_rule_attrs= */ true,
        // PORT: Java passes null (never read here); the empty mapping stands in.
        /* main_repository_mapping= */
        repository_mapping::EMPTY.clone(),
        NOOP_ESTIMATOR.clone(),
        /* enable_name_conflict_checking= */ true,
        /* track_full_macro_information= */ false,
        PackageLimits::default(),
        /* existing_rules_map_for_finalizer= */ None,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/packages/PackagePieceTest.java:277 PackagePieceTest.addRule
fn add_rule(
    target_definition_context: &mut TargetDefinitionContext,
    label: Label,
    rule_class: &Arc<RuleClass>,
) -> Arc<Rule> {
    let mut rule =
        target_definition_context.create_rule(label, rule_class, /* thread_call_stack= */ &[]);
    rule.populate_output_files(
        &StoredEventHandler::new(),
        &target_definition_context.get_package_identifier().clone(),
    )
    .expect("output files");
    let rule = Arc::new(rule);
    target_definition_context
        .add_rule(rule.clone())
        .expect("no name conflict");
    rule
}

// Java: src/test/java/com/google/devtools/build/lib/packages/PackagePieceTest.java:289 PackagePieceTest.noopMacroClass
fn noop_macro_class(set_up: &PackagePieceTestSetUp, name: &str) -> Arc<MacroClass> {
    Arc::new(
        MacroClassBuilder::new(callable(&set_up.noop_macro_implementation))
            .set_name(name.to_owned())
            .set_defining_bzl_label(fake_bzl_label())
            .build(),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/packages/PackagePieceTest.java:296 PackagePieceTest.failMacroClass
fn fail_macro_class(set_up: &PackagePieceTestSetUp, name: &str) -> Arc<MacroClass> {
    Arc::new(
        MacroClassBuilder::new(callable(&set_up.fail_macro_implementation))
            .set_name(name.to_owned())
            .set_defining_bzl_label(fake_bzl_label())
            .build(),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/packages/PackagePieceTest.java:304 PackagePieceTest.addMacro
fn add_macro(
    target_definition_context: &mut TargetDefinitionContext,
    macro_class: &Arc<MacroClass>,
    macro_instance_name: &str,
) -> Arc<MacroInstance> {
    let mut macro_ = target_definition_context
        .create_macro(
            macro_class,
            macro_instance_name,
            /* same_name_depth= */ 1,
            &[],
        )
        .expect("label");
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let values = BuildLangTypedAttributeValuesMap::new(IndexMap::from([
            (
                "name".to_owned(),
                heap.alloc_str(macro_instance_name).to_value(),
            ),
            ("visibility".to_owned(), Value::new_none()),
        ]));
        macro_class
            .get_attribute_provider()
            .populate_rule_attribute_values(
                &mut macro_,
                target_definition_context,
                &values,
                /* fail_on_unknown_attributes= */ true,
                /* is_starlark= */ true,
            )
            .expect("populates");
    });
    let macro_ = Arc::new(macro_);
    target_definition_context
        .add_macro(macro_.clone())
        .expect("no name conflict");
    macro_
}

fn rule_count(piece: &PackagePiece) -> usize {
    piece
        .get_targets()
        .values()
        .filter(|t| matches!(t, Target::Rule(_)))
        .count()
}

fn assert_packageoid_is(target: &Target, piece: &Arc<PackagePiece>) {
    match target.get_packageoid() {
        Packageoid::PackagePiece(p) => assert!(Arc::ptr_eq(&p, piece)),
        Packageoid::Package(_) => panic!("expected the package piece"),
    }
}

// Java: PackagePieceTest.packagePieceForBuildFileBuilder_basicFunctionality
#[test]
fn package_piece_for_build_file_builder_basic_functionality() {
    let set_up = package_piece_test_set_up();
    let faux_test_class = faux_test_class(&set_up);
    let mut builder = minimal_build_file_piece_builder("test_pkg");
    add_rule(
        &mut builder,
        Label::parse_canonical_unchecked("//test_pkg:foo"),
        &faux_test_class,
    );
    let macro_class = fail_macro_class(&set_up, "my_macro"); // would fail if expanded
    add_macro(&mut builder, &macro_class, "bar");
    builder.build_partial().expect("buildPartial");
    let build_file_piece = builder.finish_build_piece();
    assert_eq!(
        build_file_piece.get_package_identifier().clone(),
        PackageIdentifier::create_in_main_repo_str("test_pkg")
    );
    assert_eq!(
        build_file_piece.get_metadata().build_file_label,
        Label::parse_canonical_unchecked("//test_pkg:BUILD")
    );
    assert_eq!(
        *build_file_piece
            .get_build_file()
            .expect("BUILD file")
            .get_label(),
        Label::parse_canonical_unchecked("//test_pkg:BUILD")
    );
    assert_eq!(build_file_piece.get_targets().len(), 2); // BUILD file + foo
    assert_eq!(rule_count(&build_file_piece), 1);
    let foo = build_file_piece.get_target("foo").expect("foo");
    assert_eq!(
        *foo.get_label(),
        Label::parse_canonical_unchecked("//test_pkg:foo")
    );
    assert_eq!(foo.get_rule_class(), faux_test_class.get_name());
    assert_packageoid_is(foo, &build_file_piece);
    assert!(foo.get_declaring_macro().is_none());
    assert_eq!(
        foo.get_declaring_package(),
        PackageIdentifier::create_in_main_repo_str("test_pkg")
    );
    let bar = build_file_piece.get_macro_by_name("bar").expect("bar");
    assert_eq!(bar.get_name(), "bar");
    assert!(Arc::ptr_eq(bar.get_macro_class(), &macro_class));
    assert!(Arc::ptr_eq(
        &bar.get_package_metadata().as_arc(),
        build_file_piece.get_metadata()
    ));
}

// Java: PackagePieceTest.packagePieceForMacroBuilder_basicFunctionality
#[test]
fn package_piece_for_macro_builder_basic_functionality() {
    let set_up = package_piece_test_set_up();
    let faux_test_class = faux_test_class(&set_up);
    let foo_macro_class = noop_macro_class(&set_up, "foo_macro");
    let bar_macro_class = noop_macro_class(&set_up, "bar_macro");
    let mut build_file_piece_builder = minimal_build_file_piece_builder("test_pkg");
    let foo_macro = add_macro(&mut build_file_piece_builder, &foo_macro_class, "foo");
    build_file_piece_builder
        .build_partial()
        .expect("buildPartial");
    let build_file_piece = build_file_piece_builder.finish_build_piece();
    let mut foo_macro_piece_builder = minimal_macro_piece_builder(
        foo_macro.clone(),
        build_file_piece.get_identifier(),
        &build_file_piece,
    );
    // Normally, the macro frame would be set by MacroClass#executeMacroImplementation
    let _ =
        foo_macro_piece_builder.set_current_macro_frame(Some(MacroFrame::new(foo_macro.clone())));
    add_rule(
        &mut foo_macro_piece_builder,
        Label::parse_canonical_unchecked("//test_pkg:foo_test"),
        &faux_test_class,
    );
    let foo_bar_macro = add_macro(&mut foo_macro_piece_builder, &bar_macro_class, "foo_bar");
    foo_macro_piece_builder
        .build_partial()
        .expect("buildPartial");
    let foo_macro_piece = foo_macro_piece_builder.finish_build_piece();
    let mut foo_bar_macro_piece_builder = minimal_macro_piece_builder(
        foo_bar_macro.clone(),
        foo_macro_piece.get_identifier(),
        &build_file_piece,
    );
    let _ = foo_bar_macro_piece_builder
        .set_current_macro_frame(Some(MacroFrame::new(foo_bar_macro.clone())));
    add_rule(
        &mut foo_bar_macro_piece_builder,
        Label::parse_canonical_unchecked("//test_pkg:foo_bar_test"),
        &faux_test_class,
    );
    foo_bar_macro_piece_builder
        .build_partial()
        .expect("buildPartial");
    let foo_bar_macro_piece = foo_bar_macro_piece_builder.finish_build_piece();

    assert!(Arc::ptr_eq(
        foo_macro_piece.get_evaluated_macro().expect("macro"),
        &foo_macro
    ));
    assert!(Arc::ptr_eq(
        foo_bar_macro_piece.get_evaluated_macro().expect("macro"),
        &foo_bar_macro
    ));

    // PORT: weaker than Java's check. Java's isSameInstanceAs shows that the macro builder kept
    // the very `Declarations` object it was handed: one object shared by the BUILD file piece
    // and every macro piece of the package, never copied or rebuilt on the way. A Rust piece
    // holds its own copy (`PackageDeclarations::copy_for_packageoid`, blaze_packages
    // package/package.rs:547), because Blaze keeps a packageoid's error status (`contains_errors`,
    // the failure detail) on its declarations, and one piece's errors must not mark the others.
    // So the declarations are compared by value: equal package args, make env and loads, not
    // one shared object.
    assert!(Arc::ptr_eq(
        foo_macro_piece.get_metadata(),
        build_file_piece.get_metadata()
    ));
    assert!(**foo_macro_piece.get_declarations() == **build_file_piece.get_declarations());
    assert!(Arc::ptr_eq(
        foo_bar_macro_piece.get_metadata(),
        build_file_piece.get_metadata()
    ));
    assert!(**foo_bar_macro_piece.get_declarations() == **build_file_piece.get_declarations());

    assert_eq!(foo_macro_piece.get_targets().len(), 1);
    assert_eq!(rule_count(&foo_macro_piece), 1);
    let foo_test = foo_macro_piece.get_target("foo_test").expect("foo_test");
    assert_eq!(
        *foo_test.get_label(),
        Label::parse_canonical_unchecked("//test_pkg:foo_test")
    );
    assert_eq!(foo_test.get_rule_class(), faux_test_class.get_name());
    assert_packageoid_is(foo_test, &foo_macro_piece);
    assert!(Arc::ptr_eq(
        &foo_test
            .get_declaring_macro()
            .expect("declaring macro")
            .as_arc(),
        &foo_macro
    ));
    assert_eq!(
        foo_test.get_declaring_package(),
        fake_bzl_label().get_package_identifier().clone()
    );

    assert!(Arc::ptr_eq(
        foo_macro_piece
            .get_macro_by_name("foo_bar")
            .expect("foo_bar"),
        &foo_bar_macro
    ));

    assert_eq!(foo_bar_macro_piece.get_targets().len(), 1);
    assert_eq!(rule_count(&foo_bar_macro_piece), 1);
    let foo_bar_test = foo_bar_macro_piece
        .get_target("foo_bar_test")
        .expect("foo_bar_test");
    assert_eq!(
        *foo_bar_test.get_label(),
        Label::parse_canonical_unchecked("//test_pkg:foo_bar_test")
    );
    assert_eq!(foo_bar_test.get_rule_class(), faux_test_class.get_name());
    assert_packageoid_is(foo_bar_test, &foo_bar_macro_piece);
    assert!(Arc::ptr_eq(
        &foo_bar_test
            .get_declaring_macro()
            .expect("declaring macro")
            .as_arc(),
        &foo_bar_macro
    ));
    assert_eq!(
        foo_bar_test.get_declaring_package(),
        fake_bzl_label().get_package_identifier().clone()
    );
}
