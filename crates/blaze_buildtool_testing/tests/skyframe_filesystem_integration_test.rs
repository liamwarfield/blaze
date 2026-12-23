//! Port of `SkyframeFilesystemIntegrationTest`: Skyframe integration tests where the
//! `SyscallCache` throws `IOException`s.
//!
//! Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFilesystemIntegrationTest.java
//!
//! PORT: Java spies on `SyscallCache.NO_CACHE` with Mockito (`spy`, `when(...).thenThrow(...)`,
//! `verify(..., atLeastOnce())`); [`SpySyscallCache`] is that spy: it delegates to `NO_CACHE`,
//! counts `statIfFound(path, NOFOLLOW)` calls and throws for the paths a test programs.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_protos::failure_details::execution::Code;
use blaze_protos::failure_details::failure_detail::Category;
use blaze_runtime::module::{BlazeModule, OptionsSupplier};
use blaze_vfs::syscall_cache::{
    DelegatingSyscallCache, DirentTypeWithSkip, NoCache, SyscallCache, XattrProvider,
};
use blaze_vfs::{Dirent, FileStatus, Path, Symlinks};

/// What a programmed `statIfFound(path, NOFOLLOW)` does.
#[derive(Clone, Copy)]
enum Throw {
    /// `thenThrow(new IOException("filesystem error")).thenReturn(<the real stat>)`.
    Once,
    /// `thenThrow(new IOException("filesystem error"))`.
    Always,
}

/// `spy(SyscallCache.NO_CACHE)`.
#[derive(Default)]
struct SpySyscallCache {
    programmed: Mutex<HashMap<String, Throw>>,
    stat_no_follow_calls: Mutex<HashMap<String, usize>>,
}

impl SpySyscallCache {
    fn program(&self, path: &std::path::Path, throw: Throw) {
        self.programmed
            .lock()
            .unwrap()
            .insert(path.display().to_string(), throw);
    }

    /// `verify(syscallCache, atLeastOnce()).statIfFound(path, Symlinks.NOFOLLOW)`.
    fn verify_stat_no_follow_at_least_once(&self, path: &std::path::Path) {
        let key = path.display().to_string();
        let calls = self
            .stat_no_follow_calls
            .lock()
            .unwrap()
            .get(&key)
            .copied()
            .unwrap_or(0);
        assert!(calls >= 1, "statIfFound({key}, NOFOLLOW) was not called");
    }
}

impl XattrProvider for SpySyscallCache {}

impl SyscallCache for SpySyscallCache {
    fn readdir(&self, path: &Path) -> io::Result<Vec<Dirent>> {
        NoCache.readdir(path)
    }

    fn stat_if_found(&self, path: &Path, symlinks: Symlinks) -> io::Result<Option<FileStatus>> {
        if symlinks == Symlinks::Nofollow {
            let key = path.get_path_string().to_string();
            *self
                .stat_no_follow_calls
                .lock()
                .unwrap()
                .entry(key.clone())
                .or_default() += 1;
            let mut programmed = self.programmed.lock().unwrap();
            match programmed.get(&key).copied() {
                Some(Throw::Once) => {
                    programmed.remove(&key);
                    return Err(io::Error::other("filesystem error"));
                }
                Some(Throw::Always) => return Err(io::Error::other("filesystem error")),
                None => {}
            }
        }
        NoCache.stat_if_found(path, symlinks)
    }

    fn get_type(&self, path: &Path, symlinks: Symlinks) -> io::Result<Option<DirentTypeWithSkip>> {
        NoCache.get_type(path, symlinks)
    }

    fn clear(&self) {}
}

/// The test's module: `builder.setSyscallCache(delegatingSyscallCache)`.
struct SyscallCacheModule(Arc<DelegatingSyscallCache>);

impl OptionsSupplier for SyscallCacheModule {}

impl BlazeModule for SyscallCacheModule {
    fn name(&self) -> &'static str {
        "SkyframeFilesystemIntegrationTest"
    }

    fn workspace_init(
        &self,
        _directories: &blaze_runtime::directories::BlazeDirectories,
        builder: &mut blaze_runtime::workspace::WorkspaceBuilder,
    ) {
        builder.set_syscall_cache(self.0.clone());
    }
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFilesystemIntegrationTest.java:53 SkyframeFilesystemIntegrationTest.getRuntimeBuilder
fn set_up() -> (BuildIntegrationTestCase, Arc<SpySyscallCache>) {
    let syscall_cache = Arc::new(SpySyscallCache::default());
    let delegating_syscall_cache = Arc::new(DelegatingSyscallCache::new());
    delegating_syscall_cache.set_delegate(syscall_cache.clone());
    let t = BuildIntegrationTestCase::new_with_modules(vec![Arc::new(SyscallCacheModule(
        delegating_syscall_cache,
    ))]);
    (t, syscall_cache)
}

const GENRULE: &str =
    "genrule(name='target', srcs = ['one'], outs=['out1'], cmd='/bin/cat $(SRCS) > $@')";

/// `buildTarget` with `BlazeRuntimeWrapper.beforeCommand`'s `events.clear()`.
fn build_target(t: &mut BuildIntegrationTestCase, target: &str) -> bool {
    t.clear_events();
    t.build_target(&[target]).get_exit_code() == blaze_util::exit_code::ExitCode::SUCCESS
}

fn executed_genrule(t: &BuildIntegrationTestCase) -> bool {
    t.events()
        .iter()
        .any(|e| e.get_message().contains("Executing genrule //hello:target"))
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFilesystemIntegrationTest.java:67 SkyframeFilesystemIntegrationTest.noChangeSourceFile_dirtinessCheckerIoException_noActionExecution
#[test]
fn no_change_source_file_dirtiness_checker_io_exception_no_action_execution() {
    let (mut t, syscall_cache) = set_up();
    t.write("hello/BUILD", &[GENRULE]);
    let path_to_throw = t.write("hello/one", &["original lines"]);

    assert!(build_target(&mut t, "//hello:target"));
    assert!(executed_genrule(&t));

    // Throw an IOException during the initial filesystem access of the source file dep for
    // configured target //hello:target.
    syscall_cache.program(&path_to_throw, Throw::Once);

    assert!(build_target(&mut t, "//hello:target"));

    syscall_cache.verify_stat_no_follow_at_least_once(&path_to_throw);
    // Configured target //hello:target was dirtied during SkyValue dirtiness checking of
    // FileStateValue hello/one due to the thrown IOException. During the execution phase,
    // //hello:target is marked clean and not executed because hello/one is re-computed to the
    // same value with a subsequent successful filesystem access.
    assert!(!executed_genrule(&t));
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFilesystemIntegrationTest.java:93 SkyframeFilesystemIntegrationTest.changeSourceFile_dirtinessCheckerIoException_actionExecution
#[test]
fn change_source_file_dirtiness_checker_io_exception_action_execution() {
    let (mut t, syscall_cache) = set_up();
    t.write("hello/BUILD", &[GENRULE]);
    t.write("hello/one", &["original lines"]);

    assert!(build_target(&mut t, "//hello:target"));
    assert!(executed_genrule(&t));

    // Throw an IOException during the initial filesystem access of the source file dep for
    // configured target //hello:target.
    let path_to_throw = t.write("hello/one", &["new lines"]);
    syscall_cache.program(&path_to_throw, Throw::Once);

    assert!(build_target(&mut t, "//hello:target"));

    syscall_cache.verify_stat_no_follow_at_least_once(&path_to_throw);
    // Configured target //hello:target was dirtied during SkyValue dirtiness checking of
    // FileStateValue hello/one due to the thrown IOException. During the execution phase,
    // //hello:target is re-executed because hello/one re-computed to a different value with a
    // subsequent successful filesystem access.
    assert!(executed_genrule(&t));
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFilesystemIntegrationTest.java:119 SkyframeFilesystemIntegrationTest.persistentIoException_inputFileError
#[test]
fn persistent_io_exception_input_file_error() {
    let (mut t, syscall_cache) = set_up();
    t.write("hello/BUILD", &[GENRULE]);
    let path_to_throw = t.write("hello/one", &["original lines"]);

    assert!(build_target(&mut t, "//hello:target"));
    assert!(executed_genrule(&t));

    syscall_cache.program(&path_to_throw, Throw::Always);

    // assertThrows(BuildFailedException.class, () -> buildTarget("//hello:target"))
    assert!(!build_target(&mut t, "//hello:target"));
    let result = t.get_last_command_result().unwrap().clone();

    syscall_cache.verify_stat_no_follow_at_least_once(&path_to_throw);
    let detail = result.get_failure_detail().expect("a failure detail");
    match detail.category.as_ref() {
        Some(Category::Execution(e)) => {
            assert_eq!(
                Code::try_from(e.code).ok(),
                Some(Code::SourceInputIoException)
            )
        }
        other => panic!("not an execution failure: {other:?}"),
    }
    assert!(
        detail.message.contains("error reading file '//hello:one'"),
        "{}",
        detail.message
    );
}
