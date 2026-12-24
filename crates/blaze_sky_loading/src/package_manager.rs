//! Loading packages and targets from outside Skyframe: the query-facing package manager.
//!
//! Java: com/google/devtools/build/lib/pkgcache/{TargetProvider,PackageProvider}.java,
//! com/google/devtools/build/lib/skyframe/SkyframePackageManager.java,
//! `SkyframeExecutor.SkyframePackageLoader.getPackage` and `SkyframeExecutor.getMainRepoMapping`.

use std::sync::Arc;

use blaze_cmdline::repository_name::MAIN;
use std::collections::HashMap;

use blaze_cmdline::{
    Label, PackageIdentifier, RepositoryMapping, SignedTargetPattern, TargetParsingException,
    TargetPattern, TargetPatternParser, TargetPatternType, TargetPatternsCode,
};
use blaze_events::Event;
use indexmap::{IndexMap, IndexSet};

use crate::ignored_subdirectories::IgnoredSubdirectories;
use crate::target_pattern_eval::TargetPatternEvalError;
use crate::target_pattern_function::{
    FilteringPolicy, PackageBackedRecursivePackageProvider,
    RecursivePackageProviderBackedTargetPatternResolver, TargetPatternKey, TargetPatternValue,
};
use blaze_events::ExtendedEventHandler;
use blaze_packages::build::glob_cache::CachingPackageLocator as GlobCachingPackageLocator;
use blaze_packages::exceptions::{
    DetailedExitCode, FailureCode, NoSuchPackageException, NoSuchThingException,
};
use blaze_packages::package::{
    NoSuchPackagePieceException, Package, PackagePieceIdentifier,
    PackagePieceIdentifierForBuildFile, Packageoid,
};
use blaze_packages::target::{InputFile, Target};
use blaze_skyframe::{EvaluationContext, EvaluationResult, Evaluator, Interrupted, SkyKey};
use blaze_vfs::Path;

use crate::bzl_load::BzlLoadFailedException;
use crate::package_function::{PackageKey, PackageValue, SkyframePackageLocator};
use crate::package_lookup::PackageLookupKey;
use crate::package_pieces::PackagePieceForBuildFileKey;
use crate::precomputed::{LAZY_MACRO_EXPANSION_PACKAGES, LazyMacroExpansionPackages};
use crate::repos::RepositoryMappingKey;

/// `SkyframeExecutor.DEFAULT_THREAD_COUNT`: a smaller pool when this process runs inside a test
/// (`TestType.isInTest()`, read from the environment the test runner sets).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:381 SkyframeExecutor.DEFAULT_THREAD_COUNT
pub fn default_thread_count() -> usize {
    default_thread_count_for(blaze_util::test_type::TestType::is_in_test())
}

/// The count [`default_thread_count`] picks, given `TestType.isInTest()` as `in_test`.
fn default_thread_count_for(in_test: bool) -> usize {
    if in_test { 5 } else { 200 }
}

/// A `NoSuchThingException` or an interruption (Java `throws NoSuchPackageException,
/// NoSuchTargetException, InterruptedException`).
#[derive(Debug, Clone, thiserror::Error)]
pub enum NoSuchThingOrInterrupted {
    #[error("{0}")]
    NoSuchThing(#[from] NoSuchThingException),
    #[error("interrupted")]
    Interrupted,
}

impl From<Interrupted> for NoSuchThingOrInterrupted {
    fn from(_: Interrupted) -> Self {
        NoSuchThingOrInterrupted::Interrupted
    }
}

impl From<NoSuchPackageException> for NoSuchThingOrInterrupted {
    fn from(e: NoSuchPackageException) -> Self {
        NoSuchThingOrInterrupted::NoSuchThing(NoSuchThingException::Package(e))
    }
}

/// A `NoSuchPackageException` or an interruption.
#[derive(Debug, Clone, thiserror::Error)]
pub enum NoSuchPackageOrInterrupted {
    #[error("{0}")]
    NoSuchPackage(#[from] NoSuchPackageException),
    #[error("interrupted")]
    Interrupted,
}

impl From<Interrupted> for NoSuchPackageOrInterrupted {
    fn from(_: Interrupted) -> Self {
        NoSuchPackageOrInterrupted::Interrupted
    }
}

/// What `PackageProvider.getBuildFile(eventHandler, packageName)` throws (Java `throws
/// NoSuchPackageException, NoSuchPackagePieceException, InterruptedException`).
#[derive(Debug, Clone, thiserror::Error)]
pub enum GetBuildFileError {
    #[error("{0}")]
    NoSuchPackage(#[from] NoSuchPackageException),
    #[error("{0}")]
    NoSuchPackagePiece(#[from] NoSuchPackagePieceException),
    #[error("interrupted")]
    Interrupted,
}

impl From<Interrupted> for GetBuildFileError {
    fn from(_: Interrupted) -> Self {
        GetBuildFileError::Interrupted
    }
}

impl From<NoSuchPackageOrInterrupted> for GetBuildFileError {
    fn from(e: NoSuchPackageOrInterrupted) -> Self {
        match e {
            NoSuchPackageOrInterrupted::NoSuchPackage(e) => e.into(),
            NoSuchPackageOrInterrupted::Interrupted => GetBuildFileError::Interrupted,
        }
    }
}

impl From<NoSuchPackageOrInterrupted> for NoSuchThingOrInterrupted {
    fn from(e: NoSuchPackageOrInterrupted) -> Self {
        match e {
            NoSuchPackageOrInterrupted::NoSuchPackage(e) => e.into(),
            NoSuchPackageOrInterrupted::Interrupted => NoSuchThingOrInterrupted::Interrupted,
        }
    }
}

/// API for retrieving targets.
// Java: com/google/devtools/build/lib/pkgcache/TargetProvider.java:29 TargetProvider
pub trait TargetProvider: Send + Sync {
    /// Returns the Target identified by `label`, loading, parsing and evaluating the package if
    /// it is not already loaded.
    // Java: com/google/devtools/build/lib/pkgcache/TargetProvider.java:38 TargetProvider.getTarget
    fn get_target(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        label: &Label,
    ) -> Result<Target, NoSuchThingOrInterrupted>;

    /// Returns the BUILD file target of the package which contains the given target.
    // Java: com/google/devtools/build/lib/pkgcache/TargetProvider.java:44 TargetProvider.getBuildFile
    // PORT: the (event handler, package) overload is `SkyframePackageManager::get_build_file_of_package`
    // (Java declares it on PackageProvider, whose Rust trait is blaze_query's).
    fn get_build_file(&self, target: &Target) -> Result<Arc<InputFile>, Interrupted>;

    /// Returns all targets in the package which contains the given target.
    // Java: com/google/devtools/build/lib/pkgcache/TargetProvider.java:53 TargetProvider.getSiblingTargetsInPackage
    fn get_sibling_targets_in_package(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        target: &Target,
    ) -> Result<Vec<Target>, NoSuchPackageOrInterrupted>;
}

/// Finds BUILD files (Java `CachingPackageLocator`, with `SkyframePackageManager`'s
/// `getBaseNameForLoadedPackage`).
// Java: com/google/devtools/build/lib/packages/CachingPackageLocator.java:25 CachingPackageLocator
pub trait CachingPackageLocator: Send + Sync {
    /// Returns path of BUILD file for specified package iff the specified package exists, `None`
    /// otherwise.
    // Java: com/google/devtools/build/lib/packages/CachingPackageLocator.java:36 CachingPackageLocator.getBuildFileForPackage
    fn get_build_file_for_package(&self, package_name: &PackageIdentifier) -> Option<Path>;

    /// The base name of the BUILD file of an already visited, existing package.
    // Java: com/google/devtools/build/lib/packages/CachingPackageLocator.java:44 CachingPackageLocator.getBaseNameForLoadedPackage
    fn get_base_name_for_loaded_package(&self, package_name: &PackageIdentifier) -> String;
}

/// The error of [`SkyframePackageManager::get_main_repo_mapping`].
// Java: com/google/devtools/build/lib/skyframe/RepositoryMappingValue.java:153 RepositoryMappingValue.RepositoryMappingResolutionException
#[derive(Debug, Clone, thiserror::Error)]
#[error("Error computing the main repository mapping: {}", detailed_exit_code.message)]
pub struct RepositoryMappingResolutionException {
    pub detailed_exit_code: DetailedExitCode,
}

/// The error of the main repo mapping computation, or an interruption.
#[derive(Debug, Clone, thiserror::Error)]
pub enum RepositoryMappingResolutionOrInterrupted {
    #[error("{0}")]
    Resolution(#[from] RepositoryMappingResolutionException),
    #[error("interrupted")]
    Interrupted,
}

impl From<Interrupted> for RepositoryMappingResolutionOrInterrupted {
    fn from(_: Interrupted) -> Self {
        RepositoryMappingResolutionOrInterrupted::Interrupted
    }
}

/// Loads packages through the evaluator (Java `SkyframePackageManager` over
/// `SkyframeExecutor.SkyframePackageLoader`).
// Java: com/google/devtools/build/lib/skyframe/SkyframePackageManager.java:42 SkyframePackageManager
// PORT: skipped (rust-idiom): the statistic is counted by the build view (skyframe_build_view.rs `packages_successfully_loaded`): SkyframePackageManager.getAndClearStatistics
// PORT: skipped (rust-idiom): `dump --packages` is in commands/dump.rs (SequencedSkyframeExecutor.dumpPackages): SkyframePackageManager.dump
// PORT: skipped (rust-idiom): the query and aquery/cquery commands take the package path from the locator (`SkyframePackageLocator`): SkyframePackageManager.getPackagePath
pub struct SkyframePackageManager {
    evaluator: Arc<Evaluator>,
    locator: SkyframePackageLocator,
    /// Java `valueLookupLock`: "Used to lock evaluator on legacy calls to get existing values".
    /// Java holds it (a reentrant monitor) in five places only: `getPackage`, `getBuildFile`
    /// (here), `evaluateSkyKeys`, `getGeneratingAction` and `evaluateSkyKeyForExecutionSetup`
    /// (through [`Self::value_lookup_lock`]); `evaluate` itself does not take it.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:424 SkyframeExecutor.valueLookupLock
    value_lookup_lock: parking_lot::ReentrantMutex<()>,
    /// Java `SkyframeExecutor.cyclesReporter`, which the package loader, the main repository
    /// mapping and the target pattern evaluator share with the executor. The reporters live in
    /// `blaze_sky_top` and hold this package manager, so the executor sets a weak handle here.
    cycles_reporter: std::sync::OnceLock<std::sync::Weak<dyn CyclesReporterHandle>>,
}

/// The executor's `CyclesReporter` as the package manager reaches it (Java
/// `CyclesReporter.reportCycles`).
pub trait CyclesReporterHandle: Send + Sync {
    // Java: com/google/devtools/build/skyframe/CyclesReporter.java:75 CyclesReporter.reportCycles
    fn report_cycles(
        &self,
        cycles: &[blaze_skyframe::CycleInfo],
        top_level_key: &SkyKey,
        event_handler: &Arc<dyn ExtendedEventHandler>,
    );
}

impl SkyframePackageManager {
    pub fn new(evaluator: Arc<Evaluator>, locator: SkyframePackageLocator) -> Self {
        SkyframePackageManager {
            evaluator,
            locator,
            value_lookup_lock: parking_lot::ReentrantMutex::new(()),
            cycles_reporter: std::sync::OnceLock::new(),
        }
    }

    /// Sets the executor's cycles reporter (once).
    pub fn set_cycles_reporter(&self, cycles_reporter: std::sync::Weak<dyn CyclesReporterHandle>) {
        let _ = self.cycles_reporter.set(cycles_reporter);
    }

    /// Java `cyclesReporter.reportCycles(cycles, topLevelKey, eventHandler)`.
    /// PORT: a package manager made without an executor (unit tests of this crate) has no
    /// reporter, and reports nothing.
    fn report_cycles(
        &self,
        cycles: &[blaze_skyframe::CycleInfo],
        top_level_key: &SkyKey,
        event_handler: &Arc<dyn ExtendedEventHandler>,
    ) {
        if let Some(reporter) = self.cycles_reporter.get().and_then(|r| r.upgrade()) {
            reporter.report_cycles(cycles, top_level_key, event_handler);
        }
    }

    pub fn get_evaluator(&self) -> &Arc<Evaluator> {
        &self.evaluator
    }

    /// Evaluates `keys` (Java `SkyframeExecutor.evaluate(roots, keepGoing, numThreads,
    /// eventHandler)`).
    pub fn evaluate(
        &self,
        keys: &[SkyKey],
        keep_going: bool,
        num_threads: usize,
        event_handler: Arc<dyn ExtendedEventHandler>,
    ) -> Result<EvaluationResult, Interrupted> {
        // Java's evaluate does not take valueLookupLock; the legacy entry points do.
        let ctx = EvaluationContext {
            keep_going,
            parallelism: num_threads,
            event_handler,
            ..EvaluationContext::default()
        };
        self.evaluator.evaluate(keys, &ctx)
    }

    /// `synchronized (valueLookupLock)`: the lock of the legacy evaluation entry points (see the
    /// field). Reentrant, as Java's monitor.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:424 SkyframeExecutor.valueLookupLock
    pub fn value_lookup_lock(&self) -> parking_lot::ReentrantMutexGuard<'_, ()> {
        self.value_lookup_lock.lock()
    }

    /// Returns the package (possibly in error), loading it in keep-going mode.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2836 SkyframeExecutor.SkyframePackageLoader.getPackage
    pub fn get_package(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        pkg_name: &PackageIdentifier,
    ) -> Result<Arc<Package>, NoSuchPackageOrInterrupted> {
        let key = PackageKey::key(pkg_name.clone());
        let result = {
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2840 SkyframeExecutor.SkyframePackageLoader.getPackage
            let _lock = self.value_lookup_lock.lock();
            // Loading a single package shouldn't be too bad to do in keep_going mode even if the
            // build overall is in nokeep_going mode: the worst that happens is we parse some
            // unnecessary .bzl files.
            self.evaluate(
                &[SkyKey::new(key.clone())],
                /* keep_going= */ true,
                default_thread_count(),
                event_handler.clone(),
            )?
        };
        if let Some(error) = result.get_error(&SkyKey::new(key.clone())) {
            self.check_cycles(&event_handler, &SkyKey::new(key.clone()), pkg_name, error)?;
            let e = error
                .get_exception()
                .unwrap_or_else(|| panic!("{} {:?}", pkg_name, error));
            // PackageFunction should be catching, swallowing, and rethrowing all transitive
            // errors as NoSuchPackageExceptions or constructing packages with errors, since
            // we're in keep_going mode.
            if let Some(e) = e.downcast_ref::<NoSuchPackageException>() {
                return Err(e.clone().into());
            }
            panic!(
                "IllegalStateException: Unexpected Exception type from PackageValue for '{}'' \
                 with error: {:?}",
                pkg_name, error
            );
        }
        let value: Arc<PackageValue> = result.get(&key).expect("PACKAGE value without error");
        Ok(value.get_package().clone())
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2929 SkyframeExecutor.SkyframePackageLoader.checkCycles
    fn check_cycles(
        &self,
        event_handler: &Arc<dyn ExtendedEventHandler>,
        top_level_key: &SkyKey,
        pkg_name: &PackageIdentifier,
        error: &blaze_skyframe::ErrorInfo,
    ) -> Result<(), NoSuchPackageException> {
        if !error.get_cycle_info().is_empty() {
            self.report_cycles(error.get_cycle_info(), top_level_key, event_handler);
            // This can only happen if a package is freshly loaded outside of the target parsing
            // or loading phase
            return Err(
                NoSuchPackageException::build_file_contains_errors_with_message(
                    pkg_name.clone(),
                    format!("Cycle encountered while loading package {}", pkg_name),
                    None,
                ),
            );
        }
        Ok(())
    }

    /// Returns the BUILD file target of the package: from its BUILD file piece when the
    /// package's macros are expanded lazily, else from the monolithic package (loaded in
    /// keep-going mode).
    // Java: com/google/devtools/build/lib/skyframe/SkyframePackageManager.java:68 SkyframePackageManager.getBuildFile
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2878 SkyframeExecutor.SkyframePackageLoader.getBuildFile
    pub fn get_build_file_of_package(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        pkg_name: &PackageIdentifier,
    ) -> Result<Arc<InputFile>, GetBuildFileError> {
        let package_piece_identifier = PackagePieceIdentifierForBuildFile::new(pkg_name.clone());
        let piece_key = PackagePieceForBuildFileKey(package_piece_identifier.clone());
        let mut result_for_build_file = None;
        {
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2883 SkyframeExecutor.SkyframePackageLoader.getBuildFile
            let _lock = self.value_lookup_lock.lock();
            if self
                .get_lazy_macro_expansion_packages(&event_handler)?
                .contains(pkg_name)
            {
                result_for_build_file = Some(self.evaluate(
                    &[SkyKey::new(piece_key.clone())],
                    /* keep_going= */ true,
                    default_thread_count(),
                    event_handler.clone(),
                )?);
            }
        }
        let Some(result_for_build_file) = result_for_build_file else {
            // Need monolithic package.
            return Ok(self
                .get_package(event_handler, pkg_name)?
                .get_build_file()
                .clone());
        };
        if let Some(error) = result_for_build_file.get_error(&SkyKey::new(piece_key.clone())) {
            self.check_cycles(
                &event_handler,
                &SkyKey::new(piece_key.clone()),
                pkg_name,
                error,
            )?;
            let e = error
                .get_exception()
                .unwrap_or_else(|| panic!("{} {:?}", pkg_name, error));
            // Given a PackagePieceIdentifier.ForBuildFile, PackageFunction should be catching,
            // swallowing, and rethrowing all transitive errors as either NoSuchPackageExceptions
            // or NoSuchPackagePieceExceptions, or constructing packages with errors, since we're
            // in keep_going mode.
            if let Some(e) = e.downcast_ref::<NoSuchPackageException>() {
                return Err(e.clone().into());
            }
            if let Some(e) = e.downcast_ref::<NoSuchPackagePieceException>() {
                return Err(e.clone().into());
            }
            panic!(
                "IllegalStateException: Unexpected Exception type from \
                 PackagePieceValue.ForBuildFile for '{:?}'' with error: {:?}",
                package_piece_identifier, error
            );
        }
        let value = result_for_build_file
            .get(&piece_key)
            .expect("PACKAGE value of a BUILD file piece without error");
        Ok(value
            .for_build_file
            .get_build_file()
            .expect("a BUILD file piece has a BUILD file")
            .clone())
    }

    /// `--experimental_lazy_macro_expansion_packages`, read through the evaluator. The caller
    /// holds `value_lookup_lock`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2917 SkyframeExecutor.SkyframePackageLoader.getLazyMacroExpansionPackages
    fn get_lazy_macro_expansion_packages(
        &self,
        event_handler: &Arc<dyn ExtendedEventHandler>,
    ) -> Result<Arc<LazyMacroExpansionPackages>, Interrupted> {
        let key = LAZY_MACRO_EXPANSION_PACKAGES.get_key();
        let lazy_macro_expansion_packages_result = self.evaluate(
            &[SkyKey::new(key)],
            /* keep_going= */ true,
            default_thread_count(),
            event_handler.clone(),
        )?;
        let value = lazy_macro_expansion_packages_result
            .get(&key)
            .expect("LAZY_MACRO_EXPANSION_PACKAGES is injected");
        Ok(LAZY_MACRO_EXPANSION_PACKAGES.downcast(&value))
    }

    /// Returns true if the specified package exists (its BUILD file is found and the package is
    /// not deleted).
    // Java: com/google/devtools/build/lib/skyframe/SkyframePackageManager.java:90 SkyframePackageManager.isPackage
    // PORT: Java's InconsistentFilesystemException is never thrown on this path
    // (getBuildFileForPackage declares no exception).
    pub fn is_package(
        &self,
        _event_handler: &Arc<dyn ExtendedEventHandler>,
        package_name: &PackageIdentifier,
    ) -> bool {
        self.get_build_file_for_package(package_name).is_some()
    }

    /// Java `SkyframeExecutor.getMainRepoMapping(keepGoing, loadingPhaseThreads, eventHandler)`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3420 SkyframeExecutor.getMainRepoMapping
    pub fn get_main_repo_mapping(
        &self,
        keep_going: bool,
        loading_phase_threads: usize,
        event_handler: Arc<dyn ExtendedEventHandler>,
    ) -> Result<RepositoryMapping, RepositoryMappingResolutionOrInterrupted> {
        let main_repo_mapping_key = RepositoryMappingKey::key(MAIN.clone());
        let eval_result = self.evaluate(
            &[SkyKey::new(main_repo_mapping_key.clone())],
            keep_going,
            loading_phase_threads,
            event_handler.clone(),
        )?;
        if eval_result.has_error() {
            let error_info = eval_result
                .get_error(&SkyKey::new(main_repo_mapping_key.clone()))
                .or_else(|| eval_result.get_first_error())
                .expect("an error");
            let Some(e) = error_info.get_exception() else {
                self.report_cycles(
                    error_info.get_cycle_info(),
                    &SkyKey::new(main_repo_mapping_key.clone()),
                    &event_handler,
                );
                return Err(RepositoryMappingResolutionException {
                    detailed_exit_code: DetailedExitCode {
                        message: "cycles detected during computation of main repo mapping"
                            .to_owned(),
                        code: FailureCode::Other(
                            "ExternalRepository.REPOSITORY_MAPPING_RESOLUTION_FAILED".to_owned(),
                        ),
                    },
                }
                .into());
            };
            // Java: e instanceof DetailedException.
            if let Some(e) = e.downcast_ref::<NoSuchPackageException>() {
                return Err(RepositoryMappingResolutionException {
                    detailed_exit_code: e.get_detailed_exit_code(),
                }
                .into());
            }
            if let Some(e) = e.downcast_ref::<BzlLoadFailedException>() {
                return Err(RepositoryMappingResolutionException {
                    detailed_exit_code: e.get_detailed_exit_code().clone(),
                }
                .into());
            }
            // Java: ExternalDepsException is a DetailedException (getDetailedExitCode: its
            // message and ExternalDeps code).
            // Java: com/google/devtools/build/lib/bazel/bzlmod/ExternalDepsException.java:78 ExternalDepsException.getDetailedExitCode
            if let Some(e) = e.downcast_ref::<blaze_bzlmod_model::ExternalDepsException>() {
                let code = blaze_protos::failure_details::external_deps::Code::try_from(
                    e.get_code().number(),
                )
                .expect("an ExternalDeps.Code");
                return Err(RepositoryMappingResolutionException {
                    detailed_exit_code: DetailedExitCode {
                        message: e.get_message().to_owned(),
                        code: FailureCode::Other(format!("ExternalDeps.{}", code.as_str_name())),
                    },
                }
                .into());
            }
            // Java: FailureDetails.ExternalRepository.getDefaultInstance().
            return Err(RepositoryMappingResolutionException {
                detailed_exit_code: DetailedExitCode {
                    message: format!("error during computation of main repo mapping: {}", e),
                    code: FailureCode::Other(
                        "ExternalRepository.EXTERNAL_REPOSITORY_UNKNOWN".to_owned(),
                    ),
                },
            }
            .into());
        }
        let value = eval_result
            .get(&main_repo_mapping_key)
            .expect("REPOSITORY_MAPPING value");
        Ok(value
            .repository_mapping()
            .cloned()
            .expect("the main repository has a mapping"))
    }
}

impl TargetProvider for SkyframePackageManager {
    // Java: com/google/devtools/build/lib/skyframe/SkyframePackageManager.java:75 SkyframePackageManager.getTarget
    fn get_target(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        label: &Label,
    ) -> Result<Target, NoSuchThingOrInterrupted> {
        // TODO(https://github.com/bazelbuild/bazel/issues/23852): don't expand the full package
        // if lazy macro expansion is enabled.
        let pkg = self.get_package(event_handler, label.get_package_identifier())?;
        match pkg.get_target(label.get_name()) {
            Ok(t) => Ok(t.clone()),
            Err(e) => Err(NoSuchThingOrInterrupted::NoSuchThing(
                NoSuchThingException::Target(e),
            )),
        }
    }

    // Java: com/google/devtools/build/lib/pkgcache/PackageProvider.java:108 PackageProvider.getBuildFile
    fn get_build_file(&self, target: &Target) -> Result<Arc<InputFile>, Interrupted> {
        match target.get_packageoid() {
            // Monolithic package.
            Packageoid::Package(pkg) => Ok(pkg.get_build_file().clone()),
            // Lazy macro expansion, target is top-level.
            Packageoid::PackagePiece(piece)
                if matches!(
                    piece.get_identifier(),
                    PackagePieceIdentifier::ForBuildFile(_)
                ) =>
            {
                Ok(piece
                    .get_build_file()
                    .expect("a BUILD file piece has a BUILD file")
                    .clone())
            }
            // Lazy macro expansion, target is in a PackagePiece.ForMacro, we need to retrieve
            // the BUILD file from the (already loaded) PackagePiece.ForBuildFile.
            Packageoid::PackagePiece(_) => {
                let local_event_handler = Arc::new(blaze_events::StoredEventHandler::new());
                let build_file = match self.get_build_file_of_package(
                    local_event_handler.clone(),
                    &target.get_package_metadata().package_identifier,
                ) {
                    Ok(build_file) => build_file,
                    Err(GetBuildFileError::Interrupted) => return Err(Interrupted),
                    // If a PackagePiece.ForMacro exists, its corresponding
                    // PackagePiece.ForBuildFile must also exist (and already be loaded).
                    Err(e) => panic!(
                        "IllegalStateException: Bug in package loading machinery: failed to \
                         load package piece for BUILD file of already-loaded target {}: {}",
                        target, e
                    ),
                };
                // If PackagePiece.ForMacro was loaded, its corresponding
                // PackagePiece.ForBuildFile could not be in error.
                assert!(
                    !local_event_handler.has_errors(),
                    "IllegalStateException: Bug in package loading machinery: unexpected error \
                     while retrieving package piece for BUILD file of already-loaded target {}: \
                     {:?}",
                    target,
                    local_event_handler.get_events()
                );
                Ok(build_file)
            }
        }
    }

    // Java: com/google/devtools/build/lib/pkgcache/PackageProvider.java:147 PackageProvider.getSiblingTargetsInPackage
    fn get_sibling_targets_in_package(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        target: &Target,
    ) -> Result<Vec<Target>, NoSuchPackageOrInterrupted> {
        let pkg = self.get_package(event_handler, target.get_label().get_package_identifier())?;
        Ok(pkg.get_targets().values().cloned().collect())
    }
}

impl CachingPackageLocator for SkyframePackageManager {
    // Java: com/google/devtools/build/lib/skyframe/SkyframePackageManager.java:103 SkyframePackageManager.getBuildFileForPackage
    fn get_build_file_for_package(&self, package_name: &PackageIdentifier) -> Option<Path> {
        self.locator.get_build_file_for_package(package_name)
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframePackageManager.java:116 SkyframePackageManager.getBaseNameForLoadedPackage
    fn get_base_name_for_loaded_package(&self, package_name: &PackageIdentifier) -> String {
        let pkg_lookup_value = self
            .evaluator
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2949 SkyframeExecutor.SkyframePackageLoader.getPackageLookupValue
            .get_existing_value(&SkyKey::new(PackageLookupKey::key(package_name.clone())))
            .unwrap_or_else(|| {
                panic!("Package should already have been visited: {}", package_name)
            });
        let pkg_lookup_value = pkg_lookup_value
            .downcast::<crate::package_lookup::PackageLookupValue>()
            .unwrap_or_else(|_| panic!("PACKAGE_LOOKUP value of {}", package_name));
        assert!(
            pkg_lookup_value.package_exists(),
            "Package must exist: {} {:?}",
            package_name,
            pkg_lookup_value
        );
        pkg_lookup_value
            .get_build_file_name()
            .get_filename_fragment()
            .get_base_name()
            .to_owned()
    }
}

/// What [`SkyframePackageManager::preload_target_patterns`] throws.
#[derive(Debug, Clone, thiserror::Error)]
pub enum PreloadTargetPatternsError {
    #[error("{}", .0.get_message())]
    TargetParsing(TargetParsingException),
    #[error("interrupted")]
    Interrupted,
}

impl From<Interrupted> for PreloadTargetPatternsError {
    fn from(_: Interrupted) -> Self {
        PreloadTargetPatternsError::Interrupted
    }
}

/// A pattern and the key that resolves it (Java `SkyframeTargetPatternEvaluator.PatternLookup`):
/// simple patterns (a single target, or the targets of one package) are resolved from their
/// PACKAGE value, the others by TARGET_PATTERN.
// Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:239 SkyframeTargetPatternEvaluator.PatternLookup
enum PatternLookup {
    Simple {
        pattern: String,
        key: PackageKey,
        target_pattern: TargetPattern,
    },
    Normal {
        pattern: String,
        key: TargetPatternKey,
    },
}

impl PatternLookup {
    fn pattern(&self) -> &str {
        match self {
            PatternLookup::Simple { pattern, .. } | PatternLookup::Normal { pattern, .. } => {
                pattern
            }
        }
    }

    fn sky_key(&self) -> SkyKey {
        match self {
            PatternLookup::Simple { key, .. } => SkyKey::new(key.clone()),
            PatternLookup::Normal { key, .. } => SkyKey::new(key.clone()),
        }
    }
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:234 SkyframeTargetPatternEvaluator.createPatternParsingError
fn create_pattern_parsing_error(e: &TargetParsingException, pattern: &str) -> Event {
    // .withProperty(DetailedExitCode.class, e.getDetailedExitCode()): the query engine's port of
    // DetailedExitCode, the property type the error-sensing handlers of query read.
    let detailed_exit_code = blaze_query_engine::DetailedExitCode::of(
        e.get_detailed_exit_code()
            .get_failure_detail()
            .expect("TargetParsingException.getDetailedExitCode() has a failure detail")
            .clone(),
    );
    Event::error(format!("Skipping '{}': {}", pattern, e.get_message()))
        .with_property(Some(detailed_exit_code))
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:209 SkyframeTargetPatternEvaluator.isSimple
fn is_simple(target_pattern: &TargetPattern) -> bool {
    match target_pattern.get_type() {
        TargetPatternType::SingleTarget | TargetPatternType::TargetsInPackage => true,
        // Both of these require multiple package lookups. PATH_AS_TARGET needs to find the
        // enclosing package, and TARGETS_BELOW_DIRECTORY recursively looks for all packages
        // under a specified directory.
        TargetPatternType::PathAsTarget | TargetPatternType::TargetsBelowDirectory => false,
    }
}

/// `key_is_null_or_package`: Java's `key == null || key instanceof PackageIdentifier` (the key is
/// null for a catastrophe). `debugging` is the object the bug report names (the key, or the
/// evaluation result of a catastrophe).
// Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:166 SkyframeTargetPatternEvaluator.wrapException
pub(crate) fn wrap_exception(
    exception: &blaze_skyframe::SkyError,
    key_is_null_or_package: bool,
    debugging: &dyn std::fmt::Debug,
) -> TargetParsingException {
    if key_is_null_or_package && let Some(e) = exception.downcast_ref::<NoSuchPackageException>() {
        // A "simple" target pattern (like "//pkg:t") doesn't have a TargetPatternKey, just a
        // Package key, so it results in NoSuchPackageException that we transform here.
        return crate::target_pattern_function::target_parsing_exception_of(
            e.get_message(),
            &e.get_detailed_exit_code(),
        );
    }
    if let Some(detailed_exception) = detailed_io_exception_of(exception) {
        return TargetParsingException::with_detailed_exit_code(
            detailed_exception.get_message(),
            detailed_exception.get_detailed_exit_code(),
        );
    }
    // `debugging` is a SkyKey (PackageKey, TargetPatternKey) or the EvaluationResult; their
    // `Debug` forms are the ported `toString`: PackageIdentifier.java:267 (PackageKey),
    // TargetPatternValue.java:249 (TargetPatternKey), EvaluationResult.java:142.
    blaze_util::bug_report::send_non_fatal_bug_report(&format!(
        "java.lang.IllegalStateException: Unexpected exception: {debugging:?}"
    ));
    let message = format!(
        "Target parsing failed due to unexpected exception: {}",
        exception
    );
    match detailed_exit_code_of(&**exception) {
        Some(detailed_exit_code) => {
            TargetParsingException::with_detailed_exit_code(message, detailed_exit_code)
        }
        None => TargetParsingException::new(message, TargetPatternsCode::CannotPreloadTarget),
    }
}

/// `exception instanceof DetailedIOException`: a file system's `DetailedIOException`, as this
/// crate's `IOException` carries it or on its own.
fn detailed_io_exception_of(
    exception: &blaze_skyframe::SkyError,
) -> Option<&blaze_vfs::DetailedIOException> {
    if let Some(e) = exception.downcast_ref::<crate::io::IOException>() {
        return e.as_detailed();
    }
    exception.downcast_ref::<blaze_vfs::DetailedIOException>()
}

/// `DetailedException.getDetailedExitCode(exception)`: the exit code of an exception that has
/// one, else `None`.
///
/// PORT: `DetailedException` is a Java interface; the classes recognised are those that an error
/// of a TARGET_PATTERN or PACKAGE key, or one bubbled up from the loading functions below them,
/// can be: `TargetParsingException`, the `NoSuchThingException`s (`NoSuchPackageException`,
/// `NoSuchTargetException`), `BzlLoadFailedException` (a `SaneAnalysisException`),
/// `ProcessPackageDirectoryException` and `ExternalDepsException` (repository mapping). The other
/// implementing classes are execution, analysis and configuration exceptions, which no loading
/// key throws.
// Java: com/google/devtools/build/lib/skyframe/DetailedException.java:24 DetailedException.getDetailedExitCode
pub fn detailed_exit_code_of(
    exception: &(dyn std::error::Error + 'static),
) -> Option<blaze_util::DetailedExitCode> {
    if let Some(e) = exception.downcast_ref::<TargetParsingException>() {
        return Some(e.get_detailed_exit_code());
    }
    if let Some(e) = exception.downcast_ref::<NoSuchPackageException>() {
        return Some(e.get_detailed_exit_code().to_util());
    }
    if let Some(e) = exception.downcast_ref::<blaze_packages::exceptions::NoSuchTargetException>() {
        return Some(e.get_detailed_exit_code().to_util());
    }
    if let Some(e) = exception.downcast_ref::<BzlLoadFailedException>() {
        return Some(e.get_detailed_exit_code().to_util());
    }
    if let Some(e) =
        exception.downcast_ref::<crate::recursive_pkg::ProcessPackageDirectoryException>()
    {
        return Some(e.get_detailed_exit_code().to_util());
    }
    if let Some(e) = exception.downcast_ref::<blaze_bzlmod_model::ExternalDepsException>() {
        // Java: com/google/devtools/build/lib/bazel/bzlmod/ExternalDepsException.java:34 ExternalDepsException.<init>
        use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
        return Some(blaze_util::DetailedExitCode::of(FailureDetail {
            message: e.get_message().to_owned(),
            category: Some(Category::ExternalDeps(failure_details::ExternalDeps {
                code: e.get_code().number(),
            })),
        }));
    }
    None
}

impl SkyframePackageManager {
    /// Attempts to parse and load the given patterns; the returned map contains the results for
    /// each pattern successfully parsed (Java `SkyframeTargetPatternEvaluator`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:62 SkyframeTargetPatternEvaluator.preloadTargetPatterns
    pub fn preload_target_patterns(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        main_repo_target_parser: &TargetPatternParser,
        patterns: &[String],
        keep_going: bool,
    ) -> Result<IndexMap<String, Vec<Target>>, PreloadTargetPatternsError> {
        let mut result_builder: IndexMap<String, Vec<Target>> = IndexMap::new();
        let mut pattern_lookups: Vec<PatternLookup> = Vec::new();
        let mut all_keys: Vec<SkyKey> = Vec::new();
        for pattern in patterns {
            assert!(!pattern.starts_with('-'));
            // Java createPatternLookup.
            match SignedTargetPattern::parse(pattern, main_repo_target_parser) {
                Ok(signed) => {
                    let key = TargetPatternKey::key(signed, FilteringPolicy::NoFilter);
                    let lookup = if is_simple(key.get_parsed_pattern()) {
                        PatternLookup::Simple {
                            pattern: pattern.clone(),
                            key: PackageKey::key(key.get_parsed_pattern().get_directory().clone()),
                            target_pattern: key.get_parsed_pattern().clone(),
                        }
                    } else {
                        PatternLookup::Normal {
                            pattern: pattern.clone(),
                            key,
                        }
                    };
                    all_keys.push(lookup.sky_key());
                    pattern_lookups.push(lookup);
                }
                Err(e) => {
                    // The pattern did not parse, so no SkyKey exists for it: the parsing-failed
                    // event is posted here (TargetPatternFunction posts it for the others).
                    // Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:209 SkyframeTargetPatternEvaluator.createPatternLookup
                    event_handler.post(Arc::new(
                        crate::pattern_expanding_error::ParsingFailedEvent::new(
                            pattern.clone(),
                            e.get_message(),
                        ),
                    ));
                    if !keep_going {
                        return Err(PreloadTargetPatternsError::TargetParsing(e));
                    }
                    event_handler.handle(&create_pattern_parsing_error(&e, pattern));
                    result_builder.insert(pattern.clone(), Vec::new());
                }
            }
        }

        let result = self.evaluate(
            &all_keys,
            keep_going,
            default_thread_count(),
            event_handler.clone(),
        )?;
        if let Some(catastrophe) = result.get_catastrophe() {
            if let Some(e) = catastrophe.downcast_ref::<TargetParsingException>() {
                return Err(PreloadTargetPatternsError::TargetParsing(e.clone()));
            }
            // Java passes a null key (and the result as the bug report's object).
            return Err(PreloadTargetPatternsError::TargetParsing(wrap_exception(
                catastrophe,
                true,
                &result,
            )));
        }
        for pattern_lookup in &pattern_lookups {
            let key = pattern_lookup.sky_key();
            if let Some(result_value) = result.get_dyn(&key) {
                let processed = match pattern_lookup {
                    PatternLookup::Simple { target_pattern, .. } => {
                        let pkg = result_value
                            .clone()
                            .downcast::<PackageValue>()
                            .unwrap_or_else(|_| panic!("PACKAGE value"))
                            .get_package()
                            .clone();
                        Self::process_simple_lookup(&*event_handler, target_pattern, pkg)
                    }
                    PatternLookup::Normal { .. } => {
                        let value = result_value
                            .clone()
                            .downcast::<TargetPatternValue>()
                            .unwrap_or_else(|_| panic!("TARGET_PATTERN value"));
                        Ok(self.process_normal_lookup(&value))
                    }
                };
                match processed {
                    Ok(targets) => {
                        result_builder.insert(pattern_lookup.pattern().to_owned(), targets);
                    }
                    Err(e) => {
                        if !keep_going {
                            return Err(PreloadTargetPatternsError::TargetParsing(e));
                        }
                        event_handler
                            .handle(&create_pattern_parsing_error(&e, pattern_lookup.pattern()));
                        // Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:112 SkyframeTargetPatternEvaluator.preloadTargetPatterns
                        event_handler.post(Arc::new(
                            crate::pattern_expanding_error::PatternExpandingError::skipped(
                                pattern_lookup.pattern(),
                                e.get_message(),
                            ),
                        ));
                        result_builder.insert(pattern_lookup.pattern().to_owned(), Vec::new());
                    }
                }
            } else {
                let raw_pattern = pattern_lookup.pattern();
                let Some(error) = result.get_error(&key) else {
                    // Java: BugReport for a keep-going build without an error for the key.
                    continue;
                };
                // The posted message is the original exception's (`exception.getMessage()`), not
                // the wrapping TargetParsingException's.
                let (error_message, target_parsing_exception) = match error.get_exception() {
                    // This exception could be a TargetParsingException for a target pattern, a
                    // NoSuchPackageException for a label (or package wildcard), or potentially a
                    // lower-level exception if there is a bug in error handling.
                    Some(exception) => match exception.downcast_ref::<TargetParsingException>() {
                        Some(tpe) => (tpe.get_message().to_owned(), tpe.clone()),
                        None => (
                            match exception.downcast_ref::<NoSuchPackageException>() {
                                Some(e) => e.get_message().to_owned(),
                                None => exception.to_string(),
                            },
                            wrap_exception(
                                exception,
                                matches!(pattern_lookup, PatternLookup::Simple { .. }),
                                &key,
                            ),
                        ),
                    },
                    None => {
                        assert!(
                            !error.get_cycle_info().is_empty(),
                            "No exception or cycle {:?} {:?}",
                            key,
                            error
                        );
                        let error_message = "cycles detected during target parsing";
                        let target_parsing_exception =
                            TargetParsingException::new(error_message, TargetPatternsCode::Cycle);
                        self.report_cycles(error.get_cycle_info(), &key, &event_handler);
                        (error_message.to_owned(), target_parsing_exception)
                    }
                };
                if keep_going {
                    event_handler.handle(&create_pattern_parsing_error(
                        &target_parsing_exception,
                        raw_pattern,
                    ));
                    // Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:155 SkyframeTargetPatternEvaluator.preloadTargetPatterns
                    event_handler.post(Arc::new(
                        crate::pattern_expanding_error::PatternExpandingError::skipped(
                            raw_pattern,
                            error_message,
                        ),
                    ));
                } else {
                    // Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:157 SkyframeTargetPatternEvaluator.preloadTargetPatterns
                    event_handler.post(Arc::new(
                        crate::pattern_expanding_error::PatternExpandingError::failed(
                            vec![pattern_lookup.pattern().to_owned()],
                            error_message,
                        ),
                    ));
                    return Err(PreloadTargetPatternsError::TargetParsing(
                        target_parsing_exception,
                    ));
                }
                result_builder.insert(pattern_lookup.pattern().to_owned(), Vec::new());
            }
        }
        Ok(result_builder)
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:281 SkyframeTargetPatternEvaluator.SimpleLookup.process
    fn process_simple_lookup(
        event_handler: &dyn ExtendedEventHandler,
        target_pattern: &TargetPattern,
        pkg: Arc<Package>,
    ) -> Result<Vec<Target>, TargetParsingException> {
        let mut packages = HashMap::new();
        packages.insert(pkg.get_package_identifier().clone(), pkg);
        let provider = PackageBackedRecursivePackageProvider::new(packages);
        let resolver = RecursivePackageProviderBackedTargetPatternResolver::new(
            &provider,
            event_handler,
            FilteringPolicy::NoFilter,
        );
        let mut result: Vec<Target> = Vec::new();
        match crate::target_pattern_eval::eval(
            target_pattern,
            &resolver,
            &|| Ok(IgnoredSubdirectories::empty()),
            &[],
            &mut |partial_result| result = partial_result,
        ) {
            Ok(()) => Ok(result),
            Err(TargetPatternEvalError::TargetParsing(e)) => Err(e),
            Err(e) => panic!(
                "IllegalStateException: PackageBackedRecursivePackageProvider doesn't throw for \
                 {}: {:?}",
                target_pattern, e
            ),
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeTargetPatternEvaluator.java:262 SkyframeTargetPatternEvaluator.NormalLookup.process
    // PORT: the builder's steps are inlined: labels deduplicated in order, each package looked up
    // once in the graph, each label made a target.
    // Java: com/google/devtools/build/lib/skyframe/TargetPatternsResultBuilder.java:50 TargetPatternsResultBuilder.transformLabelsIntoTargets
    // Java: com/google/devtools/build/lib/skyframe/TargetPatternsResultBuilder.java:60 TargetPatternsResultBuilder.precomputePackages
    // Java: com/google/devtools/build/lib/skyframe/TargetPatternsResultBuilder.java:68 TargetPatternsResultBuilder.getExistingTarget
    // Java: com/google/devtools/build/lib/skyframe/TargetPatternsResultBuilder.java:80 TargetPatternsResultBuilder.getPackagesIdentifiers
    // Java: com/google/devtools/build/lib/skyframe/TargetPatternsResultBuilder.java:88 TargetPatternsResultBuilder.findPackageInGraph
    // Java: com/google/devtools/build/lib/skyframe/TargetPatternsResultBuilder.java:96 TargetPatternsResultBuilder.addLabelsOfPositivePattern
    // Java: com/google/devtools/build/lib/skyframe/TargetPatternsResultBuilder.java:40 TargetPatternsResultBuilder.build
    fn process_normal_lookup(&self, value: &TargetPatternValue) -> Vec<Target> {
        let mut packages: HashMap<PackageIdentifier, Arc<Package>> = HashMap::new();
        let mut targets: IndexSet<Label> = IndexSet::new();
        let mut result = Vec::new();
        for label in value.get_targets() {
            if !targets.insert(label.clone()) {
                continue;
            }
            let pkg_id = label.get_package_identifier();
            let pkg = packages.entry(pkg_id.clone()).or_insert_with(|| {
                self.evaluator
                    .get_existing_value(&SkyKey::new(PackageKey::key(pkg_id.clone())))
                    .unwrap_or_else(|| panic!("{} not in the graph", pkg_id))
                    .downcast::<PackageValue>()
                    .unwrap_or_else(|_| panic!("PACKAGE value"))
                    .get_package()
                    .clone()
            });
            // This target exists: TARGET_PATTERN found it in this package.
            result.push(
                pkg.get_target(label.get_name())
                    .unwrap_or_else(|e| panic!("IllegalStateException: {}", e.get_message()))
                    .clone(),
            );
        }
        result
    }
}

#[cfg(test)]
mod default_thread_count_tests {
    use super::default_thread_count_for;

    /// Blaze only: the choice of `SkyframeExecutor.DEFAULT_THREAD_COUNT`
    /// (SkyframeExecutor.java:381-385) with `TestType.isInTest()` as the argument: 5 inside a
    /// test, 200 outside.
    #[test]
    fn blaze_only_default_thread_count_is_five_in_a_test_and_two_hundred_outside() {
        assert_eq!(default_thread_count_for(true), 5);
        assert_eq!(default_thread_count_for(false), 200);
    }
}
