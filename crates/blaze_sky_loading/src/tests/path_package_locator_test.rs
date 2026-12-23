//! Port of `src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java`.
//!
//! The fixture is `FoundationTestCase`'s: an in-memory file system, its scratch, the output base
//! `/usr/local/google/_blaze_jrluser/FAKEMD5/` and an event collector of errors, warnings and
//! info as the reporter's handler.

use std::sync::Arc;

use blaze_cmdline::PackageIdentifier;
use blaze_events::{EventCollector, EventKind};
use blaze_util::string_encoding::platform_to_internal;
use blaze_vfs::syscall_cache::NoCache;
use blaze_vfs::{
    DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, Path, PathFragment, Root,
};

use crate::pkgcache::PathPackageLocator;
use crate::skyframe_executor::bazel_skyframe_executor_constants::BUILD_FILES_BY_PRIORITY;
use crate::test_util::Scratch;

struct Fixture {
    scratch: Scratch,
    event_collector: EventCollector,
    build_bazel_file_1a: Path,
    build_file_1b: Path,
    build_file_2c: Path,
    build_file_2cd: Path,
    build_file_2f: Path,
    build_file_2fgh: Path,
    build_bazel_file_3a: Path,
    build_file_3b: Path,
    build_file_3ci: Path,
    root_dir1_workspace_file: Path,
    locator: PathPackageLocator,
    locator_with_symlinks: PathPackageLocator,
}

// Java: src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java:167 PathPackageLocatorTest.createBuildFile
// Java: src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java:171 PathPackageLocatorTest.createBuildFile
fn create_build_file(
    scratch: &Scratch,
    workspace: &Path,
    package_name: &str,
    dot_bazel: bool,
) -> Path {
    let build_file_name = if dot_bazel { "BUILD.bazel" } else { "BUILD" };
    scratch.file(&format!("{workspace}/{package_name}/{build_file_name}"), "")
}

/// `FileSystemUtils.ensureSymbolicLink(link, target)`: the parent directories, then the link.
fn ensure_symbolic_link(scratch: &Scratch, link: &Path, target: &Path) {
    scratch.symlink(link.get_path_string(), target.get_path_string());
}

impl Fixture {
    // Java: src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java:64 PathPackageLocatorTest.createFiles
    fn new() -> Fixture {
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        let scratch = Scratch::in_memory(fs);
        // Java: src/test/java/com/google/devtools/build/lib/testutil/FoundationTestCase.java:82 FoundationTestCase.initializeFileSystemAndDirectories
        let output_base = scratch.dir("/usr/local/google/_blaze_jrluser/FAKEMD5/");
        let root_directory = scratch.dir("/workspace");
        scratch.file(
            root_directory
                .get_relative_str("MODULE.bazel")
                .get_path_string(),
            "",
        );
        // Java: src/test/java/com/google/devtools/build/lib/testutil/FoundationTestCase.java:103 FoundationTestCase.initializeLogging
        // The reporter there sends to this collector and to the fail-fast handler, which acts on
        // errors only (FoundationTestCase.java:66); these tests report at most a warning, so the
        // collector is the handler.
        let event_collector = EventCollector::with_mask(EventKind::ERRORS_WARNINGS_AND_INFO);

        // Root 1:
        //   WORKSPACE
        //   /A/BUILD.bazel // the build file of the package
        //   /A/BUILD       // a dummy build file, not used
        //   /B/BUILD
        //   /C/I/BUILD
        //   /C/D
        //   /C/E
        //   /F/G         // a file, not a directory
        //
        // Root 2:
        //   WORKSPACE
        //   /B/BUILD
        //   /C/BUILD
        //   /C/D/BUILD
        //   /F/BUILD
        //   /F/G
        //   /F/G/H/BUILD
        //   /I/BUILD         // a directory, not a file
        //
        // Root 3:
        //   /usr/local/google/jrluser-foo/READONLY -> root4
        //
        // Root 4 (not a package root; root 3 points to it)
        //   /A -> root1/A
        //   /B/BUILD -> root1/B/BUILD
        //   /C/I/BUILD -> root1/C/I/BUILD
        //   /C/D -> root1/C/D
        //   /C/E -> root1/C/E
        //   /F/G -> root1/F/G
        //   /H/I -> root5/H/I
        //
        // Root 5 (pointed to by Root 4)
        //   /H/I/BUILD
        let root_dir1 = scratch.path("/home/user/src-foo/workspace");
        let root_dir2 = scratch.path("/somewhere/1234567/build/workspace");
        let root_dir3_parent_parent = scratch.path("/usr/local/google/jrluser-foo");
        let root_dir3 = root_dir3_parent_parent.get_relative_str("READONLY/workspace");
        let root_dir4_parent = scratch.path("/usr/local/symlinks/client_symlink_jrluser-foo");
        let root_dir4 = root_dir4_parent.get_relative_str("workspace");
        let root_dir5 = scratch.path("/foo/bar");

        let root_dir1_workspace_file = scratch.file(&format!("{root_dir1}/WORKSPACE"), "");
        let build_bazel_file_1a = create_build_file(&scratch, &root_dir1, "A", true);
        let build_file_1b = create_build_file(&scratch, &root_dir1, "B", false);
        create_build_file(&scratch, &root_dir1, "C/I", false);
        scratch.file(&format!("{}/F/G", root_dir1.get_path_string()), "");

        scratch.dir(root_dir1.get_relative_str("C").get_path_string());
        scratch.dir(root_dir1.get_relative_str("C/D").get_path_string());
        scratch.dir(root_dir1.get_relative_str("C/E").get_path_string());

        // Workspace file in rootDir2.
        scratch.file(&format!("{root_dir2}/WORKSPACE"), "");
        create_build_file(&scratch, &root_dir2, "B", false);
        let build_file_2c = create_build_file(&scratch, &root_dir2, "C", false);
        let build_file_2cd = create_build_file(&scratch, &root_dir2, "C/D", false);
        let build_file_2f = create_build_file(&scratch, &root_dir2, "F", false);
        let build_file_2fgh = create_build_file(&scratch, &root_dir2, "F/G/H", false);
        scratch.file(&format!("{}/C/I", root_dir2.get_path_string()), "");

        // Root3 just needs a symlink to 4
        ensure_symbolic_link(
            &scratch,
            &root_dir3_parent_parent.get_relative_str("READONLY"),
            &root_dir4_parent,
        );
        let build_bazel_file_3a = root_dir3.get_relative_str("A/BUILD.bazel");
        let build_file_3b = root_dir3.get_relative_str("B/BUILD");
        let build_file_3ci = root_dir3.get_relative_str("C/I/BUILD");

        // Root4
        for rel in [
            "A",
            "B/BUILD",
            "C/I/BUILD",
            "C/D/BUILD",
            "C/E/BUILD",
            "F/G/BUILD",
        ] {
            ensure_symbolic_link(
                &scratch,
                &root_dir4.get_relative_str(rel),
                &root_dir1.get_relative_str(rel),
            );
        }
        ensure_symbolic_link(
            &scratch,
            &root_dir4.get_relative_str("H/I"),
            &root_dir5.get_relative_str("H/I"),
        );

        // Root5
        create_build_file(&scratch, &root_dir5, "H/I", false);

        let locator = PathPackageLocator::new(
            Some(output_base.clone()),
            vec![Root::from_path(root_dir1), Root::from_path(root_dir2)],
            BUILD_FILES_BY_PRIORITY.to_vec(),
        );
        let locator_with_symlinks = PathPackageLocator::new(
            Some(output_base),
            vec![Root::from_path(root_dir3)],
            BUILD_FILES_BY_PRIORITY.to_vec(),
        );
        Fixture {
            scratch,
            event_collector,
            build_bazel_file_1a,
            build_file_1b,
            build_file_2c,
            build_file_2cd,
            build_file_2f,
            build_file_2fgh,
            build_bazel_file_3a,
            build_file_3b,
            build_file_3ci,
            root_dir1_workspace_file,
            locator,
            locator_with_symlinks,
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java:177 PathPackageLocatorTest.checkNoPackage
    fn check_no_package(&self, package_name: &str) {
        check_no_package(&self.locator, package_name);
    }

    // Java: src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java:269 PathPackageLocatorTest.setLocator
    fn set_locator(&mut self, root: &str) -> Path {
        let non_existent_root = self.scratch.path(root);
        // FileSystemUtils.getWorkingDirectory() (FileSystemUtils.java:253): the process's
        // working directory as an internal string; its `(FileSystem)` form (:245) is that path
        // on the scratch's file system.
        let cwd = std::env::current_dir().expect("the working directory");
        let working_directory = platform_to_internal(cwd.as_os_str()).into_owned();
        self.locator = PathPackageLocator::create(
            /* output_base= */ None,
            &[root.to_owned()],
            &self.event_collector,
            /* workspace= */ &PathFragment::create(&working_directory),
            /* client_working_directory= */ &self.scratch.fs.get_path(&working_directory),
            BUILD_FILES_BY_PRIORITY.to_vec(),
        );
        non_existent_root
    }

    fn create(
        &self,
        path_elements: &[&str],
        workspace: &Path,
        client_path: &Path,
    ) -> PathPackageLocator {
        let path_elements: Vec<String> = path_elements.iter().map(|e| e.to_string()).collect();
        PathPackageLocator::create(
            /* output_base= */ None,
            &path_elements,
            &self.event_collector,
            workspace.as_fragment(),
            client_path,
            BUILD_FILES_BY_PRIORITY.to_vec(),
        )
    }
}

// Java: src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java:181 PathPackageLocatorTest.checkNoPackage
fn check_no_package(locator: &PathPackageLocator, package_name: &str) {
    assert_eq!(
        locator.get_package_build_file_nullable(
            &PackageIdentifier::create_in_main_repo_str(package_name),
            &NoCache
        ),
        None,
        "{package_name}"
    );
}

fn build_file(locator: &PathPackageLocator, package_name: &str) -> Option<Path> {
    locator.get_package_build_file_nullable(
        &PackageIdentifier::create_in_main_repo_str(package_name),
        &NoCache,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java:189 PathPackageLocatorTest.testGetPackageBuildFile
#[test]
fn test_get_package_build_file() {
    let f = Fixture::new();
    let locator = &f.locator;
    assert_eq!(
        build_file(locator, "A"),
        Some(f.build_bazel_file_1a.clone())
    );
    assert_eq!(
        build_file(locator, "A"),
        Some(f.build_bazel_file_1a.clone())
    );
    assert_eq!(build_file(locator, "B"), Some(f.build_file_1b.clone()));
    assert_eq!(build_file(locator, "B"), Some(f.build_file_1b.clone()));
    assert_eq!(build_file(locator, "C"), Some(f.build_file_2c.clone()));
    assert_eq!(build_file(locator, "C"), Some(f.build_file_2c.clone()));
    assert_eq!(build_file(locator, "C/D"), Some(f.build_file_2cd.clone()));
    assert_eq!(build_file(locator, "C/D"), Some(f.build_file_2cd.clone()));
    f.check_no_package("C/E");
    assert_eq!(build_file(locator, "C/E"), None);
    assert_eq!(build_file(locator, "F"), Some(f.build_file_2f.clone()));
    f.check_no_package("F/G");
    assert_eq!(build_file(locator, "F/G"), None);
    assert_eq!(
        build_file(locator, "F/G/H"),
        Some(f.build_file_2fgh.clone())
    );
    assert_eq!(
        build_file(locator, "F/G/H"),
        Some(f.build_file_2fgh.clone())
    );
    f.check_no_package("I");
}

// Java: src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java:248 PathPackageLocatorTest.testGetPackageBuildFileWithSymlinks
#[test]
fn test_get_package_build_file_with_symlinks() {
    let f = Fixture::new();
    let locator = &f.locator_with_symlinks;
    assert_eq!(
        build_file(locator, "A"),
        Some(f.build_bazel_file_3a.clone())
    );
    assert_eq!(build_file(locator, "B"), Some(f.build_file_3b.clone()));
    assert_eq!(build_file(locator, "C/I"), Some(f.build_file_3ci.clone()));
    check_no_package(locator, "C/D");
}

// Java: src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java:265 PathPackageLocatorTest.testGetWorkspaceFile
#[test]
fn test_get_workspace_file() {
    let f = Fixture::new();
    assert_eq!(
        f.locator.get_workspace_file(&NoCache),
        Some(f.root_dir1_workspace_file.clone())
    );
}

// Java: src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java:284 PathPackageLocatorTest.nonexistentRoot
#[test]
fn nonexistent_root() {
    let mut f = Fixture::new();
    let non_existent_root1 = f.set_locator("/non/existent/1/workspace");
    create_build_file(&f.scratch, &non_existent_root1, "X", false);
    // Now the root exists, but the package isn't found.
    f.check_no_package("X");
}

// Java: src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java:293 PathPackageLocatorTest.testPathResolution
#[test]
fn test_path_resolution() {
    let f = Fixture::new();
    let workspace = f.scratch.dir("/some/path/to/workspace");
    let client_path = workspace.get_relative_str("somewhere/below/workspace");
    f.scratch.dir(client_path.get_path_string());
    let below_client = client_path.get_relative_str("below/client");
    f.scratch.dir(below_client.get_path_string());

    let below = client_path.get_relative_str("below");
    let path_elements = [
        "./below/client",        // Client-relative
        ".",                     // Client-relative
        "%workspace%/somewhere", // Workspace-relative
        // Absolute
        below.get_path_string(),
    ];
    assert_eq!(
        f.create(&path_elements, &workspace, &client_path)
            .get_path_entries(),
        &[
            Root::from_path(below_client),
            Root::from_path(client_path.clone()),
            Root::from_path(workspace.get_relative_str("somewhere")),
            Root::from_path(below),
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java:324 PathPackageLocatorTest.testRelativePathWarning
#[test]
fn test_relative_path_warning() {
    let f = Fixture::new();
    let workspace = f.scratch.dir("/some/path/to/workspace");

    // No warning if workspace == cwd.
    f.create(&["./foo"], &workspace, &workspace);
    assert_eq!(f.event_collector.count(), 0);

    f.create(&["./foo"], &workspace, &workspace.get_relative_str("foo"));
    assert_eq!(f.event_collector.count(), 1);
    // assertContainsEvent: an event whose message contains the text.
    assert!(
        f.event_collector.iter().any(|e| e
            .get_message()
            .contains("The package path element 'foo' will be taken relative")),
        "FAILED: events {:?}",
        f.event_collector
            .iter()
            .map(|e| e.get_message().into_owned())
            .collect::<Vec<_>>()
    );
}

/// Regression test for bug: "IllegalArgumentException in PathPackageLocator.create()"
// Java: src/test/java/com/google/devtools/build/lib/pkgcache/PathPackageLocatorTest.java:350 PathPackageLocatorTest.testDollarSigns
#[test]
fn test_dollar_signs() {
    let f = Fixture::new();
    let workspace = f.scratch.dir("/some/path/to/workspace$1");

    f.create(
        &["%workspace%/blabla"],
        &workspace,
        &workspace.get_relative_str("foo"),
    );
}
