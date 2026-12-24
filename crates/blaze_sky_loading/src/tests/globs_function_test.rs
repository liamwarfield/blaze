//! Port of GlobTestBase (through its GLOBS subclass GlobsFunctionTest and its GLOB subclass
//! GlobFunctionTest), and GlobsValueTest.
//!
//! Java: src/test/java/com/google/devtools/build/lib/skyframe/{GlobTestBase,GlobsFunctionTest,
//! GlobFunctionTest,GlobsValueTest}.java.
//!
//! The GlobTestBase cases are in `glob_test_base_cases.rs`, included once per subclass: module
//! `glob_test_base_globs` (GlobsFunctionTest) and `glob_test_base_glob` (GlobFunctionTest with
//! `recursionInSingleFunction = true`, the GLOB function Bazel creates; the
//! `GlobFunctionWithMultipleRecursiveFunctions` variant is skipped as dead at the pin:
//! SkyframeExecutor.java:1005 creates GLOB with `recursionInSingleFunction = true`; globs.rs:1025).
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

use std::collections::{BTreeSet, HashMap, HashSet};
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
use crate::globs::{GlobDescriptor, GlobRequest, GlobValue, GlobsKey, GlobsValue};
use crate::io::{IOException, IOExceptionKind};
use crate::test_util::{FakeRepos, Scratch, TestSetup, evaluate, platform};

/// Java `GlobTestBase.CustomInMemoryFs.stubbedStats`: `None` stubs "not found".
type StubbedStats = Arc<Mutex<HashMap<String, Option<FileStatus>>>>;

/// Which subclass of GlobTestBase a fixture is: the function its globs are evaluated by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// GlobsFunctionTest: a GLOBS key with one request.
    Globs,
    /// GlobFunctionTest: a GLOB key (`GlobValue.key`, empty subdir).
    Glob,
}

// Java: GlobTestBase.setUp
struct Fixture {
    kind: Kind,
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
        Fixture::with(Kind::Globs)
    }

    // Java: GlobFunctionTest.createGlobSkyFunction
    // Java: GlobsFunctionTest.createGlobSkyFunction
    // (both functions are registered by the loading functions of TestSetup)
    fn with(kind: Kind) -> Fixture {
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
            kind,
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
    fn globs_key(&self, pattern: &str, operation: GlobberOperation) -> GlobsKey {
        GlobsKey::key(
            pkg_id(),
            Root::from_path(self.root.clone()),
            [GlobRequest::create(pattern, operation).unwrap()],
        )
    }

    // Java: GlobFunctionTest.createdGlobRelatedSkyKey
    fn glob_key(&self, pattern: &str, operation: GlobberOperation) -> GlobDescriptor {
        GlobValue::key(
            pkg_id(),
            Root::from_path(self.root.clone()),
            pattern,
            operation,
            PathFragment::empty_fragment(),
        )
        .unwrap()
    }

    // Java: GlobTestBase.createdGlobRelatedSkyKey
    fn created_glob_related_sky_key(&self, pattern: &str, operation: GlobberOperation) -> SkyKey {
        match self.kind {
            Kind::Globs => SkyKey::new(self.globs_key(pattern, operation)),
            Kind::Glob => SkyKey::new(self.glob_key(pattern, operation)),
        }
    }

    /// `evaluator.evaluate(ImmutableList.of(skyKey), EVALUATION_OPTIONS)` (no keep going).
    fn evaluate(&self, key: &SkyKey) -> EvaluationResult {
        evaluate(
            &self.evaluator,
            vec![key.clone()],
            /* keep_going= */ false,
            Arc::new(StoredEventHandler::new()),
        )
    }

    /// Java `queryGlobsValue`: the value, or the exception of `result.getError()`.
    // Java: GlobsFunctionTest.queryGlobsValue
    fn query_globs_value(&self, globs_key: &GlobsKey) -> Result<Arc<GlobsValue>, SkyError> {
        let result = self.evaluate(&SkyKey::new(globs_key.clone()));
        if result.has_error() {
            let error = result.get_first_error().expect("an error");
            return Err(error
                .get_exception()
                .unwrap_or_else(|| panic!("an exception, not a cycle: {:?}", error))
                .clone());
        }
        Ok(result.get(globs_key).expect("a GlobsValue"))
    }

    /// The matches of one glob (the value's `getMatches()`; two values are equal when their
    /// matches are).
    // Java: GlobsFunctionTest.runSingleGlob
    // Java: GlobFunctionTest.runSingleGlob
    fn run_single_glob(
        &self,
        pattern: &str,
        operation: GlobberOperation,
    ) -> Result<HashSet<PathFragment>, SkyError> {
        match self.kind {
            Kind::Globs => Ok(self
                .query_globs_value(&self.globs_key(pattern, operation))?
                .get_matches()
                .clone()),
            Kind::Glob => {
                let key = self.glob_key(pattern, operation);
                let result = self.evaluate(&SkyKey::new(key.clone()));
                if result.has_error() {
                    let error = result.get_first_error().expect("an error");
                    return Err(error
                        .get_exception()
                        .unwrap_or_else(|| panic!("an exception, not a cycle: {:?}", error))
                        .clone());
                }
                Ok(result.get(&key).expect("a GlobValue").get_matches().clone())
            }
        }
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
        assert_eq!(value1.unwrap(), value2.unwrap());
    }

    // Java: GlobsFunctionTest.getSubpackagesMatches
    // Java: GlobTestBase.assertSubpackageMatches
    fn assert_subpackage_matches(&self, pattern: &str, expecteds: &[&str]) {
        let value = self
            .run_single_glob(pattern, GlobberOperation::Subpackages)
            .unwrap_or_else(|e| panic!("glob {pattern} failed: {e}"));
        let mut got: Vec<String> = value.iter().map(|p| p.to_string()).collect();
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

// PORT: no Java counterpart. GlobsFunction keeps one regex pattern cache for its life
// (GlobsFunction.java:73) and the GLOB function one that complete() replaces
// (GlobFunction.java:56-59); PatternWithWildcardProducer passes it to UnixGlob.matches
// (PatternWithWildcardProducer.java:112), which caches a segment only when it needs a regex
// (UnixGlob.java:245-247; "b*r*" does, "foo" is no wildcard segment). Not oracle-checked.
#[test]
fn blaze_only_wildcard_segments_enter_the_regex_pattern_caches() {
    let f = Fixture::new();
    let config = &f.setup.config;
    f.query_globs_value(&f.globs_key("foo/b*r*", GlobberOperation::FilesAndDirs))
        .unwrap();
    assert_eq!(
        config.globs_function.regex_pattern_cache_keys(),
        vec!["b*r*"]
    );
    assert!(config.glob_function.regex_pattern_cache_keys().is_empty());

    let glob_key = SkyKey::new(f.glob_key("foo/b*r*", GlobberOperation::FilesAndDirs));
    assert!(!f.evaluate(&glob_key).has_error());
    assert_eq!(
        config.glob_function.regex_pattern_cache_keys(),
        vec!["b*r*"]
    );

    config.glob_function.complete();
    assert!(config.glob_function.regex_pattern_cache_keys().is_empty());
    assert_eq!(
        config.globs_function.regex_pattern_cache_keys(),
        vec!["b*r*"]
    );
}

fn path_strings(matches: &HashSet<PathFragment>) -> BTreeSet<String> {
    matches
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
fn error_of(result: &EvaluationResult, key: &SkyKey) -> IOException {
    assert!(result.has_error());
    let error_info = result
        .get_error(key)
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

mod glob_test_base_globs {
    use super::*;

    fn fixture() -> Fixture {
        Fixture::with(Kind::Globs)
    }

    include!("glob_test_base_cases.rs");
}

mod glob_test_base_glob {
    use super::*;

    fn fixture() -> Fixture {
        Fixture::with(Kind::Glob)
    }

    include!("glob_test_base_cases.rs");
}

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
        path_strings(globs_value.get_matches()),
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
    let result = f.evaluate(&SkyKey::new(globs_key.clone()));

    let exception = error_of(&result, &SkyKey::new(globs_key.clone()));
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
    let result = f.evaluate(&SkyKey::new(globs_key.clone()));

    let exception = error_of(&result, &SkyKey::new(globs_key.clone()));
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

// Java: src/test/java/com/google/devtools/build/lib/skyframe/GlobsValueTest.java:35 GlobsValueTest.testSerialization
// Not ported: Blaze has no Skyframe serialization (Java SerializationTester, FsUtils.TEST_FILESYSTEM
// and the GlobsValue.Key codec are not ported); row `serialization` of
// docs/not-ported.md (no stub, 19:11 rule).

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
