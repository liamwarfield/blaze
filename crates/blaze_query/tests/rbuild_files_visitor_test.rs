//! Port of the JUnit test `RBuildFilesVisitorTest`: `getSkyKeysForFileFragments` against a
//! graph that knows a set of packages and a set of existing directories.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

use blaze_query::sky_query::rbuild_files::get_sky_keys_for_file_fragments;
use blaze_sky_loading::actions::FileStateValue;
use blaze_sky_loading::build_file_name::BuildFileName;
use blaze_sky_loading::directory_listing::{DirectoryListingKey, DirectoryListingStateKey};
use blaze_sky_loading::file::FileKey;
use blaze_sky_loading::file_state::FileStateKey;
use blaze_sky_loading::package_lookup::{PackageLookupKey, PackageLookupValue};
use blaze_sky_loading::sky_functions::{FILE_STATE, PACKAGE_LOOKUP};
use blaze_skyframe::{SkyError, SkyKey, SkyValue, WalkableGraph};
use blaze_vfs::{
    DigestHashFunction, FileSystemRef, InMemoryFileSystem, Path, PathFragment, Root, RootedPath,
};

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:59 RBuildFilesVisitorTest.fs
static FS: LazyLock<FileSystemRef> =
    LazyLock::new(|| Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256)));

/// One root for the whole test, as Java's static field: a `Root` is equal only to a root of the
/// same file system, so every key must be made under this one.
// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:61 RBuildFilesVisitorTest.root
static ROOT: LazyLock<Root> =
    LazyLock::new(|| Root::from_path(Path::create_from_str("/root/", &FS)));

fn root() -> Root {
    ROOT.clone()
}

/// The Java test's Mockito mock of `WalkableGraph`, with its `getSuccessfulValues` answer
/// (RBuildFilesVisitorTest.java:270-293) and a count of the calls for `verify`.
struct FakeGraph {
    root: Root,
    existing_packages: HashSet<PathFragment>,
    existing_directories: HashSet<PathFragment>,
    successful_values_calls: AtomicUsize,
}

impl WalkableGraph for FakeGraph {
    fn get_value(&self, key: &SkyKey) -> Option<SkyValue> {
        unreachable!("not stubbed in the Java test: getValue({key:?})")
    }

    // Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:265 RBuildFilesVisitorTest.getSkyKeysForFiles
    fn get_successful_values(&self, keys: &[SkyKey]) -> Vec<(SkyKey, SkyValue)> {
        self.successful_values_calls.fetch_add(1, Ordering::SeqCst);
        let mut result: Vec<(SkyKey, SkyValue)> = Vec::new();
        for key in keys {
            if key.function_name() == PACKAGE_LOOKUP {
                let fragment = key
                    .downcast::<PackageLookupKey>()
                    .expect("a PACKAGE_LOOKUP key")
                    .0
                    .get_package_fragment();
                if self.existing_packages.contains(fragment) {
                    let value: SkyValue = Arc::new(PackageLookupValue::success(
                        self.root.clone(),
                        BuildFileName::Build,
                    ));
                    result.push((key.clone(), value));
                }
            } else if key.function_name() == FILE_STATE {
                let fragment = key
                    .downcast::<FileStateKey>()
                    .expect("a FILE_STATE key")
                    .argument()
                    .get_root_relative_path();
                if self.existing_directories.contains(fragment) {
                    let value: SkyValue = Arc::new(FileStateValue::DIRECTORY_FILE_STATE_NODE);
                    result.push((key.clone(), value));
                }
            } else {
                panic!("Unexpected skyframe lookup: {key:?}");
            }
        }
        result
    }

    fn get_missing_and_exceptions(&self, keys: &[SkyKey]) -> Vec<(SkyKey, Option<SkyError>)> {
        unreachable!("not stubbed in the Java test: getMissingAndExceptions({keys:?})")
    }

    fn get_exception(&self, key: &SkyKey) -> Option<SkyError> {
        unreachable!("not stubbed in the Java test: getException({key:?})")
    }

    fn is_cycle(&self, key: &SkyKey) -> bool {
        unreachable!("not stubbed in the Java test: isCycle({key:?})")
    }

    fn get_direct_deps(&self, key: &SkyKey) -> Vec<SkyKey> {
        unreachable!("not stubbed in the Java test: getDirectDeps({key:?})")
    }

    fn get_reverse_deps(&self, keys: &[SkyKey]) -> Vec<(SkyKey, Vec<SkyKey>)> {
        unreachable!("not stubbed in the Java test: getReverseDeps({keys:?})")
    }
}

/// Calls `getSkyKeysForFileFragments` on the files in `path_fragments`, with a graph seeded with
/// successful package lookups for `existing_packages` and directory file states for
/// `existing_directories`. `include_ancestor_keys` is true exactly when `existing_directories`
/// is not empty. Returns the keys and the graph (for its call count).
// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:265 RBuildFilesVisitorTest.getSkyKeysForFiles
fn get_sky_keys_for_files(
    existing_packages: HashSet<PathFragment>,
    existing_directories: HashSet<PathFragment>,
    path_fragments: HashSet<PathFragment>,
) -> (HashSet<SkyKey>, FakeGraph) {
    let include_ancestor_keys = !existing_directories.is_empty();
    let graph = FakeGraph {
        root: root(),
        existing_packages,
        existing_directories,
        successful_values_calls: AtomicUsize::new(0),
    };
    let path_fragments: Vec<PathFragment> = path_fragments.into_iter().collect();
    let keys = get_sky_keys_for_file_fragments(&graph, &path_fragments, include_ancestor_keys);
    (keys.into_iter().collect(), graph)
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:299 RBuildFilesVisitorTest.fileStates
fn file_states(paths: &[&str]) -> HashSet<SkyKey> {
    make_keys(|p| SkyKey::new(FileStateKey::key(p)), paths)
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:303 RBuildFilesVisitorTest.files
fn files(paths: &[&str]) -> HashSet<SkyKey> {
    make_keys(|p| SkyKey::new(FileKey::key(p)), paths)
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:307 RBuildFilesVisitorTest.dirStates
fn dir_states(paths: &[&str]) -> HashSet<SkyKey> {
    make_keys(|p| SkyKey::new(DirectoryListingStateKey::key(p)), paths)
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:311 RBuildFilesVisitorTest.dirs
fn dirs(paths: &[&str]) -> HashSet<SkyKey> {
    make_keys(|p| SkyKey::new(DirectoryListingKey::key(p)), paths)
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:315 RBuildFilesVisitorTest.makeKeys
fn make_keys(rooted_path_to_key: impl Fn(RootedPath) -> SkyKey, paths: &[&str]) -> HashSet<SkyKey> {
    let root = root();
    to_paths(paths)
        .iter()
        .map(|path| rooted_path_to_key(RootedPath::to_rooted_path(root.clone(), path)))
        .collect()
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:322 RBuildFilesVisitorTest.diff
fn diff(files: &[&str]) -> HashSet<PathFragment> {
    to_paths(files)
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:326 RBuildFilesVisitorTest.existingDirs
fn existing_dirs(files: &[&str]) -> HashSet<PathFragment> {
    to_paths(files)
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:330 RBuildFilesVisitorTest.existingPkgs
fn existing_pkgs(files: &[&str]) -> HashSet<PathFragment> {
    to_paths(files)
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:334 RBuildFilesVisitorTest.toPaths
fn to_paths(files: &[&str]) -> HashSet<PathFragment> {
    files
        .iter()
        .map(|file| PathFragment::create(file))
        .collect()
}

fn concat(sets: Vec<HashSet<SkyKey>>) -> HashSet<SkyKey> {
    sets.into_iter().flatten().collect()
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:69 RBuildFilesVisitorTest.testPathFragmentToSkyKey_singleAncestor
#[test]
fn test_path_fragment_to_sky_key_single_ancestor() {
    // File "foo/bar" belongs in the same directory as "foo/BUILD"; an empty existingDirs sets
    // includeAncestorDirs = false.
    let (keys, _graph) = get_sky_keys_for_files(
        existing_pkgs(&["foo"]),
        existing_dirs(&[]),
        diff(&["foo/bar"]),
    );
    assert_eq!(
        keys,
        concat(vec![file_states(&["foo/bar"]), files(&["foo/bar"])])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:85 RBuildFilesVisitorTest.testPathFragmentToSkyKey_singleAncestorTwoFiles
#[test]
fn test_path_fragment_to_sky_key_single_ancestor_two_files() {
    let (keys, graph) = get_sky_keys_for_files(
        existing_pkgs(&["foo"]),
        existing_dirs(&[]),
        diff(&["foo/bar", "foo/baz"]),
    );
    assert_eq!(
        keys,
        concat(vec![
            file_states(&["foo/bar", "foo/baz"]),
            files(&["foo/bar", "foo/baz"]),
        ])
    );
    // Because foo/bar and foo/baz belong in the same folder, the package lookup occurs at the
    // same time and only once.
    assert_eq!(graph.successful_values_calls.load(Ordering::SeqCst), 1);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:106 RBuildFilesVisitorTest.testPathFragmentToSkyKey_packageNotFoundInDirectory
#[test]
fn test_path_fragment_to_sky_key_package_not_found_in_directory() {
    let (keys, graph) = get_sky_keys_for_files(
        existing_pkgs(&["foo"]),
        existing_dirs(&[]),
        diff(&["foo/bar/baz", "foo/bar/bax"]),
    );
    assert_eq!(
        keys,
        concat(vec![
            file_states(&["foo/bar/baz", "foo/bar/bax"]),
            files(&["foo/bar/baz", "foo/bar/bax"]),
        ])
    );
    // Two steps of searching parent directories to find the package foo.
    assert_eq!(graph.successful_values_calls.load(Ordering::SeqCst), 2);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:126 RBuildFilesVisitorTest.testPathFragmentToSkyKey_onlyAncestorPackageAndDirExists
#[test]
fn test_path_fragment_to_sky_key_only_ancestor_package_and_dir_exists() {
    // existingDirs = ["foo"]: includeAncestorDirs is true, "foo/bar" is a new directory and
    // "foo" already existed.
    let (keys, _graph) = get_sky_keys_for_files(
        existing_pkgs(&["foo"]),
        existing_dirs(&["foo"]),
        diff(&["foo/bar/baz", "foo/bar/bax"]),
    );
    assert_eq!(
        keys,
        concat(vec![
            file_states(&["foo/bar/baz", "foo/bar/bax", "foo/bar"]),
            files(&["foo/bar/baz", "foo/bar/bax", "foo/bar"]),
            dirs(&["foo", "foo/bar"]),
            dir_states(&["foo", "foo/bar"]),
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:153 RBuildFilesVisitorTest.testPathFragmentToSkyKey_onlyOneSubdirectoryExists
#[test]
fn test_path_fragment_to_sky_key_only_one_subdirectory_exists() {
    // existingDirs = ["foo", "foo/bar"]: "foo/bar" existed, "foo/baz" is new.
    let (keys, _graph) = get_sky_keys_for_files(
        existing_pkgs(&["foo"]),
        existing_dirs(&["foo", "foo/bar"]),
        diff(&["foo/bar/f1", "foo/baz/f2"]),
    );
    assert_eq!(
        keys,
        concat(vec![
            file_states(&["foo/bar/f1", "foo/baz/f2", "foo/baz"]),
            files(&["foo/bar/f1", "foo/baz/f2", "foo/baz"]),
            dirs(&["foo", "foo/bar", "foo/baz"]),
            dir_states(&["foo", "foo/bar", "foo/baz"]),
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:180 RBuildFilesVisitorTest.testPathFragmentToSkyKey_bothSubdirectoryExists
#[test]
fn test_path_fragment_to_sky_key_both_subdirectory_exists() {
    // existingDirs = ["foo", "foo/bar", "foo/baz"]: no new directories.
    let (keys, _graph) = get_sky_keys_for_files(
        existing_pkgs(&["foo"]),
        existing_dirs(&["foo", "foo/bar", "foo/baz"]),
        diff(&["foo/bar/f1", "foo/baz/f2"]),
    );
    assert_eq!(
        keys,
        concat(vec![
            file_states(&["foo/bar/f1", "foo/baz/f2"]),
            files(&["foo/bar/f1", "foo/baz/f2"]),
            dirs(&["foo/bar", "foo/baz"]),
            dir_states(&["foo/bar", "foo/baz"]),
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:209 RBuildFilesVisitorTest.testPathFragmentToSkyKey_packageInDifferentAncestor
#[test]
fn test_path_fragment_to_sky_key_package_in_different_ancestor() {
    let (keys, graph) = get_sky_keys_for_files(
        existing_pkgs(&["foo"]),
        existing_dirs(&[]),
        diff(&["foo/bar", "foo/bar/bax"]),
    );
    assert_eq!(
        keys,
        concat(vec![
            file_states(&["foo/bar", "foo/bar/bax"]),
            files(&["foo/bar", "foo/bar/bax"]),
        ])
    );
    // The search for "foo/bar/bax"'s package takes two hops: two calls to the graph.
    assert_eq!(graph.successful_values_calls.load(Ordering::SeqCst), 2);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/RBuildFilesVisitorTest.java:231 RBuildFilesVisitorTest.testPathFragmentToSkyKey_noAncestorKeys
#[test]
fn test_path_fragment_to_sky_key_no_ancestor_keys() {
    // "foo/bar" has no parent package, so no keys come back.
    let (keys, _graph) =
        get_sky_keys_for_files(existing_pkgs(&[]), existing_dirs(&[]), diff(&["foo/bar"]));
    assert!(keys.is_empty(), "keys: {keys:?}");
}
