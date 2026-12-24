//! Port of `lib/includescanning`: the include scanner of `CppCompileAction`
//! (`--experimental_unsupported_and_brittle_include_scanning` with the `cc_include_scanning`
//! feature), and the parts of `IncludeScanningModule` that register it.
//!
//! PORT: the package's Java lives outside `lib/rules/cpp`, but its classes implement this
//! crate's `CppIncludeScanningContext` and read `CppCompileAction`, so the module is here.
//!
//! Not ported:
//! - `SpawnIncludeScanner` (grep-includes run as a spawn, remote extraction of inclusions):
//!   not applicable (docs/not-ported.md, 2026-12-13): reached only with a `grep_includes` tool in
//!   `CcToolchainInfo`, which Bazel never sets; `shouldParseRemotely` is ported
//!   ([`spawn_include_scanner`]) and `IncludeParser::extract_inclusions_from_file` fails the
//!   action where Java would run the spawn.
//! - `IncludeHintsFunction`, `Hints.getRules` and `IncludeScanningSkyFunctions`: Bazel's
//!   `IncludeScanningModule.getIncludeHintsFilename()` returns null, so no hints file is read
//!   and the function is never registered.
//! - `SwigIncludeScanner`, `SwigIncludeParser` and `SwigIncludeScanningContextImpl`: no rule
//!   of Bazel's creates a swig action.

// PORT: skipped, not applicable 2026-12-13 (docs/not-ported.md, `SpawnIncludeScanner`), Bazel never sets CcToolchainInfo's grep_includes (rules_cc cc_toolchain.bzl:78-80, builtins semantics.bzl:67): SpawnIncludeScanner.setInMemoryOutput, SpawnIncludeScanner.getIncludesOutput, SpawnIncludeScanner.execPath, SpawnIncludeScanner.extractInclusions, SpawnIncludeScanner.spawnGrep, SpawnIncludeScanner.dump
// PORT: skipped, not applicable 2026-12-13 (docs/not-ported.md, `SpawnIncludeScanner`), GrepIncludesAction, built only by spawnGrep: SpawnIncludeScanner.GrepIncludesAction.<init>, SpawnIncludeScanner.GrepIncludesAction.getOwner, SpawnIncludeScanner.GrepIncludesAction.getMnemonic, SpawnIncludeScanner.GrepIncludesAction.isShareable, SpawnIncludeScanner.GrepIncludesAction.getProgressMessage, SpawnIncludeScanner.GrepIncludesAction.describe, SpawnIncludeScanner.GrepIncludesAction.inputsKnown, SpawnIncludeScanner.GrepIncludesAction.discoversInputs, SpawnIncludeScanner.GrepIncludesAction.getTools, SpawnIncludeScanner.GrepIncludesAction.getInputs, SpawnIncludeScanner.GrepIncludesAction.getOriginalInputs, SpawnIncludeScanner.GrepIncludesAction.getSchedulingDependencies, SpawnIncludeScanner.GrepIncludesAction.getExecProperties, SpawnIncludeScanner.GrepIncludesAction.getExecutionPlatform, SpawnIncludeScanner.GrepIncludesAction.getOutputs, SpawnIncludeScanner.GrepIncludesAction.getClientEnvironmentVariables, SpawnIncludeScanner.GrepIncludesAction.getPrimaryInput, SpawnIncludeScanner.GrepIncludesAction.getPrimaryOutput, SpawnIncludeScanner.GrepIncludesAction.getMandatoryInputs, SpawnIncludeScanner.GrepIncludesAction.getKey, SpawnIncludeScanner.GrepIncludesAction.describeKey, SpawnIncludeScanner.GrepIncludesAction.prettyPrint, SpawnIncludeScanner.GrepIncludesAction.getInputFilesForExtraAction, SpawnIncludeScanner.GrepIncludesAction.getMandatoryOutputs
// PORT: skipped, not applicable 2026-12-13 (docs/not-ported.md, `SpawnIncludeScanner`), GrepIncludesSpawn, built only by spawnGrep: SpawnIncludeScanner.GrepIncludesSpawn.<init>, SpawnIncludeScanner.GrepIncludesSpawn.getInputFiles, SpawnIncludeScanner.GrepIncludesSpawn.getOutputFiles, SpawnIncludeScanner.GrepIncludesSpawn.getToolFiles, SpawnIncludeScanner.GrepIncludesSpawn.getOutputEdgesForExecutionGraph, IncludeParser.processIncludes
// PORT: skipped, Bazel's IncludeScanningModule.getIncludeHintsFilename() returns null, so the function is never registered: IncludeHintsFunction.<init>, IncludeHintsFunction.compute, IncludeHintsFunction.createFailureDetail, IncludeHintsFunction.IncludeHintsFunctionException.<init>, IncludeScanningModule.workspaceInit, IncludeScanningModule.getSkyFunctions
// PORT: skipped, no rule of Bazel's creates a swig action: SwigIncludeParser.<init>, SwigIncludeParser.skipParentheses, SwigIncludeParser.getFileType, SwigIncludeParser.expectIncludeKeyword, SwigIncludeParser.isValidInclusionKind, SwigIncludeParser.createOtherInclusion, SwigIncludeScanner.<init>
// PORT: skipped, the standalone DummyCppIncludeExtractionContext (crate::cpp::cpp_include_extraction_context) answers the same artifact resolver: IncludeScanningModule.CppIncludeExtractionContextImpl, IncludeScanningModule.CppIncludeExtractionContextImpl.<init>, IncludeScanningModule.CppIncludeExtractionContextImpl.getArtifactResolver
// PORT: skipped, IncludeScanningModule's two holders (IncludeScanningModule.java:84, :86) need no supplier: the spawn include scanner holder is the per-build IncludeScannerLifecycleManager's Arc (`spawn_include_scanner`, made with the manager, which lives one build), and the artifactFactory holder is set at :128, cleared at :134 and never read at the pin (the factory is read from the build view directly, IncludeScanningModule.java:311 and :358); BazelRepositoryModule's two holders are server-5's (blaze_bzlmod config.rs): MutableSupplier.get, MutableSupplier.set, MutableSupplier.toString

pub mod cpp_include_scanning_context_impl;
pub mod include_parser;
pub mod inclusion_with_context;
pub mod legacy_include_scanner;
pub mod spawn_include_scanner;

use std::any::TypeId;
use std::sync::Arc;
use std::time::Duration;

use blaze_actions::actions::artifact_factory::ArtifactFactory;
use blaze_exec::actions::action_execution::ActionContextRef;
use blaze_optdefs::command::build_request_options::BuildRequestOptions;
use blaze_optdefs::misc::include_scanning_options::IncludeScanningOptions;
use blaze_util::concurrent::direct_executor_service::new_direct_executor_service;
use blaze_util::concurrent::executor::{ExecutorService, Runnable};
use blaze_util::concurrent::executor_util::{new_slack_pool, uninterruptible_shutdown_now};
use blaze_util::concurrent::synchronous_queue::SynchronousQueue;
use blaze_util::concurrent::thread_per_task_executor::{
    VirtualThreadFactory, new_thread_per_task_executor,
};
use blaze_util::concurrent::thread_pool_executor::{NameFormatThreadFactory, ThreadPoolExecutor};
use blaze_vfs::Path;
use parking_lot::Mutex;

use crate::cpp::cpp_include_scanning_context::CppIncludeScanningContext;
use cpp_include_scanning_context_impl::{CppIncludeScanningContextImpl, IncludeScannerSupplier};
use include_parser::{Hints, HintsRules, IncludeParser};
use spawn_include_scanner::SpawnIncludeScanner;

/// `SwigIncludeScanningContextImpl implements SwigIncludeScanningContext`.
///
/// PORT: Java's fields (the command environment, the spawn include scanner supplier, the include
/// pool and the inclusion cache) serve only `extractSwigIncludes`, which has no caller at the pin
/// (see `cpp::swig_include_scanning_context`).
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:170 IncludeScanningModule.SwigIncludeScanningContextImpl
// PORT: skipped (dead-at-pin): no rule of Bazel's creates a SWIG action, so nothing calls the implementation either (see cpp::swig_include_scanning_context): IncludeScanningModule.SwigIncludeScanningContextImpl.extractSwigIncludes
pub struct SwigIncludeScanningContextImpl;

impl crate::cpp::swig_include_scanning_context::SwigIncludeScanningContext
    for SwigIncludeScanningContextImpl
{
}

/// `registryBuilder.register(SwigIncludeScanningContext.class,
/// lifecycleManager.getSwigActionContext())`.
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:102 IncludeScanningModule.registerActionContexts
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:274 IncludeScanningModule.IncludeScannerLifecycleManager.getSwigActionContext
pub fn swig_include_scanning_context() -> (TypeId, ActionContextRef) {
    let context: Arc<dyn crate::cpp::swig_include_scanning_context::SwigIncludeScanningContext> =
        Arc::new(SwigIncludeScanningContextImpl);
    (
        TypeId::of::<Arc<dyn crate::cpp::swig_include_scanning_context::SwigIncludeScanningContext>>(
        ),
        Arc::new(context) as ActionContextRef,
    )
}

/// `IncludeScanningModule.IncludeScannerLifecycleManager`, the module's executor lifecycle
/// listener (`executorInit` adds it for every build): the build's include pool and
/// `IncludeScannerSupplier`, created with the executor (`executorCreated`), the supplier
/// initialized when the execution phase starts, and the pool shut down when it ends
/// (`executionPhaseEnding`, with `--experimental_reuse_include_scanning_threads`), which both of
/// the execution tool's loops call (blaze_buildtool `PreparedExecution::execution_phase_ending`
/// and `PreparedExecution::shutdown`, through blaze_sky_top's listener).
///
/// PORT: `executorCreated`'s two log lines are the build command's (blaze_runtime
/// `executor_created`), which runs where Java's `executorCreated` does; the pool and the
/// supplier are made here when the action contexts are registered
/// ([`include_scanning_context`]), before that. A pool starts its threads only with its first
/// task, so nothing observable happens earlier.
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:243 IncludeScanningModule.IncludeScannerLifecycleManager
pub struct IncludeScannerLifecycleManager {
    artifact_factory: Arc<ArtifactFactory>,
    /// `spawnIncludeScannerSupplier`'s scanner, created with the manager.
    spawn_include_scanner: Arc<SpawnIncludeScanner>,
    /// `env.getOutputService().isLocalOnly()`, given to the scanner when the execution phase
    /// starts.
    output_service_is_local_only: bool,
    /// `options.includeScanningParallelism` (`--experimental_include_scanning_parallelism`).
    include_scanning_parallelism: i32,
    /// `options.experimentalReuseIncludeScanningThreads`.
    reuse_include_scanning_threads: bool,
    /// `useAsyncExecution(env)` ([`use_async_execution`]).
    use_async_execution: bool,
    /// `includePool`, set by `executorCreated`, cleared by `executionPhaseEnding`.
    include_pool: Mutex<Option<Arc<dyn ExecutorService>>>,
    /// `includeScannerSupplier`, set by `executorCreated`.
    include_scanner_supplier: std::sync::OnceLock<Arc<IncludeScannerSupplier>>,
}

impl IncludeScannerLifecycleManager {
    /// `env.getSkyframeBuildView().getArtifactFactory()` is the factory of the supplier and of
    /// the hints. `options` are the build request's `IncludeScanningOptions`;
    /// `use_async_execution` is `useAsyncExecution(env)`; `output_service_is_local_only` is
    /// `env.getOutputService().isLocalOnly()`.
    // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:252 IncludeScanningModule.IncludeScannerLifecycleManager.<init>
    pub fn new(
        artifact_factory: Arc<ArtifactFactory>,
        options: &IncludeScanningOptions,
        use_async_execution: bool,
        output_service_is_local_only: bool,
    ) -> IncludeScannerLifecycleManager {
        IncludeScannerLifecycleManager {
            artifact_factory,
            spawn_include_scanner: Arc::new(SpawnIncludeScanner::new(
                options.experimental_remote_extraction_threshold,
            )),
            output_service_is_local_only,
            include_scanning_parallelism: options.include_scanning_parallelism,
            reuse_include_scanning_threads: options.experimental_reuse_include_scanning_threads,
            use_async_execution,
            include_pool: Mutex::new(None),
            include_scanner_supplier: std::sync::OnceLock::new(),
        }
    }

    /// The include pool part of `executorCreated` (IncludeScanningModule.java:327-351, under the
    /// method's marker at [`include_scanning_context`]): makes the pool and keeps it as
    /// `includePool`.
    ///
    /// PORT: the log line of the two pool branches is the build command's (see the type's
    /// documentation).
    fn create_include_pool(&self) -> Arc<dyn ExecutorService> {
        let threads = self.include_scanning_parallelism;
        let include_pool: Arc<dyn ExecutorService> = if self.use_async_execution {
            // `Thread.ofVirtual().name("Include scanner ", 0).factory()`.
            Arc::new(new_thread_per_task_executor(Box::new(
                VirtualThreadFactory::with_counter("Include scanner ", 0),
            )))
        } else if threads > 0 {
            // "Include scanning configured to use a pool with %d threads": see the PORT note.
            let threads = threads as usize;
            if self.reuse_include_scanning_threads {
                Arc::new(ThreadPoolExecutor::with_handler(
                    threads,
                    threads,
                    Duration::ZERO,
                    Box::new(SynchronousQueue::new()),
                    Box::new(NameFormatThreadFactory::new("Include scanner %d")),
                    Box::new(|r: Runnable, _: &ThreadPoolExecutor| r()),
                ))
            } else {
                Arc::new(new_slack_pool(threads, "Include scanner"))
            }
        } else {
            // "Include scanning configured to use a direct executor": see the PORT note.
            Arc::new(new_direct_executor_service())
        };
        *self.include_pool.lock() = Some(include_pool.clone());
        include_pool
    }

    /// `executionPhaseEnding`: with `--experimental_reuse_include_scanning_threads`, shuts the
    /// include pool down and forgets it.
    // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:315 IncludeScanningModule.IncludeScannerLifecycleManager.executionPhaseEnding
    pub fn execution_phase_ending(&self) {
        if self.reuse_include_scanning_threads {
            let mut include_pool = self.include_pool.lock();
            if let Some(pool) = include_pool.as_ref()
                && !pool.is_shutdown()
            {
                uninterruptible_shutdown_now(&**pool);
            }
            *include_pool = None;
        }
    }

    /// `executionPhaseStarting`: `useIncludeHints` is false in Bazel (`getIncludeHintsFilename()`
    /// returns null), so the hints' rules are `HintsRules.EMPTY`; then
    /// `includeScannerSupplier.init(new IncludeParser(new Hints(hintsRules, syscallCache,
    /// artifactFactory)))`.
    // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:279 IncludeScanningModule.IncludeScannerLifecycleManager.executionPhaseStarting
    // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:90 IncludeScanningModule.getIncludeHintsFilename
    pub fn execution_phase_starting(&self) {
        let supplier = self
            .include_scanner_supplier
            .get()
            .unwrap_or_else(|| panic!("NullPointerException: includeScannerSupplier"));
        supplier.init(IncludeParser::new(Some(Hints::new(
            HintsRules::empty(),
            Some(self.artifact_factory.clone()),
        ))));
        // spawnScannerSupplier.get().setOutputService(env.getOutputService()).
        // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:362 IncludeScanningModule.IncludeScannerLifecycleManager.executionPhaseStarting
        self.spawn_include_scanner
            .set_output_service(self.output_service_is_local_only);
    }
}

/// The `CppIncludeScanningContext` of one command: `IncludeScanningModule.registerActionContexts`
/// with the `IncludeScannerLifecycleManager`'s supplier, created as `executorCreated` creates it;
/// the manager initializes it when the execution phase starts
/// ([`IncludeScannerLifecycleManager::execution_phase_starting`]). Keyed as `blaze_exec::exec::action_execution_context::get_context`
/// finds it (`Arc<dyn CppIncludeScanningContext>`).
///
/// `output_path` is `directories.getOutputPath(execRoot.getBaseName())` (`<execroot>/bazel-out`).
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:96 IncludeScanningModule.registerActionContexts
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:112 IncludeScanningModule.executorInit
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:252 IncludeScannerLifecycleManager.IncludeScannerLifecycleManager
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:270 IncludeScannerLifecycleManager.getCppActionContext
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:326 IncludeScannerLifecycleManager.executorCreated
pub fn include_scanning_context(
    exec_root: Path,
    output_path: Path,
    lifecycle_manager: &IncludeScannerLifecycleManager,
) -> (TypeId, ActionContextRef) {
    let include_pool = lifecycle_manager.create_include_pool();
    // executorCreated: `includeScannerSupplier = new IncludeScannerSupplier(directories,
    // includePool, shouldShuffle(env), artifactFactory, spawnScannerSupplier, execRoot)`
    // (IncludeScanningModule.java:349).
    let include_scanner_supplier = Arc::new(IncludeScannerSupplier::new(
        output_path,
        include_pool,
        should_shuffle(lifecycle_manager.use_async_execution),
        exec_root,
        lifecycle_manager.artifact_factory.clone(),
        lifecycle_manager.spawn_include_scanner.clone(),
    ));
    if lifecycle_manager
        .include_scanner_supplier
        .set(include_scanner_supplier.clone())
        .is_err()
    {
        panic!("IllegalStateException: the include scanner supplier is created once per build");
    }
    let context: Arc<dyn CppIncludeScanningContext> =
        Arc::new(CppIncludeScanningContextImpl::new(include_scanner_supplier));
    (
        TypeId::of::<Arc<dyn CppIncludeScanningContext>>(),
        Arc::new(context) as ActionContextRef,
    )
}

/// `useAsyncExecution(env)`: `--experimental_async_execution` of the command's
/// `BuildRequestOptions`, false when the command has none.
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:367 IncludeScanningModule.useAsyncExecution
pub fn use_async_execution(build_request_options: Option<&BuildRequestOptions>) -> bool {
    build_request_options.is_some_and(|o| o.use_async_execution)
}

/// `shouldShuffle(env)`: `!useAsyncExecution(env)`. Don't shuffle if using virtual threads,
/// otherwise it introduces high CPU regression on machines with large number of cores.
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:372 IncludeScanningModule.shouldShuffle
fn should_shuffle(use_async_execution: bool) -> bool {
    !use_async_execution
}

#[cfg(test)]
mod tests {
    use super::*;
    use blaze_vfs::PathFragment;
    use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem};

    /// A manager with `--experimental_include_scanning_parallelism=threads` and
    /// `--experimental_reuse_include_scanning_threads=reuse`, after `executorCreated`.
    fn manager_after_executor_created(threads: i32, reuse: bool) -> IncludeScannerLifecycleManager {
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        let exec_root_parent = fs.get_path_fragment(&PathFragment::create("/e/execroot"));
        let exec_root = exec_root_parent.get_relative(&PathFragment::create("_main"));
        let output_path = exec_root.get_relative(&PathFragment::create("bazel-out"));
        let options = IncludeScanningOptions {
            include_scanning_parallelism: threads,
            experimental_reuse_include_scanning_threads: reuse,
            ..IncludeScanningOptions::default()
        };
        let manager = IncludeScannerLifecycleManager::new(
            Arc::new(ArtifactFactory::new(exec_root_parent, "bazel-out")),
            &options,
            /* use_async_execution= */ false,
            /* output_service_is_local_only= */ true,
        );
        let _ = include_scanning_context(exec_root, output_path, &manager);
        manager
    }

    /// Not oracle-checked. With `--experimental_reuse_include_scanning_threads`,
    /// `executionPhaseEnding` shuts the pool down and forgets it
    /// (IncludeScanningModule.java:316-321).
    #[test]
    fn blaze_only_execution_phase_ending_shuts_a_reused_pool_down() {
        let manager = manager_after_executor_created(2, true);
        let pool = manager
            .include_pool
            .lock()
            .clone()
            .expect("the include pool");
        assert!(!pool.is_shutdown());
        manager.execution_phase_ending();
        assert!(pool.is_shutdown());
        assert!(manager.include_pool.lock().is_none());
    }

    /// Not oracle-checked. Without it, `executionPhaseEnding` leaves the pool alone
    /// (IncludeScanningModule.java:316).
    #[test]
    fn blaze_only_execution_phase_ending_keeps_a_slack_pool() {
        let manager = manager_after_executor_created(2, false);
        manager.execution_phase_ending();
        let pool = manager
            .include_pool
            .lock()
            .clone()
            .expect("the include pool");
        assert!(!pool.is_shutdown());
        pool.shutdown();
    }

    /// A manager with the given parallelism, reuse flag and `useAsyncExecution`.
    fn manager(
        threads: i32,
        reuse: bool,
        use_async_execution: bool,
    ) -> IncludeScannerLifecycleManager {
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        let exec_root_parent = fs.get_path_fragment(&PathFragment::create("/e/execroot"));
        let options = IncludeScanningOptions {
            include_scanning_parallelism: threads,
            experimental_reuse_include_scanning_threads: reuse,
            ..IncludeScanningOptions::default()
        };
        IncludeScannerLifecycleManager::new(
            Arc::new(ArtifactFactory::new(exec_root_parent, "bazel-out")),
            &options,
            use_async_execution,
            /* output_service_is_local_only= */ true,
        )
    }

    /// The name of the thread that runs a task handed to `pool`.
    fn thread_name_of_a_task(pool: &Arc<dyn ExecutorService>) -> String {
        let (tx, rx) = std::sync::mpsc::channel();
        pool.execute(Box::new(move || {
            let name = std::thread::current().name().unwrap_or("").to_string();
            tx.send(name).unwrap();
        }));
        rx.recv_timeout(Duration::from_secs(60)).unwrap()
    }

    /// Not oracle-checked. `executorCreated`'s four branches (IncludeScanningModule.java:328-351):
    /// with `useAsyncExecution`, a thread-per-task executor whose virtual threads are named
    /// "Include scanner 0", "Include scanner 1", ...; with a parallelism above zero, a
    /// `ThreadPoolExecutor` of that many threads named "Include scanner <n>", whether the reuse
    /// flag picks the fixed pool (:338-344) or `newSlackPool` (:346, ExecutorUtil.java:104-119);
    /// otherwise a direct executor, which runs a task on the caller's thread. The fixed and the
    /// slack pool differ in keep-alive and core-thread time-out, which `ThreadPoolExecutor` does
    /// not expose; this test does not tell them apart beyond their class and size.
    #[test]
    fn blaze_only_executor_created_makes_the_pool_of_each_branch() {
        use blaze_util::concurrent::direct_executor_service::DirectExecutorService;
        use blaze_util::concurrent::thread_per_task_executor::ThreadPerTaskExecutor;

        let pool = manager(80, false, true).create_include_pool();
        assert!(
            pool.as_any()
                .downcast_ref::<ThreadPerTaskExecutor>()
                .is_some()
        );
        assert_eq!(thread_name_of_a_task(&pool), "Include scanner 0");
        assert_eq!(thread_name_of_a_task(&pool), "Include scanner 1");
        pool.shutdown();

        for reuse in [true, false] {
            let pool = manager(3, reuse, false).create_include_pool();
            let thread_pool = pool
                .as_any()
                .downcast_ref::<ThreadPoolExecutor>()
                .unwrap_or_else(|| panic!("reuse={reuse}: not a ThreadPoolExecutor"));
            assert_eq!(thread_pool.get_core_pool_size(), 3, "reuse={reuse}");
            assert_eq!(thread_pool.get_maximum_pool_size(), 3, "reuse={reuse}");
            assert_eq!(
                thread_name_of_a_task(&pool),
                "Include scanner 0",
                "reuse={reuse}"
            );
            pool.shutdown();
        }

        let pool = manager(0, false, false).create_include_pool();
        assert!(
            pool.as_any()
                .downcast_ref::<DirectExecutorService>()
                .is_some()
        );
        let caller = std::thread::current().name().unwrap_or("").to_string();
        assert_eq!(thread_name_of_a_task(&pool), caller);
    }
}
