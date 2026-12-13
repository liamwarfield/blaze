//! Port of `src/test/java/com/google/devtools/build/lib/pkgcache/PackageLoadingTest.java`:
//! `testDeletedPackages`. It runs on one kept evaluator across the option changes, as the Java
//! test's executor keeps its graph between `setOptions` calls; with a new evaluator per
//! command it would pass without `SequencedSkyframeExecutor.setDeletedPackages`. The other
//! cases of the class are not in this file yet.

use std::sync::Arc;

use blaze_cmdline::{Label, PackageIdentifier};
use blaze_events::StoredEventHandler;
use blaze_optdefs::command::package_options::PackageOptions;
use blaze_options::Foreign;
use blaze_packages::exceptions::NoSuchPackageException;
use blaze_packages::package::Package;
use blaze_skyframe::{Evaluator, SkyKey};

use crate::package_function::PackageKey;
use crate::package_lookup::PackageLookupKey;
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

/// Java `getPackageManager().isPackage(reporter, pkg)`: whether PACKAGE_LOOKUP finds the package.
// Java: com/google/devtools/build/lib/skyframe/SkyframePackageManager.java:113 SkyframePackageManager.isPackage
fn is_package(evaluator: &Evaluator, package_name: &str) -> bool {
    let key = PackageLookupKey::key(PackageIdentifier::create_in_main_repo_str(package_name));
    let events = Arc::new(StoredEventHandler::new());
    let result = evaluate(evaluator, vec![SkyKey::new(key.clone())], false, events);
    result.get(&key).expect("a value").package_exists()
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
    let evaluator = t.setup.evaluator();
    // The test's reporter: every event of the test (FoundationTestCase.eventCollector).
    let events = Arc::new(StoredEventHandler::new());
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

    assert!(is_package(&evaluator, "c/d"));

    let options = package_options(&t, &["c/d"]);
    t.setup.set_package_options_on(&evaluator, options);
    // PORT: Java's invalidatePackages() (ModifiedFileSet.EVERYTHING_MODIFIED) is not repeated
    // here: no file changes between the commands, so it changes no value.

    assert!(!is_package(&evaluator, "c/d"));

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
