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
//! - The include pool (`--experimental_include_scanning_parallelism`,
//!   `--experimental_reuse_include_scanning_threads`): not ported yet; until then the scan
//!   runs in the action's thread (see `LegacyIncludeScanner`).

// PORT: skipped, not applicable 2026-12-13 (docs/not-ported.md, `SpawnIncludeScanner`), Bazel never sets CcToolchainInfo's grep_includes (rules_cc cc_toolchain.bzl:78-80, builtins semantics.bzl:67): SpawnIncludeScanner.setInMemoryOutput, SpawnIncludeScanner.getIncludesOutput, SpawnIncludeScanner.execPath, SpawnIncludeScanner.extractInclusions, SpawnIncludeScanner.spawnGrep, SpawnIncludeScanner.dump
// PORT: skipped, not applicable 2026-12-13 (docs/not-ported.md, `SpawnIncludeScanner`), GrepIncludesAction, built only by spawnGrep: SpawnIncludeScanner.GrepIncludesAction.<init>, SpawnIncludeScanner.GrepIncludesAction.getOwner, SpawnIncludeScanner.GrepIncludesAction.getMnemonic, SpawnIncludeScanner.GrepIncludesAction.isShareable, SpawnIncludeScanner.GrepIncludesAction.getProgressMessage, SpawnIncludeScanner.GrepIncludesAction.describe, SpawnIncludeScanner.GrepIncludesAction.inputsKnown, SpawnIncludeScanner.GrepIncludesAction.discoversInputs, SpawnIncludeScanner.GrepIncludesAction.getTools, SpawnIncludeScanner.GrepIncludesAction.getInputs, SpawnIncludeScanner.GrepIncludesAction.getOriginalInputs, SpawnIncludeScanner.GrepIncludesAction.getSchedulingDependencies, SpawnIncludeScanner.GrepIncludesAction.getExecProperties, SpawnIncludeScanner.GrepIncludesAction.getExecutionPlatform, SpawnIncludeScanner.GrepIncludesAction.getOutputs, SpawnIncludeScanner.GrepIncludesAction.getClientEnvironmentVariables, SpawnIncludeScanner.GrepIncludesAction.getPrimaryInput, SpawnIncludeScanner.GrepIncludesAction.getPrimaryOutput, SpawnIncludeScanner.GrepIncludesAction.getMandatoryInputs, SpawnIncludeScanner.GrepIncludesAction.getKey, SpawnIncludeScanner.GrepIncludesAction.describeKey, SpawnIncludeScanner.GrepIncludesAction.prettyPrint, SpawnIncludeScanner.GrepIncludesAction.getInputFilesForExtraAction, SpawnIncludeScanner.GrepIncludesAction.getMandatoryOutputs
// PORT: skipped, not applicable 2026-12-13 (docs/not-ported.md, `SpawnIncludeScanner`), GrepIncludesSpawn, built only by spawnGrep: SpawnIncludeScanner.GrepIncludesSpawn.<init>, SpawnIncludeScanner.GrepIncludesSpawn.getInputFiles, SpawnIncludeScanner.GrepIncludesSpawn.getOutputFiles, SpawnIncludeScanner.GrepIncludesSpawn.getToolFiles, SpawnIncludeScanner.GrepIncludesSpawn.getOutputEdgesForExecutionGraph, IncludeParser.processIncludes
// PORT: skipped, Bazel's IncludeScanningModule.getIncludeHintsFilename() returns null, so the function is never registered: IncludeHintsFunction.<init>, IncludeHintsFunction.compute, IncludeHintsFunction.createFailureDetail, IncludeHintsFunction.IncludeHintsFunctionException.<init>, IncludeScanningModule.workspaceInit, IncludeScanningModule.getSkyFunctions
// PORT: skipped, no rule of Bazel's creates a swig action: SwigIncludeParser.<init>, SwigIncludeParser.skipParentheses, SwigIncludeParser.getFileType, SwigIncludeParser.expectIncludeKeyword, SwigIncludeParser.isValidInclusionKind, SwigIncludeParser.createOtherInclusion, SwigIncludeScanner.<init>
// PORT: not ported yet: the include pool (--experimental_include_scanning_parallelism, --experimental_reuse_include_scanning_threads); until then the scan runs in the action's thread (see LegacyIncludeScanner): IncludeScanningModule.IncludeScannerLifecycleManager.executorCreated, IncludeScanningModule.IncludeScannerLifecycleManager.executionPhaseEnding, IncludeScanningModule.useAsyncExecution, IncludeScanningModule.shouldShuffle, LegacyIncludeScanner.ExecRuntimeException, LegacyIncludeScanner.InterruptedRuntimeException, LegacyIncludeScanner.ExecRuntimeException.<init>, LegacyIncludeScanner.ExecRuntimeException.getRealCause, LegacyIncludeScanner.InterruptedRuntimeException.<init>, LegacyIncludeScanner.InterruptedRuntimeException.getRealCause
// PORT: skipped, the standalone DummyCppIncludeExtractionContext (crate::cpp::cpp_include_extraction_context) answers the same artifact resolver: IncludeScanningModule.CppIncludeExtractionContextImpl, IncludeScanningModule.CppIncludeExtractionContextImpl.<init>, IncludeScanningModule.CppIncludeExtractionContextImpl.getArtifactResolver
// PORT: skipped, IncludeScanningModule's two holders (IncludeScanningModule.java:84, :86) need no supplier: the spawn include scanner holder is the per-build IncludeScannerLifecycleManager's Arc (`spawn_include_scanner`, made with the manager, which lives one build), and the artifactFactory holder is set at :128, cleared at :134 and never read at the pin (the factory is read from the build view directly, IncludeScanningModule.java:311 and :358); BazelRepositoryModule's two holders are server-5's (blaze_bzlmod config.rs): MutableSupplier.get, MutableSupplier.set, MutableSupplier.toString

pub mod cpp_include_scanning_context_impl;
pub mod include_parser;
pub mod inclusion_with_context;
pub mod legacy_include_scanner;
pub mod spawn_include_scanner;

use std::any::TypeId;
use std::sync::Arc;

use blaze_actions::actions::artifact_factory::ArtifactFactory;
use blaze_exec::actions::action_execution::ActionContextRef;
use blaze_vfs::Path;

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
/// listener (`executorInit` adds it for every build): the build's `IncludeScannerSupplier`,
/// created with the executor (`executorCreated`) and initialized when the execution phase starts.
///
/// PORT: the include pool of `executorCreated` (a slack pool of
/// `--experimental_include_scanning_parallelism` threads) and its shutdown in
/// `executionPhaseEnding` are not ported yet, speed only (listed in docs/missing-features.md,
/// 2026-12-22); until then Blaze's include scanner runs on the action's thread.
/// `executorCreated`'s log line is the build command's (blaze_runtime `executor_created`).
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:243 IncludeScanningModule.IncludeScannerLifecycleManager
pub struct IncludeScannerLifecycleManager {
    artifact_factory: Arc<ArtifactFactory>,
    /// `spawnIncludeScannerSupplier`'s scanner, created with the manager.
    spawn_include_scanner: Arc<SpawnIncludeScanner>,
    /// `env.getOutputService().isLocalOnly()`, given to the scanner when the execution phase
    /// starts.
    output_service_is_local_only: bool,
    /// `includeScannerSupplier`, set by `executorCreated`.
    include_scanner_supplier: std::sync::OnceLock<Arc<IncludeScannerSupplier>>,
}

impl IncludeScannerLifecycleManager {
    /// `env.getSkyframeBuildView().getArtifactFactory()` is the factory of the supplier and of
    /// the hints. `remote_extraction_threshold` is
    /// `--experimental_remote_include_extraction_size_threshold`;
    /// `output_service_is_local_only` is `env.getOutputService().isLocalOnly()`.
    // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:252 IncludeScanningModule.IncludeScannerLifecycleManager.<init>
    pub fn new(
        artifact_factory: Arc<ArtifactFactory>,
        remote_extraction_threshold: i32,
        output_service_is_local_only: bool,
    ) -> IncludeScannerLifecycleManager {
        IncludeScannerLifecycleManager {
            artifact_factory,
            spawn_include_scanner: Arc::new(SpawnIncludeScanner::new(remote_extraction_threshold)),
            output_service_is_local_only,
            include_scanner_supplier: std::sync::OnceLock::new(),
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
    // executorCreated: `includeScannerSupplier = new IncludeScannerSupplier(directories,
    // includePool, ..., artifactFactory, spawnScannerSupplier, execRoot)`.
    // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:349 IncludeScanningModule.IncludeScannerLifecycleManager.executorCreated
    let include_scanner_supplier = Arc::new(IncludeScannerSupplier::new(
        output_path,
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
