//! Port of GlobTestBase (through its GLOBS subclass GlobsFunctionTest) and GlobsValueTest.
//!
//! Java: src/test/java/com/google/devtools/build/lib/skyframe/{GlobTestBase,GlobsFunctionTest,
//! GlobsValueTest}.java.
//!
//! PORT: Java's `CustomInMemoryFs` (an in-memory file system whose `statIfFound` can be stubbed)
//! is the scratch directory on the real file system wrapped in a `FaultInjectingFileSystem` whose
//! `stat` hook answers the stubbed paths. Java's `/root/workspace` is the scratch workspace, and
//! `/writableRoot/workspace` a sibling directory; the package path is `[writableRoot, root]` as in
//! Java. One evaluator lives for the whole test, as Java's `InMemoryMemoizingEvaluator`, and
//! Java's `differencer.invalidate` / `differencer.inject` are `Evaluator::invalidate` /
//! `Evaluator::inject`.
//!
//! The Java `@TestParameter boolean` tests are one Rust test per parameter value, named
//! `<test>_<parameter>_<value>`.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use blaze_cmdline::{PackageIdentifier, RepositoryName};
use blaze_events::StoredEventHandler;
use blaze_packages::build::unix_glob::{self, DirectFilesystemOps, UnixGlobBuilder};
use blaze_packages::package::GlobberOperation;
use blaze_skyframe::{EvaluationResult, Evaluator, SkyError, SkyKey};
use blaze_vfs::{
    DigestHashFunction, Dirent, DirentType, FileStatus, FileSystemExt, Path, PathFragment, Root,
    RootedPath, UnixFileSystem,
};

use crate::actions::FileValue;
use crate::actions::file_state_value::FileStateValue;
use crate::directory_listing::{DirectoryListingStateKey, DirectoryListingStateValue};
use crate::file::FileKey;
use crate::file_state::FileStateKey;
use crate::globs::{GlobRequest, GlobsKey, GlobsValue};
use crate::io::{IOException, IOExceptionKind};
use crate::test_util::{FakeRepos, Scratch, TestSetup, evaluate, platform};

/// Java `GlobTestBase.CustomInMemoryFs.stubbedStats`: `None` stubs "not found".
type StubbedStats = Arc<Mutex<HashMap<String, Option<FileStatus>>>>;

// Java: GlobTestBase.setUp
struct Fixture {
    setup: TestSetup,
    evaluator: Evaluator,
    stubbed_stats: StubbedStats,
    root: Path,
    writable_root: Path,
    pkg_path: Path,
}

// Java: GlobTestBase.PKG_ID
fn pkg_id() -> PackageIdentifier {
    PackageIdentifier::create_in_main_repo_str("pkg")
}

impl Fixture {
    fn new() -> Fixture {
        let stubbed_stats: StubbedStats = Arc::default();
        let stubs = stubbed_stats.clone();
        // Java: GlobTestBase.CustomInMemoryFs.statIfFound
        let scratch = Scratch::with_file_system(move |unix| {
            blaze_vfs::testing::FaultInjectingFileSystem::new(
                unix,
                blaze_vfs::testing::Hooks {
                    stat: Some(Box::new(move |path, _follow_symlinks| {
                        stubs
                            .lock()
                            .unwrap()
                            .get(path)
                            .map(|stubbed| match stubbed {
                                Some(status) => Ok(*status),
                                None => Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
                            })
                    })),
                    ..Default::default()
                },
            )
        });
        let setup = TestSetup::with_scratch(FakeRepos::default(), scratch);
        let root = setup.workspace().clone();
        let writable_root = setup.scratch.path("writableRoot/workspace");
        let pkg_path = root.get_relative(pkg_id().get_package_fragment());
        setup.set_package_path(vec![
            Root::from_path(writable_root.clone()),
            Root::from_path(root.clone()),
        ]);
        let evaluator = setup.evaluator();
        let f = Fixture {
            setup,
            evaluator,
            stubbed_stats,
            root,
            writable_root,
            pkg_path,
        };
        f.create_test_files();
        f
    }

    // Java: GlobTestBase.CustomInMemoryFs.stubStat
    fn stub_stat(&self, path: &Path, stubbed_result: Option<FileStatus>) {
        self.stubbed_stats
            .lock()
            .unwrap()
            .insert(path.get_path_string().to_owned(), stubbed_result);
    }

    fn pkg(&self, rel: &str) -> Path {
        self.pkg_path.get_relative(&PathFragment::create(rel))
    }

    fn create_directory_and_parents(&self, path: &Path) {
        self.setup.scratch.dir(path.get_path_string());
    }

    // Java: FileSystemUtils.createEmptyFile
    fn create_empty_file(&self, path: &Path) {
        self.setup.scratch.file(path.get_path_string(), "");
    }

    // Java: FileSystemUtils.ensureSymbolicLink
    fn ensure_symbolic_link(&self, link: &Path, target: &str) {
        self.setup.scratch.symlink(link.get_path_string(), target);
    }

    fn root_rooted_path(&self, path: &Path) -> RootedPath {
        RootedPath::to_rooted_path_from_path(Root::from_path(self.root.clone()), path)
    }

    // Java: GlobTestBase.createTestFiles
    fn create_test_files(&self) {
        self.create_directory_and_parents(&self.pkg_path);
        self.create_empty_file(&self.pkg("BUILD"));
        for dir in [
            "foo/bar/wiz",
            "foo/barnacle/wiz",
            "food/barnacle/wiz",
            "fool/barnacle/wiz",
        ] {
            self.create_directory_and_parents(&self.pkg(dir));
        }
        self.create_empty_file(&self.pkg("foo/bar/wiz/file"));

        // Used for testing the behavior of globbing into nested subpackages.
        for dir in ["a1/b1/c", "a2/b2/c"] {
            self.create_directory_and_parents(&self.pkg(dir));
        }
        self.create_empty_file(&self.pkg("a2/b2/BUILD"));
    }

    // Java: GlobsFunctionTest.createdGlobRelatedSkyKey
    fn created_glob_related_sky_key(&self, pattern: &str, operation: GlobberOperation) -> GlobsKey {
        GlobsKey::key(
            pkg_id(),
            Root::from_path(self.root.clone()),
            [GlobRequest::create(pattern, operation).unwrap()],
        )
    }

    /// `evaluator.evaluate(ImmutableList.of(skyKey), EVALUATION_OPTIONS)` (no keep going).
    fn evaluate(&self, key: &GlobsKey) -> EvaluationResult {
        evaluate(
            &self.evaluator,
            vec![SkyKey::new(key.clone())],
            /* keep_going= */ false,
            Arc::new(StoredEventHandler::new()),
        )
    }

    /// Java `queryGlobsValue`: the value, or the exception of `result.getError()`.
    // Java: GlobsFunctionTest.queryGlobsValue
    fn query_globs_value(&self, globs_key: &GlobsKey) -> Result<Arc<GlobsValue>, SkyError> {
        let result = self.evaluate(globs_key);
        if result.has_error() {
            let error = result.get_first_error().expect("an error");
            return Err(error
                .get_exception()
                .unwrap_or_else(|| panic!("an exception, not a cycle: {:?}", error))
                .clone());
        }
        Ok(result.get(globs_key).expect("a GlobsValue"))
    }

    // Java: GlobsFunctionTest.runSingleGlob
    fn run_single_glob(
        &self,
        pattern: &str,
        operation: GlobberOperation,
    ) -> Result<Arc<GlobsValue>, SkyError> {
        self.query_globs_value(&self.created_glob_related_sky_key(pattern, operation))
    }

    // Java: GlobsFunctionTest.assertSingleGlobMatches
    fn assert_single_glob_matches_op(
        &self,
        pattern: &str,
        operation: GlobberOperation,
        expecteds: &[&str],
    ) {
        let value = self
            .run_single_glob(pattern, operation)
            .unwrap_or_else(|e| panic!("glob {pattern} failed: {e}"));
        assert_eq!(
            path_strings(&value),
            expecteds
                .iter()
                .map(|s| (*s).to_owned())
                .collect::<BTreeSet<_>>(),
            "pattern {pattern}"
        );
    }

    // Java: GlobTestBase.assertSingleGlobMatches
    fn assert_single_glob_matches(&self, pattern: &str, expecteds: &[&str]) {
        self.assert_single_glob_matches_op(pattern, GlobberOperation::FilesAndDirs, expecteds);
    }

    // Java: GlobTestBase.assertGlobWithoutDirsMatches
    fn assert_glob_without_dirs_matches(&self, pattern: &str, expecteds: &[&str]) {
        self.assert_single_glob_matches_op(pattern, GlobberOperation::Files, expecteds);
    }

    // Java: GlobTestBase.assertGlobsEqual
    fn assert_globs_equal(&self, pattern1: &str, pattern2: &str) {
        let value1 = self.run_single_glob(pattern1, GlobberOperation::FilesAndDirs);
        let value2 = self.run_single_glob(pattern2, GlobberOperation::FilesAndDirs);
        assert_eq!(*value1.unwrap(), *value2.unwrap());
    }

    // Java: GlobsFunctionTest.getSubpackagesMatches
    // Java: GlobTestBase.assertSubpackageMatches
    fn assert_subpackage_matches(&self, pattern: &str, expecteds: &[&str]) {
        let value = self
            .run_single_glob(pattern, GlobberOperation::Subpackages)
            .unwrap_or_else(|e| panic!("glob {pattern} failed: {e}"));
        let mut got: Vec<String> = value.get_matches().iter().map(|p| p.to_string()).collect();
        got.sort();
        let mut expected: Vec<String> = expecteds.iter().map(|s| (*s).to_owned()).collect();
        expected.sort();
        assert_eq!(got, expected, "pattern {pattern}");
    }

    // Java: GlobTestBase.makeEmptyPackage
    fn make_empty_package_at(&self, new_package_path: &Path) {
        self.create_directory_and_parents(new_package_path);
        self.create_empty_file(&new_package_path.get_relative(&PathFragment::create("BUILD")));
    }

    // Java: GlobTestBase.makeEmptyPackage
    fn make_empty_package(&self, path: &str) {
        self.make_empty_package_at(&self.pkg(path));
    }
}

fn path_strings(value: &GlobsValue) -> BTreeSet<String> {
    value
        .get_matches()
        .iter()
        .map(|p| p.get_path_string().to_owned())
        .collect()
}

/// The `IOException` of an evaluation error.
fn io_exception(error: &SkyError) -> &IOException {
    error
        .downcast_ref::<IOException>()
        .unwrap_or_else(|| panic!("an IOException, got {error:?}"))
}

/// `result.getError(skyKey).getException()`, an `IOException`.
fn error_of(result: &EvaluationResult, key: &GlobsKey) -> IOException {
    assert!(result.has_error());
    let error_info = result
        .get_error(&SkyKey::new(key.clone()))
        .unwrap_or_else(|| panic!("no error for {key:?}: {result:?}"));
    io_exception(error_info.get_exception().expect("an exception")).clone()
}

/// A stubbed `FileStatus` that says "regular file", with the other fields of `real_stat`.
fn regular_file_status(real_stat: &std::fs::Metadata) -> FileStatus {
    use std::os::unix::fs::MetadataExt;
    FileStatus::new(
        0o100644,
        real_stat.mtime() * 1000 + real_stat.mtime_nsec() / 1_000_000,
        real_stat.ctime() * 1000 + real_stat.ctime_nsec() / 1_000_000,
        real_stat.size() as i64,
        real_stat.ino() as i64,
    )
}

// Java: GlobTestBase.testSimple
#[test]
fn test_simple() {
    let f = Fixture::new();
    f.assert_single_glob_matches("food", /* => */ &["food"]);
}

// Java: GlobTestBase.testIgnoreList
#[test]
fn test_ignore_list() {
    let f = Fixture::new();
    f.setup.scratch.file(
        f.root.get_relative_str(".bazelignore").get_path_string(),
        "pkg/foo/bar",
    );
    f.assert_single_glob_matches("foo/**", &["foo/barnacle/wiz", "foo/barnacle", "foo"]);
    f.evaluator
        .invalidate([SkyKey::new(FileStateKey::key(RootedPath::to_rooted_path(
            Root::from_path(f.root.clone()),
            &PathFragment::create(".bazelignore"),
        )))]);

    f.create_empty_file(&f.root.get_relative_str(".bazelignore"));
    f.assert_single_glob_matches(
        "foo/**",
        &[
            "foo/bar/wiz",
            "foo/bar/wiz/file",
            "foo/bar",
            "foo/barnacle/wiz",
            "foo/barnacle",
            "foo",
        ],
    );
}

// Java: GlobTestBase.testStartsWithStar
#[test]
fn test_starts_with_star() {
    let f = Fixture::new();
    f.assert_single_glob_matches("*oo", /* => */ &["foo"]);
}

// Java: GlobTestBase.testStartsWithStarWithMiddleStar
#[test]
fn test_starts_with_star_with_middle_star() {
    let f = Fixture::new();
    f.assert_single_glob_matches("*f*o", /* => */ &["foo"]);
}

// Java: GlobTestBase.testSingleMatchEqual
#[test]
fn test_single_match_equal() {
    let f = Fixture::new();
    f.assert_globs_equal("*oo", "*f*o"); // both produce "foo"
}

// Java: GlobTestBase.testEndsWithStar
#[test]
fn test_ends_with_star() {
    let f = Fixture::new();
    f.assert_single_glob_matches("foo*", /* => */ &["foo", "food", "fool"]);
}

// Java: GlobTestBase.testEndsWithStarWithMiddleStar
#[test]
fn test_ends_with_star_with_middle_star() {
    let f = Fixture::new();
    f.assert_single_glob_matches("f*oo*", /* => */ &["foo", "food", "fool"]);
}

// Java: GlobTestBase.testMultipleMatchesEqual
#[test]
fn test_multiple_matches_equal() {
    let f = Fixture::new();
    f.assert_globs_equal("foo*", "f*oo*"); // both produce "foo", "food", "fool"
}

// Java: GlobTestBase.testMiddleStar
#[test]
fn test_middle_star() {
    let f = Fixture::new();
    f.assert_single_glob_matches("f*o", /* => */ &["foo"]);
}

// Java: GlobTestBase.testTwoMiddleStars
#[test]
fn test_two_middle_stars() {
    let f = Fixture::new();
    f.assert_single_glob_matches("f*o*o", /* => */ &["foo"]);
}

// Java: GlobTestBase.testSingleStarPatternWithNamedChild
#[test]
fn test_single_star_pattern_with_named_child() {
    let f = Fixture::new();
    f.assert_single_glob_matches("*/bar", /* => */ &["foo/bar"]);
}

// Java: GlobTestBase.testDeepSubpackages
#[test]
fn test_deep_subpackages() {
    let f = Fixture::new();
    f.assert_single_glob_matches("*/*/c", /* => */ &["a1/b1/c"]);
}

// Java: GlobTestBase.testSingleStarPatternWithChildGlob
#[test]
fn test_single_star_pattern_with_child_glob() {
    let f = Fixture::new();
    f.assert_single_glob_matches(
        "*/bar*",
        /* => */
        &["foo/bar", "foo/barnacle", "food/barnacle", "fool/barnacle"],
    );
}

// Java: GlobTestBase.testSingleStarAsChildGlob
#[test]
fn test_single_star_as_child_glob() {
    let f = Fixture::new();
    f.assert_single_glob_matches(
        "foo/*/wiz",
        /* => */ &["foo/bar/wiz", "foo/barnacle/wiz"],
    );
}

// Java: GlobTestBase.testNoAsteriskAndFilesDontExist
#[test]
fn test_no_asterisk_and_files_dont_exist() {
    let f = Fixture::new();
    // Note un-UNIX like semantics:
    f.assert_single_glob_matches("ceci/n'est/pas/une/globbe", /* => nothing */ &[]);
}

// Java: GlobTestBase.testSingleAsteriskUnderNonexistentDirectory
#[test]
fn test_single_asterisk_under_nonexistent_directory() {
    let f = Fixture::new();
    // Note un-UNIX like semantics:
    f.assert_single_glob_matches("not-there/*", /* => nothing */ &[]);
}

// Java: GlobTestBase.testDifferentGlobsSameResultEqual
#[test]
fn test_different_globs_same_result_equal() {
    let f = Fixture::new();
    // Once the globs are run, it doesn't matter what pattern ran; only the output.
    f.assert_globs_equal("not-there/*", "syzygy/*"); // Both produce nothing.
}

// Java: GlobTestBase.testGlobUnderFile
#[test]
fn test_glob_under_file() {
    let f = Fixture::new();
    f.assert_single_glob_matches("foo/bar/wiz/file/*", /* => nothing */ &[]);
}

// Java: GlobTestBase.testGlobEqualsHashCode
// PORT: `GlobsValue` has `PartialEq` but no `Hash` (Java's hashCode is never used: the value is
// compared, not hashed); the equality half of `EqualsTester` is checked.
#[test]
fn test_glob_equals_hash_code() {
    let f = Fixture::new();
    let run = |pattern: &str, operation| (*f.run_single_glob(pattern, operation).unwrap()).clone();
    // Each "equality group" forms a set of elements that are all equals() to one another.
    let groups: Vec<Vec<GlobsValue>> = vec![
        // Matches nothing.
        vec![run("no-such-file", GlobberOperation::FilesAndDirs)],
        // Matches BUILD.
        vec![
            run("BUILD", GlobberOperation::FilesAndDirs),
            run("BUILD", GlobberOperation::Files),
        ],
        // Matches lots of things.
        vec![run("**", GlobberOperation::FilesAndDirs)],
        // Matches foo/bar and foo/barnacle.
        vec![
            run("f*o/bar*", GlobberOperation::FilesAndDirs),
            run("foo/bar*", GlobberOperation::FilesAndDirs),
        ],
    ];
    for (i, group) in groups.iter().enumerate() {
        for a in group {
            for b in group {
                assert_eq!(a, b, "group {i}");
            }
            for (j, other) in groups.iter().enumerate() {
                if i != j {
                    for b in other {
                        assert_ne!(a, b, "groups {i} and {j}");
                    }
                }
            }
        }
    }
}

// Java: GlobTestBase.testGlobDoesNotCrossPackageBoundary
#[test]
fn test_glob_does_not_cross_package_boundary() {
    let f = Fixture::new();
    f.create_empty_file(&f.pkg("foo/BUILD"));
    // "foo/bar" should not be in the results because foo is a separate package.
    f.assert_single_glob_matches("f*/*", /* => */ &["food/barnacle", "fool/barnacle"]);
}

// Java: GlobTestBase.testGlobDirectoryMatchDoesNotCrossPackageBoundary
#[test]
fn test_glob_directory_match_does_not_cross_package_boundary() {
    let f = Fixture::new();
    f.create_empty_file(&f.pkg("foo/bar/BUILD"));
    // "foo/bar" should not be in the results because foo/bar is a separate package.
    f.assert_single_glob_matches("foo/*", /* => */ &["foo/barnacle"]);
}

// Java: GlobTestBase.testStarStarDoesNotCrossPackageBoundary
#[test]
fn test_star_star_does_not_cross_package_boundary() {
    let f = Fixture::new();
    f.create_empty_file(&f.pkg("foo/bar/BUILD"));
    // "foo/bar" should not be in the results because foo/bar is a separate package.
    f.assert_single_glob_matches(
        "foo/**",
        /* => */ &["foo/barnacle/wiz", "foo/barnacle", "foo"],
    );
}

// Java: GlobTestBase.testGlobDoesNotCrossPackageBoundaryUnderOtherPackagePath
#[test]
fn test_glob_does_not_cross_package_boundary_under_other_package_path() {
    let f = Fixture::new();
    f.create_directory_and_parents(&f.writable_root.get_relative_str("pkg/foo/bar"));
    f.create_empty_file(&f.writable_root.get_relative_str("pkg/foo/bar/BUILD"));
    // "foo/bar" should not be in the results because foo/bar is detected as a separate package,
    // even though it is under a different package path.
    f.assert_single_glob_matches(
        "foo/**",
        /* => */ &["foo/barnacle/wiz", "foo/barnacle", "foo"],
    );
}

// Java: GlobTestBase.testGlobWithoutWildcards
// (`alwaysUsesDirListing()` is false for GLOBS.)
#[test]
fn test_glob_without_wildcards() {
    let f = Fixture::new();
    let pattern = "foo/bar/wiz/file";

    f.assert_single_glob_matches(pattern, &["foo/bar/wiz/file"]);
    // Ensure that the glob depends on the FileValue and not on the DirectoryListingValue.
    std::fs::remove_file(platform(&f.pkg("foo/bar/wiz/file"))).unwrap();

    // Nothing has been invalidated yet, so the cached result is returned.
    f.assert_single_glob_matches(pattern, &["foo/bar/wiz/file"]);

    f.evaluator
        .invalidate([SkyKey::new(DirectoryListingStateKey::key(
            f.root_rooted_path(&f.pkg("foo/bar/wiz")),
        ))]);
    // The result should not rely on the DirectoryListingValue, so it's still a cache hit.
    f.assert_single_glob_matches(pattern, &["foo/bar/wiz/file"]);

    f.evaluator.invalidate([SkyKey::new(FileStateKey::key(
        f.root_rooted_path(&f.pkg("foo/bar/wiz/file")),
    ))]);

    // This should have invalidated the glob result.
    f.assert_single_glob_matches(pattern, /* => nothing */ &[]);
}

// Java: GlobsFunctionTest.assertIllegalPattern
fn assert_illegal_pattern(pattern: &str) {
    assert!(
        GlobRequest::create(pattern, GlobberOperation::FilesAndDirs).is_err(),
        "invalid pattern not detected: {pattern}"
    );
}

// Java: GlobTestBase.testIllegalPatterns
#[test]
fn test_illegal_patterns() {
    assert_illegal_pattern("foo**bar");
    assert_illegal_pattern("?");
    assert_illegal_pattern("");
    assert_illegal_pattern(".");
    assert_illegal_pattern("/foo");
    assert_illegal_pattern("./foo");
    assert_illegal_pattern("foo/");
    assert_illegal_pattern("foo/./bar");
    assert_illegal_pattern("../foo/bar");
    assert_illegal_pattern("foo//bar");
}

// Java: GlobTestBase.testIllegalRecursivePatterns
#[test]
fn test_illegal_recursive_patterns() {
    for prefix in ["", "*/", "**/", "ba/"] {
        let suffix = &format!("/{prefix}")[..prefix.len()];
        for pattern in ["**fo", "fo**", "**fo**", "fo**fo", "fo**fo**fo"] {
            assert_illegal_pattern(&format!("{prefix}{pattern}"));
            assert_illegal_pattern(&format!("{pattern}{suffix}"));
        }
    }
}

/// Tests that globs can contain Java regular expression special characters
// Java: GlobTestBase.testSpecialRegexCharacter
#[test]
fn test_special_regex_character() {
    let f = Fixture::new();
    let a_dot_b = f.pkg_path.get_child("a.b");
    f.create_empty_file(&a_dot_b);
    f.create_empty_file(&f.pkg_path.get_child("aab"));
    // Note: this contains two asterisks because otherwise a RE is not built,
    // as an optimization.
    let matches = UnixGlobBuilder::new(f.pkg_path.clone(), Arc::new(DirectFilesystemOps))
        .add_pattern("*a.b*")
        .glob_interruptible()
        .unwrap();
    assert_eq!(matches, vec![a_dot_b]);
}

// Java: GlobTestBase.testMatchesCallWithNoCache
#[test]
fn test_matches_call_with_no_cache() {
    assert!(unix_glob::matches_cached("*a*b", "CaCb", None));
}

// Java: GlobTestBase.testHiddenFiles
#[test]
fn test_hidden_files() {
    let f = Fixture::new();
    for dir in [".hidden", "..also.hidden", "not.hidden"] {
        f.create_directory_and_parents(&f.pkg(dir));
    }
    // Note that these are not in the result: ".", ".."
    f.assert_single_glob_matches(
        "*",
        &[
            "..also.hidden",
            ".hidden",
            "BUILD",
            "a1",
            "a2",
            "foo",
            "food",
            "fool",
            "not.hidden",
        ],
    );
    f.assert_single_glob_matches("*.hidden", &["not.hidden"]);
}

const ALL_FILES_AND_DIRS: &[&str] = &[
    "a1/b1/c",
    "a1/b1",
    "a1",
    "a2",
    "foo/bar/wiz",
    "foo/bar/wiz/file",
    "foo/bar",
    "foo/barnacle/wiz",
    "foo/barnacle",
    "foo",
    "food/barnacle/wiz",
    "food/barnacle",
    "food",
    "fool/barnacle/wiz",
    "fool/barnacle",
    "fool",
    "BUILD",
];

// Java: GlobTestBase.testDoubleStar
#[test]
fn test_double_star() {
    let f = Fixture::new();
    f.assert_single_glob_matches("**", ALL_FILES_AND_DIRS);
}

// Java: GlobTestBase.testDoubleStarExcludeDirs
#[test]
fn test_double_star_exclude_dirs() {
    let f = Fixture::new();
    f.assert_glob_without_dirs_matches("**", &["foo/bar/wiz/file", "BUILD"]);
}

// Java: GlobTestBase.testDoubleDoubleStar
#[test]
fn test_double_double_star() {
    let f = Fixture::new();
    f.assert_single_glob_matches("**/**", ALL_FILES_AND_DIRS);
}

// Java: GlobTestBase.testDirectoryWithDoubleStar
#[test]
fn test_directory_with_double_star() {
    let f = Fixture::new();
    f.assert_single_glob_matches(
        "foo/**",
        &[
            "foo/bar/wiz",
            "foo/bar/wiz/file",
            "foo/bar",
            "foo/barnacle/wiz",
            "foo/barnacle",
            "foo",
        ],
    );
}

// Java: GlobTestBase.testDoubleStarPatternWithNamedChild
#[test]
fn test_double_star_pattern_with_named_child() {
    let f = Fixture::new();
    f.assert_single_glob_matches("**/bar", &["foo/bar"]);
}

// Java: GlobTestBase.testDoubleStarPatternWithErrorChild
#[test]
fn test_double_star_pattern_with_error_child() {
    let f = Fixture::new();
    f.ensure_symbolic_link(&f.pkg_path.get_child("self"), "self");

    let error = f
        .run_single_glob("**/self", GlobberOperation::Files)
        .expect_err("an IOException");
    assert_eq!(io_exception(&error).get_message(), "Symlink cycle");
}

// Java: GlobTestBase.testDoubleStarPatternWithChildGlob
#[test]
fn test_double_star_pattern_with_child_glob() {
    let f = Fixture::new();
    f.assert_single_glob_matches(
        "**/ba*",
        &["foo/bar", "foo/barnacle", "food/barnacle", "fool/barnacle"],
    );
}

// Java: GlobTestBase.testDoubleStarAsChildGlob
#[test]
fn test_double_star_as_child_glob() {
    let f = Fixture::new();
    f.create_empty_file(&f.pkg("foo/barnacle/wiz/wiz"));
    f.create_directory_and_parents(&f.pkg("foo/barnacle/baz/wiz"));

    f.assert_single_glob_matches(
        "foo/**/wiz",
        &[
            "foo/bar/wiz",
            "foo/barnacle/wiz",
            "foo/barnacle/baz/wiz",
            "foo/barnacle/wiz/wiz",
        ],
    );
}

// Java: GlobTestBase.testDoubleStarUnderNonexistentDirectory
#[test]
fn test_double_star_under_nonexistent_directory() {
    let f = Fixture::new();
    f.assert_single_glob_matches("not-there/**", /* => nothing */ &[]);
}

// Java: GlobTestBase.testDoubleStarUnderFile
#[test]
fn test_double_star_under_file() {
    let f = Fixture::new();
    f.assert_single_glob_matches("foo/bar/wiz/file/**", /* => nothing */ &[]);
}

/// Regression test for b/13319874: Directory listing crash.
// Java: GlobTestBase.testResilienceToFilesystemInconsistencies_directoryExistence
#[test]
fn test_resilience_to_filesystem_inconsistencies_directory_existence() {
    let f = Fixture::new();
    // Our custom filesystem says "pkgPath/BUILD" exists but "pkgPath" does not exist.
    f.stub_stat(&f.pkg_path, None);
    let pkg_rooted_path = f.root_rooted_path(&f.pkg_path);
    let pkg_dir_file_state_value = FileStateValue::create(&pkg_rooted_path).unwrap();
    let pkg_dir_value = FileValue::value(
        vec![pkg_rooted_path.clone()],
        None,
        None,
        &pkg_rooted_path,
        pkg_dir_file_state_value.clone(),
        pkg_rooted_path.clone(),
        pkg_dir_file_state_value,
    );
    f.evaluator
        .inject(FileKey::key(pkg_rooted_path), pkg_dir_value);
    let expected_message = format!("{} is no longer an existing directory", f.pkg_path);
    let sky_key = f.created_glob_related_sky_key("*/foo", GlobberOperation::FilesAndDirs);
    let result = f.evaluate(&sky_key);
    let exception = error_of(&result, &sky_key);
    assert!(exception.is_inconsistent_filesystem(), "{exception:?}");
    assert!(
        exception.get_message().contains(&expected_message),
        "{exception:?}"
    );
}

// Java: GlobTestBase.testResilienceToFilesystemInconsistencies_subdirectoryExistence
#[test]
fn test_resilience_to_filesystem_inconsistencies_subdirectory_existence() {
    let f = Fixture::new();
    // Our custom filesystem says directory "pkgPath/foo/bar" contains a subdirectory "wiz" but a
    // direct stat on "pkgPath/foo/bar/wiz" says it does not exist.
    let foo_bar_dir = f.pkg("foo/bar");
    f.stub_stat(&foo_bar_dir.get_relative_str("wiz"), None);
    let foo_bar_dir_rooted_path = f.root_rooted_path(&foo_bar_dir);
    let foo_bar_dir_listing_value =
        DirectoryListingStateValue::create(vec![Dirent::new("wiz", DirentType::Directory)]);
    f.evaluator.inject(
        DirectoryListingStateKey::key(foo_bar_dir_rooted_path),
        foo_bar_dir_listing_value,
    );
    let expected_message = format!(
        "{} is no longer an existing directory.",
        foo_bar_dir.get_relative_str("wiz")
    );
    let sky_key = f.created_glob_related_sky_key("**/wiz", GlobberOperation::FilesAndDirs);
    let result = f.evaluate(&sky_key);
    let exception = error_of(&result, &sky_key);
    assert!(exception.is_inconsistent_filesystem(), "{exception:?}");
    assert!(
        exception.get_message().contains(&expected_message),
        "{exception:?}"
    );
}

// Java: GlobTestBase.testResilienceToFilesystemInconsistencies_symlinkType
#[test]
fn test_resilience_to_filesystem_inconsistencies_symlink_type() {
    let f = Fixture::new();
    let wiz_rooted_path = f.root_rooted_path(&f.pkg("foo/bar/wiz"));
    let file_rooted_path = f.root_rooted_path(&f.pkg("foo/bar/wiz/file"));
    let real_stat = std::fs::metadata(platform(&file_rooted_path.as_path())).unwrap();
    // The stat says foo/bar/wiz/file is a real file, not a symlink.
    f.stub_stat(
        &file_rooted_path.as_path(),
        Some(regular_file_status(&real_stat)),
    );
    // But the dir listing say foo/bar/wiz/file is a symlink.
    let wiz_dir_listing_value =
        DirectoryListingStateValue::create(vec![Dirent::new("file", DirentType::Symlink)]);
    f.evaluator.inject(
        DirectoryListingStateKey::key(wiz_rooted_path),
        wiz_dir_listing_value,
    );
    let expected_message = format!(
        "readdir and stat disagree about whether {} is a symlink",
        file_rooted_path.as_path()
    );
    let sky_key = f.created_glob_related_sky_key("foo/bar/wiz/*", GlobberOperation::FilesAndDirs);
    let result = f.evaluate(&sky_key);
    let exception = error_of(&result, &sky_key);
    assert!(exception.is_inconsistent_filesystem(), "{exception:?}");
    assert!(
        exception.get_message().contains(&expected_message),
        "{exception:?}"
    );
}

/// When globbing symlinks, the returned path should use the path of the symlink source instead of
/// the symlink target, regardless of whether glob pattern contains wildcard character or not.
// Java: GlobTestBase.testSymlinks
fn test_symlinks(with_wildcard: bool) {
    let f = Fixture::new();
    f.create_directory_and_parents(&f.pkg("symlinks"));
    f.ensure_symbolic_link(&f.pkg("symlinks/dangling.txt"), "nope");
    f.create_empty_file(&f.pkg("symlinks/yup"));
    f.ensure_symbolic_link(&f.pkg("symlinks/existing.txt"), "yup");

    let glob_pattern = if with_wildcard {
        "symlinks/*.txt"
    } else {
        "symlinks/existing.txt"
    };
    f.assert_single_glob_matches(glob_pattern, &["symlinks/existing.txt"]);
}

#[test]
fn test_symlinks_with_wildcard_true() {
    test_symlinks(true);
}

#[test]
fn test_symlinks_with_wildcard_false() {
    test_symlinks(false);
}

// Java: GlobTestBase.testSymlinks_symlinkPointToDirectory
#[test]
fn test_symlinks_symlink_point_to_directory() {
    let f = Fixture::new();
    f.create_directory_and_parents(&f.root.get_relative_str("target_direc"));
    f.create_empty_file(&f.root.get_relative_str("target_direc/file1"));
    f.create_directory_and_parents(&f.root.get_relative_str("target_direc/sub"));
    f.create_empty_file(&f.root.get_relative_str("target_direc/sub/file2"));

    f.ensure_symbolic_link(
        &f.pkg("symlink"),
        f.root.get_relative_str("target_direc").get_path_string(),
    );
    f.assert_single_glob_matches(
        "symlink/**",
        &[
            "symlink/sub",
            "symlink/sub/file2",
            "symlink",
            "symlink/file1",
        ],
    );
}

// Java: GlobTestBase.symlinkFileValueWithError_symlinkCycleToSelf
#[test]
fn symlink_file_value_with_error_symlink_cycle_to_self() {
    let f = Fixture::new();
    f.ensure_symbolic_link(&f.pkg_path.get_child("self"), "self");

    let error = f
        .run_single_glob("self", GlobberOperation::FilesAndDirs)
        .expect_err("an IOException");
    assert_eq!(io_exception(&error).get_message(), "Symlink cycle");
}

// Java: GlobTestBase.symlinkFileValueWithError_symlinkCycleBetweenTwoSymlinks
fn symlink_file_value_with_error_symlink_cycle_between_two_symlinks(with_wildcard: bool) {
    let f = Fixture::new();
    f.create_directory_and_parents(&f.pkg("foo"));
    f.create_directory_and_parents(&f.pkg("bar"));

    f.ensure_symbolic_link(&f.pkg("foo/a"), f.pkg("bar/b").get_path_string());
    f.ensure_symbolic_link(&f.pkg("bar/b"), f.pkg("foo/a").get_path_string());

    let glob_pattern = if with_wildcard { "foo/*" } else { "foo/a" };
    let error = f
        .run_single_glob(glob_pattern, GlobberOperation::FilesAndDirs)
        .expect_err("an IOException");
    assert_eq!(io_exception(&error).get_message(), "Symlink cycle");
}

#[test]
fn symlink_file_value_with_error_symlink_cycle_between_two_symlinks_with_wildcard_true() {
    symlink_file_value_with_error_symlink_cycle_between_two_symlinks(true);
}

#[test]
fn symlink_file_value_with_error_symlink_cycle_between_two_symlinks_with_wildcard_false() {
    symlink_file_value_with_error_symlink_cycle_between_two_symlinks(false);
}

// Java: GlobTestBase.symlinkSubdirValueWithError
#[test]
fn symlink_subdir_value_with_error() {
    let f = Fixture::new();
    let cycle = f.pkg_path.get_child("cycle");
    f.ensure_symbolic_link(&cycle.get_child("self"), "self");
    f.ensure_symbolic_link(&f.pkg_path.get_child("symlink"), cycle.get_path_string());

    let error = f
        .run_single_glob("symlink/self", GlobberOperation::FilesAndDirs)
        .expect_err("an IOException");
    assert_eq!(io_exception(&error).get_message(), "Symlink cycle");
}

// Java: GlobTestBase.testSymlinks_unboundedSymlinkExpansion
// (`alwaysUsesDirListing()` is false for GLOBS.)
fn test_symlinks_unbounded_symlink_expansion(with_recursive_wildcard: bool) {
    let f = Fixture::new();
    f.create_directory_and_parents(&f.pkg("parent/sub"));
    f.ensure_symbolic_link(
        &f.pkg("parent/sub/symlink"),
        f.pkg("parent").get_path_string(),
    );

    let glob_pattern = if with_recursive_wildcard {
        "parent/**"
    } else {
        "parent/sub/symlink"
    };
    let sky_key = f.created_glob_related_sky_key(glob_pattern, GlobberOperation::FilesAndDirs);

    let result = f.evaluate(&sky_key);

    if with_recursive_wildcard {
        let exception = error_of(&result, &sky_key);
        assert!(
            matches!(
                exception.kind(),
                IOExceptionKind::FileSymlinkInfiniteExpansion { .. }
            ),
            "{exception:?}"
        );
        assert!(
            exception
                .get_message()
                .contains("Infinite symlink expansion"),
            "{exception:?}"
        );
    } else {
        assert!(!result.has_error(), "{result:?}");
    }
}

#[test]
fn test_symlinks_unbounded_symlink_expansion_with_recursive_wildcard_true() {
    test_symlinks_unbounded_symlink_expansion(true);
}

#[test]
fn test_symlinks_unbounded_symlink_expansion_with_recursive_wildcard_false() {
    test_symlinks_unbounded_symlink_expansion(false);
}

/// Covers the scenario when a directory has two symlinks of different status.
///
/// One of the symlinks is a normal one whose path should be accepted by `SymlinkProducer`.
///
/// The other symlink shows different `readdir` and `stat` status. `readdir` shows that it is a
/// symlink but `stat` shows that it is a normal file. A `InconsistentFilesystemException` should be
/// accepted for this path by `SymlinkProducer`.
///
/// `PatternWithWildcardProducer` immediately returns `DONE` when knowing the number of accepted
/// symlink paths (1) is smaller than the number of symlink queried (2). The size mismatch indicates
/// that one of the symlinks goes wrong.
// Java: GlobTestBase.testSymlinks_oneNormalOneInconsistencyFilesystemError
#[test]
fn test_symlinks_one_normal_one_inconsistency_filesystem_error() {
    let f = Fixture::new();
    f.create_directory_and_parents(&f.pkg("inconsistent"));
    f.create_empty_file(&f.pkg("target"));
    f.ensure_symbolic_link(
        &f.pkg("inconsistent/good"),
        f.pkg("target").get_path_string(),
    );
    f.ensure_symbolic_link(
        &f.pkg("inconsistent/bad"),
        f.pkg("target").get_path_string(),
    );

    let bad_rooted_path = f.root_rooted_path(&f.pkg("inconsistent/bad"));
    let real_stat = std::fs::metadata(platform(&bad_rooted_path.as_path())).unwrap();
    // Intentionally say "regular file, not a symbolic link", which disagrees with the file system.
    f.stub_stat(
        &bad_rooted_path.as_path(),
        Some(regular_file_status(&real_stat)),
    );

    let sky_key = f.created_glob_related_sky_key("inconsistent/*", GlobberOperation::FilesAndDirs);
    let result = f.evaluate(&sky_key);
    let exception = error_of(&result, &sky_key);
    assert!(exception.is_inconsistent_filesystem(), "{exception:?}");
    assert!(
        exception
            .get_message()
            .contains("Inconsistent filesystem operations. readdir and stat disagree"),
        "{exception:?}"
    );
}

/// The test below covers the case when `DirectoryListingValue` contains multiple symlinks, which
/// is common for bazel shell integration tests. Bazel shell integration tests usually create
/// symlinks for all source files.
///
/// Expect all matches to be returned when globbing multiple symlinks under the directory.
// Java: GlobTestBase.testSymlinksUnderDirectory_shouldAllBeGlobbed
#[test]
fn test_symlinks_under_directory_should_all_be_globbed() {
    let f = Fixture::new();
    f.create_directory_and_parents(&f.root.get_relative_str("targets"));
    f.create_directory_and_parents(&f.pkg("symlinks"));
    for c in 'a'..='z' {
        let target = f.root.get_relative_str(&format!("targets/{c}.ext"));
        f.create_empty_file(&target);
        f.ensure_symbolic_link(
            &f.pkg(&format!("symlinks/{c}.ext")),
            target.get_path_string(),
        );
    }

    let all_expected_paths: Vec<String> =
        ('a'..='z').map(|c| format!("symlinks/{c}.ext")).collect();
    let all_expected_paths: Vec<&str> = all_expected_paths.iter().map(String::as_str).collect();
    f.assert_single_glob_matches_op(
        "symlinks/*.ext",
        GlobberOperation::FilesAndDirs,
        &all_expected_paths,
    );
}

// Java: GlobTestBase.subpackages_simple
#[test]
fn subpackages_simple() {
    let f = Fixture::new();
    f.make_empty_package("horse");
    f.make_empty_package("monkey");
    f.make_empty_package("horse/saddle");

    // "horse/saddle" should not be in the results because horse/saddle is too deep. a2/b2 added by
    // setup().
    f.assert_subpackage_matches("**", /* => */ &["a2/b2", "horse", "monkey"]);
}

// Java: GlobTestBase.subpackages_empty
#[test]
fn subpackages_empty() {
    let f = Fixture::new();
    f.assert_subpackage_matches("foo/*", &[]);
    f.assert_subpackage_matches("foo/**", &[]);
}

// Java: GlobTestBase.subpackages_doubleStarPatternWithNamedChild
#[test]
fn subpackages_double_star_pattern_with_named_child() {
    let f = Fixture::new();
    f.assert_subpackage_matches("**/bar", &[]);
}

// Java: GlobTestBase.subpackages_noWildcard
#[test]
fn subpackages_no_wildcard() {
    let f = Fixture::new();
    f.make_empty_package("sub1");
    f.make_empty_package("sub2");
    f.make_empty_package("sub3/deep");
    f.make_empty_package("sub4/deeper/deeper");

    f.assert_subpackage_matches("sub", &[]);
    f.assert_subpackage_matches("sub1", &["sub1"]);
    f.assert_subpackage_matches("sub2", &["sub2"]);
    f.assert_subpackage_matches("sub3/deep", &["sub3/deep"]);
    f.assert_subpackage_matches("sub4/deeper/deeper", &["sub4/deeper/deeper"]);
}

// Java: GlobTestBase.subpackages_zeroLevelDeep
fn subpackages_zero_level_deep(with_deeper_subpackage: bool) {
    let f = Fixture::new();
    f.make_empty_package("sub");
    if with_deeper_subpackage {
        f.make_empty_package("sub/subOfSub");
    }

    f.assert_subpackage_matches("sub/*", &[]);

    // `**` is considered to matching nothing below.
    f.assert_subpackage_matches("sub/**", &["sub"]);
    f.assert_subpackage_matches("sub/**/**", &["sub"]);

    f.assert_subpackage_matches("sub/**/foo", &[]);
    f.assert_subpackage_matches("sub/**/foo/**", &[]);
}

#[test]
fn subpackages_zero_level_deep_with_deeper_subpackage_true() {
    subpackages_zero_level_deep(true);
}

#[test]
fn subpackages_zero_level_deep_with_deeper_subpackage_false() {
    subpackages_zero_level_deep(false);
}

// Java: GlobTestBase.subpackages_oneLevelDeep
#[test]
fn subpackages_one_level_deep() {
    let f = Fixture::new();
    f.make_empty_package("base/sub");
    f.make_empty_package("base/sub2");
    f.make_empty_package("base/sub3");

    let matching_patterns = [
        "base/*",
        "base/**",
        "base/**/**",
        "base/**/sub*",
        "base/**/sub*/**",
    ];

    for pattern in matching_patterns {
        f.assert_subpackage_matches(
            pattern,
            /* => */ &["base/sub", "base/sub2", "base/sub3"],
        );
    }
}

// Java: GlobTestBase.subpackages_deepRecurse
#[test]
fn subpackages_deep_recurse() {
    let f = Fixture::new();
    f.make_empty_package("base/sub/1");
    f.make_empty_package("base/sub/2");
    f.make_empty_package("base/sub2/3");
    f.make_empty_package("base/sub2/4");
    f.make_empty_package("base/sub3/5");
    f.make_empty_package("base/sub3/6");

    f.create_empty_file(&f.pkg("foo/bar/BUILD"));

    // * doesn't go deep enough, so no matches
    f.assert_subpackage_matches("base/*", &[]);

    let matching_patterns = [
        "base/**",
        "base/*/*",
        "base/*/*/**",
        "base/*/*/**/**",
        "base/**/sub*/**",
    ];

    for pattern in matching_patterns {
        f.assert_subpackage_matches(
            pattern,
            &[
                "base/sub/1",
                "base/sub/2",
                "base/sub2/3",
                "base/sub2/4",
                "base/sub3/5",
                "base/sub3/6",
            ],
        );
    }
}

// Java: GlobTestBase.subpackages_middleWildcard
#[test]
fn subpackages_middle_wildcard() {
    let f = Fixture::new();
    f.make_empty_package("base/same");
    f.make_empty_package("base/sub1/same");
    f.make_empty_package("base/sub2/same");
    f.make_empty_package("base/sub3/same");
    f.make_empty_package("base/sub4/same");
    f.make_empty_package("base/sub5/same");
    f.make_empty_package("base/sub6/same");
    f.make_empty_package("base/sub7/sub8/same");
    f.make_empty_package("base/sub9/sub10/sub11/same");

    f.assert_subpackage_matches(
        "base/*/same",
        &[
            "base/sub1/same",
            "base/sub2/same",
            "base/sub3/same",
            "base/sub4/same",
            "base/sub5/same",
            "base/sub6/same",
        ],
    );

    f.assert_subpackage_matches(
        "base/**/same",
        &[
            "base/same",
            "base/sub1/same",
            "base/sub2/same",
            "base/sub3/same",
            "base/sub4/same",
            "base/sub5/same",
            "base/sub6/same",
            "base/sub7/sub8/same",
            "base/sub9/sub10/sub11/same",
        ],
    );
}

// Java: GlobTestBase.subpackages_testSymlinks
#[test]
fn subpackages_test_symlinks() {
    let f = Fixture::new();
    let new_package_path = f.pkg("path/to/pkg");
    f.make_empty_package_at(&new_package_path);

    f.create_directory_and_parents(&f.pkg("symlinks"));
    f.ensure_symbolic_link(
        &f.pkg("symlinks/deeplink"),
        new_package_path.get_path_string(),
    );
    f.ensure_symbolic_link(&f.pkg("shallowlink"), new_package_path.get_path_string());

    f.assert_subpackage_matches(
        "**",
        &["a2/b2", "symlinks/deeplink", "path/to/pkg", "shallowlink"],
    );
    f.assert_subpackage_matches("*", &["shallowlink"]);

    f.assert_subpackage_matches("symlinks/**", &["symlinks/deeplink"]);
    f.assert_subpackage_matches("symlinks/*", &["symlinks/deeplink"]);
}

// The test cases below cover scenario when there are multiple GlobRequests defined.

// Java: GlobsFunctionTest.testGlobs_allGlobRequestsAllSucceeds
#[test]
fn test_globs_all_glob_requests_all_succeeds() {
    let f = Fixture::new();
    let glob_request1 =
        GlobRequest::create("foo/barnacle/**", GlobberOperation::FilesAndDirs).unwrap();
    let glob_request2 = GlobRequest::create("foo/bar/**", GlobberOperation::Files).unwrap();
    let glob_request3 = GlobRequest::create("a2/**", GlobberOperation::Subpackages).unwrap();

    let globs_value = f
        .query_globs_value(&GlobsKey::key(
            pkg_id(),
            Root::from_path(f.root.clone()),
            [glob_request1, glob_request2, glob_request3],
        ))
        .unwrap();
    assert_eq!(
        path_strings(&globs_value),
        [
            "a2/b2",
            "foo/barnacle",
            "foo/barnacle/wiz",
            "foo/bar/wiz/file"
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<BTreeSet<_>>()
    );
}

// Java: GlobsFunctionTest.testGlobs_oneGoodAndOneGlobUnboundedSymlink
#[test]
fn test_globs_one_good_and_one_glob_unbounded_symlink() {
    let f = Fixture::new();
    f.create_directory_and_parents(&f.pkg("parent/sub"));
    f.ensure_symbolic_link(
        &f.pkg("parent/sub/symlink"),
        f.pkg("parent").get_path_string(),
    );

    let unbounded_symlinks_glob_request =
        GlobRequest::create("parent/sub/*", GlobberOperation::FilesAndDirs).unwrap();
    let good_glob_request = GlobRequest::create("foo/bar/**", GlobberOperation::Files).unwrap();

    let globs_key = GlobsKey::key(
        pkg_id(),
        Root::from_path(f.root.clone()),
        [unbounded_symlinks_glob_request, good_glob_request],
    );
    let result = f.evaluate(&globs_key);

    let exception = error_of(&result, &globs_key);
    assert!(
        matches!(
            exception.kind(),
            IOExceptionKind::FileSymlinkInfiniteExpansion { .. }
        ),
        "{exception:?}"
    );
    assert!(
        exception
            .get_message()
            .contains("Infinite symlink expansion"),
        "{exception:?}"
    );
}

// Java: GlobsFunctionTest.testGlobs_bothTwoGlobBothAreSymlinkCycles
#[test]
fn test_globs_both_two_glob_both_are_symlink_cycles() {
    let f = Fixture::new();
    f.create_directory_and_parents(&f.pkg("parent/sub1"));
    f.ensure_symbolic_link(
        &f.pkg("parent/sub1/self1"),
        f.pkg("parent").get_path_string(),
    );
    let symlink_glob_request1 =
        GlobRequest::create("parent/sub1/*", GlobberOperation::FilesAndDirs).unwrap();

    f.create_directory_and_parents(&f.pkg("parent/sub2"));
    f.ensure_symbolic_link(
        &f.pkg("parent/sub2/self2"),
        f.pkg("parent").get_path_string(),
    );
    let symlink_glob_request2 =
        GlobRequest::create("parent/sub2/*", GlobberOperation::FilesAndDirs).unwrap();

    let globs_key = GlobsKey::key(
        pkg_id(),
        Root::from_path(f.root.clone()),
        [symlink_glob_request1, symlink_glob_request2],
    );
    let result = f.evaluate(&globs_key);

    let exception = error_of(&result, &globs_key);
    let IOExceptionKind::FileSymlinkInfiniteExpansion { chain, .. } = exception.kind() else {
        panic!("a FileSymlinkInfiniteExpansionException, got {exception:?}");
    };
    assert!(
        exception
            .get_message()
            .contains("Infinite symlink expansion"),
        "{exception:?}"
    );

    // The two globs are evaluated in parallel inside GlobsFunction, so it is non-deterministic
    // which SymlinkInfiniteExpansionException is thrown and caught first. So this test only needs
    // to verify the output error is from either one of the SymlinkInfiniteExpansion errors.
    let candidates = [
        f.root_rooted_path(&f.pkg("parent/sub1/self1")),
        f.root_rooted_path(&f.pkg("parent/sub2/self2")),
    ];
    assert!(
        chain.iter().any(|p| candidates.contains(p)),
        "chain {chain:?}"
    );
}

// Java: GlobsValueTest.testSerialization
#[test]
#[ignore = "Blaze has no Skyframe serialization (Java SerializationTester, FsUtils.TEST_FILESYSTEM and the GlobsValue.Key codec are not ported)"]
fn test_serialization() {
    unreachable!("ignored: no serialization port");
}

// Java: GlobsValueTest.testPrintingDeterministic
#[test]
fn test_printing_deterministic() {
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let package_id = PackageIdentifier::create(
        RepositoryName::create("foo").unwrap(),
        PathFragment::create("//bar"),
    );
    let package_root = Root::from_path(fs.get_path("/packageRoot"));

    let glob_request1 = GlobRequest::create("*", GlobberOperation::FilesAndDirs).unwrap();
    let glob_request2 = GlobRequest::create("foo/**", GlobberOperation::Subpackages).unwrap();
    let glob_request3 = GlobRequest::create("**/*", GlobberOperation::Files).unwrap();

    let key = |requests: [&GlobRequest; 3]| {
        format!(
            "{:?}",
            GlobsKey::key(
                package_id.clone(),
                package_root.clone(),
                requests.into_iter().cloned()
            )
        )
    };
    let key1 = key([&glob_request1, &glob_request2, &glob_request3]);
    let key2 = key([&glob_request1, &glob_request3, &glob_request2]);
    let key3 = key([&glob_request2, &glob_request1, &glob_request3]);
    let key4 = key([&glob_request2, &glob_request3, &glob_request1]);
    let key5 = key([&glob_request3, &glob_request1, &glob_request2]);
    let key6 = key([&glob_request3, &glob_request2, &glob_request1]);
    super::equals_tester(&[vec![
        key1,
        key2,
        key3,
        key4,
        key5,
        key6,
        "<GlobsKey packageRoot = /packageRoot, packageIdentifier = @@foo///bar, \
         globRequests = [GlobRequest: * FILES_AND_DIRS,GlobRequest: **/* FILES,\
         GlobRequest: foo/** SUBPACKAGES]>"
            .to_owned(),
    ]]);
}
