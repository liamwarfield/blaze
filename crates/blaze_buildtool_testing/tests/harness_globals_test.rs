//! The test case resets the process-global repository remote helpers delegate when it is
//! dropped, also while a failing test unwinds (exec-6, root's queue row of 2026-12-13). Java's
//! delegate is a field of each RemoteModule (RemoteModule.java:185), so every test starts with an
//! empty one; Blaze-only, no JUnit class checks this.
//!
//! Before (no reset in `Drop`, seen in the S1 step of 2026-12-13): after one rewinding case
//! panicked, every later case of the binary panicked at the `check_state!(current.is_none())` of
//! `init_repository_remote_helpers_factory` (blaze_repo_rules remote_helpers.rs:132).

use std::sync::Arc;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_repo_rules::repository::remote_helpers::{
    RemoteRepoContentsCache, RepositoryRemoteExecutor, RepositoryRemoteHelpersFactory,
    init_repository_remote_helpers_factory, reset_repository_remote_helpers_factory,
};

/// A factory that creates nothing: only its presence in the delegate matters here.
struct NoHelpers;

impl RepositoryRemoteHelpersFactory for NoHelpers {
    fn create_executor(&self) -> Option<Arc<dyn RepositoryRemoteExecutor>> {
        None
    }

    fn create_repo_contents_cache(&self) -> Option<Arc<dyn RemoteRepoContentsCache>> {
        None
    }
}

#[test]
fn a_failing_test_case_does_not_leave_the_repository_remote_helpers_factory_set() {
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _t = BuildIntegrationTestCase::new();
        // What a command's RemoteModule.beforeCommand does (RemoteModule.java:367).
        init_repository_remote_helpers_factory(Arc::new(NoHelpers));
        panic!("a failing test case");
    }));
    assert!(failed.is_err());

    let _t = BuildIntegrationTestCase::new();
    // Panics in its checkState if the delegate of the failed test case is still set.
    init_repository_remote_helpers_factory(Arc::new(NoHelpers));
    reset_repository_remote_helpers_factory();
}
