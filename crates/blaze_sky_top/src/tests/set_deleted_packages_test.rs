//! Not a Java test: the executor's `setDeletedPackages` (SequencedSkyframeExecutor.java:373) and
//! the package manager over the server's graph, with the steps of
//! `SequencedSkyframeExecutorTest.testSetDeletedPackages` (that test itself is ported in
//! blaze_runtime's sequenced_skyframe_executor_test). The packages hold `filegroup`s where
//! Java's hold `cc_library`s: only the packages' existence is checked.

use std::sync::Arc;

use blaze_cmdline::PackageIdentifier;
use blaze_events::{ExtendedEventHandler, StoredEventHandler};
use blaze_sky_loading::package_manager::{CachingPackageLocator, SkyframePackageManager};

use crate::testing::BuildViewTestCase;

fn pkg(name: &str) -> PackageIdentifier {
    PackageIdentifier::create_in_main_repo_str(name)
}

fn assert_package(
    package_manager: &SkyframePackageManager,
    event_handler: &Arc<dyn ExtendedEventHandler>,
    name: &str,
    exists: bool,
) {
    assert_eq!(
        package_manager.is_package(event_handler, &pkg(name)),
        exists,
        "isPackage({name})"
    );
    assert_eq!(
        package_manager
            .get_build_file_for_package(&pkg(name))
            .is_some(),
        exists,
        "getBuildFileForPackage({name})"
    );
    assert_eq!(
        package_manager
            .get_package(event_handler.clone(), &pkg(name))
            .is_ok(),
        exists,
        "getPackage({name})"
    );
}

#[test]
fn set_deleted_packages_deletes_the_package_and_keeps_the_others() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "foo/bar/BUILD",
        &["filegroup(name = 'bar', srcs = ['bar.h'])\n"],
    );
    t.scratch.file(
        "foo/baz/BUILD",
        &["filegroup(name = 'baz', srcs = ['baz.h'])\n"],
    );
    let event_handler: Arc<dyn ExtendedEventHandler> = Arc::new(StoredEventHandler::new());
    let executor = t.skyframe_executor();
    let package_manager = executor.get_package_manager().clone();

    assert_package(&package_manager, &event_handler, "foo/bar", true);
    assert_package(&package_manager, &event_handler, "foo/baz", true);
    assert_package(&package_manager, &event_handler, "not/a/package", false);

    executor.set_deleted_packages([pkg("foo/bar")]);

    assert_package(&package_manager, &event_handler, "foo/bar", false);
    assert_package(&package_manager, &event_handler, "foo/baz", true);
    // The server's view of the same graph agrees.
    let server_package_manager = executor
        .incremental_state()
        .expect("the harness keeps the graph")
        .get_package_manager()
        .expect("a package manager over the server's graph");
    assert_package(&server_package_manager, &event_handler, "foo/bar", false);
    assert_package(&server_package_manager, &event_handler, "foo/baz", true);

    // Undeleting the package brings it back.
    executor.set_deleted_packages(std::iter::empty());
    assert_package(&package_manager, &event_handler, "foo/bar", true);
}
