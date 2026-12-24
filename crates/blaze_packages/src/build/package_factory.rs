//! Port of the non-Skyframe parts of `packages/PackageFactory.java`: creating package builders,
//! the non-Skyframe globber, executing a BUILD file into a builder, and the post-load checks.
//!
//! `PackageFactory.checkBuildSyntax` (glob prefetch patterns and generator names) is ported in
//! `blaze_starlark::syntax` (`CompiledFile::build_facts`). Agent D's PACKAGE function calls
//! [`PackageFactory::new_package_builder`], [`PackageFactory::execute_build_file`] and
//! [`PackageFactory::after_done_loading_package`].

use crate::package::package_overhead_estimator::PackageOverheadEstimator;
use std::sync::Arc;

use blaze_cmdline::PackageIdentifier;
use blaze_cmdline::RepositoryMapping;
use blaze_events::EventHandler;
use blaze_events::ExtendedEventHandler;
use blaze_starlark::EvalError;
use blaze_starlark::Location;
use blaze_starlark::StarlarkSemantics;
use blaze_starlark::ThreadContext;
use blaze_starlark::error::EvalErrorKind;
use blaze_starlark::eval::CompiledFile;
use blaze_starlark::eval::EvalOptions;
use blaze_starlark::loader::LoadMap;
use blaze_vfs::Path;
use blaze_vfs::RootedPath;
use indexmap::IndexMap;
use starlark::environment::Globals;

use crate::build::glob_cache::CachingPackageLocator;
use crate::build::glob_cache::GlobCache;
use crate::build::glob_cache::IgnoredSubdirectoriesMatcher;
use crate::build::glob_cache::NonSkyframeGlobber;
use crate::exceptions::DetailedExitCode;
use crate::exceptions::PackageLoadingCode;
use crate::native_rules::RuleClassProvider;
use crate::package::ConfigSettingVisibilityPolicy;
use crate::package::Globber;
use crate::package::GlobberError;
use crate::package::GlobberOperation;
use crate::package::InvalidPackageException;
use crate::package::Package;
use crate::package::PackageSettings;
use crate::package::PackageValidator;
use crate::package::TargetDefinitionContext;

/// The logger's name (Java `GoogleLogger.forEnclosingClass()`).
const CLASS: &str = "com.google.devtools.build.lib.packages.PackageFactory";

/// The BUILD file evaluation was interrupted (Java `InterruptedException`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("interrupted")]
pub struct BuildFileInterrupted;

/// Creates packages (Java `PackageFactory`).
// PORT: skipped, test-only: PackageFactory.BuilderForTesting.disableChecks, PackageFactory.BuilderForTesting.setPackageValidator, PackageFactory.BuilderForTesting.setPackageOverheadEstimator, PackageFactory.BuilderForTesting.build
// PORT: skipped, the fork-join pool of legacy globbing (parallelism only; Bazel globs through the GLOBS function, SINGLE_GLOBS_HYBRID): PackageFactory.setGlobbingThreads, PackageFactory.makeDefaultSizedForkJoinPoolForGlobbing, PackageFactory.makeForkJoinPool
// PORT: skipped, no caller in Bazel 9.3.2: RelativePackageNameResolver.<init>, RelativePackageNameResolver.resolve
// PORT: skipped, no caller in Bazel 9.3.2: RuleFormatter.serializeRule, RuleFormatter.evaluateStarlarkComputedDefault
// PORT: skipped, no caller in Bazel 9.3.2: LoadedPackageProvider.<init>, LoadedPackageProvider.getEventHandler, LoadedPackageProvider.getLoadedTarget
// Java: com/google/devtools/build/lib/packages/PackageFactory.java:84 PackageFactory
pub struct PackageFactory {
    rule_class_provider: Arc<RuleClassProvider>,
    max_directories_to_eagerly_visit_in_globbing: i32,
    package_settings: PackageSettings,
    package_validator: Arc<dyn PackageValidator>,
    package_overhead_estimator: Arc<dyn PackageOverheadEstimator>,
    /// `syscallCache` (`setSyscallCache`; `NO_CACHE` until set).
    syscall_cache: std::sync::RwLock<Arc<dyn blaze_vfs::syscall_cache::SyscallCache>>,
}

impl PackageFactory {
    /// Constructs a `PackageFactory` instance with a specific glob path translator and rule
    /// factory.
    // PORT: the globbing executor and loading listener are not ported (single build per
    // process; metrics).
    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:145 PackageFactory.<init>
    pub fn new(
        rule_class_provider: Arc<RuleClassProvider>,
        package_settings: PackageSettings,
        package_validator: Arc<dyn PackageValidator>,
        package_overhead_estimator: Arc<dyn PackageOverheadEstimator>,
    ) -> Self {
        PackageFactory {
            rule_class_provider,
            max_directories_to_eagerly_visit_in_globbing: 0,
            package_settings,
            package_validator,
            package_overhead_estimator,
            syscall_cache: std::sync::RwLock::new(blaze_vfs::syscall_cache::no_cache()),
        }
    }

    /// Sets the syscall cache used for globbing (the executor's, `SkyframeExecutor.<init>`).
    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:190 PackageFactory.setSyscallCache
    pub fn set_syscall_cache(
        &self,
        syscall_cache: Arc<dyn blaze_vfs::syscall_cache::SyscallCache>,
    ) {
        *self.syscall_cache.write().unwrap() = syscall_cache;
    }

    /// Sets the max number of directories to eagerly traverse on the first glob for a given
    /// package (`--experimental_max_directories_to_eagerly_visit_in_globbing`); `-2` enables
    /// the glob prefetch of [`PackageFactory::execute_build_file`].
    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:201 PackageFactory.setMaxDirectoriesToEagerlyVisitInGlobbing
    pub fn set_max_directories_to_eagerly_visit_in_globbing(
        &mut self,
        max_directories_to_eagerly_visit_in_globbing: i32,
    ) {
        self.max_directories_to_eagerly_visit_in_globbing =
            max_directories_to_eagerly_visit_in_globbing;
    }

    /// Returns the immutable, unordered set of names of all the known rule classes.
    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:207 PackageFactory.getRuleClassProvider
    pub fn get_rule_class_provider(&self) -> &Arc<RuleClassProvider> {
        &self.rule_class_provider
    }

    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:132 PackageFactory.getPackageSettingsForTesting
    pub fn get_package_settings(&self) -> &PackageSettings {
        &self.package_settings
    }

    /// A builder for the package `package_id` (also used by PACKAGE to create empty packages
    /// in case of error before BUILD execution).
    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:215 PackageFactory.newPackageBuilder
    pub fn new_package_builder(
        &self,
        package_id: PackageIdentifier,
        filename: RootedPath,
        associated_module_name: Option<String>,
        associated_module_version: Option<String>,
        starlark_semantics: &StarlarkSemantics,
        repository_mapping: RepositoryMapping,
        main_repository_mapping: RepositoryMapping,
        cpu_bound_semaphore: Option<Arc<blaze_util::semaphore::Semaphore>>,
        generator_map: Option<IndexMap<Location, String>>,
        config_setting_visibility_policy: Option<ConfigSettingVisibilityPolicy>,
        globber: Option<Arc<dyn Globber>>,
    ) -> TargetDefinitionContext {
        let mut builder = Package::new_package_builder(
            self.package_settings,
            package_id,
            filename,
            self.rule_class_provider
                .get_runfiles_prefix()
                .expect("setRunfilesPrefix was not called")
                .to_owned(),
            associated_module_name,
            associated_module_version,
            starlark_semantics.incompatible_no_implicit_file_export,
            starlark_semantics.incompatible_simplify_unconditional_selects_in_rule_attrs,
            repository_mapping,
            main_repository_mapping,
            self.package_overhead_estimator.clone(),
            generator_map,
            config_setting_visibility_policy,
            globber,
            /* enable_name_conflict_checking= */ true,
            /* track_full_macro_information= */ true,
            self.package_validator.get_package_limits(),
        );
        // Java passes cpuBoundSemaphore to the builder's constructor.
        builder.cpu_bound_semaphore = cpu_bound_semaphore;
        builder
    }

    /// A builder for a package assembled from package pieces (lazy macro expansion).
    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:252 PackageFactory.newPackageFromPackagePiecesBuilder
    pub fn new_package_from_package_pieces_builder(
        &self,
        metadata: Arc<crate::package::PackageMetadata>,
        declarations: Arc<crate::package::PackageDeclarations>,
        starlark_semantics: &StarlarkSemantics,
        main_repository_mapping: RepositoryMapping,
        cpu_bound_semaphore: Option<Arc<blaze_util::semaphore::Semaphore>>,
        generator_map: Option<IndexMap<Location, String>>,
        config_setting_visibility_policy: Option<ConfigSettingVisibilityPolicy>,
        globber: Option<Arc<dyn Globber>>,
        build_file: Arc<crate::target::InputFile>,
    ) -> TargetDefinitionContext {
        // PORT: Java passes configSettingVisibilityPolicy here but the metadata (from the BUILD
        // file piece) already carries it; Package.newPackageFromPackagePiecesBuilder ignores it.
        let _ = config_setting_visibility_policy;
        let mut builder = TargetDefinitionContext::new_package_from_package_pieces_builder(
            self.package_settings,
            metadata,
            declarations,
            starlark_semantics.incompatible_no_implicit_file_export,
            starlark_semantics.incompatible_simplify_unconditional_selects_in_rule_attrs,
            main_repository_mapping,
            self.package_overhead_estimator.clone(),
            generator_map,
            globber,
            /* enable_name_conflict_checking= */ true,
            /* track_full_macro_information= */ true,
            self.package_validator.get_package_limits(),
            build_file,
        );
        // Java passes cpuBoundSemaphore to the builder's constructor.
        builder.cpu_bound_semaphore = cpu_bound_semaphore;
        builder
    }

    /// A builder for the BUILD file piece of a package (lazy macro expansion).
    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:283 PackageFactory.newPackagePieceForBuildFileBuilder
    pub fn new_package_piece_for_build_file_builder(
        &self,
        package_piece_id: crate::package::PackagePieceIdentifierForBuildFile,
        filename: RootedPath,
        associated_module_name: Option<String>,
        associated_module_version: Option<String>,
        starlark_semantics: &StarlarkSemantics,
        repository_mapping: RepositoryMapping,
        main_repository_mapping: RepositoryMapping,
        cpu_bound_semaphore: Option<Arc<blaze_util::semaphore::Semaphore>>,
        generator_map: Option<IndexMap<Location, String>>,
        config_setting_visibility_policy: Option<ConfigSettingVisibilityPolicy>,
        globber: Option<Arc<dyn Globber>>,
    ) -> TargetDefinitionContext {
        let mut builder = TargetDefinitionContext::new_package_piece_for_build_file_builder(
            self.package_settings,
            package_piece_id,
            filename,
            self.rule_class_provider
                .get_runfiles_prefix()
                .expect("setRunfilesPrefix was not called")
                .to_owned(),
            associated_module_name,
            associated_module_version,
            starlark_semantics.incompatible_no_implicit_file_export,
            starlark_semantics.incompatible_simplify_unconditional_selects_in_rule_attrs,
            repository_mapping,
            main_repository_mapping,
            self.package_overhead_estimator.clone(),
            generator_map,
            config_setting_visibility_policy,
            globber,
            /* enable_name_conflict_checking= */ true,
            /* track_full_macro_information= */ true,
            self.package_validator.get_package_limits(),
        );
        // Java passes cpuBoundSemaphore to the builder's constructor.
        builder.cpu_bound_semaphore = cpu_bound_semaphore;
        builder
    }

    /// A builder for the piece of one symbolic macro (lazy macro expansion).
    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:320 PackageFactory.newPackagePieceForMacroBuilder
    pub fn new_package_piece_for_macro_builder(
        &self,
        metadata: Arc<crate::package::PackageMetadata>,
        declarations: Arc<crate::package::PackageDeclarations>,
        macro_: Arc<crate::macros::MacroInstance>,
        parent_identifier: crate::package::PackagePieceIdentifier,
        starlark_semantics: &StarlarkSemantics,
        main_repository_mapping: RepositoryMapping,
        cpu_bound_semaphore: Option<Arc<blaze_util::semaphore::Semaphore>>,
        existing_rules_map_for_finalizer: Option<IndexMap<String, Arc<crate::target::Rule>>>,
    ) -> TargetDefinitionContext {
        let mut builder = TargetDefinitionContext::new_package_piece_for_macro_builder(
            metadata,
            declarations,
            macro_,
            parent_identifier,
            starlark_semantics.incompatible_simplify_unconditional_selects_in_rule_attrs,
            main_repository_mapping,
            self.package_overhead_estimator.clone(),
            /* enable_name_conflict_checking= */ true,
            /* track_full_macro_information= */ true,
            self.package_validator.get_package_limits(),
            existing_rules_map_for_finalizer,
        );
        // Java passes cpuBoundSemaphore to the builder's constructor.
        builder.cpu_bound_semaphore = cpu_bound_semaphore;
        builder
    }

    /// Enforces `--max_computation_steps` on a package piece. (Java does not run the package
    /// validator on pieces yet, its TODO below; the step check is Java's.)
    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:415 PackageFactory.afterDoneLoadingPackagePiece
    pub fn after_done_loading_package_piece(
        &self,
        pkg_piece: &crate::package::PackagePiece,
        starlark_semantics: &StarlarkSemantics,
    ) -> Result<(), crate::package::NoSuchPackagePieceException> {
        // TODO(https://github.com/bazelbuild/bazel/issues/23852): add package piece validation.

        // Enforce limit on number of compute steps in BUILD file (b/151622307).
        let max_steps = starlark_semantics.max_computation_steps;
        let steps = pkg_piece.get_computation_steps();
        if max_steps > 0 && steps > max_steps {
            let message = format!(
                "{} took {steps} computation steps, but --max_computation_steps={max_steps}",
                if matches!(
                    pkg_piece.get_identifier(),
                    crate::package::PackagePieceIdentifier::ForBuildFile(_)
                ) {
                    "BUILD file computation without expanding symbolic macros"
                } else {
                    "symbolic macro evaluation"
                }
            );
            // PORT: Java's InvalidPackagePieceException (a NoSuchPackagePieceException subclass
            // that adds no behaviour) is its superclass here.
            return Err(crate::package::NoSuchPackagePieceException::new(
                pkg_piece.get_identifier(),
                message.clone(),
                Some(DetailedExitCode::package_loading(
                    message,
                    PackageLoadingCode::MaxComputationStepsExceeded,
                )),
            ));
        }
        Ok(())
    }

    /// The non-Skyframe globber of a package (Java `createNonSkyframeGlobber`).
    // Java's `threadStateReceiverForMetrics` parameter is left out: in Bazel it is always
    // `ThreadStateReceiver.NULL_INSTANCE` (whose `started()` does nothing), because no Bazel
    // module calls `WorkspaceBuilder.setSkyKeyStateReceiver`, so the executor gets
    // `SkyKeyStateReceiver.NULL_INSTANCE`, whose `makeThreadStateReceiver` is NULL_INSTANCE.
    // Java: com/google/devtools/build/lib/runtime/WorkspaceBuilder.java:130 WorkspaceBuilder.build
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4425 SkyframeExecutor.SkyKeyStateReceiver.makeThreadStateReceiver
    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:347 PackageFactory.createNonSkyframeGlobber
    pub fn create_non_skyframe_globber(
        &self,
        package_directory: Path,
        package_id: PackageIdentifier,
        ignored_subdirectories: Arc<dyn IgnoredSubdirectoriesMatcher>,
        locator: Arc<dyn CachingPackageLocator>,
    ) -> NonSkyframeGlobber {
        NonSkyframeGlobber::new(Arc::new(GlobCache::with_syscall_cache(
            package_directory,
            package_id,
            ignored_subdirectories,
            locator,
            self.syscall_cache.read().unwrap().clone(),
        )))
    }

    /// Runs the package validator, enforces `--max_computation_steps` and tells the loading
    /// listener.
    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:371 PackageFactory.afterDoneLoadingPackage
    pub fn after_done_loading_package(
        &self,
        pkg: &Package,
        starlark_semantics: &StarlarkSemantics,
        metrics: &crate::package::package_loading_listener::Metrics,
        event_handler: &dyn ExtendedEventHandler,
    ) -> Result<(), InvalidPackageException> {
        // Java: com/google/devtools/build/lib/packages/PackageFactory.java:379 PackageFactory.afterDoneLoadingPackage
        self.package_validator
            .validate(pkg, metrics, event_handler)?;

        // Enforce limit on number of compute steps in BUILD file (b/151622307).
        let max_steps = starlark_semantics.max_computation_steps;
        let steps = pkg.get_computation_steps();
        if max_steps > 0 && steps > max_steps {
            let message = format!(
                "BUILD file computation took {steps} steps, but --max_computation_steps={max_steps}"
            );
            return Err(
                InvalidPackageException::invalid_package_with_detailed_exit_code(
                    pkg.get_package_identifier().clone(),
                    message.clone(),
                    DetailedExitCode::package_loading(
                        message,
                        PackageLoadingCode::MaxComputationStepsExceeded,
                    ),
                ),
            );
        }
        // packageLoadingListener.onLoadingCompleteAndSuccessful(pkg, starlarkSemantics,
        // lazyMacroExpansionPackages, metrics)
        // Java: com/google/devtools/build/lib/packages/PackageFactory.java:405 PackageFactory.afterDoneLoadingPackage
        if let Some(listener) = crate::package::package_loading_listener::package_loading_listener()
        {
            listener.on_loading_complete_and_successful(pkg, metrics);
        }
        Ok(())
    }

    /// Executes a compiled BUILD file into the package builder held as the payload of `ctx`
    /// (Java `executeBuildFile`). Evaluation errors are recorded on the builder (an error event
    /// and "contains errors"), as in Java. `direct_loads` are the contexts of the loaded modules
    /// (Java `loadedModules.values()`, given to `pkgBuilder.setLoads`).
    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:472 PackageFactory.executeBuildFile
    pub fn execute_build_file(
        &self,
        ctx: &ThreadContext,
        build_file_program: CompiledFile,
        globals: &Globals,
        loaded_modules: &LoadMap,
        direct_loads: Vec<Arc<crate::bzl_context::BazelModuleContext>>,
        opts: &EvalOptions,
    ) -> Result<(), BuildFileInterrupted> {
        let globber = with_builder(ctx, |b| b.get_globber().cloned());
        // Prefetch glob patterns asynchronously.
        if self.max_directories_to_eagerly_visit_in_globbing == -2
            && let Some(globber) = &globber
        {
            let facts = &build_file_program.build_facts;
            let allow_empty = true;
            // One try around the three calls: the first BadGlobException skips the rest.
            for (patterns, operation) in [
                (&facts.globs, GlobberOperation::Files),
                (&facts.globs_with_dirs, GlobberOperation::FilesAndDirs),
                (&facts.subpackages, GlobberOperation::Subpackages),
            ] {
                match globber.run_async(patterns, &[], operation, allow_empty) {
                    Ok(_) => {}
                    // PORT: Java's runAsync may throw InterruptedException (Globber.java:47),
                    // which leaves executeBuildFile (:481). Java's NonSkyframeGlobber only starts
                    // the glob there; Blaze's computes it, and its interrupt check consumes the
                    // thread's status (unix_glob.rs, `interrupted()` in GlobVisitor::glob), so
                    // the interrupt is returned here rather than lost.
                    Err(GlobberError::Interrupted) => return Err(BuildFileInterrupted),
                    // PORT: runAsync declares no IOException (Globber.java:47-49); Blaze's
                    // run_async never returns Io (an I/O error is kept in the glob's result,
                    // glob_cache.rs safe_glob_unsorted), so this arm is not reached.
                    Err(GlobberError::Io { .. }) => {}
                    Err(GlobberError::BadGlob(ex)) => {
                        // Java: com/google/devtools/build/lib/packages/PackageFactory.java:494 PackageFactory.executeBuildFile
                        if blaze_util::server_logger::is_loggable(
                            blaze_util::server_logger::Level::Warning,
                            CLASS,
                        ) {
                            blaze_util::server_logger::warning(
                                CLASS,
                                "executeBuildFile",
                                &format!(
                                    "Suppressing exception for globs=[{}], globsWithDirs=[{}]",
                                    facts.globs.join(", "),
                                    facts.globs_with_dirs.join(", ")
                                ),
                                Some(&format!(
                                    "com.google.devtools.build.lib.packages.Globber$BadGlobException: {ex}"
                                )),
                            );
                        }
                        // Ignore exceptions. Errors will be properly reported when the actual
                        // globbing is done.
                        break;
                    }
                }
            }
        }

        let cpu_semaphore = with_builder(ctx, |b| b.get_cpu_bound_semaphore().cloned());
        // try { cpuSemaphore.acquire(); executeBuildFileImpl(...); }
        let result = match &cpu_semaphore {
            Some(cpu_semaphore)
                if cpu_semaphore
                    .acquire(&blaze_shell::thread_interrupt::interrupted)
                    .is_err() =>
            {
                Err(BuildFileInterrupted)
            }
            _ => self.execute_build_file_impl(
                ctx,
                build_file_program,
                globals,
                loaded_modules,
                direct_loads,
                opts,
            ),
        };
        if let Some(globber) = &globber {
            // catch (InterruptedException e) { globber.onInterrupt(); throw e; }
            if result.is_err() {
                globber.on_interrupt();
            }
            // finally { globber.onCompletion(); ...
            globber.on_completion();
        }
        // ... if (cpuSemaphore != null) cpuSemaphore.release(); } (also after an interrupted
        // acquire, as Java's finally does).
        if let Some(cpu_semaphore) = &cpu_semaphore {
            cpu_semaphore.release();
        }
        result
    }

    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:505 PackageFactory.executeBuildFileImpl
    fn execute_build_file_impl(
        &self,
        ctx: &ThreadContext,
        build_file_program: CompiledFile,
        globals: &Globals,
        loaded_modules: &LoadMap,
        direct_loads: Vec<Arc<crate::bzl_context::BazelModuleContext>>,
        opts: &EvalOptions,
    ) -> Result<(), BuildFileInterrupted> {
        // pkgBuilder.setLoads(loadedModules.values())
        with_builder(ctx, |b| b.set_loads_from_modules(direct_loads));
        // PORT: the module, thread, loader and print handler are set up by
        // `blaze_starlark::eval::exec_module` from `ctx` (its events must replay into the
        // builder's local event handler; agent D supplies them). The rule definition
        // environment thread-local (for analysis_test) is the payload's rule class provider.
        // try (var updater = pkgBuilder.updateStartedThreadComputationSteps(thread))
        // PORT: the steps are counted only when the semantics compile them
        // (`count_computation_steps`); otherwise the package's count stays 0.
        let steps = with_builder(ctx, |b| b.update_started_thread_computation_steps());
        let opts = EvalOptions {
            max_callstack_size: opts.max_callstack_size,
            cancelled: opts.cancelled.clone(),
            computation_steps: Some(steps.clone()),
        };
        let (result, kept_heap) = blaze_starlark::eval::exec_build_module(
            build_file_program,
            globals,
            loaded_modules,
            ctx,
            &opts,
        );
        if let Some(heap) = kept_heap {
            // PORT: Blaze-only (decision D7). The BUILD thread handed model objects (the rule
            // class of a `testing.analysis_test`) cells for values it made; the frozen BUILD
            // module fills them, and the package keeps its heap for its targets, as it keeps the
            // heaps of the .bzl files it loaded. Java keeps those objects through the package's
            // targets: a Rule's rule class, whose attributes hold their transition factories and
            // whose configuredTargetFunction is the implementation.
            // Java: com/google/devtools/build/lib/packages/Packageoid.java:84 Packageoid.targets
            // Java: com/google/devtools/build/lib/packages/Rule.java:86 Rule.ruleClass
            // Java: com/google/devtools/build/lib/packages/RuleClass.java:1729 RuleClass.attributeProvider
            // Java: com/google/devtools/build/lib/packages/RuleClass.java:1750 RuleClass.configuredTargetFunction
            // Java: com/google/devtools/build/lib/packages/Attribute.java:261 Attribute.ImmutableAttributeFactory.transitionFactory
            with_builder(ctx, |b| b.get_declarations().add_module_heaps([heap]));
        }
        with_builder(ctx, |b| b.close_started_thread(&steps));
        match result {
            Ok(()) => Ok(()),
            Err(ex) => Self::handle_eval_error(ctx, &ex),
        }
    }

    // Java: com/google/devtools/build/lib/packages/PackageFactory.java:505 PackageFactory.executeBuildFileImpl
    fn handle_eval_error(ctx: &ThreadContext, ex: &EvalError) -> Result<(), BuildFileInterrupted> {
        if ex.kind == EvalErrorKind::Cancelled {
            if with_builder(ctx, |b| b.contains_errors()) {
                // Suppress the interrupted exception: we have an error of our own to return.
                // Java: com/google/devtools/build/lib/packages/PackageFactory.java:552 PackageFactory.executeBuildFileImpl
                blaze_util::thread_interrupt::interrupt_current();
                // Java: com/google/devtools/build/lib/packages/PackageFactory.java:553 PackageFactory.executeBuildFileImpl
                if blaze_util::server_logger::is_loggable(
                    blaze_util::server_logger::Level::Info,
                    CLASS,
                ) {
                    let description = with_builder(ctx, |b| b.get_short_description());
                    blaze_util::server_logger::info_with_cause(
                        CLASS,
                        "executeBuildFileImpl",
                        &format!(
                            "Suppressing InterruptedException for {description} because an error was also found"
                        ),
                        "java.lang.InterruptedException",
                    );
                }
                return Ok(());
            }
            return Err(BuildFileInterrupted);
        }
        if let EvalErrorKind::Syntax(errors) = &ex.kind {
            // PORT: starlark-rust reports some static errors (undefined names) when executing;
            // Java reports them before execution, one SYNTAX_ERROR event per error.
            // Java: com/google/devtools/build/lib/skyframe/PackageFunction.java:1238 PackageFunction.loadPackage
            with_builder(ctx, |b| {
                for err in errors {
                    b.get_local_event_handler().handle(&Package::error(
                        Some(&err.location),
                        &err.message,
                        PackageLoadingCode::SyntaxError,
                    ));
                }
                b.set_contains_errors();
            });
            return Ok(());
        }
        with_builder(ctx, |b| {
            b.get_local_event_handler().handle(&Package::error(
                None,
                &ex.message_with_stack(),
                PackageLoadingCode::StarlarkEvalError,
            ));
            b.set_contains_errors();
        });
        Ok(())
    }
}

/// Runs `f` on the package builder that is `ctx`'s payload.
fn with_builder<R>(ctx: &ThreadContext, f: impl FnOnce(&mut TargetDefinitionContext) -> R) -> R {
    let mut b = ctx
        .payload::<TargetDefinitionContext>()
        .expect("the BUILD thread context must hold the package builder");
    f(&mut b)
}

/// The print handler of a BUILD thread (Java `Event.makeDebugPrintHandler(handler)`): `print()`
/// output becomes a DEBUG event at the caller's location on `handler` (the package builder's
/// local event handler, so prints and errors keep their order). Warnings go to the same handler.
// Java: com/google/devtools/build/lib/events/Event.java:425 Event.makeDebugPrintHandler
pub struct DebugPrintHandler {
    handler: Arc<dyn EventHandler>,
}

impl DebugPrintHandler {
    pub fn new(handler: Arc<dyn EventHandler>) -> Self {
        DebugPrintHandler { handler }
    }
}

impl blaze_starlark::thread::StarlarkEvents for DebugPrintHandler {
    // Java: com/google/devtools/build/lib/events/Event.java:425 Event.makeDebugPrintHandler
    // Java: net/starlark/java/eval/StarlarkThread.java:428 StarlarkThread.getCallerLocation
    // A print with no Starlark caller frame (no location here) is at `Location.BUILTIN`, as
    // getCallerLocation gives for a thread at top level.
    fn debug(&self, location: Option<&Location>, message: &str) {
        self.handler.handle(&blaze_events::Event::debug_at(
            Some(
                location
                    .map(crate::package::package::to_event_location)
                    .unwrap_or_else(|| blaze_events::Location::builtin().clone()),
            ),
            message,
        ));
    }

    fn warn(&self, location: Option<&Location>, message: &str) {
        self.handler.handle(&blaze_events::Event::warn_at(
            location.map(crate::package::package::to_event_location),
            message,
        ));
    }

    // Java: com/google/devtools/build/lib/events/EventHandler.java:26 EventHandler.handle
    // Java: com/google/devtools/build/lib/events/Event.java:346 Event.error
    fn error(&self, location: Option<&Location>, message: &str) {
        self.handler.handle(&blaze_events::Event::error_at(
            location.map(crate::package::package::to_event_location),
            message,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::DebugPrintHandler;
    use blaze_events::{Event, EventCollector, Location};
    use blaze_starlark::thread::StarlarkEvents;
    use std::sync::Arc;

    // Java: src/test/java/com/google/devtools/build/lib/events/EventTest.java:274 EventTest.debugPrintHandler
    // The Java test prints through a transient thread with no frames; here that is a print with
    // no caller location.
    #[test]
    fn debug_print_handler() {
        let handler = Arc::new(EventCollector::new());
        let print_handler = DebugPrintHandler::new(handler.clone());

        print_handler.debug(None, "someMessage");

        assert_eq!(
            handler.iter().collect::<Vec<_>>(),
            vec![Event::debug_at(
                Some(Location::builtin().clone()),
                "someMessage"
            )]
        );
    }
}
