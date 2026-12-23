//! `testRunfilesEmptyInput` of `SpawnLogContextTestBase`, run against both execution-log formats
//! (`CompactSpawnLogContextTest`, `ExpandedSpawnLogContextTest`).
//!
//! The test runs here, not beside its siblings in `blaze_exec/tests/spawn_log_*_test.rs`,
//! because Java's `createRunfilesTree` installs `BazelPyBuiltins.GET_INIT_PY_FILES` as the
//! empty-files supplier (`SpawnLogContextTestBase.java:2189`), and that supplier lives in this
//! crate (`python/py_builtins.rs`), which `blaze_exec`'s tests cannot reach. The shared base
//! module and the two per-format hooks are the same code `blaze_exec`'s tests use.

#[path = "../../blaze_exec/tests/spawn_log_test_base/mod.rs"]
mod spawn_log_test_base;

use std::sync::Arc;

use blaze_exec::exec::io::MessageInputStream;
use blaze_exec::exec::spawn_log_context::SpawnLogContext;
use blaze_optdefs::misc::remote_options::RemoteOptions;
use blaze_options::Options;
use blaze_protos::tools::protos::SpawnExec;
use blaze_rules::python::py_builtins::GET_INIT_PY_FILES;
use blaze_vfs::DigestHashFunction;
use spawn_log_test_base::{Fixture, SpawnLogContextTest};

/// `RemoteOptions` defaults with `remoteDefaultExecProperties` set, as both Java subclasses'
/// `createSpawnLogContext` do.
fn remote_options(platform_properties: &[(&str, &str)]) -> Arc<RemoteOptions> {
    let mut remote_options = Options::<RemoteOptions>::get_defaults();
    remote_options.remote_default_exec_properties = platform_properties
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    Arc::new(remote_options)
}

mod compact {
    use super::*;
    use blaze_events::EventHandler;
    use blaze_exec::exec::compact_spawn_log_context::CompactSpawnLogContext;
    use blaze_exec::exec::spawn_log_reconstructor::SpawnLogReconstructor;
    use spawn_log_test_base::WORKSPACE_NAME;

    /// The hooks of `CompactSpawnLogContextTest` (as in `blaze_exec/tests/spawn_log_compact_test.rs`).
    struct CompactSpawnLogContextTest;

    impl SpawnLogContextTest for CompactSpawnLogContextTest {
        // Java: com/google/devtools/build/lib/exec/CompactSpawnLogContextTest.java:318 CompactSpawnLogContextTest.createSpawnLogContext
        fn create_spawn_log_context_with(
            &self,
            f: &Fixture,
            platform_properties: &[(&str, &str)],
        ) -> Box<dyn SpawnLogContext> {
            let reporter: Arc<dyn EventHandler> = f.stored_event_handler.clone();
            Box::new(
                CompactSpawnLogContext::new(
                    &f.scratch_path("log"),
                    f.exec_root.as_fragment().clone(),
                    WORKSPACE_NAME.to_string(),
                    f.sibling_repository_layout,
                    Some(remote_options(platform_properties)),
                    DigestHashFunction::Sha256,
                    // SyscallCache.NO_CACHE
                    Arc::new(blaze_vfs::syscall_cache::NoCache),
                    "00000000-0000-0000-0000-000000000000".to_string(),
                    reporter,
                )
                .unwrap(),
            )
        }

        // Java: com/google/devtools/build/lib/exec/CompactSpawnLogContextTest.java:336 CompactSpawnLogContextTest.closeAndAssertLog
        fn close_and_assert_log(
            &self,
            f: &Fixture,
            context: Box<dyn SpawnLogContext>,
            expected: Vec<SpawnExec>,
        ) {
            context.close().unwrap();

            let mut actual = Vec::new();
            let mut reconstructor =
                SpawnLogReconstructor::new(f.scratch_path("log").get_input_stream().unwrap())
                    .unwrap();
            while let Some(ex) = reconstructor.read().unwrap() {
                actual.push(ex);
            }
            reconstructor.close().unwrap();

            assert_eq!(actual, expected);
        }

        fn is_compact(&self) -> bool {
            true
        }
    }

    #[test]
    fn test_runfiles_empty_input() {
        spawn_log_test_base::test_runfiles_empty_input(
            &CompactSpawnLogContextTest,
            &GET_INIT_PY_FILES,
        );
    }
}

mod expanded {
    use super::*;
    use blaze_exec::exec::expanded_spawn_log_context::{Encoding, ExpandedSpawnLogContext};
    use blaze_exec::exec::io::BinaryInputStreamWrapper;

    /// The hooks of `ExpandedSpawnLogContextTest` (as in `blaze_exec/tests/spawn_log_expanded_test.rs`).
    struct ExpandedSpawnLogContextTest;

    impl SpawnLogContextTest for ExpandedSpawnLogContextTest {
        // Java: com/google/devtools/build/lib/exec/ExpandedSpawnLogContextTest.java:39 ExpandedSpawnLogContextTest.createSpawnLogContext
        fn create_spawn_log_context_with(
            &self,
            f: &Fixture,
            platform_properties: &[(&str, &str)],
        ) -> Box<dyn SpawnLogContext> {
            Box::new(
                ExpandedSpawnLogContext::new(
                    f.scratch_path("log"),
                    f.scratch_path("temp"),
                    Encoding::Binary,
                    /* sorted= */ false,
                    f.exec_root.as_fragment().clone(),
                    Some(remote_options(platform_properties)),
                    DigestHashFunction::Sha256,
                    // SyscallCache.NO_CACHE
                    Arc::new(blaze_vfs::syscall_cache::NoCache),
                )
                .unwrap(),
            )
        }

        // Java: com/google/devtools/build/lib/exec/ExpandedSpawnLogContextTest.java:56 ExpandedSpawnLogContextTest.closeAndAssertLog
        fn close_and_assert_log(
            &self,
            f: &Fixture,
            context: Box<dyn SpawnLogContext>,
            expected: Vec<SpawnExec>,
        ) {
            context.close().unwrap();

            let mut actual = Vec::new();
            let mut input = BinaryInputStreamWrapper::<SpawnExec>::new(
                f.scratch_path("log").get_input_stream().unwrap(),
            );
            while let Some(ex) = input.read().unwrap() {
                actual.push(ex);
            }

            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn test_runfiles_empty_input() {
        spawn_log_test_base::test_runfiles_empty_input(
            &ExpandedSpawnLogContextTest,
            &GET_INIT_PY_FILES,
        );
    }
}
