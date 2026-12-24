//! Port of PackageFunctionTest (the monolithic-package `ComputationMode`).
//!
//! Java: src/test/java/com/google/devtools/build/lib/skyframe/PackageFunctionTest.java. Builtins
//! injection is disabled (`--experimental_builtins_bzl_path=`), so BUILD files see the native
//! rules directly.
//!
//! Differences from the Java test environment that the ports below carry:
//! - `PreludeTest` sets the prelude to `//tools/test_build_rules:test_prelude`; the rule class
//!   provider here is Bazel's, whose prelude is `//tools/build_rules:prelude_bazel`. Only that
//!   path is substituted.
//! - Java's workspace is `/workspace`; here it is a temp directory, so expected texts that name
//!   a workspace path are built with `PackageLoadingTestCase::workspace_path`.
//! - Every evaluation uses a fresh evaluator. A Java test that changes files, invalidates them
//!   and loads again is ported as loads from scratch: its assertions on each load are kept, the
//!   Skyframe invalidation itself is not exercised (tests whose assertion is about invalidation,
//!   for example "same instance after an irrelevant change", stay ignored).
//! - `assertDetailedExitCode(ex, code, exitCode)`: the `PackageLoading.Code` is asserted, the
//!   process `ExitCode` is not (it is not derived in this crate).

use std::sync::Arc;

use blaze_cmdline::{Label, PackageIdentifier};
use blaze_events::{Event, StoredEventHandler};
use blaze_packages::exceptions::{NoSuchPackageException, NoSuchPackageKind, PackageLoadingCode};
use blaze_packages::package::GlobberOperation;
use blaze_packages::package::Package;
use blaze_skyframe::{EvaluationResult, SkyKey, WalkableGraph};
use blaze_vfs::{PathFragment, Root, RootedPath};

use crate::directory_listing::DirectoryListingKey;
use crate::file::FileKey;
use crate::globs::{GlobRequest, GlobsKey, GlobsValue};
use crate::package_function::{GlobbingStrategy, PackageKey};
use crate::package_lookup::PackageLookupKey;
use crate::test_util::{FakeRepos, TestSetup, evaluate};
use crate::tests::package_loading_test_case::{
    PackageLoadingTestCase, assert_contains_event, assert_does_not_contain_event,
};

fn setup() -> TestSetup {
    TestSetup::with_bazel_rules(FakeRepos::default())
}

fn file(setup: &TestSetup, rel: &str, contents: &str) {
    setup.scratch.file(&setup.ws(rel), contents);
}

fn key(pkg: &str) -> PackageKey {
    PackageKey::key(PackageIdentifier::create_in_main_repo_str(pkg))
}

fn eval(setup: &TestSetup, pkg: &str) -> (EvaluationResult, Arc<StoredEventHandler>) {
    let evaluator = setup.evaluator();
    let events = Arc::new(StoredEventHandler::new());
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(key(pkg))],
        false,
        events.clone(),
    );
    (result, events)
}

// Java: PackageFunctionTest.validPackageoid
fn valid_package(setup: &TestSetup, pkg: &str) -> (Arc<Package>, Arc<StoredEventHandler>) {
    let (result, events) = eval(setup, pkg);
    assert!(!result.has_error(), "{:?}", result);
    (result.get(&key(pkg)).unwrap().get_package().clone(), events)
}

// Java: PackageFunctionTest.validPackageoidWithoutErrors
fn valid_package_without_errors(setup: &TestSetup, pkg: &str) -> Arc<Package> {
    let (pkg, events) = valid_package(setup, pkg);
    assert!(!pkg.contains_errors(), "{:?}", events.get_events());
    pkg
}

/// A test `PackageValidator` (Java: a mock's `doAnswer` or an anonymous subclass): for package
/// `name`, reports a warning event and throws `InvalidPackageException(pkgId, message)`.
struct FailingValidator {
    name: &'static str,
    message: &'static str,
}

impl blaze_packages::package::PackageValidator for FailingValidator {
    fn validate(
        &self,
        pkg: &blaze_packages::package::Package,
        _metrics: &blaze_packages::package::package_loading_listener::Metrics,
        event_handler: &dyn blaze_events::ExtendedEventHandler,
    ) -> Result<(), blaze_packages::package::InvalidPackageException> {
        if pkg.get_name() == self.name {
            event_handler.handle(&blaze_events::Event::warn("warning event"));
            return Err(NoSuchPackageException::invalid_package(
                pkg.get_package_identifier().clone(),
                self.message,
            ));
        }
        Ok(())
    }
}

/// Java `validPackageoidWithoutErrors(pkg)` on a kept `evaluator` (the test's one executor).
fn valid_package_without_errors_on(
    evaluator: &blaze_skyframe::Evaluator,
    pkg: &str,
) -> Arc<Package> {
    let result = evaluate(
        evaluator,
        vec![SkyKey::new(key(pkg))],
        false,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(!result.has_error(), "{result:?}");
    let package = result.get(&key(pkg)).unwrap().get_package().clone();
    assert!(!package.contains_errors());
    package
}

fn multiple_glob_change_test(build_file: &str) {
    let s = setup();
    file(&s, "foo/BUILD", build_file);
    let evaluator = s.evaluator();
    let pkg = valid_package_without_errors_on(&evaluator, "foo");
    file(&s, "foo/irrelevant", "");
    crate::tests::package_loading_test_case::invalidate_files_under_path_for_testing(
        &evaluator,
        &["foo/irrelevant"],
        &Root::from_path(s.workspace().clone()),
    );
    assert!(Arc::ptr_eq(
        &valid_package_without_errors_on(&evaluator, "foo"),
        &pkg
    ));
}

// Java: PackageFunctionTest.testOneNewElementInMultipleGlob
#[test]
fn test_one_new_element_in_multiple_glob() {
    multiple_glob_change_test(
        "filegroup(\n    name = \"foo\",\n    srcs = glob(\n        [\"*.sh\"],\n        allow_empty = True,\n    ),\n)\n\nfilegroup(\n    name = \"bar\",\n    srcs = glob(\n        [\n            \"*.sh\",\n            \"*.txt\",\n        ],\n        allow_empty = True,\n    ),\n)\n",
    );
}

// Java: PackageFunctionTest.testNoNewElementInMultipleGlob
#[test]
fn test_no_new_element_in_multiple_glob() {
    multiple_glob_change_test(
        "filegroup(\n    name = \"foo\",\n    srcs = glob(\n        [\n            \"*.sh\",\n            \"*.txt\",\n        ],\n        allow_empty = True,\n    ),\n)\n\nfilegroup(\n    name = \"bar\",\n    srcs = glob(\n        [\n            \"*.sh\",\n            \"*.txt\",\n        ],\n        allow_empty = True,\n    ),\n)\n",
    );
}

/// A test `PackageValidator` counting the validations of package `name` (Java: the mock's
/// `doAnswer` incrementing `validationCount`).
struct CountingValidator {
    name: &'static str,
    validation_count: Arc<std::sync::atomic::AtomicUsize>,
}

impl blaze_packages::package::PackageValidator for CountingValidator {
    fn validate(
        &self,
        pkg: &blaze_packages::package::Package,
        _metrics: &blaze_packages::package::package_loading_listener::Metrics,
        _event_handler: &dyn blaze_events::ExtendedEventHandler,
    ) -> Result<(), blaze_packages::package::InvalidPackageException> {
        if pkg.get_name() == self.name {
            self.validation_count
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(())
    }
}

// Java: PackageFunctionTest.testSkyframeExecutorClearedPackagesResultsInReload
#[test]
fn test_skyframe_executor_cleared_packages_results_in_reload() {
    let mut s = setup();
    file(&s, "pkg/BUILD", "filegroup(name='foo', srcs=['foo.sh'])");
    file(&s, "pkg/foo.sh", "");

    // Use number of times the package was validated as a proxy for number of times it was loaded.
    let validation_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    s.config.package_factory =
        Arc::new(blaze_packages::build::package_factory::PackageFactory::new(
            s.config.rule_class_provider.clone(),
            blaze_packages::package::PackageSettings::default(),
            Arc::new(CountingValidator {
                name: "pkg",
                validation_count: validation_count.clone(),
            }),
            // Java: com/google/devtools/build/lib/packages/PackageFactory.java:104 PackageFactory.BuilderForTesting.packageOverheadEstimator (NOOP_ESTIMATOR)
            blaze_packages::package::package_overhead_estimator::NOOP_ESTIMATOR.clone(),
        ));
    let evaluator = s.evaluator();
    let eval = || {
        evaluate(
            &evaluator,
            vec![SkyKey::new(key("pkg"))],
            false,
            Arc::new(StoredEventHandler::new()),
        )
    };

    let result1 = eval();
    assert!(!result1.has_error(), "{result1:?}");

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1679 SkyframeExecutor.clearLoadedPackages
    evaluator.delete(|k, _| k.function_name() == crate::sky_functions::PACKAGE);

    let result2 = eval();
    assert!(!result2.has_error(), "{result2:?}");

    assert_eq!(
        validation_count.load(std::sync::atomic::Ordering::SeqCst),
        2
    );
}

// Java: PackageFunctionTest.veryBrokenPackagePostsDoneToProgressReceiver
#[test]
fn very_broken_package_posts_done_to_progress_receiver() {
    let s = setup();
    // Note: syntax error (recovered), non-existent .bzl file.
    file(&s, "pkg/BUILD", "load('//does_not:exist.bzl', 'broken'");

    let (result, events) = eval(&s, "pkg");
    // assertThatEvaluationResult(result).hasErrorEntryForKeyThat(key): only returns a subject for
    // `result.getError(key)` and checks nothing (EvaluationResultSubject.java:53-57); nothing is
    // chained on it here, so no assertion.
    let _ = result.get_error(&SkyKey::new(key("pkg")));
    assert!(
        messages(&events)
            .iter()
            .any(|m| m.contains("syntax error at 'newline': expected ,")),
        "{:?}",
        messages(&events)
    );
    // getSkyframeExecutor().getPackageProgressReceiver().progressState()
    assert_eq!(
        s.config.package_progress.progress_state(),
        ("1 packages loaded".to_owned(), String::new())
    );
}

// Java: PackageFunctionTest.testInvalidPackage
#[test]
fn test_invalid_package() {
    let mut s = setup();
    file(&s, "pkg/BUILD", "filegroup(name='foo', srcs=['foo.sh'])");
    file(&s, "pkg/foo.sh", "");
    // Java mocks PackageValidator.validate (the test case's delegating validator).
    s.config.package_factory =
        Arc::new(blaze_packages::build::package_factory::PackageFactory::new(
            s.config.rule_class_provider.clone(),
            blaze_packages::package::PackageSettings::default(),
            Arc::new(FailingValidator {
                name: "pkg",
                message: "no good",
            }),
            // Java: com/google/devtools/build/lib/packages/PackageFactory.java:104 PackageFactory.BuilderForTesting.packageOverheadEstimator (NOOP_ESTIMATOR)
            blaze_packages::package::package_overhead_estimator::NOOP_ESTIMATOR.clone(),
        ));

    let (result, events) = eval(&s, "pkg");
    let ex = result
        .get_error(&SkyKey::new(key("pkg")))
        .expect("an error")
        .exception_as::<NoSuchPackageException>()
        .expect("a NoSuchPackageException")
        .clone();
    assert_eq!(ex.kind(), NoSuchPackageKind::InvalidPackage);
    assert!(
        ex.get_message().contains("no such package 'pkg': no good"),
        "{}",
        ex.get_message()
    );
    assert!(
        messages(&events)
            .iter()
            .any(|m| m.contains("warning event")),
        "{:?}",
        messages(&events)
    );
}

// Java: PackageFunctionTest.evaluatePackageoidToException
fn evaluate_package_to_exception(setup: &TestSetup, pkg: &str) -> NoSuchPackageException {
    let (result, _) = eval(setup, pkg);
    let error = result.get_error(&SkyKey::new(key(pkg))).expect("an error");
    error
        .exception_as::<NoSuchPackageException>()
        .expect("a NoSuchPackageException")
        .clone()
}

fn messages(events: &StoredEventHandler) -> Vec<String> {
    events
        .get_events()
        .iter()
        .map(|e| e.get_message().into_owned())
        .collect()
}

#[test]
fn test_valid_package() {
    let s = setup();
    file(&s, "pkg/BUILD", "filegroup(name = 'foo')");
    let pkg = valid_package_without_errors(&s, "pkg");
    assert!(pkg.get_targets().contains_key("foo"));
}

#[test]
fn test_load_ok() {
    let s = setup();
    file(&s, "p/a.bzl", "a = 1; b = 1; d = 1");
    file(&s, "p/subdir/a.bzl", "c = 1; e = 1");
    file(
        &s,
        "p/BUILD",
        "load(\"//p:a.bzl\", \"d\")\n\
         load(\"//p:subdir/a.bzl\", \"e\")\n\
         load(\":a.bzl\", \"a\")\n\
         load(\"a.bzl\", \"b\")\n\
         load(\"subdir/a.bzl\", \"c\")\n",
    );
    valid_package_without_errors(&s, "p");
}

#[test]
fn test_load_bad_label() {
    let s = setup();
    file(&s, "p/BUILD", "load('this\tis not a label', 'a')");
    let (_, events) = eval(&s, "p");
    let messages = messages(&events);
    assert!(
        messages.iter().any(|m| m.contains(
            "in load statement: invalid target name 'this<?>is not a label': target names may \
             not contain non-printable characters"
        )),
        "{:?}",
        messages
    );
}

#[test]
fn test_recursive_glob_never_matches_package_directory() {
    let s = setup();
    file(
        &s,
        "foo/BUILD",
        "[filegroup(name = x + '-matched') for x in glob(['**'], exclude_directories = 0)]",
    );
    file(&s, "foo/bar", "");
    let pkg = valid_package_without_errors(&s, "foo");
    assert_eq!(
        pkg.get_target("bar-matched").unwrap().get_name(),
        "bar-matched"
    );
    assert!(pkg.get_target("-matched").is_err());
}

#[test]
fn test_package_loading_error_on_missing_build_file_single_package_path() {
    let s = setup();
    file(&s, "foo/bar", "");
    // There is no foo/BUILD file, but we enforce loading package 'foo'.
    let ex = evaluate_package_to_exception(&s, "foo");
    assert!(
        ex.get_message().contains(
            "BUILD file not found in any of the following directories. Add a BUILD file to a \
             directory to mark it as a package.\n - foo"
        ),
        "{}",
        ex.get_message()
    );
    assert_eq!(ex.kind(), NoSuchPackageKind::BuildFileNotFound);
    assert_eq!(
        ex.get_detailed_exit_code().code,
        blaze_packages::exceptions::FailureCode::PackageLoading(
            PackageLoadingCode::BuildFileMissing
        )
    );
}

#[test]
fn test_labels_crosses_subpackage_boundaries_single_subpackage_crossing() {
    let s = setup();
    file(&s, "pkg/foo/BUILD", "exports_files(['sub/bar/blah'])");
    file(&s, "pkg/foo/sub/BUILD", "");
    let (pkg, events) = valid_package(&s, "pkg/foo");
    assert!(pkg.contains_errors());
    let messages = messages(&events);
    assert!(
        messages.iter().any(|m| m.contains(
            "Label '//pkg/foo:sub/bar/blah' is invalid because 'pkg/foo/sub' is a subpackage; \
             perhaps you meant to put the colon here: '//pkg/foo/sub:bar/blah'?"
        )),
        "{:?}",
        messages
    );
}

#[test]
fn test_glob_allow_empty_function_param() {
    let s = setup();
    file(&s, "pkg/BUILD", "x = glob(['*.foo'], allow_empty=True)");
    let (pkg, events) = valid_package(&s, "pkg");
    assert!(!pkg.contains_errors());
    assert!(events.get_events().is_empty(), "{:?}", messages(&events));
}

#[test]
fn test_non_existing_starlark_extension() {
    let s = setup();
    file(
        &s,
        "test/starlark/BUILD",
        "load('//test/starlark:bad_extension.bzl', 'some_symbol')",
    );
    let ex = evaluate_package_to_exception(&s, "test/starlark");
    let expected_msg = "error loading package 'test/starlark': cannot load \
                        '//test/starlark:bad_extension.bzl': no such file";
    assert_eq!(ex.get_message(), expected_msg);
    assert_eq!(
        ex.get_detailed_exit_code().code,
        blaze_packages::exceptions::FailureCode::PackageLoading(
            PackageLoadingCode::ImportStarlarkFileError
        )
    );
}

// Not a Java test: `//external` is rejected before anything else.
#[test]
fn external_package_is_not_available() {
    let s = setup();
    let ex = evaluate_package_to_exception(&s, "external");
    assert_eq!(
        ex.get_message(),
        "no such package 'external': //external package is not available since the \
         WORKSPACE file is deprecated, please migrate to Bzlmod. See \
         https://bazel.build/external/migration#bind-targets."
    );
}

// Not a Java test: a syntax error yields a package in error with one event per error.
#[test]
fn syntax_error_gives_package_in_error() {
    let s = setup();
    file(&s, "pkg/BUILD", "filegroup(name = 'a'\n");
    let (pkg, events) = valid_package(&s, "pkg");
    assert!(pkg.contains_errors());
    assert!(!events.get_events().is_empty());
}

// ---------------------------------------------------------------------------------------------
// Tests on `PackageLoadingTestCase`.
// ---------------------------------------------------------------------------------------------

// Java: PackageFunctionTest.evaluatePackageoidToException, with the events it reported.
fn exception_and_events(
    t: &PackageLoadingTestCase,
    pkg: &str,
) -> (NoSuchPackageException, Vec<Event>) {
    let (result, events) = t.evaluate_package(pkg);
    assert!(result.has_error(), "{:?}", result);
    let ex = result
        .get_error(&SkyKey::new(key(pkg)))
        .expect("an error")
        .exception_as::<NoSuchPackageException>()
        .expect("a NoSuchPackageException")
        .clone();
    (ex, events)
}

fn assert_package_loading_code(ex: &NoSuchPackageException, code: PackageLoadingCode) {
    assert_eq!(
        ex.get_detailed_exit_code().code,
        blaze_packages::exceptions::FailureCode::PackageLoading(code)
    );
}

// Java: PackageFunctionTest.assertSrcs (`containsExactlyElementsIn(expected).inOrder()`).
fn assert_srcs(
    pkg: &crate::tests::package_loading_test_case::LoadedPackage,
    target_name: &str,
    expected: &[&str],
) {
    assert_eq!(pkg.label_list_attr(target_name, "srcs"), expected);
}

const DISALLOW_EMPTY_GLOB_MESSAGE: &str = "glob pattern '*.foo' didn't match anything, but \
     allow_empty is set to False (the default value of allow_empty can be set with \
     --incompatible_disallow_empty_glob).";

const ALL_EXCLUDED_GLOB_MESSAGE: &str = "all files in the glob have been excluded, but \
     allow_empty is set to False (the default value of allow_empty can be set with \
     --incompatible_disallow_empty_glob).";

// Java: PackageFunctionTest.testGlobOrderStable
#[test]
fn test_glob_order_stable() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "foo/BUILD",
        &["filegroup(name = 'foo', srcs = glob(['**/*.txt']))"],
    );
    t.scratch_file("foo/b.txt", &[]);
    t.scratch_file("foo/c/c.txt", &[]);
    let pkg = t.get_package_without_errors("foo");
    assert_srcs(&pkg, "foo", &["//foo:b.txt", "//foo:c/c.txt"]);
    t.scratch_file("foo/d.txt", &[]);
    let pkg = t.get_package_without_errors("foo");
    assert_srcs(
        &pkg,
        "foo",
        &["//foo:b.txt", "//foo:c/c.txt", "//foo:d.txt"],
    );
}

// Java: PackageFunctionTest.testGlobOrderStableWithNonSkyframeAndSkyframeComponents
// (`resetEvaluator()` and the second `preparePackageLoading` are what every load does here).
#[test]
fn test_glob_order_stable_with_non_skyframe_and_skyframe_components() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "foo/BUILD",
        &["filegroup(name = 'foo', srcs = glob(['*.txt']))"],
    );
    t.scratch_file("foo/b.txt", &[]);
    t.scratch_file("foo/a.config", &[]);
    assert_srcs(
        &t.get_package_without_errors("foo"),
        "foo",
        &["//foo:b.txt"],
    );
    t.scratch_file(
        "foo/BUILD",
        &["filegroup(name = 'foo', srcs = glob(['*.txt', '*.config']))"],
    );
    assert_srcs(
        &t.get_package_without_errors("foo"),
        "foo",
        &["//foo:a.config", "//foo:b.txt"],
    );
    t.scratch_file(
        "foo/BUILD",
        &["filegroup(name = 'foo', srcs = glob(['*.txt', '*.config'])) # comment"],
    );
    assert_srcs(
        &t.get_package_without_errors("foo"),
        "foo",
        &["//foo:a.config", "//foo:b.txt"],
    );
    assert_srcs(
        &t.get_package_without_errors("foo"),
        "foo",
        &["//foo:a.config", "//foo:b.txt"],
    );
}

// Java: PackageFunctionTest.globEscapesAt
#[test]
fn glob_escapes_at() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "foo/BUILD",
        &["filegroup(name = 'foo', srcs = glob(['*.txt']))"],
    );
    t.scratch_file("foo/@f.txt", &[]);
    assert_srcs(
        &t.get_package_without_errors("foo"),
        "foo",
        &["//foo:@f.txt"],
    );

    t.scratch_file(
        "foo/BUILD",
        &["filegroup(name = 'foo', srcs = glob(['*.txt'])) # comment"],
    );
    assert_srcs(
        &t.get_package_without_errors("foo"),
        "foo",
        &["//foo:@f.txt"],
    );
}

// Java: PackageFunctionTest.testGlobWithExternalSymlink. Not ported: `assertThat(fooPkg2)
// .isNotEqualTo(fooPkg)` (every load here builds a new package, so it would hold trivially).
#[test]
fn test_glob_with_external_symlink() {
    let t = PackageLoadingTestCase::new();
    let build_file = [
        "filegroup(",
        "    name = \"foo\",",
        "    srcs = glob([\"*.sh\"]),",
        ")",
        "",
        "filegroup(",
        "    name = \"bar\",",
        "    srcs = glob([\"link.sh\"]),",
        ")",
        "",
        "filegroup(",
        "    name = \"baz\",",
        "    srcs = glob([\"subdir_link/*.txt\"]),",
        ")",
    ];
    t.scratch_file("foo/BUILD", &build_file);
    t.scratch_file("foo/ordinary.sh", &[]);
    // Java `scratch.file("../ops/target.txt")`: next to the workspace, outside of it.
    let external_target = t.setup.scratch.file("ops/target.txt", "");
    t.setup.scratch.symlink(
        &t.setup.ws("foo/link.sh"),
        external_target.get_path_string(),
    );
    t.setup.scratch.symlink(
        &t.setup.ws("foo/subdir_link"),
        external_target
            .get_parent_directory()
            .unwrap()
            .get_path_string(),
    );
    let foo_pkg = t.get_package_without_errors("foo");
    assert_srcs(&foo_pkg, "foo", &["//foo:link.sh", "//foo:ordinary.sh"]);
    assert_srcs(&foo_pkg, "bar", &["//foo:link.sh"]);
    assert_srcs(&foo_pkg, "baz", &["//foo:subdir_link/target.txt"]);

    let mut build_file_2 = build_file.to_vec();
    build_file_2[3] = ")  #comment";
    t.scratch_file("foo/BUILD", &build_file_2);
    let foo_pkg_2 = t.get_package_without_errors("foo");
    assert_srcs(&foo_pkg_2, "foo", &["//foo:link.sh", "//foo:ordinary.sh"]);
    assert_srcs(&foo_pkg_2, "bar", &["//foo:link.sh"]);
    assert_srcs(&foo_pkg_2, "baz", &["//foo:subdir_link/target.txt"]);
}

// Java: PackageFunctionTest.testTransitiveStarlarkDepsStoredInPackage
#[test]
fn test_transitive_starlark_deps_stored_in_package() {
    let mut t = PackageLoadingTestCase::new();
    t.scratch_file("foo/BUILD", &["load('//bar:ext.bzl', 'a')"]);
    t.scratch_file("bar/BUILD", &[]);
    t.scratch_file(
        "bar/ext.bzl",
        &["load(\"//baz:ext.scl\", \"b\")", "", "a = b"],
    );
    t.scratch_file("baz/BUILD", &[]);
    t.scratch_file("baz/ext.scl", &["b = 1"]);
    t.scratch_file("qux/BUILD", &[]);
    t.scratch_file("qux/ext.bzl", &["c = 1"]);
    t.set_build_language_options(&["--experimental_enable_scl_dialect=true"]);

    let pkg = t.get_package_without_errors("foo");
    assert_eq!(
        loaded_starlark_files(&pkg.package),
        ["//bar:ext.bzl", "//baz:ext.scl"]
    );

    t.scratch_file(
        "bar/ext.bzl",
        &["load(\"//qux:ext.bzl\", \"c\")", "", "a = c"],
    );
    let pkg = t.get_package_without_errors("foo");
    assert_eq!(
        loaded_starlark_files(&pkg.package),
        ["//bar:ext.bzl", "//qux:ext.bzl"]
    );
}

// Java `getOrComputeTransitivelyLoadedStarlarkFiles()` under `containsExactly` (no order).
fn loaded_starlark_files(pkg: &Package) -> Vec<String> {
    let mut files: Vec<String> = pkg
        .get_declarations()
        .get_or_compute_transitively_loaded_starlark_files()
        .iter()
        .map(|l| l.to_string())
        .collect();
    files.sort();
    files
}

// Java: PackageFunctionTest.testNonExistingStarlarkExtensionFromExtension
#[test]
fn test_non_existing_starlark_extension_from_extension() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "test/starlark/extension.bzl",
        &[
            "load(\"//test/starlark:bad_extension.bzl\", \"some_symbol\")",
            "",
            "a = \"a\"",
        ],
    );
    t.scratch_file(
        "test/starlark/BUILD",
        &["load('//test/starlark:extension.bzl', 'a')"],
    );
    let ex = t.get_package_exception("test/starlark");
    assert_eq!(
        ex.get_message(),
        format!(
            "error loading package 'test/starlark': at {}:1:6: cannot load \
             '//test/starlark:bad_extension.bzl': no such file",
            t.workspace_path("test/starlark/extension.bzl")
        )
    );
    assert_package_loading_code(&ex, PackageLoadingCode::ImportStarlarkFileError);
}

// Java: PackageFunctionTest.testBuiltinsInjectionFailure
#[test]
fn test_builtins_injection_failure() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_builtins_bzl_path=tools/builtins_staging"]);
    t.scratch_file(
        "tools/builtins_staging/exports.bzl",
        &[
            "1 // 0  # <-- dynamic error",
            "exported_toplevels = {}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    t.scratch_file("pkg/BUILD", &[]);

    let ex = t.get_package_exception("pkg");
    assert_eq!(
        ex.get_message(),
        "error loading package 'pkg': Internal error while loading Starlark builtins: Failed to \
         load builtins sources: initialization of module 'exports.bzl' (internal) failed"
    );
    assert_package_loading_code(&ex, PackageLoadingCode::BuiltinsInjectionFailure);
}

// Java: PackageFunctionTest.testLoadFromExternalPackage
#[test]
fn test_load_from_external_package() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("p/BUILD", &["load('//external:file.bzl', 'a')"]);
    let (_, events) = t.evaluate_package("p");
    assert_contains_event(
        &events,
        "Starlark files may not be loaded from the //external package",
    );
}

// Java: PackageFunctionTest.testLoadWithoutBzlSuffix
#[test]
fn test_load_without_bzl_suffix() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("p/BUILD", &["load('//p:file.starlark', 'a')"]);
    let (_, events) = t.evaluate_package("p");
    assert_contains_event(
        &events,
        "The label must reference a file with extension \".bzl\"",
    );
}

// Java: PackageFunctionTest.testBzlVisibilityViolation
#[test]
fn test_bzl_visibility_violation() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);
    t.scratch_file("a/BUILD", &["load(\"//b:foo.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file("b/foo.bzl", &["visibility(\"private\")", "x = 1"]);

    let (ex, events) = exception_and_events(&t, "a");
    assert!(
        ex.get_message().contains(
            "error loading package 'a': file //a:BUILD contains .bzl load visibility violations"
        ),
        "{}",
        ex.get_message()
    );
    assert_package_loading_code(&ex, PackageLoadingCode::ImportStarlarkFileError);
    assert_contains_event(
        &events,
        "Starlark file //b:foo.bzl is not visible for loading from package //a.",
    );
}

// Java: PackageFunctionTest.testBzlVisibilityViolationDemotedToWarningWhenBreakGlassFlagIsSet
#[test]
fn test_bzl_visibility_violation_demoted_to_warning_when_break_glass_flag_is_set() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&[
        "--experimental_bzl_visibility=true",
        "--check_bzl_visibility=false",
    ]);
    t.scratch_file("a/BUILD", &["load(\"//b:foo.bzl\", \"x\")"]);
    t.scratch_file("b/BUILD", &[]);
    t.scratch_file("b/foo.bzl", &["visibility(\"private\")", "x = 1"]);

    let pkg = t.get_package_without_errors("a");
    pkg.assert_contains_event(
        "Starlark file //b:foo.bzl is not visible for loading from package //a.",
    );
    pkg.assert_contains_event("Continuing because --nocheck_bzl_visibility is active");
}

// Java: PackageFunctionTest.testVisibilityCallableNotAvailableInBUILD
#[test]
fn test_visibility_callable_not_available_in_build() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);
    t.scratch_file("a/BUILD", &["visibility(\"public\")"]);
    let (_, events) = t.evaluate_package("a");
    assert_contains_event(&events, "name 'visibility' is not defined");
}

// Java: PackageFunctionTest.testVisibilityCallableErroneouslyInvokedInBUILD
#[test]
fn test_visibility_callable_erroneously_invoked_in_build() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_bzl_visibility=true"]);
    t.scratch_file(
        "a/BUILD",
        &["load(\":helper.bzl\", \"helper\")", "", "helper()"],
    );
    t.scratch_file(
        "a/helper.bzl",
        &["def helper():", "    visibility(\"public\")"],
    );
    let (_, events) = t.evaluate_package("a");
    assert_contains_event(
        &events,
        "visibility() can only be used during .bzl initialization (top-level evaluation)",
    );
}

// Regression test for the two ugly consequences of a bug where GlobFunction incorrectly matched
// dangling symlinks.
// Java: PackageFunctionTest.testIncrementalSkyframeHybridGlobbingOnDanglingSymlink. Each load is
// from scratch here, so the Skyframe cache hits and change pruning the Java test is about are not
// exercised; the assertions on each load are kept. Not ported: `assertThat(newPkg)
// .isNotSameInstanceAs(pkg)` (every load here builds a new package, so it would hold trivially).
#[test]
fn test_incremental_skyframe_hybrid_globbing_on_dangling_symlink() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("foo/BUILD", &["exports_files(glob(['*.txt']))"]);
    t.scratch_file("foo/existing.txt", &[]);
    t.setup
        .scratch
        .symlink(&t.setup.ws("foo/dangling.txt"), "nope");

    let pkg = t.get_package_without_errors("foo");
    assert!(!pkg.package.contains_errors());
    assert_eq!(pkg.target("existing.txt").get_name(), "existing.txt");
    assert!(pkg.package.get_target("dangling.txt").is_err());

    t.scratch_file(
        "foo/BUILD",
        &[
            "exports_files(glob([\"*.txt\"]))",
            "#some-irrelevant-comment",
        ],
    );

    let pkg2 = t.get_package_without_errors("foo");
    assert!(!pkg2.package.contains_errors());
    assert_eq!(pkg2.target("existing.txt").get_name(), "existing.txt");
    assert!(pkg2.package.get_target("dangling.txt").is_err());
    // One consequence of the bug was that dangling symlinks were matched by globs evaluated by
    // Skyframe globbing, meaning there would incorrectly be corresponding targets in packages
    // that had skyframe cache hits during skyframe hybrid globbing.

    t.scratch_file("foo/nope", &[]);

    let new_pkg = t.get_package_without_errors("foo");
    assert!(!new_pkg.package.contains_errors());
    assert_eq!(new_pkg.target("existing.txt").get_name(), "existing.txt");
    // Another consequence of the bug is that change pruning would incorrectly cut off changes that
    // caused a dangling symlink potentially matched by a glob to come into existence.
    assert_eq!(new_pkg.target("dangling.txt").get_name(), "dangling.txt");
}

// Java: PackageFunctionTest.testPackageLoadingErrorOnMissingBuildFile_multiplePackagePath
#[test]
fn test_package_loading_error_on_missing_build_file_multiple_package_path() {
    let mut t = PackageLoadingTestCase::new();
    t.scratch_file("foo/bar", &[]);
    // Java `scratch.dir("/ws2")`: a second root next to the workspace.
    t.setup.scratch.file("ws2/foo/bar", "");
    let other_root_dir = t.setup.scratch.path("ws2").get_path_string().to_owned();
    let root_directory = t.setup.workspace().get_path_string().to_owned();
    t.set_package_options(|o| {
        o.package_path = vec![root_directory.clone(), other_root_dir.clone()];
    });

    // There is no foo/BUILD file under both `package_path`s foo directory, but we enforce loading
    // package 'foo'.
    let ex = t.get_package_exception("foo");
    let message = ex.get_message();
    assert!(
        message.contains(
            "BUILD file not found in any of the following directories. Add a BUILD file to a \
             directory to mark it as a package."
        ),
        "{message}"
    );
    // Print the absolute directory paths if multiple `package_path`s are provided.
    assert!(
        message.contains(&format!("- {root_directory}/foo")),
        "{message}"
    );
    assert!(
        message.contains(&format!("- {other_root_dir}/foo")),
        "{message}"
    );
    assert_eq!(ex.kind(), NoSuchPackageKind::BuildFileNotFound);
    assert_package_loading_code(&ex, PackageLoadingCode::BuildFileMissing);
}

// Java: PackageFunctionTest.testLabelsCrossesSubpackageBoundaries_complexSubpackageCrossing
#[test]
fn test_labels_crosses_subpackage_boundaries_complex_subpackage_crossing() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/foo/BUILD",
        &[
            "exports_files([\"sub11/sub12/blah1\"])",
            "",
            "exports_files([\"sub21/sub22/blah2\"])",
        ],
    );
    t.scratch_file("pkg/foo/sub11/BUILD", &[]);
    t.scratch_file("pkg/foo/sub11/sub12/BUILD", &[]);
    t.scratch_file("pkg/foo/sub21/BUILD", &[]);
    t.scratch_file("pkg/foo/sub21/sub22/BUILD", &[]);

    let pkg = t.get_package("pkg/foo");
    assert!(pkg.package.contains_errors());

    // Only the deepest package that crosses subpackage boundary should be displayed in the error
    // message.
    pkg.assert_contains_event(
        "Label '//pkg/foo:sub11/sub12/blah1' is invalid because 'pkg/foo/sub11/sub12' is a \
         subpackage; perhaps you meant to put the colon here: '//pkg/foo/sub11/sub12:blah1'?",
    );
    pkg.assert_contains_event(
        "Label '//pkg/foo:sub21/sub22/blah2' is invalid because 'pkg/foo/sub21/sub22' is a \
         subpackage; perhaps you meant to put the colon here: '//pkg/foo/sub21/sub22:blah2'?",
    );
    assert_eq!(pkg.error_events().len(), 2, "{:#?}", pkg.error_events());
}

// Java: PackageFunctionTest.testGlobAllowEmpty_paramValueMustBeBoolean
#[test]
fn test_glob_allow_empty_param_value_must_be_boolean() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("pkg/BUILD", &["x = glob(['*.foo'], allow_empty = 5)"]);
    let pkg = t.get_package("pkg");
    pkg.assert_contains_event("expected boolean for argument `allow_empty`, got `5`");
}

// Java: PackageFunctionTest.testGlobAllowEmpty_starlarkOption
#[test]
fn test_glob_allow_empty_starlark_option() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--incompatible_disallow_empty_glob=false"]);
    t.scratch_file("pkg/BUILD", &["x = glob(['*.foo'])"]);
    let pkg = t.get_package("pkg");
    assert!(!pkg.package.contains_errors());
    pkg.assert_no_events();
}

// Java: PackageFunctionTest.testGlobDisallowEmpty_functionParam_wasNonEmptyAndBecomesEmpty
#[test]
fn test_glob_disallow_empty_function_param_was_non_empty_and_becomes_empty() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("pkg/BUILD", &["x = glob(['*.foo'], allow_empty=False)"]);
    t.scratch_file("pkg/blah.foo", &[]);
    let pkg = t.get_package("pkg");
    assert!(!pkg.package.contains_errors());
    pkg.assert_no_events();

    t.delete_file("pkg/blah.foo");
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(DISALLOW_EMPTY_GLOB_MESSAGE);
}

// Java: PackageFunctionTest.testGlobDisallowEmpty_starlarkOption_wasNonEmptyAndBecomesEmpty
#[test]
fn test_glob_disallow_empty_starlark_option_was_non_empty_and_becomes_empty() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--incompatible_disallow_empty_glob=true"]);
    t.scratch_file("pkg/BUILD", &["x = glob(['*.foo'])"]);
    t.scratch_file("pkg/blah.foo", &[]);
    let pkg = t.get_package("pkg");
    assert!(!pkg.package.contains_errors());
    pkg.assert_no_events();

    t.delete_file("pkg/blah.foo");
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(DISALLOW_EMPTY_GLOB_MESSAGE);
}

// Java: PackageFunctionTest.testGlobDisallowEmpty_functionParam_wasEmptyAndStaysEmpty
#[test]
fn test_glob_disallow_empty_function_param_was_empty_and_stays_empty() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("pkg/BUILD", &["x = glob(['*.foo'], allow_empty=False)"]);
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(DISALLOW_EMPTY_GLOB_MESSAGE);

    t.scratch_file(
        "pkg/BUILD",
        &["x = glob(['*.foo'], allow_empty=False) #comment"],
    );
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(DISALLOW_EMPTY_GLOB_MESSAGE);
}

// Java: PackageFunctionTest.testGlobDisallowEmpty_starlarkOption_wasEmptyAndStaysEmpty
#[test]
fn test_glob_disallow_empty_starlark_option_was_empty_and_stays_empty() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--incompatible_disallow_empty_glob=true"]);
    t.scratch_file("pkg/BUILD", &["x = glob(['*.foo'])"]);
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(DISALLOW_EMPTY_GLOB_MESSAGE);

    t.scratch_file("pkg/BUILD", &["x = glob(['*.foo']) #comment"]);
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(DISALLOW_EMPTY_GLOB_MESSAGE);
}

// Java: PackageFunctionTest.testGlobDisallowEmpty_functionParam_wasEmptyDueToExcludeAndStaysEmpty
#[test]
fn test_glob_disallow_empty_function_param_was_empty_due_to_exclude_and_stays_empty() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/BUILD",
        &["x = glob(include=['*.foo'], exclude=['blah.*'], allow_empty=False)"],
    );
    t.scratch_file("pkg/blah.foo", &[]);
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(ALL_EXCLUDED_GLOB_MESSAGE);

    t.scratch_file(
        "pkg/BUILD",
        &["x = glob(include=['*.foo'], exclude=['blah.*'], allow_empty=False) # comment"],
    );
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(ALL_EXCLUDED_GLOB_MESSAGE);
}

// Java: PackageFunctionTest.testGlobDisallowEmpty_starlarkOption_wasEmptyDueToExcludeAndStaysEmpty
#[test]
fn test_glob_disallow_empty_starlark_option_was_empty_due_to_exclude_and_stays_empty() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--incompatible_disallow_empty_glob=true"]);
    t.scratch_file(
        "pkg/BUILD",
        &["x = glob(include=['*.foo'], exclude=['blah.*'])"],
    );
    t.scratch_file("pkg/blah.foo", &[]);
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(ALL_EXCLUDED_GLOB_MESSAGE);

    t.scratch_file(
        "pkg/BUILD",
        &["x = glob(include=['*.foo'], exclude=['blah.*']) # comment"],
    );
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(ALL_EXCLUDED_GLOB_MESSAGE);
}

// Java: PackageFunctionTest.testGlobDisallowEmpty_functionParam_wasEmptyAndBecomesNonEmpty
#[test]
fn test_glob_disallow_empty_function_param_was_empty_and_becomes_non_empty() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("pkg/BUILD", &["x = glob(['*.foo'], allow_empty=False)"]);
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(DISALLOW_EMPTY_GLOB_MESSAGE);

    t.scratch_file("pkg/blah.foo", &[]);
    let pkg = t.get_package("pkg");
    assert!(!pkg.package.contains_errors());
    pkg.assert_no_events();
}

// Java: PackageFunctionTest.testGlobDisallowEmpty_starlarkOption_wasEmptyAndBecomesNonEmpty
#[test]
fn test_glob_disallow_empty_starlark_option_was_empty_and_becomes_non_empty() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--incompatible_disallow_empty_glob=true"]);
    t.scratch_file("pkg/BUILD", &["x = glob(['*.foo'])"]);
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(DISALLOW_EMPTY_GLOB_MESSAGE);

    t.scratch_file("pkg/blah.foo", &[]);
    let pkg = t.get_package("pkg");
    assert!(!pkg.package.contains_errors());
    pkg.assert_no_events();
}

// Java: PackageFunctionTest.testPackageRecordsLoadedModules
#[test]
fn test_package_records_loaded_modules() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("p/BUILD", &["load('a.bzl', 'a'); load(':b.bzl', 'b')"]);
    t.scratch_file("p/a.bzl", &["load('c.bzl', 'c'); a = c"]);
    t.scratch_file("p/b.bzl", &["load(':c.bzl', 'c'); b = c"]);
    t.scratch_file("p/c.bzl", &["load(':d.bzl', 'd'); c = d"]);
    t.scratch_file("p/d.bzl", &["d = 0"]);

    // load p
    let p = t.get_package_without_errors("p");

    assert_eq!(
        loaded_starlark_files(&p.package),
        ["//p:a.bzl", "//p:b.bzl", "//p:c.bzl", "//p:d.bzl"]
    );
    assert_eq!(
        p.package
            .get_declarations()
            .count_transitively_loaded_starlark_files(),
        4
    );

    // Custom visitation: c.bzl is visited twice, but the second time we don't recurse, so d.bzl is
    // only visited once.
    let mut loads: Vec<String> = Vec::new();
    p.package
        .get_declarations()
        .visit_load_graph(&mut |load: &Label| -> Result<bool, ()> {
            let first_visit = !loads.contains(&load.to_string());
            loads.push(load.to_string());
            Ok(first_visit)
        })
        .unwrap();
    loads.sort();
    assert_eq!(
        loads,
        [
            "//p:a.bzl",
            "//p:b.bzl",
            "//p:c.bzl",
            "//p:c.bzl",
            "//p:d.bzl"
        ]
    );
}

// Java: PackageFunctionTest.testSymlinkCycleWithStarlarkExtension
#[test]
fn test_symlink_cycle_with_starlark_extension() {
    let t = PackageLoadingTestCase::new();
    t.setup
        .scratch
        .symlink(&t.setup.ws("test/starlark/extension.bzl"), "extension.bzl");
    t.scratch_file(
        "test/starlark/BUILD",
        &["load('//test/starlark:extension.bzl', 'a')"],
    );

    let ex = t.get_package_exception("test/starlark");
    assert_eq!(
        ex.get_message(),
        "error loading package 'test/starlark': Encountered error while reading extension file \
         'test/starlark/extension.bzl': Symlink cycle"
    );
    assert_package_loading_code(&ex, PackageLoadingCode::ImportStarlarkFileError);
}

// Java: PackageFunctionTest.testSymlinkCycleEncounteredWhileHandlingLabelCrossingSubpackageBoundaries
#[test]
fn test_symlink_cycle_encountered_while_handling_label_crossing_subpackage_boundaries() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("pkg/BUILD", &["exports_files(['sub/blah'])"]);
    let sub_build_file_path = t.workspace_path("pkg/sub/BUILD");
    t.setup
        .scratch
        .symlink(&t.setup.ws("pkg/sub/BUILD"), &sub_build_file_path);

    let (ex, events) = exception_and_events(&t, "pkg");
    assert_eq!(ex.kind(), NoSuchPackageKind::BuildFileNotFound);
    assert!(
        ex.get_message().contains(
            "no such package 'pkg/sub': Symlink cycle detected while trying to find BUILD file"
        ),
        "{}",
        ex.get_message()
    );
    assert_contains_event(&events, "circular symlinks detected");
}

// Regression test for b/206459361.
// Java: PackageFunctionTest.nonSkyframeGlobbingIOException_andLabelCrossingSubpackageBoundaries_withKeepGoing
#[test]
fn non_skyframe_globbing_io_exception_and_label_crossing_subpackage_boundaries_with_keep_going() {
    let t = PackageLoadingTestCase::new();
    // When a package's BUILD file and the relevant filesystem state is such that non-Skyframe
    // globbing will encounter an IOException due to a directory symlink cycle *and* the BUILD file
    // defines a target with a label that crosses subpackage boundaries,
    t.scratch_file(
        "pkg/BUILD",
        &[
            "exports_files([\"sub/blah\"])  # label crossing subpackage boundaries",
            "",
            "glob([\"globcycle/**/foo.txt\"])  # triggers non-Skyframe globbing error",
        ],
    );
    t.scratch_file("pkg/sub/BUILD", &[]);
    let pkg_globcycle_path = t.workspace_path("pkg/globcycle");
    t.setup
        .scratch
        .symlink(&t.setup.ws("pkg/globcycle"), &pkg_globcycle_path);
    // Java: `assertThrows(IOException.class, () -> pkgGlobcyclePath.statIfFound(FOLLOW))`.
    assert!(
        std::fs::metadata(&*blaze_util::string_encoding::internal_to_platform(
            &pkg_globcycle_path
        ))
        .is_err()
    );

    // ... and we evaluate the package with keepGoing == true, we expect the evaluation to fail with
    // the non-Skyframe globbing error, but for the label crossing event to *not* get added (because
    // the globbing IOException would put Package.Builder in a state on which we cannot run
    // handleLabelsCrossingSubpackagesAndPropagateInconsistentFilesystemExceptions).
    let (result, events) = t.evaluate_package_keep_going("pkg");
    let ex = result
        .get_error(&SkyKey::new(key("pkg")))
        .expect("an error entry for the package key")
        .exception_as::<NoSuchPackageException>()
        .expect("a NoSuchPackageException")
        .clone();
    assert!(
        ex.get_message()
            .contains(&format!("Symlink cycle: {pkg_globcycle_path}")),
        "{}",
        ex.get_message()
    );
    assert_does_not_contain_event(
        &events,
        "Label '//pkg:sub/blah' is invalid because 'pkg/sub' is a subpackage",
    );
}

// ---------------------------------------------------------------------------------------------
// PackageFunctionTest.PreludeTest. The prelude is `//tools/build_rules:prelude_bazel` (Java:
// `//tools/test_build_rules:test_prelude`).
// ---------------------------------------------------------------------------------------------

// Java: PackageFunctionTest.PreludeTest.testPreludeDefinedSymbolIsUsable
#[test]
fn test_prelude_defined_symbol_is_usable() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("tools/build_rules/BUILD", &[]);
    t.scratch_file("tools/build_rules/prelude_bazel", &["foo = 'FOO'"]);
    t.scratch_file("pkg/BUILD", &["print(foo)"]);

    let pkg = t.get_package_without_errors("pkg");
    pkg.assert_contains_event("FOO");
}

// Java: PackageFunctionTest.PreludeTest.testPreludeAutomaticallyReexportsLoadedSymbols
#[test]
fn test_prelude_automatically_reexports_loaded_symbols() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("tools/build_rules/BUILD", &[]);
    t.scratch_file(
        "tools/build_rules/prelude_bazel",
        &["load('//util:common.bzl', 'foo')"],
    );
    t.scratch_file("util/BUILD", &[]);
    t.scratch_file("util/common.bzl", &["foo = 'FOO'"]);
    t.scratch_file("pkg/BUILD", &["print(foo)"]);

    let pkg = t.get_package_without_errors("pkg");
    pkg.assert_contains_event("FOO");
}

// TODO(brandjon): Invert this test once the prelude is a module instead of a syntactic
// mutation on BUILD files.
// Java: PackageFunctionTest.PreludeTest.testPreludeCanExportUnderscoreSymbols
#[test]
fn test_prelude_can_export_underscore_symbols() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("tools/build_rules/BUILD", &[]);
    t.scratch_file("tools/build_rules/prelude_bazel", &["_foo = 'FOO'"]);
    t.scratch_file("pkg/BUILD", &["print(_foo)"]);

    let pkg = t.get_package_without_errors("pkg");
    pkg.assert_contains_event("FOO");
}

// Java: PackageFunctionTest.PreludeTest.testPreludeCanShadowUniversal
#[test]
fn test_prelude_can_shadow_universal() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("tools/build_rules/BUILD", &[]);
    t.scratch_file("tools/build_rules/prelude_bazel", &["len = 'FOO'"]);
    t.scratch_file("pkg/BUILD", &["print(len)"]);

    let pkg = t.get_package_without_errors("pkg");
    pkg.assert_contains_event("FOO");
}

// Java: PackageFunctionTest.PreludeTest.testPreludeCanShadowPredeclareds
#[test]
fn test_prelude_can_shadow_predeclareds() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("tools/build_rules/BUILD", &[]);
    t.scratch_file("tools/build_rules/prelude_bazel", &["cc_library = 'FOO'"]);
    t.scratch_file("pkg/BUILD", &["print(cc_library)"]);

    let pkg = t.get_package_without_errors("pkg");
    pkg.assert_contains_event("FOO");
}

// Java: PackageFunctionTest.PreludeTest.testPreludeCanShadowInjectedPredeclareds
#[test]
fn test_prelude_can_shadow_injected_predeclareds() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_builtins_bzl_path=tools/builtins_staging"]);
    t.scratch_file(
        "tools/builtins_staging/exports.bzl",
        &[
            "exported_toplevels = {}",
            "exported_rules = {\"cc_library\": \"BAR\"}",
            "exported_to_java = {}",
        ],
    );
    t.scratch_file("tools/build_rules/BUILD", &[]);
    t.scratch_file("tools/build_rules/prelude_bazel", &["cc_library = 'FOO'"]);
    t.scratch_file("pkg/BUILD", &["print(cc_library)"]);

    let pkg = t.get_package_without_errors("pkg");
    pkg.assert_contains_event("FOO");
}

// Java: PackageFunctionTest.PreludeTest.testPreludeSymbolCannotBeMutated
#[test]
fn test_prelude_symbol_cannot_be_mutated() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("tools/build_rules/BUILD", &[]);
    t.scratch_file("tools/build_rules/prelude_bazel", &["foo = ['FOO']"]);
    t.scratch_file("pkg/BUILD", &["foo.append('BAR')"]);

    let (_, events) = t.evaluate_package("pkg");
    assert_contains_event(&events, "trying to mutate a frozen list value");
}

// Java: PackageFunctionTest.PreludeTest.testPreludeCanAccessBzlDialectFeatures
#[test]
fn test_prelude_can_access_bzl_dialect_features() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("tools/build_rules/BUILD", &[]);
    // Test both bzl symbols and syntax (e.g. function defs).
    t.scratch_file(
        "tools/build_rules/prelude_bazel",
        &["def foo():", "    return native.glob"],
    );
    t.scratch_file("pkg/BUILD", &["print(foo())"]);

    let pkg = t.get_package_without_errors("pkg");
    // Prelude can access native.glob (though only a BUILD thread can call it).
    pkg.assert_contains_event("<built-in method glob of native value>");
}

// Java: PackageFunctionTest.PreludeTest.testPreludeNeedNotBePresent
#[test]
fn test_prelude_need_not_be_present() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("pkg/BUILD", &["print('FOO')"]);

    let pkg = t.get_package_without_errors("pkg");
    pkg.assert_contains_event("FOO");
}

// Java: PackageFunctionTest.PreludeTest.testPreludeNeedNotBePresent_evenWhenPackageIs
#[test]
fn test_prelude_need_not_be_present_even_when_package_is() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("tools/build_rules/BUILD", &[]);
    t.scratch_file("pkg/BUILD", &["print('FOO')"]);

    let pkg = t.get_package_without_errors("pkg");
    pkg.assert_contains_event("FOO");
}

// Java: PackageFunctionTest.PreludeTest.testPreludeFileNotRecognizedWithoutPackage
#[test]
fn test_prelude_file_not_recognized_without_package() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("tools/build_rules/prelude_bazel", &["foo = 'FOO'"]);
    t.scratch_file("pkg/BUILD", &["print(foo)"]);

    // The prelude file is not found without a corresponding package to contain it. BUILD files
    // get processed as if no prelude file is present.
    let (_, events) = t.evaluate_package("pkg");
    assert_contains_event(&events, "name 'foo' is not defined");
}

// Java: PackageFunctionTest.PreludeTest.testPreludeFailsWhenErrorInPreludeFile
#[test]
fn test_prelude_fails_when_error_in_prelude_file() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("tools/build_rules/BUILD", &[]);
    t.scratch_file(
        "tools/build_rules/prelude_bazel",
        &[
            "1//0", // <-- dynamic error
            "foo = 'FOO'",
        ],
    );
    t.scratch_file("pkg/BUILD", &["print(foo)"]);

    let (_, events) = t.evaluate_package("pkg");
    assert_contains_event(
        &events,
        &format!(
            "File \"{}\", line 1, column 2, in <toplevel>",
            t.workspace_path("tools/build_rules/prelude_bazel")
        ),
    );
    assert_contains_event(&events, "Error: integer division by zero");
}

// Java: PackageFunctionTest.PreludeTest.testPreludeWorksEvenWhenPreludePackageInError
#[test]
fn test_prelude_works_even_when_prelude_package_in_error() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "tools/build_rules/BUILD",
        &["1//0"], // <-- dynamic error
    );
    t.scratch_file("tools/build_rules/prelude_bazel", &["foo = 'FOO'"]);
    t.scratch_file("pkg/BUILD", &["print(foo)"]);

    // Succeeds because prelude loading is only dependent on the prelude package's existence, not
    // its evaluation.
    let pkg = t.get_package_without_errors("pkg");
    pkg.assert_contains_event("FOO");
}

// Java: PackageFunctionTest.symbolicMacroExpansion_onlyInFullPackages (MONOLITHIC_PACKAGE)
#[test]
fn symbolic_macro_expansion_only_in_full_packages() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "pkg/macro.bzl",
        &[
            "def legacy(name, visibility = None, **kwargs):",
            "    native.filegroup(name = name, visibility = visibility, **kwargs)",
            "",
            "symbolic = macro(",
            "    implementation = legacy,",
            ")",
        ],
    );
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":macro.bzl\", \"legacy\", \"symbolic\")",
            "legacy(name = \"target_in_legacy_macro\")",
            "symbolic(name = \"target_in_symbolic_macro\")",
        ],
    );
    let pkg = t.get_package_without_errors("pkg");
    assert!(
        pkg.package
            .get_targets()
            .contains_key("target_in_legacy_macro")
    );
    assert!(
        pkg.package
            .get_targets()
            .contains_key("target_in_symbolic_macro")
    );
}

// Java: PackageFunctionTest.package_withBadMacroImplementation (MONOLITHIC_PACKAGE)
#[test]
fn package_with_bad_macro_implementation() {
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
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(&format!(
        "Traceback (most recent call last):\n\
         \tFile \"{build}\", line 2, column 9, in <toplevel>\n\
         \t\tmy_macro(name = \"foo\")\n\
         \tFile \"{bzl}\", line 4, column 1, in my_macro\n\
         \t\tmy_macro = macro(implementation = _impl)\n\
         \tFile \"{bzl}\", line 3, column 9, in _impl\n\
         \t\tfail(\"fail fail fail\")\n\
         Error in fail: fail fail fail",
        build = t.workspace_path("pkg/BUILD"),
        bzl = t.workspace_path("pkg/my_macro.bzl"),
    ));
    assert_eq!(pkg.error_events().len(), 1, "{:?}", pkg.error_events());
}

// Java: PackageFunctionTest.package_withMacroNameConflict (MONOLITHIC_PACKAGE, inFinalizer
// false and true)
#[test]
fn package_with_macro_name_conflict() {
    for in_finalizer in [false, true] {
        let t = PackageLoadingTestCase::new();
        t.scratch_file(
            "pkg/my_macro.bzl",
            &[
                "def _impl(name, visibility):",
                "    native.filegroup(name = name + \"_bar\")",
                &format!(
                    "my_macro = macro(implementation = _impl, finalizer = {})",
                    if in_finalizer { "True" } else { "False" }
                ),
            ],
        );
        t.scratch_file(
            "pkg/BUILD",
            &[
                "load(\":my_macro.bzl\", \"my_macro\")",
                "genrule(name = \"foo_bar\", outs = [\"unused\"], cmd = \"touch $@\")",
                "my_macro(name = \"foo\")  # will try to create another target named \"foo_bar\"",
            ],
        );
        let pkg = t.get_package("pkg");
        assert!(pkg.package.contains_errors());
        pkg.assert_contains_event(&format!(
            "filegroup rule 'foo_bar' conflicts with existing genrule rule, defined at {}:2:8",
            t.workspace_path("pkg/BUILD")
        ));
    }
}

/// Java `preparePackageLoading(PACKAGE_FROM_PACKAGE_PIECES)`: lazy macro expansion for every
/// package (`LazyMacroExpansionPackages.ALL`).
fn lazy_test_case() -> PackageLoadingTestCase {
    let mut t = PackageLoadingTestCase::new();
    t.set_package_options(|o| {
        o.lazy_macro_expansion_packages =
            blaze_optdefs::command::package_options::LazyMacroExpansionPackages::All;
    });
    t
}

fn symbolic_macro_expansion_only_in_full_packages_files(t: &PackageLoadingTestCase) {
    t.scratch_file(
        "pkg/macro.bzl",
        &[
            "def legacy(name, visibility = None, **kwargs):",
            "    native.filegroup(name = name, visibility = visibility, **kwargs)",
            "",
            "symbolic = macro(",
            "    implementation = legacy,",
            ")",
        ],
    );
    t.scratch_file(
        "pkg/BUILD",
        &[
            "load(\":macro.bzl\", \"legacy\", \"symbolic\")",
            "legacy(name = \"target_in_legacy_macro\")",
            "symbolic(name = \"target_in_symbolic_macro\")",
        ],
    );
}

// Java: PackageFunctionTest.symbolicMacroExpansion_onlyInFullPackages (PACKAGE_PIECE_FOR_BUILD_FILE)
#[test]
fn symbolic_macro_expansion_only_in_full_packages_package_piece_for_build_file() {
    let t = PackageLoadingTestCase::new();
    symbolic_macro_expansion_only_in_full_packages_files(&t);
    let key = crate::package_pieces::PackagePieceForBuildFileKey(
        blaze_packages::package::PackagePieceIdentifierForBuildFile::new(
            PackageIdentifier::create_in_main_repo_str("pkg"),
        ),
    );
    let evaluator = t.setup.evaluator();
    let events = Arc::new(StoredEventHandler::new());
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(key.clone())],
        false,
        events.clone(),
    );
    assert!(!result.has_error(), "{result:?}");
    let piece = result.get(&key).unwrap().for_build_file.clone();
    assert!(!piece.contains_errors(), "{:?}", messages(&events));
    assert!(piece.get_targets().contains_key("target_in_legacy_macro"));
    assert!(!piece.get_targets().contains_key("target_in_symbolic_macro"));
}

// Java: PackageFunctionTest.symbolicMacroExpansion_onlyInFullPackages (PACKAGE_FROM_PACKAGE_PIECES)
#[test]
fn symbolic_macro_expansion_only_in_full_packages_package_from_package_pieces() {
    let t = lazy_test_case();
    symbolic_macro_expansion_only_in_full_packages_files(&t);
    let pkg = t.get_package_without_errors("pkg");
    assert!(
        pkg.package
            .get_targets()
            .contains_key("target_in_legacy_macro")
    );
    assert!(
        pkg.package
            .get_targets()
            .contains_key("target_in_symbolic_macro")
    );
}

// Java: PackageFunctionTest.package_withBadMacroImplementation (PACKAGE_FROM_PACKAGE_PIECES)
#[test]
fn package_with_bad_macro_implementation_package_from_package_pieces() {
    let t = lazy_test_case();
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
    let pkg = t.get_package("pkg");
    assert!(pkg.package.contains_errors());
    pkg.assert_contains_event(&format!(
        "Traceback (most recent call last):\n\
         \tFile \"{build}\", line 2, column 9, in <toplevel>\n\
         \t\tmy_macro(name = \"foo\")\n\
         \tFile \"{bzl}\", line 4, column 1, in my_macro\n\
         \t\tmy_macro = macro(implementation = _impl)\n\
         \tFile \"{bzl}\", line 3, column 9, in _impl\n\
         \t\tfail(\"fail fail fail\")\n\
         Error in fail: fail fail fail",
        build = t.workspace_path("pkg/BUILD"),
        bzl = t.workspace_path("pkg/my_macro.bzl"),
    ));
    assert_contains_event(
        &pkg.events,
        &format!(
            "ERROR {}: cannot compute package //pkg: error in package piece for macro //pkg:foo \
             defined by //pkg:my_macro.bzl%my_macro",
            t.workspace_path("pkg/BUILD")
        ),
    );
    assert_eq!(pkg.error_events().len(), 2, "{:?}", pkg.error_events());
}

// Java: PackageFunctionTest.package_withMacroNameConflict (PACKAGE_FROM_PACKAGE_PIECES, inFinalizer
// false and true)
#[test]
fn package_with_macro_name_conflict_package_from_package_pieces() {
    for in_finalizer in [false, true] {
        let t = lazy_test_case();
        t.scratch_file(
            "pkg/my_macro.bzl",
            &[
                "def _impl(name, visibility):",
                "    native.filegroup(name = name + \"_bar\")",
                &format!(
                    "my_macro = macro(implementation = _impl, finalizer = {})",
                    if in_finalizer { "True" } else { "False" }
                ),
            ],
        );
        t.scratch_file(
            "pkg/BUILD",
            &[
                "load(\":my_macro.bzl\", \"my_macro\")",
                "genrule(name = \"foo_bar\", outs = [\"unused\"], cmd = \"touch $@\")",
                "my_macro(name = \"foo\")  # will try to create another target named \"foo_bar\"",
            ],
        );
        let pkg = t.get_package("pkg");
        assert!(pkg.package.contains_errors());
        pkg.assert_contains_event(&format!(
            "filegroup rule 'foo_bar' conflicts with existing genrule rule, defined at {}:2:8",
            t.workspace_path("pkg/BUILD")
        ));
    }
}

// Java: PackageFunctionTest.testNonSkyframeGlobbingEncountersSymlinkCycleAndThrowsIOException
// (`globUnderSingleDep = true`; PORT: skipped (dead-at-pin): the MULTIPLE_GLOB_HYBRID run, see
// package_function.rs:518). The harness evaluates from scratch each time, so the reload after
// the BUILD file change is a second clean load; Java's `stubStatError` applies only to
// `globUnderSingleDep = false`.
#[test]
fn test_non_skyframe_globbing_encounters_symlink_cycle_and_throws_io_exception() {
    let mut t = PackageLoadingTestCase::new();
    let expected = format!("Symlink cycle: {}", t.workspace_path("foo/cycle"));
    for error in
        non_skyframe_globbing_encounters_symlink_cycle(&mut t, GlobbingStrategy::SingleGlobsHybrid)
    {
        // The result is a *non-transient* Skyframe error.
        assert!(!error.is_transitively_transient(), "{error:?}");
        // And that error is a NoSuchPackageException
        let e = error
            .exception_as::<NoSuchPackageException>()
            .expect("a NoSuchPackageException");
        // With a useful error message,
        assert!(
            e.get_message().contains(&expected),
            "{:?} does not contain {expected:?}",
            e.get_message()
        );
    }
}

/// [`test_non_skyframe_globbing_encounters_symlink_cycle_and_throws_io_exception`] with the
/// `NON_SKYFRAME` strategy (`--notrack_incremental_state`), which Java's test does not
/// parameterize. There is no GLOBS error to prefer, so the error is the non-Skyframe globber's
/// (PackageFunction.java:556-562: a cause that is neither a DetailedIOException nor a
/// SkyframeGlobbingIOException is TRANSIENT). Expected message: the oracle,
/// `build --notrack_incremental_state //cyc:all` (ws-oracle/cyc): "no such package 'cyc': error
/// globbing [cycle/**/foo.txt] op=FILES: [unix_jni.cc:382] <ws>/cyc/cycle (Too many levels of
/// symbolic links)", the same as with `--track_incremental_state`.
#[test]
fn non_skyframe_strategy_encounters_symlink_cycle_and_throws_io_exception() {
    let mut t = PackageLoadingTestCase::new();
    let expected = format!(
        "no such package 'foo': error globbing [cycle/**/foo.txt] op=FILES: [unix_jni.cc:382] {} \
         (Too many levels of symbolic links)",
        t.workspace_path("foo/cycle")
    );
    for error in
        non_skyframe_globbing_encounters_symlink_cycle(&mut t, GlobbingStrategy::NonSkyframe)
    {
        assert!(error.is_transitively_transient(), "{error:?}");
        let e = error
            .exception_as::<NoSuchPackageException>()
            .expect("a NoSuchPackageException");
        assert_eq!(e.get_message(), expected);
    }
}

/// The same symlink cycle with the default strategy and without keep_going (the oracle's
/// `build --nobuild //cyc:all`, ws-oracle/cyc; and the sweep thread's je-probe): the non-Skyframe
/// globbing error is thrown while GLOBS is not done yet, so GLOBS is never evaluated and no
/// "circular symlinks detected" is printed. Oracle: "no such package 'cyc': error globbing
/// [cycle/**/foo.txt] op=FILES: [unix_jni.cc:382] <ws>/cyc/cycle (Too many levels of symbolic
/// links)". (With keep_going, Java's evaluator runs PACKAGE again once GLOBS is done, and GLOBS's
/// "Symlink issue" error wins: the test above.)
#[test]
fn symlink_cycle_under_a_glob_without_keep_going_throws_the_non_skyframe_error() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("foo/BUILD", &["glob(['cycle/**/foo.txt'])"]);
    t.setup.scratch.symlink(&t.setup.ws("foo/cycle"), "cycle");
    let (result, events) = t.evaluate_package("foo");
    let error = result
        .get_error(&SkyKey::new(key("foo")))
        .expect("an error for //foo");
    let e = error
        .exception_as::<NoSuchPackageException>()
        .expect("a NoSuchPackageException");
    assert_eq!(
        e.get_message(),
        format!(
            "no such package 'foo': error globbing [cycle/**/foo.txt] op=FILES: [unix_jni.cc:382] \
             {} (Too many levels of symbolic links)",
            t.workspace_path("foo/cycle")
        )
    );
    assert!(
        !events
            .iter()
            .any(|e| e.get_message().contains("circular symlinks detected")),
        "{events:?}"
    );
}

/// The cpu-bound semaphore (Java `SkyframeExecutor.cpuBoundSemaphore`, handed to PACKAGE):
/// `PackageFactory.executeBuildFile` holds one permit while the BUILD file runs and `native.glob`
/// gives it back while it globs (`StarlarkNativeModule.runGlobOperation`). With one permit, a
/// package that globs loads (a glob that kept the permit would block nobody here, but the
/// count must balance), and every load, successful or not, gives the permit back.
#[test]
fn cpu_bound_semaphore_is_released_after_each_package() {
    let mut t = PackageLoadingTestCase::new();
    let semaphore = Arc::new(blaze_util::semaphore::Semaphore::new(1));
    t.setup.config.cpu_bound_semaphore = Some(semaphore.clone());
    t.scratch_file(
        "globs/BUILD",
        &["filegroup(name = 'fg', srcs = glob(['*.txt']))"],
    );
    t.scratch_file("globs/a.txt", &[]);
    t.scratch_file("broken/BUILD", &["fail('broken')"]);
    t.scratch_file("cycle/BUILD", &["glob(['cycle/**/foo.txt'])"]);
    t.setup.scratch.symlink(&t.setup.ws("cycle/cycle"), "cycle");

    let pkg = t.get_package_without_errors("globs");
    assert_eq!(pkg.label_list_attr("fg", "srcs"), ["//globs:a.txt"]);
    assert_eq!(semaphore.available_permits(), 1);

    let (result, _) = t.evaluate_package("broken");
    assert!(
        result
            .get(&key("broken"))
            .map(|v| v.get_package().contains_errors())
            .unwrap_or(true)
    );
    assert_eq!(semaphore.available_permits(), 1);

    let (result, _) = t.evaluate_package("cycle");
    assert!(result.has_error());
    assert_eq!(semaphore.available_permits(), 1);
}

/// Loads `//foo`, whose glob meets a directory symlink cycle, twice (the second time after a BUILD
/// file change) in keep-going mode with `strategy`, and returns the package's error each time.
fn non_skyframe_globbing_encounters_symlink_cycle(
    t: &mut PackageLoadingTestCase,
    strategy: GlobbingStrategy,
) -> Vec<blaze_skyframe::ErrorInfo> {
    t.setup.config.globbing_strategy = strategy;
    // When a package's BUILD file and the relevant filesystem state is such that non-Skyframe
    // globbing will encounter an IOException due to a directory symlink cycle,
    t.scratch_file("foo/BUILD", &["glob(['cycle/**/foo.txt'])"]);
    t.setup.scratch.symlink(&t.setup.ws("foo/cycle"), "cycle");
    let pkg_key = SkyKey::new(key("foo"));
    let mut errors = Vec::new();
    for build in [
        "glob(['cycle/**/foo.txt'])",
        "glob(['cycle/**/foo.txt']) # dummy comment to force package loading",
    ] {
        t.scratch_file("foo/BUILD", &[build]);
        // Then, when we evaluate the PackageValue node for the Package in keepGoing mode,
        let (result, _) = t.evaluate_package_keep_going("foo");
        errors.push(
            result
                .get_error(&pkg_key)
                .expect("an error for //foo")
                .clone(),
        );
    }
    errors
}

// Java: PackageFunctionTest.testGlobbingSkyframeDependencyStructure (MONOLITHIC_PACKAGE,
// `globUnderSingleDep = true`; PORT: skipped (dead-at-pin): the MULTIPLE_GLOB_HYBRID run, see
// package_function.rs:518).
#[test]
fn test_globbing_skyframe_dependency_structure() {
    let t = PackageLoadingTestCase::new();
    let pkg_root = Root::from_path(t.setup.workspace().clone());
    t.scratch_file(
        "foo/BUILD",
        &["glob(['dir/*.sh'])", "subpackages(include = ['subpkg/**'])"],
    );
    t.scratch_file("foo/dir/bar.sh", &[]);
    t.scratch_file("foo/dir/baz.sh", &[]);
    t.scratch_file("foo/subpkg/BUILD", &[]);

    let pkg_key = SkyKey::new(key("foo"));
    let evaluator = t.setup.evaluator();
    let events = Arc::new(StoredEventHandler::new());
    evaluate(&evaluator, vec![pkg_key.clone()], true, events);

    // The package subgraph with single Globs node looks like this:
    // PKG["foo"]
    //  |- GLOBS[["dir/*.sh", FILES], ["subpkg/**", SUBPACKAGES]]
    //      |- FILE["foo/dir"]
    //      |- DIRECTORY_LISTING["foo/dir"]
    //      |- PACKAGE_LOOKUP["foo/dir"]
    //      |- FILE["foo/subdir"]
    //      |- PACKAGE_LOOKUP["foo/subdir"]
    let globs_key = SkyKey::new(GlobsKey::key(
        PackageIdentifier::create_in_main_repo_str("foo"),
        pkg_root.clone(),
        [
            GlobRequest::create("dir/*.sh", GlobberOperation::Files).unwrap(),
            GlobRequest::create("subpkg/**", GlobberOperation::Subpackages).unwrap(),
        ],
    ));
    assert!(
        evaluator.get_direct_deps(&pkg_key).contains(&globs_key),
        "{:?}",
        evaluator.get_direct_deps(&pkg_key)
    );

    let globs_value = evaluator
        .get_value(&globs_key)
        .expect("a GLOBS value")
        .downcast::<GlobsValue>()
        .unwrap_or_else(|_| panic!("a GlobsValue"));
    let mut matches: Vec<String> = globs_value
        .get_matches()
        .iter()
        .map(|m| m.get_path_string().to_owned())
        .collect();
    matches.sort();
    assert_eq!(matches, ["dir/bar.sh", "dir/baz.sh", "subpkg"]);
    let globs_direct_deps = evaluator.get_direct_deps(&globs_key);
    let rooted =
        |rel: &str| RootedPath::to_rooted_path(pkg_root.clone(), &PathFragment::create(rel));
    for expected in [
        SkyKey::new(DirectoryListingKey::key(rooted("foo/dir"))),
        SkyKey::new(FileKey::key(rooted("foo/dir"))),
        SkyKey::new(FileKey::key(rooted("foo/subpkg"))),
        SkyKey::new(PackageLookupKey::key(
            PackageIdentifier::create_in_main_repo_str("foo/dir"),
        )),
        SkyKey::new(PackageLookupKey::key(
            PackageIdentifier::create_in_main_repo_str("foo/subpkg"),
        )),
    ] {
        assert!(
            globs_direct_deps.contains(&expected),
            "{expected:?} not in {globs_direct_deps:?}"
        );
    }
}

/// With the `NON_SKYFRAME` strategy (`--notrack_incremental_state`; Java
/// `PackageFunctionWithoutGlobDeps`) the package's globs are done by the non-Skyframe globber
/// alone: PACKAGE requests no GLOBS node, and the package is the same.
#[test]
fn non_skyframe_strategy_requests_no_globs_node() {
    let mut t = PackageLoadingTestCase::new();
    t.scratch_file(
        "foo/BUILD",
        &[
            "filegroup(name = 'fg', srcs = glob(['dir/*.sh']))",
            "subpackages(include = ['subpkg/**'])",
        ],
    );
    t.scratch_file("foo/dir/bar.sh", &[]);
    t.scratch_file("foo/dir/baz.sh", &[]);
    t.scratch_file("foo/subpkg/BUILD", &[]);
    let pkg_key = SkyKey::new(key("foo"));
    let has_globs = |evaluator: &blaze_skyframe::Evaluator| {
        evaluator
            .get_values()
            .keys()
            .any(|k| k.function_name() == crate::sky_functions::GLOBS)
    };

    for strategy in [
        GlobbingStrategy::SingleGlobsHybrid,
        GlobbingStrategy::NonSkyframe,
    ] {
        t.setup.config.globbing_strategy = strategy;
        let evaluator = t.setup.evaluator();
        let events = Arc::new(StoredEventHandler::new());
        let result = evaluate(&evaluator, vec![pkg_key.clone()], false, events);
        assert!(!result.has_error(), "{result:?}");
        let pkg = result.get(&key("foo")).unwrap().get_package().clone();
        assert!(!pkg.contains_errors());
        assert_srcs(
            &crate::tests::package_loading_test_case::LoadedPackage {
                package: pkg,
                events: Vec::new(),
            },
            "fg",
            &["//foo:dir/bar.sh", "//foo:dir/baz.sh"],
        );
        assert_eq!(
            has_globs(&evaluator),
            strategy == GlobbingStrategy::SingleGlobsHybrid,
            "{strategy:?}"
        );
        assert_eq!(
            evaluator
                .get_direct_deps(&pkg_key)
                .iter()
                .any(|k| k.function_name() == crate::sky_functions::GLOBS),
            strategy == GlobbingStrategy::SingleGlobsHybrid,
            "{strategy:?}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// The tests on Java's CustomInMemoryFs.
// ---------------------------------------------------------------------------------------------

/// Java `PackageFunctionTest.CustomInMemoryFs`: the stubs a test sets, by absolute path, read by
/// the hooks of a [`blaze_vfs::testing::FaultInjectingFileSystem`] over the real file system.
#[derive(Default)]
struct CustomFs {
    /// `stubbedStats`: `Ok(None)` is a stubbed null status, `Err` a stubbed `IOException`.
    stubbed_stats: parking_lot::Mutex<
        std::collections::HashMap<String, Result<Option<blaze_vfs::FileStatus>, String>>,
    >,
    /// `makeUnreadableAfterReaddir`.
    make_unreadable_after_readdir: parking_lot::Mutex<std::collections::HashSet<String>>,
    /// `pathsToErrorOnGetInputStream`.
    paths_to_error_on_get_input_stream:
        parking_lot::Mutex<std::collections::HashMap<String, String>>,
}

impl CustomFs {
    // Java: PackageFunctionTest.CustomInMemoryFs.stubStat
    fn stub_stat(&self, path: &str, stubbed_result: Option<blaze_vfs::FileStatus>) {
        self.stubbed_stats
            .lock()
            .insert(path.to_owned(), Ok(stubbed_result));
    }

    // Java: PackageFunctionTest.CustomInMemoryFs.stubStatError
    fn stub_stat_error(&self, path: &str, message: &str) {
        self.stubbed_stats
            .lock()
            .insert(path.to_owned(), Err(message.to_owned()));
    }

    // Java: PackageFunctionTest.CustomInMemoryFs.scheduleMakeUnreadableAfterReaddir
    fn schedule_make_unreadable_after_readdir(&self, path: &str) {
        self.make_unreadable_after_readdir
            .lock()
            .insert(path.to_owned());
    }

    // Java: PackageFunctionTest.CustomInMemoryFs.throwExceptionOnGetInputStream
    fn throw_exception_on_get_input_stream(&self, path: &str, message: &str) {
        self.paths_to_error_on_get_input_stream
            .lock()
            .insert(path.to_owned(), message.to_owned());
    }
}

/// [`setup`] on a [`CustomFs`] (Java `createFileSystem()` returns `new CustomInMemoryFs(...)`).
fn setup_with_custom_fs() -> (TestSetup, Arc<CustomFs>) {
    let fs = Arc::new(CustomFs::default());
    let (stat_fs, readdir_fs, input_fs) = (fs.clone(), fs.clone(), fs.clone());
    let scratch = crate::test_util::Scratch::with_file_system(move |delegate| {
        let readdir_delegate = delegate.clone();
        blaze_vfs::testing::FaultInjectingFileSystem::new(
            delegate,
            blaze_vfs::testing::Hooks {
                // Java: PackageFunctionTest.CustomInMemoryFs.statIfFound
                stat: Some(Box::new(move |path, _follow| {
                    stat_fs
                        .stubbed_stats
                        .lock()
                        .get(path)
                        .map(|stubbed| match stubbed {
                            Ok(Some(status)) => Ok(status.clone()),
                            Ok(None) => Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
                            Err(message) => Err(std::io::Error::other(message.clone())),
                        })
                })),
                // Java: PackageFunctionTest.CustomInMemoryFs.readdir
                readdir: Some(Box::new(move |path, follow| {
                    if !readdir_fs
                        .make_unreadable_after_readdir
                        .lock()
                        .contains(path)
                    {
                        return None;
                    }
                    let fragment = PathFragment::create(path);
                    let result = readdir_delegate.readdir(&fragment, follow);
                    readdir_delegate
                        .set_readable(&fragment, false)
                        .expect("setReadable");
                    Some(result)
                })),
                // Java: PackageFunctionTest.CustomInMemoryFs.getInputStream
                get_input_stream: Some(Box::new(move |path| {
                    input_fs
                        .paths_to_error_on_get_input_stream
                        .lock()
                        .get(path)
                        .map(|message| Err(std::io::Error::other(message.clone())))
                })),
                ..Default::default()
            },
        )
    });
    (
        TestSetup::with_bazel_rules_on(FakeRepos::default(), scratch),
        fs,
    )
}

/// The absolute path of `rel` in the workspace (Java `scratch.file(...)`'s `Path`).
fn ws_path(setup: &TestSetup, rel: &str) -> String {
    format!("{}/{}", setup.workspace().get_path_string(), rel)
}

// Java: PackageFunctionTest.testIOErrorLookingForSubpackageForLabelIsHandled
#[test]
fn test_io_error_looking_for_subpackage_for_label_is_handled() {
    let (s, fs) = setup_with_custom_fs();
    file(
        &s,
        "foo/BUILD",
        "filegroup(name = 'foo', srcs = ['bar/baz.sh'])",
    );
    file(&s, "foo/bar/BUILD", "");
    fs.stub_stat_error(&ws_path(&s, "foo/bar/BUILD"), "nope");

    let (result, events) = eval(&s, "foo");
    assert!(
        result.get_error(&SkyKey::new(key("foo"))).is_some(),
        "{result:?}"
    );
    assert!(
        messages(&events).iter().any(|m| m.contains("nope")),
        "{:#?}",
        messages(&events)
    );
}

// Java: PackageFunctionTest.testPackageLoadingErrorOnIOExceptionReadingBuildFile
#[test]
fn test_package_loading_error_on_io_exception_reading_build_file() {
    let (s, fs) = setup_with_custom_fs();
    file(&s, "foo/BUILD", "");
    fs.throw_exception_on_get_input_stream(&ws_path(&s, "foo/BUILD"), "nope");

    let ex = evaluate_package_to_exception(&s, "foo");
    assert!(ex.get_message().contains("nope"), "{}", ex.get_message());
    // hasCauseThat().isInstanceOf(IOException.class): the ported exception keeps the cause's
    // message.
    assert!(
        ex.get_cause().is_some_and(|c| c.contains("nope")),
        "{:?}",
        ex.get_cause()
    );
    assert_package_loading_code(&ex, PackageLoadingCode::BuildFileMissing);
    // ExitCode.BUILD_FAILURE follows from the code (blaze_packages' DetailedExitCode keeps the
    // code only).
}

// Java: PackageFunctionTest.testPackageLoadingErrorOnIOExceptionReadingBzlFile
#[test]
fn test_package_loading_error_on_io_exception_reading_bzl_file() {
    let (s, fs) = setup_with_custom_fs();
    file(&s, "foo/BUILD", "load('//foo:bzl.bzl', 'x')");
    file(&s, "foo/bzl.bzl", "");
    fs.throw_exception_on_get_input_stream(&ws_path(&s, "foo/bzl.bzl"), "nope");

    let ex = evaluate_package_to_exception(&s, "foo");
    assert!(ex.get_message().contains("nope"), "{}", ex.get_message());
    assert!(
        ex.get_cause().is_some_and(|c| c.contains("nope")),
        "{:?}",
        ex.get_cause()
    );
    assert_package_loading_code(&ex, PackageLoadingCode::ImportStarlarkFileError);
    // ExitCode.BUILD_FAILURE follows from the code (blaze_packages' DetailedExitCode keeps the
    // code only).
}

/// Java `evaluatePackageoidToException(pkg, keepGoing)` on an evaluator the test prepared (its
/// injections are applied at the start of the evaluation).
fn evaluate_package_to_exception_on(
    evaluator: &blaze_skyframe::Evaluator,
    pkg: &str,
    keep_going: bool,
) -> NoSuchPackageException {
    let result = evaluate(
        evaluator,
        vec![SkyKey::new(key(pkg))],
        keep_going,
        Arc::new(StoredEventHandler::new()),
    );
    result
        .get_error(&SkyKey::new(key(pkg)))
        .expect("an error")
        .exception_as::<NoSuchPackageException>()
        .expect("a NoSuchPackageException")
        .clone()
}

// Java: PackageFunctionTest.testPropagatesFilesystemInconsistencies
#[test]
fn test_propagates_filesystem_inconsistencies() {
    let (s, fs) = setup_with_custom_fs();
    let pkg_root = Root::from_path(s.workspace().clone());
    file(&s, "foo/BUILD", "");
    let evaluator = s.evaluator();

    // Our custom filesystem says that fooDir is neither a file nor directory nor symlink
    let inconsistent_file_status = blaze_vfs::FileStatus::new(0, 0, 0, 0, 0);
    fs.stub_stat(&ws_path(&s, "foo/BUILD"), Some(inconsistent_file_status));
    let pkg_rooted_path = RootedPath::to_rooted_path(pkg_root, &PathFragment::create("foo"));
    let foo_dir_value =
        crate::actions::file_state_value::FileStateValue::create_with_syscall_cache(
            &pkg_rooted_path,
            &blaze_vfs::syscall_cache::NoCache,
            None,
        )
        .expect("the state of foo");
    evaluator.inject(
        crate::file_state::FileStateKey::key(pkg_rooted_path),
        foo_dir_value,
    );

    let ex = evaluate_package_to_exception_on(&evaluator, "foo", false);
    let msg = ex.get_message();
    assert!(msg.contains("Inconsistent filesystem operations"), "{msg}");
    assert!(
        msg.contains(&format!(
            "according to stat, existing path {} is neither a file nor directory nor symlink.",
            ws_path(&s, "foo/BUILD")
        )),
        "{msg}"
    );
    // ExitCode.LOCAL_ENVIRONMENTAL_ERROR follows from the code.
    assert_package_loading_code(
        &ex,
        PackageLoadingCode::PersistentInconsistentFilesystemError,
    );
}

// Java: PackageFunctionTest.testPropagatesFilesystemInconsistencies_globbing
#[test]
fn test_propagates_filesystem_inconsistencies_globbing() {
    let (s, fs) = setup_with_custom_fs();
    let pkg_root = Root::from_path(s.workspace().clone());
    file(
        &s,
        "foo/BUILD",
        "filegroup(\n    name = \"foo\",\n    srcs = glob([\"bar/**/baz.sh\"]),\n)\n\n\
         x = 1 // 0\n", // causes 'foo' to be marked in error
    );
    file(&s, "foo/bar/baz/baz.sh", "");
    let evaluator = s.evaluator();

    // Our custom filesystem says "foo/bar/baz" does not exist but it also says that "foo/bar"
    // has a child directory "baz".
    fs.stub_stat(&ws_path(&s, "foo/bar/baz"), None);
    let bar_dir_rooted_path =
        RootedPath::to_rooted_path(pkg_root, &PathFragment::create("foo/bar"));
    evaluator.inject(
        crate::directory_listing::DirectoryListingStateKey::key(bar_dir_rooted_path),
        crate::directory_listing::DirectoryListingStateValue::create(vec![blaze_vfs::Dirent::new(
            "baz",
            blaze_vfs::dirent::DirentType::Directory,
        )]),
    );

    let ex = evaluate_package_to_exception_on(&evaluator, "foo", false);
    let msg = ex.get_message();
    assert!(msg.contains("Inconsistent filesystem operations"), "{msg}");
    assert!(
        msg.contains(&format!(
            "{} is no longer an existing directory",
            ws_path(&s, "foo/bar/baz")
        )),
        "{msg}"
    );
    // ExitCode.LOCAL_ENVIRONMENTAL_ERROR follows from the code.
    assert_package_loading_code(
        &ex,
        PackageLoadingCode::PersistentInconsistentFilesystemError,
    );
}

// Java: PackageFunctionTest.testDiscrepancyBetweenGlobbingErrors
#[test]
fn test_discrepancy_between_globbing_errors() {
    let (s, fs) = setup_with_custom_fs();
    file(
        &s,
        "foo/BUILD",
        "filegroup(name = 'foo', srcs = glob(['bar/*.sh']))",
    );
    file(&s, "foo/bar/baz.sh", "");
    let bar_dir = ws_path(&s, "foo/bar");
    fs.schedule_make_unreadable_after_readdir(&bar_dir);
    let evaluator = s.evaluator();

    let ex = evaluate_package_to_exception_on(
        &evaluator, "foo",
        // Use --keep_going, not --nokeep_going, semantics so as to exercise the situation we
        // want to exercise.
        //
        // In --nokeep_going semantics, the GlobValue node's error would halt normal evaluation
        // and trigger error bubbling. Then, during error bubbling we would freshly compute the
        // PackageValue node again, meaning we would do non-Skyframe globbing except this time
        // non-Skyframe globbing would encounter the io error, meaning there actually wouldn't
        // be a discrepancy.
        /* keep_going= */
        true,
    );
    // The test leaves the directory unreadable; make it readable again for the scratch cleanup.
    let _ = std::fs::set_permissions(
        &bar_dir,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    );
    let msg = ex.get_message();
    assert!(msg.contains("Inconsistent filesystem operations"), "{msg}");
    // The real file system's message carries the JNI prefix of Java's UnixFileSystem (the Java
    // test's InMemoryFileSystem has none).
    assert!(
        msg.contains(&format!(
            "Encountered error '[unix_jni.cc:562] {bar_dir} (Permission denied)'"
        )),
        "{msg}"
    );
    // ExitCode.LOCAL_ENVIRONMENTAL_ERROR follows from the code.
    assert_package_loading_code(
        &ex,
        PackageLoadingCode::TransientInconsistentFilesystemError,
    );
}

/// A test `PackageOverheadEstimator` answering a fixed overhead (Java: the mock's
/// `thenReturn(OptionalLong.of(42))`).
struct FixedOverheadEstimator(i64);

impl blaze_packages::package::package_overhead_estimator::PackageOverheadEstimator
    for FixedOverheadEstimator
{
    fn estimate_package_overhead(&self, _pkg: &blaze_packages::package::Packageoid) -> Option<i64> {
        Some(self.0)
    }
}

/// A test `PackageValidator` keeping the overhead of each package it validates (Java: the
/// mock's `ArgumentCaptor<Package>`).
struct OverheadCapturingValidator(std::sync::Mutex<Vec<Option<i64>>>);

impl blaze_packages::package::PackageValidator for OverheadCapturingValidator {
    fn validate(
        &self,
        pkg: &blaze_packages::package::Package,
        _metrics: &blaze_packages::package::package_loading_listener::Metrics,
        _event_handler: &dyn blaze_events::ExtendedEventHandler,
    ) -> Result<(), blaze_packages::package::InvalidPackageException> {
        self.0.lock().unwrap().push(pkg.get_package_overhead());
        Ok(())
    }
}

// Java: PackageFunctionTest.testPackageOverheadPassedToValidationLogic
#[test]
fn test_package_overhead_passed_to_validation_logic() {
    let mut s = setup();
    file(&s, "pkg/BUILD", "# Contents doesn't matter, it's all fake");

    let validator = Arc::new(OverheadCapturingValidator(
        std::sync::Mutex::new(Vec::new()),
    ));
    s.config.package_factory =
        Arc::new(blaze_packages::build::package_factory::PackageFactory::new(
            s.config.rule_class_provider.clone(),
            blaze_packages::package::PackageSettings::default(),
            validator.clone(),
            Arc::new(FixedOverheadEstimator(42)),
        ));

    let (result, _events) = eval(&s, "pkg");
    assert!(!result.has_error(), "{result:?}");

    let packages = validator.0.lock().unwrap();
    assert_eq!(packages.first().copied(), Some(Some(42)), "{packages:?}");
}
