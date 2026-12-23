//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/LocalRepositoryLookupFunctionTest.java`.
//!
//! PORT: Java's `setUp` builds an evaluator with only the functions the lookup needs, with
//! REPOSITORY_MAPPING answering `RepositoryMappingValue.VALUE_FOR_EMPTY_ROOT_MODULE` and
//! REPO_DEFINITION answering `NOT_FOUND`. This crate's `TestSetup` registers the loading functions
//! over `FakeRepos`, whose repository mapping is the same value and which knows no repository.

use blaze_cmdline::repository_name::MAIN;
use blaze_vfs::{PathFragment, Root, RootedPath};

use crate::local_repository_lookup::{LocalRepositoryLookupKey, LocalRepositoryLookupValue};
use crate::test_util::{FakeRepos, TestSetup, value_of};

// Java: src/test/java/com/google/devtools/build/lib/skyframe/LocalRepositoryLookupFunctionTest.java:64 LocalRepositoryLookupFunctionTest.setUp
fn set_up() -> TestSetup {
    TestSetup::new(FakeRepos::default())
}

fn root_directory(setup: &TestSetup) -> Root {
    Root::from_path(setup.workspace().clone())
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/LocalRepositoryLookupFunctionTest.java:132 LocalRepositoryLookupFunctionTest.lookupDirectory
fn lookup_directory(setup: &TestSetup, directory: RootedPath) -> LocalRepositoryLookupValue {
    let evaluator = setup.evaluator();
    (*value_of(&evaluator, LocalRepositoryLookupKey::key(directory))).clone()
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/LocalRepositoryLookupFunctionTest.java:150 LocalRepositoryLookupFunctionTest.testNoPath
#[test]
fn test_no_path() {
    let setup = set_up();
    let repository_lookup_value = lookup_directory(
        &setup,
        RootedPath::to_rooted_path(root_directory(&setup), &PathFragment::empty_fragment()),
    );
    assert_eq!(repository_lookup_value.get_repository(), &*MAIN);
    assert_eq!(
        repository_lookup_value.get_path(),
        PathFragment::empty_fragment()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/LocalRepositoryLookupFunctionTest.java:160 LocalRepositoryLookupFunctionTest.testActualPackage
#[test]
fn test_actual_package() {
    let setup = set_up();
    setup.scratch.file(&setup.ws("some/path/BUILD"), "");

    let repository_lookup_value = lookup_directory(
        &setup,
        RootedPath::to_rooted_path(root_directory(&setup), &PathFragment::create("some/path")),
    );
    assert_eq!(repository_lookup_value.get_repository(), &*MAIN);
    assert_eq!(
        repository_lookup_value.get_path(),
        PathFragment::empty_fragment()
    );
}
