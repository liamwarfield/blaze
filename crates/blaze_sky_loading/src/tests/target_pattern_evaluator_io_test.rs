//! Target pattern evaluation over a file system that misreports: the failure detail of a
//! filesystem inconsistency met while resolving a pattern.
//!
//! Java: src/test/java/com/google/devtools/build/lib/pkgcache/TargetPatternEvaluatorIOTest.java.
//! Its `@TestParameter boolean keepGoing` cases are one test per value. The file system's
//! transformers are a `FaultInjectingFileSystem`'s hooks; `TestUtils.makeDisappearingFileCache`
//! is the syscall cache below (blaze_query_testing has the same helper; this crate does not
//! depend on it).
//!
//! PORT: `testBadStat` and `testBadStatPathAsTarget` declare `sh_library(name = 'parent')`;
//! this harness has Bazel's own rules without `sh_library` (it comes from rules_shell), so the
//! package declares a `filegroup`, as `testBadReaddirKeepGoing` does. The rule's kind is not
//! what these tests check.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use blaze_cmdline::{TargetParsingException, TargetPattern};
use blaze_events::{EventKind, StoredEventHandler};
use blaze_protos::failure_details::failure_detail::Category;
use blaze_protos::failure_details::package_loading;
use blaze_vfs::symlinks::Symlinks;
use blaze_vfs::syscall_cache::{DirentTypeWithSkip, SyscallCache, XattrProvider, no_cache};
use blaze_vfs::testing::{FaultInjectingFileSystem, Hooks};
use blaze_vfs::{Dirent, DirentType, FileStatus, Path, PathFragment};

use crate::package_function::SkyframePackageLocator;
use crate::package_manager::{PreloadTargetPatternsError, SkyframePackageManager};
use crate::test_util::{FakeRepos, Scratch, TestSetup};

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

/// `parseTargetPatternList(parser, reporter, patterns, keepGoing)` expected to throw.
// Java: src/test/java/com/google/devtools/build/lib/pkgcache/AbstractTargetPatternEvaluatorTest.java parseTargetPatternList
fn parse_target_pattern_list_throws(
    setup: &TestSetup,
    pattern: &str,
    keep_going: bool,
) -> TargetParsingException {
    let events = Arc::new(StoredEventHandler::new());
    match manager(setup).preload_target_patterns(
        events,
        TargetPattern::default_parser(),
        &[pattern.to_owned()],
        keep_going,
    ) {
        Err(PreloadTargetPatternsError::TargetParsing(e)) => e,
        Err(PreloadTargetPatternsError::Interrupted) => panic!("InterruptedException"),
        Ok(_) => panic!("expected TargetParsingException for {pattern}"),
    }
}

/// `e.getDetailedExitCode().getFailureDetail().getPackageLoading().getCode()`.
fn package_loading_code(e: &TargetParsingException) -> Option<i32> {
    match e
        .get_detailed_exit_code()
        .get_failure_detail()
        .and_then(|d| d.category.clone())
    {
        Some(Category::PackageLoading(p)) => Some(p.code),
        _ => None,
    }
}

/// The file system of a Java test that overrides `statNullable` on an `InMemoryFileSystem`:
/// `stat` asks `transform` first, and `readdir` is Java's base `FileSystem.readdir`, which
/// `InMemoryFileSystem` does not override: each child's type is `direntFromStat` of
/// `statNullable(child)`, the overridden one (so a listing stats every child through
/// `transform`). Blaze's scratch file system is Unix's, whose `readdir` takes the types from the
/// directory itself, as Java's `UnixFileSystem.readdir` does (UnixFileSystem.java:88).
// Java: com/google/devtools/build/lib/vfs/FileSystem.java:619 FileSystem.readdir
// Java: com/google/devtools/build/lib/vfs/FileSystem.java:594 FileSystem.direntFromStat
fn stat_transforming_scratch(
    transform: impl Fn(&str, bool, FileStatus) -> FileStatus + Send + Sync + 'static,
) -> Scratch {
    type StatFn = dyn Fn(&str, bool) -> io::Result<FileStatus> + Send + Sync;
    let stat: Arc<StatFn> = Arc::new(move |path: &str, follow_symlinks: bool| {
        let metadata = if follow_symlinks {
            std::fs::metadata(path)
        } else {
            std::fs::symlink_metadata(path)
        }?;
        Ok(transform(
            path,
            follow_symlinks,
            FileStatus::from_metadata(&metadata),
        ))
    });
    let stat_for_readdir = stat.clone();
    Scratch::with_file_system(move |unix| {
        FaultInjectingFileSystem::new(
            unix,
            Hooks {
                stat: Some(Box::new(move |path, follow_symlinks| {
                    Some(stat(path, follow_symlinks))
                })),
                readdir: Some(Box::new(move |path, follow_symlinks| {
                    let entries = match std::fs::read_dir(path) {
                        Ok(entries) => entries,
                        Err(e) => return Some(Err(e)),
                    };
                    let mut dirents = Vec::new();
                    for entry in entries {
                        let name = match entry {
                            Ok(entry) => entry.file_name().to_string_lossy().into_owned(),
                            Err(e) => return Some(Err(e)),
                        };
                        let child = format!("{path}/{name}");
                        let dirent_type = match stat_for_readdir(&child, follow_symlinks) {
                            Err(_) => DirentType::Unknown,
                            Ok(s) if s.is_special_file() => DirentType::Unknown,
                            Ok(s) if s.is_file() => DirentType::File,
                            Ok(s) if s.is_directory() => DirentType::Directory,
                            Ok(s) if s.is_symbolic_link() => DirentType::Symlink,
                            Ok(_) => DirentType::Unknown,
                        };
                        dirents.push(Dirent::new(name, dirent_type));
                    }
                    Some(Ok(dirents))
                })),
                ..Default::default()
            },
        )
    })
}

/// `createInconsistentFileStateTransformer(badPathSuffix)`: a path ending in `badPathSuffix`
/// is a directory once, then neither a directory, a file nor a symbolic link. Its first stat is
/// the listing of its parent (see [`stat_transforming_scratch`]); the second, FileStateValue's,
/// then fails with "neither a file nor directory nor symlink" (FileStateValue.java:130).
/// PORT: Java's flag flips at the first `isDirectory()` call on any status of the path; here at
/// its first stat (a Rust `FileStatus` is plain data). Each stat here is read by one
/// `isDirectory()`-deciding check, so the two agree.
// Java: src/test/java/com/google/devtools/build/lib/pkgcache/TargetPatternEvaluatorIOTest.java:173 TargetPatternEvaluatorIOTest.createInconsistentFileStateTransformer
fn inconsistent_file_state_scratch(bad_path_suffix: &'static str) -> Scratch {
    let is_directory = Arc::new(AtomicBool::new(true));
    stat_transforming_scratch(move |path, _follow_symlinks, stat| {
        if !path.ends_with(bad_path_suffix) {
            return stat;
        }
        let directory_bit = if is_directory.swap(false, Ordering::SeqCst) {
            0o040000
        } else {
            0
        };
        FileStatus::new(
            stat.get_permissions() | directory_bit,
            stat.get_last_modified_time(),
            stat.get_last_change_time(),
            stat.get_size(),
            stat.get_node_id(),
        )
    })
}

/// `createBadDirectoryListingTransformer(badPathSuffix)`.
// Java: src/test/java/com/google/devtools/build/lib/pkgcache/TargetPatternEvaluatorIOTest.java:244 TargetPatternEvaluatorIOTest.createBadDirectoryListingTransformer
fn bad_directory_listing_scratch(bad_path_suffix: &'static str) -> Scratch {
    Scratch::with_file_system(move |unix| {
        FaultInjectingFileSystem::new(
            unix,
            Hooks {
                readdir: Some(Box::new(move |path, _follow_symlinks| {
                    path.ends_with(bad_path_suffix).then(|| {
                        Err(io::Error::other(format!(
                            "Path ended in {bad_path_suffix}, so readdir failed."
                        )))
                    })
                })),
                ..Default::default()
            },
        )
    })
}

/// `TestUtils.makeDisappearingFileCache(path)`.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestUtils.java:131 TestUtils.makeDisappearingFileCache
struct DisappearingFileCache {
    bad_path: PathFragment,
}

impl XattrProvider for DisappearingFileCache {}

impl SyscallCache for DisappearingFileCache {
    fn readdir(&self, path: &Path) -> io::Result<Vec<Dirent>> {
        no_cache().readdir(path)
    }

    fn stat_if_found(&self, path: &Path, symlinks: Symlinks) -> io::Result<Option<FileStatus>> {
        if path.as_fragment().ends_with(&self.bad_path) {
            Ok(None)
        } else {
            no_cache().stat_if_found(path, symlinks)
        }
    }

    fn get_type(&self, path: &Path, _symlinks: Symlinks) -> io::Result<Option<DirentTypeWithSkip>> {
        Ok(Some(if path.as_fragment().ends_with(&self.bad_path) {
            DirentTypeWithSkip::File
        } else {
            DirentTypeWithSkip::FilesystemOpSkipped
        }))
    }

    fn clear(&self) {}
}

/// `testBadStat`: a child with an inconsistent stat (first a directory, then not) makes `...`
/// fail with TRANSIENT_INCONSISTENT_FILESYSTEM_ERROR (the ProcessPackageDirectoryException arm
/// of TargetPatternFunction.java:168), even with keep going.
// Java: src/test/java/com/google/devtools/build/lib/pkgcache/TargetPatternEvaluatorIOTest.java:104 TargetPatternEvaluatorIOTest.testBadStat
fn test_bad_stat(keep_going: bool) {
    // Java declares sh_library(name = 'parent'); this harness has Bazel's own rules, where
    // sh_library is not native (rules_shell defines it), so a filegroup stands in. No assertion
    // depends on the rule's kind: the failure is the listing of parent/badstat.
    let s = TestSetup::with_bazel_rules_on(
        FakeRepos::default(),
        inconsistent_file_state_scratch("parent/badstat"),
    );
    s.scratch
        .file(&s.ws("parent/BUILD"), "filegroup(name = 'parent')");
    s.scratch.dir(&s.ws("parent/badstat"));
    let e = parse_target_pattern_list_throws(&s, "//parent/...", keep_going);
    assert!(
        e.get_message()
            .contains("Inconsistent filesystem operations"),
        "{}",
        e.get_message()
    );
    assert_eq!(
        package_loading_code(&e),
        Some(package_loading::Code::TransientInconsistentFilesystemError as i32),
        "{e:?}"
    );
}

#[test]
fn test_bad_stat_keep_going() {
    test_bad_stat(true);
}

#[test]
fn test_bad_stat_no_keep_going() {
    test_bad_stat(false);
}

/// The ProcessPackageDirectoryException arm on its own (Blaze-only; no JUnit case reaches it
/// in this harness while `testBadStat` waits): a BUILD file listed in its directory whose stat
/// fails, under `...`, fails with the exception's code, TRANSIENT_INCONSISTENT_FILESYSTEM_ERROR
/// (PostAnalysisQueryTest.inconsistentSkyQueryIncremental's case, at the loading level).
// Java: com/google/devtools/build/lib/skyframe/TargetPatternFunction.java:168 TargetPatternFunction.TargetPatternFunctionException.<init>
// Java: com/google/devtools/build/lib/io/ProcessPackageDirectoryException.java:38 ProcessPackageDirectoryException.<init>
fn disappearing_build_file_under_recursive_pattern(keep_going: bool) {
    let mut s = TestSetup::with_bazel_rules(FakeRepos::default());
    s.scratch
        .file(&s.ws("parent/BUILD"), "filegroup(name = 'parent')");
    s.config.syscall_cache = Arc::new(DisappearingFileCache {
        bad_path: PathFragment::create("parent/BUILD"),
    });
    let e = parse_target_pattern_list_throws(&s, "//parent/...", keep_going);
    assert!(
        e.get_message()
            .contains("could not be processed: Inconsistent filesystem operations"),
        "{}",
        e.get_message()
    );
    assert_eq!(
        package_loading_code(&e),
        Some(package_loading::Code::TransientInconsistentFilesystemError as i32),
        "{e:?}"
    );
}

#[test]
fn disappearing_build_file_under_recursive_pattern_keep_going() {
    disappearing_build_file_under_recursive_pattern(true);
}

#[test]
fn disappearing_build_file_under_recursive_pattern_no_keep_going() {
    disappearing_build_file_under_recursive_pattern(false);
}

/// `testBadStatPathAsTarget`: a BUILD file that is listed but whose stat fails makes the
/// path-as-target `parent` fail with TRANSIENT_INCONSISTENT_FILESYSTEM_ERROR (the
/// InconsistentFilesystemException arm of TargetPatternFunction.java:163), even with keep going.
// Java: src/test/java/com/google/devtools/build/lib/pkgcache/TargetPatternEvaluatorIOTest.java:131 TargetPatternEvaluatorIOTest.testBadStatPathAsTarget
fn test_bad_stat_path_as_target(keep_going: bool) {
    // Java declares sh_library(name = 'parent'); this harness has Bazel's own rules, where
    // sh_library is not native (rules_shell defines it), so a filegroup stands in. No assertion
    // depends on the rule's kind: the failure is the stat of parent/BUILD.
    let mut s = TestSetup::with_bazel_rules(FakeRepos::default());
    s.scratch
        .file(&s.ws("parent/BUILD"), "filegroup(name = 'parent')");
    s.config.syscall_cache = Arc::new(DisappearingFileCache {
        bad_path: PathFragment::create("parent/BUILD"),
    });
    let e = parse_target_pattern_list_throws(&s, "parent", keep_going);
    assert!(
        e.get_message()
            .contains("Inconsistent filesystem operations"),
        "{}",
        e.get_message()
    );
    assert_eq!(
        package_loading_code(&e),
        Some(package_loading::Code::TransientInconsistentFilesystemError as i32),
        "{e:?}"
    );
}

#[test]
fn test_bad_stat_path_as_target_keep_going() {
    test_bad_stat_path_as_target(true);
}

#[test]
fn test_bad_stat_path_as_target_no_keep_going() {
    test_bad_stat_path_as_target(false);
}

/// `testBadReaddirKeepGoing`: a subdirectory whose listing fails does not stop the rest of `...`.
// Java: src/test/java/com/google/devtools/build/lib/pkgcache/TargetPatternEvaluatorIOTest.java:150 TargetPatternEvaluatorIOTest.testBadReaddirKeepGoing
#[test]
fn test_bad_readdir_keep_going() {
    let s = TestSetup::with_bazel_rules_on(
        FakeRepos::default(),
        bad_directory_listing_scratch("parent/badstat"),
    );
    s.scratch
        .file(&s.ws("parent/BUILD"), "filegroup(name = 'parent')");
    s.scratch.dir(&s.ws("parent/badstat"));
    let events = Arc::new(StoredEventHandler::new());
    let result = manager(&s)
        .preload_target_patterns(
            events.clone(),
            TargetPattern::default_parser(),
            &["//parent/...".to_owned()],
            true,
        )
        .expect("no error");
    let labels: Vec<String> = result["//parent/..."]
        .iter()
        .map(|t| t.get_label().to_string())
        .collect();
    assert_eq!(labels, ["//parent:parent"]);
    let expected = "Failed to list directory contents, for parent/badstat, skipping: Path ended in \
                    parent/badstat, so readdir failed";
    assert!(
        events
            .get_events()
            .iter()
            .any(|e| e.get_kind() == EventKind::Error && e.get_message().contains(expected)),
        "{:?}",
        events.get_events()
    );
}

/// The objects of type `T` posted on `events`.
fn posted<T: Clone + 'static>(events: &StoredEventHandler) -> Vec<T> {
    events
        .get_posts()
        .iter()
        .filter_map(|p| {
            let any: &dyn std::any::Any = &**p;
            any.downcast_ref::<T>().cloned()
        })
        .collect()
}

/// A pattern whose package does not exist: without keep-going, one `PatternExpandingError.failed`
/// is posted before the throw, with the exception's message; with keep-going, one `skipped`.
/// No Java test asserts these posts; the build event file shows them (an aborted `pattern` or
/// `patternSkipped` event).
// Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:155 SkyframeTargetPatternEvaluator.preloadTargetPatterns
// Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:157 SkyframeTargetPatternEvaluator.preloadTargetPatterns
#[test]
fn failed_pattern_posts_pattern_expanding_error() {
    use crate::pattern_expanding_error::PatternExpandingError;
    let s = TestSetup::with_bazel_rules(FakeRepos::default());
    let pattern = "//nosuchpkg:all".to_owned();

    let events = Arc::new(StoredEventHandler::new());
    let e = match manager(&s).preload_target_patterns(
        events.clone(),
        TargetPattern::default_parser(),
        std::slice::from_ref(&pattern),
        false,
    ) {
        Err(PreloadTargetPatternsError::TargetParsing(e)) => e,
        other => panic!("expected TargetParsingException: {:?}", other.map(|_| ())),
    };
    assert_eq!(
        posted::<PatternExpandingError>(&events),
        [PatternExpandingError::failed(
            vec![pattern.clone()],
            e.get_message()
        )]
    );

    let events = Arc::new(StoredEventHandler::new());
    let result = manager(&s)
        .preload_target_patterns(
            events.clone(),
            TargetPattern::default_parser(),
            std::slice::from_ref(&pattern),
            true,
        )
        .expect("keep-going");
    assert!(result[&pattern].is_empty());
    assert_eq!(
        posted::<PatternExpandingError>(&events),
        [PatternExpandingError::skipped(&pattern, e.get_message())]
    );
}

/// A pattern that parses but fails to evaluate in TARGET_PATTERN (no package below its
/// directory): TARGET_PATTERN posts one `ParsingFailedEvent` with the pattern and the exception's
/// message, with and without keep-going. No Java test asserts this post (and no subscriber reads
/// it at the pin). Not oracle-checked.
// Blaze: the post is TargetPatternFunction.java:109, in compute's catch of TargetParsingException;
// the exception is "no targets found beneath" (RecursivePackageProviderBackedTargetPatternResolver
// .java:328). A single-target or in-package pattern would not do: the preload looks it up as a
// package, not a TARGET_PATTERN key (SkyframeTargetPatternEvaluator.java:202, isSimple :219).
#[test]
fn blaze_only_failed_pattern_posts_parsing_failed_event() {
    use crate::pattern_expanding_error::ParsingFailedEvent;
    let s = TestSetup::with_bazel_rules(FakeRepos::default());
    let pattern = "//nosuchdir/...".to_owned();
    for keep_going in [false, true] {
        let events = Arc::new(StoredEventHandler::new());
        let outcome = manager(&s).preload_target_patterns(
            events.clone(),
            TargetPattern::default_parser(),
            std::slice::from_ref(&pattern),
            keep_going,
        );
        let posts = posted::<ParsingFailedEvent>(&events);
        assert_eq!(posts.len(), 1, "keep_going={keep_going}: {posts:?}");
        assert_eq!(posts[0].get_pattern(), pattern);
        if !keep_going {
            match outcome {
                Err(PreloadTargetPatternsError::TargetParsing(e)) => {
                    assert_eq!(posts[0].get_message(), e.get_message())
                }
                other => panic!("expected TargetParsingException: {:?}", other.map(|_| ())),
            }
        } else {
            assert!(outcome.expect("keep-going")[&pattern].is_empty());
        }
    }
}

/// A pattern that does not parse posts a `ParsingFailedEvent` with the parser's message, with
/// and without keep-going.
// Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:209 SkyframeTargetPatternEvaluator.createPatternLookup
#[test]
fn unparsable_pattern_posts_parsing_failed_event() {
    use crate::pattern_expanding_error::ParsingFailedEvent;
    let s = TestSetup::with_bazel_rules(FakeRepos::default());
    let pattern = "///foo".to_owned();
    for keep_going in [false, true] {
        let events = Arc::new(StoredEventHandler::new());
        let outcome = manager(&s).preload_target_patterns(
            events.clone(),
            TargetPattern::default_parser(),
            std::slice::from_ref(&pattern),
            keep_going,
        );
        let posts = posted::<ParsingFailedEvent>(&events);
        assert_eq!(posts.len(), 1, "keep_going={keep_going}: {posts:?}");
        assert_eq!(posts[0].get_pattern(), pattern);
        if !keep_going {
            match outcome {
                Err(PreloadTargetPatternsError::TargetParsing(e)) => {
                    assert_eq!(posts[0].get_message(), e.get_message())
                }
                other => panic!("expected TargetParsingException: {:?}", other.map(|_| ())),
            }
        } else {
            assert!(outcome.expect("keep-going")[&pattern].is_empty());
        }
    }
}

/// PREPARE_DEPS_OF_PATTERN's exception for each cause: both wrap the cause's message; the
/// failure detail is the ProcessPackageDirectoryException's own (`e.getDetailedExitCode()`, its
/// message) for that cause, and the wrapping message for an InconsistentFilesystemException;
/// both TRANSIENT_INCONSISTENT_FILESYSTEM_ERROR (Blaze-only; PrepareDepsOfPatternsFunctionTest
/// has no filesystem case). The constructors are called directly: the first has no producer
/// through the function's preparer (see its comment).
// Java: com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternFunction.java:163 PrepareDepsOfPatternFunction.PrepareDepsOfPatternException.<init>
// Java: com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternFunction.java:173 PrepareDepsOfPatternFunction.PrepareDepsOfPatternException.<init>
#[test]
fn prepare_deps_of_pattern_exception_failure_details() {
    use crate::prepare_deps::PrepareDepsOfPatternException;
    use blaze_packages::exceptions::{DetailedExitCode, PackageLoadingCode};
    let pattern = TargetPattern::default_parser()
        .parse("//parent/...")
        .expect("a pattern");
    let cause =
        "Directory '/ws/parent' could not be processed: Inconsistent filesystem operations.";
    let wrapped = format!("Preparing deps of pattern '//parent/...' failed: {cause}");

    let e = PrepareDepsOfPatternException::of_process_package_directory(&pattern, cause);
    assert_eq!(e.get_message(), wrapped);
    assert_eq!(
        e.get_detailed_exit_code(),
        DetailedExitCode::package_loading(
            cause,
            PackageLoadingCode::TransientInconsistentFilesystemError
        )
    );

    let e = PrepareDepsOfPatternException::of_inconsistent_filesystem(&pattern, cause);
    assert_eq!(e.get_message(), wrapped);
    assert_eq!(
        e.get_detailed_exit_code(),
        DetailedExitCode::package_loading(
            wrapped.clone(),
            PackageLoadingCode::TransientInconsistentFilesystemError
        )
    );
}

// Not a Java test: SkyframeTargetPatternEvaluator.wrapException (:176-179) turns a
// DetailedIOException into a TargetParsingException with the exception's own message and
// DetailedExitCode, before any bug report.
#[test]
fn wrapped_detailed_io_exception_keeps_its_message_and_exit_code() {
    let detailed =
        blaze_vfs::DetailedIOException::new("lost file contents", "REMOTE_FILE_EVICTED", false);
    let exception: blaze_skyframe::SkyError = Arc::new(crate::io::IOException::from_io(
        &io::Error::from(detailed.clone()),
    ));
    let tpe = crate::package_manager::wrap_exception(&exception, false, &"//pkg:all");
    assert_eq!(tpe.get_message(), "lost file contents");
    assert_eq!(
        tpe.get_detailed_exit_code(),
        detailed.get_detailed_exit_code()
    );
}

// Not a Java test: DetailedException.getDetailedExitCode (:24) over the exception classes a
// loading key's error can be; None for any other exception.
#[test]
fn detailed_exit_code_of_detailed_exceptions() {
    let external: blaze_skyframe::SkyError =
        Arc::new(blaze_bzlmod_model::ExternalDepsException::with_message(
            blaze_bzlmod_model::ExternalDepsCode::BadModule,
            "bad module",
        ));
    let code = crate::package_manager::detailed_exit_code_of(&*external).expect("external deps");
    let failure_detail = code.get_failure_detail().expect("failure detail");
    assert_eq!(failure_detail.message, "bad module");
    assert_eq!(
        failure_detail.category,
        Some(Category::ExternalDeps(
            blaze_protos::failure_details::ExternalDeps {
                code: blaze_bzlmod_model::ExternalDepsCode::BadModule.number(),
            }
        ))
    );
    let parsing: blaze_skyframe::SkyError = Arc::new(TargetParsingException::new(
        "no such pattern",
        blaze_cmdline::TargetPatternsCode::TargetFormatInvalid,
    ));
    assert_eq!(
        crate::package_manager::detailed_exit_code_of(&*parsing),
        Some(
            TargetParsingException::new(
                "no such pattern",
                blaze_cmdline::TargetPatternsCode::TargetFormatInvalid,
            )
            .get_detailed_exit_code()
        )
    );
    let other: blaze_skyframe::SkyError = Arc::new(io::Error::other("plain"));
    assert_eq!(crate::package_manager::detailed_exit_code_of(&*other), None);
}
