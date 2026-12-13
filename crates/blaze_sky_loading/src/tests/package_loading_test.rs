//! Port of `src/test/java/com/google/devtools/build/lib/pkgcache/PackageLoadingTest.java`:
//! `testDeletedPackages` and the `getBuildFile_*` cases. `testDeletedPackages` runs on one kept
//! evaluator across the option changes, as the Java test's executor keeps its graph between
//! `setOptions` calls; with a new evaluator per command it would pass without
//! `SequencedSkyframeExecutor.setDeletedPackages`. The other cases of the class are not in this
//! file yet.

use std::sync::Arc;

use blaze_cmdline::{Label, PackageIdentifier};
use blaze_events::StoredEventHandler;
use blaze_events::{EventKind, ExtendedEventHandler};
use blaze_optdefs::command::package_options::{LazyMacroExpansionPackages, PackageOptions};
use blaze_options::Foreign;
use blaze_packages::exceptions::NoSuchPackageException;
use blaze_packages::package::{Package, PackagePieceIdentifier, Packageoid};
use blaze_packages::target::Target;
use blaze_skyframe::{Evaluator, SkyKey};

use crate::package_function::{PackageKey, SkyframePackageLocator};
use crate::package_manager::SkyframePackageManager;
use crate::test_util::evaluate;
use crate::tests::package_loading_test_case::{PackageLoadingTestCase, assert_contains_event};

/// Java `createBuildFile(workspace, packageName, targets...)`: `root` is the scratch directory of
/// a package path entry ("workspace" is `/workspace`, "otherroot" is `/otherroot`).
// Java: com/google/devtools/build/lib/pkgcache/PackageLoadingTest.java:461 (test) PackageLoadingTest.createBuildFile
fn create_build_file(t: &PackageLoadingTestCase, root: &str, package_name: &str, targets: &[&str]) {
    let mut lines = vec!["load('//test_defs:foo_library.bzl', 'foo_library')".to_owned()];
    for target in targets {
        lines.push(format!("foo_library(name='{target}')"));
    }
    t.setup
        .scratch
        .file(&format!("{root}/{package_name}/BUILD"), &lines.join("\n"));
}

/// The command's `PackageOptions` for `--package_path=/workspace:/otherroot` and the given
/// `--deleted_packages` (the list `CommaSeparatedPackageNameListConverter` makes of each value,
/// concatenated over the repeated option).
fn package_options(t: &PackageLoadingTestCase, deleted_packages: &[&str]) -> PackageOptions {
    let mut options = t.setup.package_options.clone().unwrap_or_default();
    options.package_path = vec![
        t.setup
            .scratch
            .path("workspace")
            .get_path_string()
            .to_owned(),
        t.setup
            .scratch
            .path("otherroot")
            .get_path_string()
            .to_owned(),
    ];
    options.deleted_packages = deleted_packages
        .iter()
        .map(|p| Foreign(PackageIdentifier::create_in_main_repo_str(p)))
        .collect();
    options
}

/// Java `setUpCacheWithTwoRootLocator()`. Its `setOptions` runs before the test's kept
/// evaluator exists (the evaluator is built with the package path's precomputed values).
// Java: com/google/devtools/build/lib/pkgcache/PackageLoadingTest.java:428 (test) PackageLoadingTest.setUpCacheWithTwoRootLocator
fn set_up_cache_with_two_root_locator(t: &mut PackageLoadingTestCase) {
    // Root 1:
    //   /a/BUILD
    //   /b/BUILD
    //   /c/d
    //   /c/e
    //
    // Root 2:
    //   /b/BUILD
    //   /c/BUILD
    //   /c/d/BUILD
    //   /f/BUILD
    //   /f/g
    //   /f/g/h/BUILD
    t.setup.scratch.dir("workspace");
    t.setup.scratch.dir("otherroot");

    create_build_file(t, "workspace", "a", &["foo.txt", "bar/foo.txt"]);
    create_build_file(t, "workspace", "b", &["foo.txt", "bar/foo.txt"]);

    t.setup.scratch.dir("workspace/c");
    t.setup.scratch.dir("workspace/c/d");
    t.setup.scratch.dir("workspace/c/e");

    create_build_file(
        t,
        "otherroot",
        "c",
        &["d", "d/foo.txt", "foo.txt", "bar/foo.txt", "e", "e/foo.txt"],
    );
    create_build_file(t, "otherroot", "c/d", &["foo.txt"]);
    create_build_file(
        t,
        "otherroot",
        "f",
        &["g/foo.txt", "g/h", "g/h/foo.txt", "foo.txt"],
    );
    create_build_file(t, "otherroot", "f/g/h", &["foo.txt"]);

    let options = package_options(t, &[]);
    t.setup.set_package_options(options);
}

/// Java `getPackage(packageName)` on the kept `evaluator`: the package, or the
/// `NoSuchPackageException`, with the events of the evaluation.
fn get_package(
    evaluator: &Evaluator,
    package_name: &str,
    events: &Arc<StoredEventHandler>,
) -> Result<Arc<Package>, NoSuchPackageException> {
    let key = PackageKey::key(PackageIdentifier::create_in_main_repo_str(package_name));
    let result = evaluate(
        evaluator,
        vec![SkyKey::new(key.clone())],
        false,
        events.clone(),
    );
    match result.get(&key) {
        Some(value) => Ok(value.get_package().clone()),
        None => Err(result
            .get_error(&SkyKey::new(key))
            .expect("an error")
            .exception_as::<NoSuchPackageException>()
            .expect("a NoSuchPackageException")
            .clone()),
    }
}

/// Java `getPackageManager()`: the package manager over the test's kept `evaluator`, sharing
/// the setup's package locator and deleted-package set.
fn package_manager(
    t: &PackageLoadingTestCase,
    evaluator: &Arc<Evaluator>,
) -> SkyframePackageManager {
    SkyframePackageManager::new(
        evaluator.clone(),
        SkyframePackageLocator {
            pkg_locator: t.setup.config.pkg_locator.clone(),
            deleted_packages: t.setup.config.deleted_packages.clone(),
            syscall_cache: t.setup.config.syscall_cache.clone(),
        },
    )
}

/// Java `assertLabelValidity(expected, labelString)`: `getTarget(label)` succeeds, or throws
/// `NoSuchPackageException` / `NoSuchTargetException`.
// Java: com/google/devtools/build/lib/pkgcache/PackageLoadingTest.java:473 (test) PackageLoadingTest.assertLabelValidity
fn assert_label_validity(
    evaluator: &Evaluator,
    events: &Arc<StoredEventHandler>,
    expected: bool,
    label_string: &str,
) {
    let label = Label::parse_canonical_unchecked(label_string);
    let (actual, error) =
        match get_package(evaluator, &label.get_package_name().to_string(), events) {
            Err(e) => (false, Some(e.get_message())),
            Ok(pkg) => match pkg.get_target(label.get_name()) {
                Ok(_) => (true, None),
                Err(e) => (false, Some(e.get_message().to_string())),
            },
        };
    assert_eq!(
        actual,
        expected,
        "assertLabelValidity({label_string}) {}",
        error.unwrap_or_default()
    );
}

/// Java `assertPackageLoadingFails(pkgName, expectedError)`. `assertContainsEvent` reads the
/// test's event collector (`FoundationTestCase.eventCollector`), which holds every event since
/// the test began, so the error reported by an earlier load of the package still counts when
/// this load is a cache hit.
// Java: com/google/devtools/build/lib/pkgcache/PackageLoadingTest.java:498 (test) PackageLoadingTest.assertPackageLoadingFails
fn assert_package_loading_fails(
    evaluator: &Evaluator,
    events: &Arc<StoredEventHandler>,
    pkg_name: &str,
    expected_error: &str,
) {
    let pkg = get_package(evaluator, pkg_name, events).expect("the package");
    assert!(pkg.contains_errors());
    assert_contains_event(&events.get_events(), expected_error);
}

// Java: PackageLoadingTest.testDeletedPackages
#[test]
fn test_deleted_packages() {
    let mut t = PackageLoadingTestCase::new();
    set_up_cache_with_two_root_locator(&mut t);
    create_build_file(&t, "workspace", "c", &["d/x", "e/x"]);
    create_build_file(&t, "workspace", "c/e", &["x"]);
    let evaluator = Arc::new(t.setup.evaluator());
    // The test's reporter: every event of the test (FoundationTestCase.eventCollector).
    let events = Arc::new(StoredEventHandler::new());
    let reporter: Arc<dyn ExtendedEventHandler> = events.clone();
    let c_d = PackageIdentifier::create_in_main_repo_str("c/d");
    // Now package c exists in both roots, and c/d exists in only in the second
    // root.  It's as if we've merged c and c/d in the first root.

    // c/d is still a subpackage--found in the second root:
    assert_eq!(
        get_package(&evaluator, "c/d", &events)
            .expect("c/d")
            .get_filename()
            .as_path(),
        t.setup.scratch.path("otherroot/c/d/BUILD")
    );

    // Subpackage labels are still valid...
    assert_label_validity(&evaluator, &events, true, "//c/d:foo.txt");
    assert_label_validity(&evaluator, &events, true, "//c/e:x");
    // ...and this crosses package boundaries:
    assert_label_validity(&evaluator, &events, false, "//c:d/x");
    assert_package_loading_fails(
        &evaluator,
        &events,
        "c",
        "Label '//c:d/x' is invalid because 'c/d' is a subpackage; have you deleted c/d/BUILD? \
         If so, use the --deleted_packages=c/d option",
    );

    assert!(package_manager(&t, &evaluator).is_package(&reporter, &c_d));

    let options = package_options(&t, &["c/d"]);
    t.setup.set_package_options_on(&evaluator, options);
    // PORT: Java's invalidatePackages() (ModifiedFileSet.EVERYTHING_MODIFIED) is not repeated
    // here: no file changes between the commands, so it changes no value.

    assert!(!package_manager(&t, &evaluator).is_package(&reporter, &c_d));

    // c/d is no longer a subpackage--even though there's a BUILD file in the
    // second root:
    let e = get_package(&evaluator, "c/d", &events).expect_err("NoSuchPackageException");
    assert_eq!(
        e.get_message(),
        "no such package 'c/d': Package is considered deleted due to --deleted_packages"
    );

    // Labels in the subpackage are no longer valid...
    assert_label_validity(&evaluator, &events, false, "//c/d:x");
    // ...and now d is just a subdirectory of c:
    assert_label_validity(&evaluator, &events, true, "//c:d/x");

    // Verify that multiple --deleted_packages options are concatenated
    let options = package_options(&t, &["c/d", "c/e"]);
    t.setup.set_package_options_on(&evaluator, options);

    assert_label_validity(&evaluator, &events, false, "//c/d:x");
    assert_label_validity(&evaluator, &events, false, "//c/e:x");
    assert_label_validity(&evaluator, &events, true, "//c:d/x");
    assert_label_validity(&evaluator, &events, true, "//c:e/x");

    // Verify that comma-separated values work, too
    let options = package_options(&t, &["c/d", "c/e"]);
    t.setup.set_package_options_on(&evaluator, options);

    assert_label_validity(&evaluator, &events, false, "//c/d:x");
    assert_label_validity(&evaluator, &events, false, "//c/e:x");
    assert_label_validity(&evaluator, &events, true, "//c:d/x");
    assert_label_validity(&evaluator, &events, true, "//c:e/x");
}

/// Java `setOptions("--experimental_lazy_macro_expansion_packages=*")` when the test parameter
/// `lazyMacroExpansion` is true.
fn set_lazy_macro_expansion(t: &mut PackageLoadingTestCase, lazy_macro_expansion: bool) {
    if lazy_macro_expansion {
        t.set_package_options(|o| {
            o.lazy_macro_expansion_packages = LazyMacroExpansionPackages::All;
        });
    }
}

// Java: com/google/devtools/build/lib/pkgcache/PackageLoadingTest.java:203 (test) PackageLoadingTest.createPkg1
fn create_pkg1(t: &PackageLoadingTestCase) {
    t.scratch_file(
        "pkg1/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'foo') # a BUILD file",
        ],
    );
}

fn contains_errors(packageoid: &Packageoid) -> bool {
    match packageoid {
        Packageoid::Package(pkg) => pkg.contains_errors(),
        Packageoid::PackagePiece(piece) => piece.contains_errors(),
    }
}

// Java: PackageLoadingTest.getBuildFile_basicFunctionality
fn get_build_file_basic_functionality(lazy_macro_expansion: bool) {
    let mut t = PackageLoadingTestCase::new();
    set_lazy_macro_expansion(&mut t, lazy_macro_expansion);
    create_pkg1(&t);
    let evaluator = Arc::new(t.setup.evaluator());
    let manager = package_manager(&t, &evaluator);
    let reporter = Arc::new(StoredEventHandler::new());
    let pkg1 = PackageIdentifier::create_in_main_repo_str("pkg1");
    let build_file = manager
        .get_package(reporter.clone(), &pkg1)
        .expect("pkg1")
        .get_build_file()
        .clone();
    assert_eq!(build_file.get_label().get_name(), "BUILD");
    let from_manager = manager
        .get_build_file_of_package(reporter.clone(), &pkg1)
        .expect("the BUILD file");
    assert!(Arc::ptr_eq(&from_manager, &build_file));
    let packageoid = Target::InputFile(build_file).get_packageoid();
    if lazy_macro_expansion {
        assert!(
            matches!(&packageoid, Packageoid::PackagePiece(piece)
                if matches!(piece.get_identifier(), PackagePieceIdentifier::ForBuildFile(_))),
            "{packageoid:?}"
        );
    } else {
        assert!(
            matches!(packageoid, Packageoid::Package(_)),
            "{packageoid:?}"
        );
    }
}

#[test]
fn get_build_file_basic_functionality_lazy_macro_expansion_false() {
    get_build_file_basic_functionality(false);
}

#[test]
fn get_build_file_basic_functionality_lazy_macro_expansion_true() {
    get_build_file_basic_functionality(true);
}

// Java: PackageLoadingTest.getBuildFile_onNonexistentPackage_failsCleanly
fn get_build_file_on_nonexistent_package_fails_cleanly(lazy_macro_expansion: bool) {
    let mut t = PackageLoadingTestCase::new();
    set_lazy_macro_expansion(&mut t, lazy_macro_expansion);
    let evaluator = Arc::new(t.setup.evaluator());
    let e = package_manager(&t, &evaluator)
        .get_package(
            Arc::new(StoredEventHandler::new()),
            &PackageIdentifier::create_in_main_repo_str("not-there"),
        )
        .expect_err("NoSuchPackageException");
    assert!(
        e.to_string()
            .contains("no such package 'not-there': BUILD file not found"),
        "{e}"
    );
}

#[test]
fn get_build_file_on_nonexistent_package_fails_cleanly_lazy_macro_expansion_false() {
    get_build_file_on_nonexistent_package_fails_cleanly(false);
}

#[test]
fn get_build_file_on_nonexistent_package_fails_cleanly_lazy_macro_expansion_true() {
    get_build_file_on_nonexistent_package_fails_cleanly(true);
}

// Java: PackageLoadingTest.getBuildFile_doesNotExpandMacrosInLazyMacroExpansionMode
fn get_build_file_does_not_expand_macros_in_lazy_macro_expansion_mode(lazy_macro_expansion: bool) {
    let mut t = PackageLoadingTestCase::new();
    set_lazy_macro_expansion(&mut t, lazy_macro_expansion);
    t.scratch_file(
        "pkg1/BUILD",
        &[
            "load(\":bad_macro.bzl\", \"bad_macro\")",
            "bad_macro(name = \"foo\")",
        ],
    );
    t.scratch_file(
        "pkg1/bad_macro.bzl",
        &[
            "def _impl(name, visibility):",
            "    fail(\"bad_macro is broken\")",
            "",
            "bad_macro = macro(implementation = _impl)",
        ],
    );
    let evaluator = Arc::new(t.setup.evaluator());
    // reporter.removeHandler(failFastHandler): the errors are collected, not fatal.
    let reporter = Arc::new(StoredEventHandler::new());
    let build_file = package_manager(&t, &evaluator)
        .get_build_file_of_package(
            reporter.clone(),
            &PackageIdentifier::create_in_main_repo_str("pkg1"),
        )
        .expect("the BUILD file");
    let packageoid = Target::InputFile(build_file).get_packageoid();
    // The test's eventCollector keeps EventKind.ERRORS_WARNINGS_AND_INFO (FoundationTestCase).
    let collected: Vec<String> = reporter
        .get_events()
        .iter()
        .filter(|e| EventKind::ERRORS_WARNINGS_AND_INFO.contains(e.get_kind()))
        .map(|e| e.get_message().into_owned())
        .collect();
    if lazy_macro_expansion {
        // In lazy mode, getBuildFile() doesn't expand bad_macro and doesn't encounter the fail().
        assert!(!contains_errors(&packageoid));
        assert!(collected.is_empty(), "unexpected events: {collected:#?}");
    } else {
        assert!(contains_errors(&packageoid));
        assert!(
            collected.iter().any(|m| m.contains("bad_macro is broken")),
            "no event contains \"bad_macro is broken\"; events: {collected:#?}"
        );
    }
}

#[test]
fn get_build_file_does_not_expand_macros_in_lazy_macro_expansion_mode_lazy_macro_expansion_false() {
    get_build_file_does_not_expand_macros_in_lazy_macro_expansion_mode(false);
}

#[test]
fn get_build_file_does_not_expand_macros_in_lazy_macro_expansion_mode_lazy_macro_expansion_true() {
    get_build_file_does_not_expand_macros_in_lazy_macro_expansion_mode(true);
}

// Java's valueLookupLock (SkyframeExecutor.java:424) is taken by the legacy entry points only:
// an evaluation proceeds while another thread holds it, and getPackage (:2840) waits for it.
#[test]
fn value_lookup_lock_is_taken_only_by_the_legacy_entry_points() {
    let t = PackageLoadingTestCase::new();
    create_pkg1(&t);
    let evaluator = Arc::new(t.setup.evaluator());
    let manager = package_manager(&t, &evaluator);
    let reporter: Arc<dyn ExtendedEventHandler> = Arc::new(StoredEventHandler::new());
    let pkg1 = PackageIdentifier::create_in_main_repo_str("pkg1");
    let timeout = std::time::Duration::from_secs(120);
    let guard = manager.value_lookup_lock();
    let (manager, reporter, pkg1) = (&manager, &reporter, &pkg1);
    std::thread::scope(|s| {
        let (evaluated, evaluated_rx) = std::sync::mpsc::channel();
        s.spawn(move || {
            manager
                .evaluate(
                    &[SkyKey::new(PackageKey::key(pkg1.clone()))],
                    /* keep_going= */ true,
                    crate::package_manager::DEFAULT_THREAD_COUNT,
                    reporter.clone(),
                )
                .expect("not interrupted");
            evaluated.send(()).unwrap();
        });
        evaluated_rx
            .recv_timeout(timeout)
            .expect("evaluate proceeds while valueLookupLock is held");

        let (loaded, loaded_rx) = std::sync::mpsc::channel();
        s.spawn(move || {
            manager.get_package(reporter.clone(), &pkg1).expect("pkg1");
            loaded.send(()).unwrap();
        });
        assert!(
            loaded_rx
                .recv_timeout(std::time::Duration::from_millis(500))
                .is_err(),
            "getPackage waits for valueLookupLock"
        );
        drop(guard);
        loaded_rx
            .recv_timeout(timeout)
            .expect("getPackage proceeds once valueLookupLock is released");
    });
}
