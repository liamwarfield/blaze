//! Target pattern resolution: TARGET_PATTERN and `SkyframeTargetPatternEvaluator`.
//!
//! Java: src/test/java/com/google/devtools/build/lib/skyframe/TargetPatternFunctionTest.java and
//! SkyframeTargetPatternEvaluatorTest.java (subset; the rest needs incremental invalidation and
//! test rules).

use std::sync::Arc;

use blaze_cmdline::TargetPattern;
use blaze_events::StoredEventHandler;

use crate::package_function::SkyframePackageLocator;
use crate::package_manager::SkyframePackageManager;
use crate::test_util::{FakeRepos, TestSetup};

fn setup() -> TestSetup {
    TestSetup::with_bazel_rules(FakeRepos::default())
}

fn file(setup: &TestSetup, rel: &str, contents: &str) {
    setup.scratch.file(&setup.ws(rel), contents);
}

fn manager(setup: &TestSetup) -> SkyframePackageManager {
    SkyframePackageManager::new(
        Arc::new(setup.evaluator()),
        SkyframePackageLocator {
            pkg_locator: setup.config.pkg_locator.clone(),
            deleted_packages: setup.config.deleted_packages.clone(),
            syscall_cache: setup.config.syscall_cache.clone(),
        },
    )
}

fn preload(setup: &TestSetup, pattern: &str) -> (Vec<String>, Arc<StoredEventHandler>) {
    let m = manager(setup);
    let events = Arc::new(StoredEventHandler::new());
    let result = m
        .preload_target_patterns(
            events.clone(),
            TargetPattern::default_parser(),
            &[pattern.to_owned()],
            true,
        )
        .expect("no error");
    let mut labels: Vec<String> = result[pattern]
        .iter()
        .map(|t| t.get_label().to_string())
        .collect();
    labels.sort();
    (labels, events)
}

#[test]
fn recursive_pattern_finds_targets_in_all_packages() {
    let s = setup();
    file(&s, "a/BUILD", "filegroup(name = 'x')");
    file(&s, "a/b/BUILD", "filegroup(name = 'y')");
    file(&s, "c/d.txt", "");
    let (labels, _) = preload(&s, "//...");
    assert_eq!(labels, vec!["//a/b:y", "//a:x"]);
}

#[test]
fn all_in_package_lists_rules_only() {
    let s = setup();
    file(&s, "a/BUILD", "filegroup(name = 'x', srcs = ['f.txt'])");
    file(&s, "a/f.txt", "");
    let (labels, _) = preload(&s, "//a:all");
    assert_eq!(labels, vec!["//a:x"]);
    let (labels, _) = preload(&s, "//a:*");
    assert_eq!(labels, vec!["//a:BUILD", "//a:f.txt", "//a:x"]);
}

#[test]
fn missing_package_is_skipped_with_error() {
    let s = setup();
    file(&s, "a/BUILD", "");
    let (labels, events) = preload(&s, "//nope:all");
    assert!(labels.is_empty());
    let messages: Vec<String> = events
        .get_events()
        .iter()
        .map(|e| e.get_message().into_owned())
        .collect();
    assert!(
        messages
            .iter()
            .any(|m| m.starts_with("Skipping '//nope:all': ")),
        "{:?}",
        messages
    );
}

// Not a Java test (RecursivePackageProvider.java:144 has none): the BUILD file of a pre-fetched
// package is that package's own (`getPackage(...).getBuildFile()`), and a package outside the
// map is a NoSuchPackageException (`getPackage` throws `new NoSuchPackageException(pkg, "")`).
#[test]
fn package_backed_provider_get_build_file() {
    use crate::target_pattern_function::{PackageBackedRecursivePackageProvider, ProviderError};
    use blaze_cmdline::PackageIdentifier;
    use blaze_packages::exceptions::NoSuchThingException;

    let s = setup();
    file(&s, "a/BUILD", "filegroup(name = 'x')");
    let a = PackageIdentifier::create_in_main_repo_str("a");
    let pkg = manager(&s)
        .get_package(Arc::new(StoredEventHandler::new()), &a)
        .expect("package a");
    let provider = PackageBackedRecursivePackageProvider::new(
        [(a.clone(), pkg.clone())].into_iter().collect(),
    );
    let events = StoredEventHandler::new();
    let build_file = provider
        .get_build_file(&events, &a)
        .expect("the BUILD file");
    assert!(Arc::ptr_eq(&build_file, pkg.get_build_file()));
    let missing = PackageIdentifier::create_in_main_repo_str("b");
    match provider.get_build_file(&events, &missing) {
        Err(ProviderError::NoSuchThing(NoSuchThingException::Package(e))) => {
            assert_eq!(e.get_package_id(), &missing);
        }
        Err(_) => panic!("not a NoSuchPackageException"),
        Ok(_) => panic!("a BUILD file for a package outside the map"),
    }
}
