//! Registers the loading SkyFunctions on an [`EvaluatorBuilder`] and injects their precomputed
//! values.
//!
//! Java: the loading part of `SkyframeExecutor.skyFunctions()`
//! (com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:760) and
//! `BazelSkyframeExecutorConstants`. The rest of `SkyframeExecutor` belongs to blaze_sky_top.

use blaze_vfs::syscall_cache::SyscallCache;
use std::collections::HashSet;
use std::sync::Arc;

use blaze_cmdline::{PackageIdentifier, RepositoryName};
use blaze_optdefs::command::package_options::{LazyMacroExpansionPackages, PackageOptions};
use blaze_packages::package::ConfigSettingVisibilityPolicy;
use blaze_packages::package::RuleVisibility;
use blaze_skyframe::EvaluatorBuilder;
use blaze_starlark::env::NativeRegistry;
use blaze_starlark::{FileKind, StarlarkSemantics};
use blaze_vfs::{DigestHashFunction, Path, PathFragment, Root};
use indexmap::IndexMap;
use parking_lot::RwLock;

use crate::build_file_name::BuildFileName;
use crate::bzl_compile::{BzlCompileFunction, BzlCompileKey};
use crate::bzl_load::{BzlLoadConfig, BzlLoadFunction, BzlLoadKey};
use crate::containing_package_lookup::{
    ContainingPackageLookupKey, containing_package_lookup_function,
};
use crate::directories::LoadingDirectories;
use crate::directory_listing::{
    DirectoryListingKey, DirectoryListingStateFunction, DirectoryListingStateKey,
    directory_listing_function,
};
use crate::file::{FileFunction, FileKey};
use crate::file_chain_uniqueness::{
    FileSymlinkCycleUniquenessKey, FileSymlinkInfiniteExpansionUniquenessKey,
    file_symlink_cycle_uniqueness_function, file_symlink_infinite_expansion_uniqueness_function,
};
use crate::file_state::{
    ExternalFileAction, ExternalFilesHelper, ExternalFilesKnowledgeState, FileStateFunction,
    FileStateKey,
};
use crate::globs::{GlobDescriptor, GlobFunction, GlobsFunction, GlobsKey};
use crate::ignored_subdirectories::{IgnoredSubdirectoriesKey, ignored_subdirectories_function};
use crate::local_repository_lookup::{LocalRepositoryLookupKey, local_repository_lookup_function};
use crate::package_function::{
    self, GlobbingStrategy, PackageFunction, PackageFunctionConfig, PackageKey,
    SkyframePackageLocator,
};
use crate::package_lookup::{
    CrossRepositoryLabelViolationStrategy, PackageLookupFunction, PackageLookupKey,
};
use crate::pkgcache::PathPackageLocator;
use crate::precomputed::{
    AUTOLOAD_SYMBOLS, CONFIG_SETTING_VISIBILITY_POLICY, DEFAULT_VISIBILITY,
    LAZY_MACRO_EXPANSION_PACKAGES, PATH_PACKAGE_LOCATOR, REPOSITORY_OVERRIDES, STARLARK_SEMANTICS,
};
use crate::prepare_deps::{
    CollectPackagesUnderDirectoryFunction, CollectPackagesUnderDirectoryKey,
    CollectTargetsInPackageKey, PrepareDepsOfPatternFunction, PrepareDepsOfPatternKey,
    PrepareDepsOfTargetsUnderDirectoryFunction, PrepareDepsOfTargetsUnderDirectoryKey,
    TargetPatternSequence, collect_targets_in_package_function, prepare_deps_of_patterns_function,
};
use crate::recursive_pkg::{
    PackageErrorKey, PackageErrorMessageKey, RecursivePkgFunction, RecursivePkgKey,
    package_error_function, package_error_message_function,
};
use crate::repo_file::{
    RepoFileFunction, RepoFileKey, RepoPackageArgsKey, repo_package_args_function,
};
use crate::repos::{
    ExternalRepos, RepositoryDirectoryFunction, RepositoryDirectoryKey, RepositoryMappingFunction,
    RepositoryMappingKey,
};
use crate::starlark_builtins::{StarlarkBuiltinsFunction, StarlarkBuiltinsKey};
use crate::target_pattern_function::{TargetPatternKey, target_pattern_function};
use crate::transitive_target::{TransitiveTargetKey, transitive_target_function};
use crate::transitive_traversal::{TransitiveTraversalKey, transitive_traversal_function};
use blaze_packages::build::package_factory::PackageFactory;
use blaze_packages::builtins::{AutoloadSymbols, BazelStarlarkEnvironment};
use blaze_packages::native_rules::RuleClassProvider;
use blaze_packages::package::{NoopValidator, PackageSettings};
use blaze_util::io::timestamp_granularity_monitor::TimestampGranularityMonitor;

/// Hardcoded constants describing bazel-on-skyframe behavior.
// Java: com/google/devtools/build/lib/skyframe/BazelSkyframeExecutorConstants.java:26 BazelSkyframeExecutorConstants
pub mod bazel_skyframe_executor_constants {
    use super::*;

    // PORT: skipped (rust-idiom): the private constructor of a static-only class: BazelSkyframeExecutorConstants.<init>

    // Java: com/google/devtools/build/lib/skyframe/BazelSkyframeExecutorConstants.java:30 BazelSkyframeExecutorConstants.CROSS_REPOSITORY_LABEL_VIOLATION_STRATEGY
    pub const CROSS_REPOSITORY_LABEL_VIOLATION_STRATEGY: CrossRepositoryLabelViolationStrategy =
        CrossRepositoryLabelViolationStrategy::Error;

    // Java: com/google/devtools/build/lib/skyframe/BazelSkyframeExecutorConstants.java:32 BazelSkyframeExecutorConstants.BUILD_FILES_BY_PRIORITY
    pub const BUILD_FILES_BY_PRIORITY: [BuildFileName; 2] =
        [BuildFileName::BuildDotBazel, BuildFileName::Build];
}

/// What the loading functions are constructed with (Java: the `SkyframeExecutor` fields and
/// constructor arguments they read).
pub struct LoadingFunctionsConfig {
    pub directories: LoadingDirectories,
    /// Java `SkyframeExecutor.pkgLocator` (an `AtomicReference<PathPackageLocator>`).
    pub pkg_locator: Arc<RwLock<PathPackageLocator>>,
    /// Java `SkyframeExecutor.deletedPackages` (`--deleted_packages`).
    pub deleted_packages: Arc<RwLock<HashSet<PackageIdentifier>>>,
    pub external_file_action: ExternalFileAction,
    /// The repo contents cache directory, if enabled (Java `ExternalFilesHelper`'s supplier).
    pub repo_contents_cache_path: Option<Path>,
    pub cross_repository_label_violation_strategy: CrossRepositoryLabelViolationStrategy,
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3143 SkyframeExecutor.getBuildFilesByPriority
    pub build_files_by_priority: Vec<BuildFileName>,
    /// Java `ruleClassProvider.getToolsRepository()`: `@bazel_tools` in Bazel; `None` when no
    /// module set it (Java's null).
    pub tools_repository: Option<RepositoryName>,
    /// Bzlmod and repository fetching (REPOSITORY_MAPPING, REPOSITORY_DIRECTORY).
    pub external_repos: Arc<dyn ExternalRepos>,
    /// The natives of every file kind (Java `BazelStarlarkEnvironment`); REPO_FILE uses
    /// `FileKind::RepoFile`.
    pub native_registry: Arc<NativeRegistry>,
    /// The file system's digest function (BZL_COMPILE digests).
    pub digest_function: DigestHashFunction,
    /// Java `ruleClassProvider.getBazelStarlarkEnvironment()`.
    pub bazel_starlark_environment: Arc<BazelStarlarkEnvironment>,
    /// Java `ConfiguredRuleClassProvider` (native rule classes).
    pub rule_class_provider: Arc<RuleClassProvider>,
    /// Java `SkyframeExecutor.pkgFactory`.
    pub package_factory: Arc<PackageFactory>,
    /// Java `--show_loading_progress`.
    pub show_loading_progress: bool,
    /// Java `SkyframeExecutor.getGlobbingStrategy()`, the strategy PACKAGE is built with.
    /// The default is `SINGLE_GLOBS_HYBRID` (state kept for incrementality).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:760 SkyframeExecutor.skyFunctions
    pub globbing_strategy: GlobbingStrategy,
    /// Java `SkyframeExecutor.cpuBoundSemaphore`, handed to PACKAGE and EVAL_MACRO
    /// (SkyframeExecutor.java:835, :841); `None` (Java's empty `AtomicReference`) by default.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:760 SkyframeExecutor.skyFunctions (:835, :841)
    pub cpu_bound_semaphore: Option<Arc<blaze_util::semaphore::Semaphore>>,
    /// Java `SkyframeExecutor.packageProgress`, handed to PACKAGE: the process's receiver by
    /// default (see `package_progress_receiver`).
    pub package_progress: Arc<crate::package_progress_receiver::PackageProgressReceiver>,
    /// Java `ruleClassProvider.getConfigurationFragmentMap().keySet()`.
    /// PORT: filled once the configuration fragments are ported (blaze_config).
    pub fragment_names: Vec<String>,
    /// The knowledge of Java's `externalFilesHelper` (one per server in Java; see
    /// [`ExternalFilesKnowledgeState`]).
    pub external_files_knowledge: Arc<ExternalFilesKnowledgeState>,
    /// Java `SkyframeExecutor.tsgm`, set per command by `preparePackageLoading`; `None` outside
    /// a command (tests).
    pub tsgm: Option<Arc<TimestampGranularityMonitor>>,
    /// Java `SkyframeExecutor.syscallCache` (the workspace's; `NO_CACHE` until the executor sets
    /// it), used by FILE_STATE, DIRECTORY_LISTING_STATE and the package factory's globs.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:399 SkyframeExecutor.syscallCache
    pub syscall_cache: Arc<dyn SyscallCache>,
    /// Java `SkyframeExecutor`'s GLOBS function (made with the executor, so once per server;
    /// a server hands its own in), whose pattern cache lives as long.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:805 SkyframeExecutor.skyFunctions
    pub globs_function: Arc<GlobsFunction>,
    /// Java `SkyframeExecutor.globFunction`, whose `complete` ends each command.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1004 SkyframeExecutor.newGlobFunction
    pub glob_function: Arc<GlobFunction>,
}

impl LoadingFunctionsConfig {
    /// Bazel's configuration (`SequencedSkyframeExecutor` with `BazelSkyframeExecutorConstants`
    /// and `BazelRuleClassProvider`): one package path entry, the workspace. The builder settings
    /// of `newBazelSkyframeExecutorBuilder` that loading reads are fields here (the executor's
    /// own are blaze_sky_top's `SequencedSkyframeExecutor.Builder` skip).
    // Java: com/google/devtools/build/lib/skyframe/BazelSkyframeExecutorConstants.java:58 BazelSkyframeExecutorConstants.newBazelSkyframeExecutorBuilder
    pub fn for_bazel(
        directories: LoadingDirectories,
        external_repos: Arc<dyn ExternalRepos>,
        native_registry: Arc<NativeRegistry>,
        bazel_starlark_environment: Arc<BazelStarlarkEnvironment>,
        rule_class_provider: Arc<RuleClassProvider>,
    ) -> LoadingFunctionsConfig {
        let build_files_by_priority =
            bazel_skyframe_executor_constants::BUILD_FILES_BY_PRIORITY.to_vec();
        let pkg_locator = PathPackageLocator::new(
            Some(directories.get_output_base().clone()),
            vec![Root::from_path(directories.get_workspace().clone())],
            build_files_by_priority.clone(),
        );
        let digest_function = directories
            .get_output_base()
            .get_file_system()
            .get_digest_function();
        LoadingFunctionsConfig {
            directories,
            pkg_locator: Arc::new(RwLock::new(pkg_locator)),
            deleted_packages: Arc::new(RwLock::new(HashSet::new())),
            // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:190
            external_file_action: ExternalFileAction::DependOnExternalPkgForExternalRepoPaths,
            repo_contents_cache_path: None,
            cross_repository_label_violation_strategy:
                bazel_skyframe_executor_constants::CROSS_REPOSITORY_LABEL_VIOLATION_STRATEGY,
            build_files_by_priority,
            // Java: com/google/devtools/build/lib/skyframe/RepositoryMappingFunction.java:85 RepositoryMappingFunction.computeInternal
            tools_repository: rule_class_provider.get_tools_repository_or_null().cloned(),
            external_repos,
            native_registry,
            digest_function,
            bazel_starlark_environment,
            // Java: BlazeRuntime's PackageFactory: Bazel modules install no package validator
            // and the default package settings.
            package_factory: Arc::new(PackageFactory::new(
                rule_class_provider.clone(),
                PackageSettings::default(),
                Arc::new(NoopValidator),
                blaze_packages::package::package_overhead_estimator::package_overhead_estimator(),
            )),
            rule_class_provider,
            show_loading_progress: false,
            globbing_strategy: GlobbingStrategy::default(),
            cpu_bound_semaphore: None,
            package_progress: crate::package_progress_receiver::PACKAGE_PROGRESS.clone(),
            fragment_names: bazel_fragment_names(),
            external_files_knowledge: Arc::default(),
            tsgm: None,
            syscall_cache: blaze_vfs::syscall_cache::no_cache(),
            globs_function: Arc::default(),
            glob_function: Arc::default(),
        }
    }

    /// Applies the `PackageOptions` that are not precomputed values: the package path
    /// (`--package_path`), `--deleted_packages` and `--show_loading_progress`. Call it before
    /// [`register_loading_functions`] (PACKAGE reads `show_loading_progress` when it is
    /// registered), and inject the precomputed values with
    /// [`inject_loading_precomputed_with_package_options`].
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:333 BlazeWorkspace.getOrCreatePackageLocatorForCommand
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3035 SkyframeExecutor.syncPackageLoading
    pub fn sync_package_loading(&mut self, package_options: &PackageOptions) {
        self.sync_package_loading_with_evaluator(package_options, None);
    }

    /// [`LoadingFunctionsConfig::sync_package_loading`] for a caller that keeps `evaluator`
    /// across commands: a change of `--deleted_packages` deletes the PACKAGE_LOOKUP nodes of the
    /// packages it adds or removes (see [`LoadingFunctionsConfig::set_deleted_packages`]).
    /// `None` is a caller that builds a new evaluator for each command, so no graph holds a
    /// PACKAGE_LOOKUP node of an earlier command.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3035 SkyframeExecutor.syncPackageLoading
    pub fn sync_package_loading_with_evaluator(
        &mut self,
        package_options: &PackageOptions,
        evaluator: Option<&blaze_skyframe::Evaluator>,
    ) {
        // Java: BlazeWorkspace.getOrCreatePackageLocatorForCommand (the event handler is
        // NullEventHandler.INSTANCE and the client working directory is the workspace).
        // PORT: skipped (platform): `directories.getVirtualSourceRoot()` (Google-internal).
        let workspace = self.directories.get_workspace().clone();
        let pkg_locator = PathPackageLocator::create(
            Some(self.directories.get_output_base().clone()),
            &package_options.package_path,
            blaze_events::NullEventHandler::INSTANCE,
            workspace.as_fragment(),
            &workspace,
            self.build_files_by_priority.clone(),
        );
        self.sync_package_loading_with_locator(pkg_locator, package_options, evaluator);
    }

    /// [`LoadingFunctionsConfig::sync_package_loading_with_evaluator`] with the command's package
    /// locator, which the caller made (Java passes the environment's `PathPackageLocator`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3035 SkyframeExecutor.syncPackageLoading
    pub fn sync_package_loading_with_locator(
        &mut self,
        pkg_locator: PathPackageLocator,
        package_options: &PackageOptions,
        evaluator: Option<&blaze_skyframe::Evaluator>,
    ) {
        // Java: SkyframeExecutor.java:1727 setPackageLocator(pkgLocator)
        *self.pkg_locator.write() = pkg_locator;
        // Java: SkyframeExecutor.java:1711 setShowLoadingProgress(packageOptions.showLoadingProgress)
        self.show_loading_progress = package_options.show_loading_progress;
        // Java: SkyframeExecutor.java:3060 setDeletedPackages(packageOptions.getDeletedPackages())
        self.set_deleted_packages(evaluator, package_options.get_deleted_packages());
    }

    /// Sets the packages that should be treated as deleted and ignored. The PACKAGE_LOOKUP nodes
    /// of the packages whose state changes are deleted from `evaluator`'s graph, with their
    /// reverse transitive closure: PackageLookupValue is a HERMETIC node type (the deleted set
    /// is not one of its dependencies), so invalidation would not reach it.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:373 SequencedSkyframeExecutor.setDeletedPackages
    pub fn set_deleted_packages(
        &self,
        evaluator: Option<&blaze_skyframe::Evaluator>,
        pkgs: impl IntoIterator<Item = PackageIdentifier>,
    ) {
        let new_deleted_packages_set: HashSet<PackageIdentifier> = pkgs.into_iter().collect();

        let newly_deleted_or_not_deleted_packages: HashSet<PackageIdentifier> = self
            .deleted_packages
            .read()
            .symmetric_difference(&new_deleted_packages_set)
            .cloned()
            .collect();
        if !newly_deleted_or_not_deleted_packages.is_empty() {
            if let Some(evaluator) = evaluator {
                // PackageLookupValue is a HERMETIC node type, so we can't invalidate it.
                // Java: com/google/devtools/build/lib/skyframe/PackageLookupValue.java:122 PackageLookupValue.appliesToKey
                evaluator.delete(|k, _| {
                    k.downcast::<PackageLookupKey>()
                        .is_some_and(|k| newly_deleted_or_not_deleted_packages.contains(&k.0))
                });
            }
        }

        *self.deleted_packages.write() = new_deleted_packages_set;
    }

    /// [`LoadingFunctionsConfig::for_bazel`] with Bazel's rule class provider and Starlark
    /// environment (with the rule sets' objects `rule_set_objects`).
    pub fn for_bazel_default(
        directories: LoadingDirectories,
        external_repos: Arc<dyn ExternalRepos>,
        rule_set_objects: blaze_packages::builtins::RuleSetObjects,
    ) -> LoadingFunctionsConfig {
        let rule_class_provider = Arc::new(RuleClassProvider::create_bazel());
        let bazel_starlark_environment =
            crate::environment::bazel_starlark_environment(&rule_class_provider, rule_set_objects);
        Self::for_bazel(
            directories,
            external_repos,
            Arc::new(Self::default_native_registry()),
            bazel_starlark_environment,
            rule_class_provider,
        )
    }

    /// The natives every loading file kind needs from this crate's owners: blaze_starlark's
    /// builtins plus REPO.bazel's `repo()` / `ignore_directories()`.
    pub fn default_native_registry() -> NativeRegistry {
        let mut registry = NativeRegistry::with_blaze_starlark_builtins();
        registry.register(
            &[FileKind::RepoFile],
            blaze_packages::repo_file::register_repo_file_globals,
        );
        registry
    }
}

/// The Starlark names of Bazel's configuration fragments (Java
/// `ConfiguredRuleClassProvider.getConfigurationFragmentMap().keySet()`: the `@StarlarkBuiltin`
/// name of each fragment registered by `BazelRuleClassProvider.RULE_SETS`; fragments without one,
/// `ConfigFeatureFlagConfiguration` and `TestConfiguration`, are not in the map).
// PORT: move to blaze_config with the fragments.
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:825 ConfiguredRuleClassProvider.createFragmentMap
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:843 ConfiguredRuleClassProvider.getConfigurationFragmentMap
pub fn bazel_fragment_names() -> Vec<String> {
    [
        // AndroidConfiguration (BazelRuleClassProvider.ANDROID_RULES)
        "android",
        // AppleConfiguration (ObjcRules)
        "apple",
        // BazelAndroidConfiguration (ANDROID_RULES)
        "bazel_android",
        // BazelPythonConfiguration (PYTHON_RULES)
        "bazel_py",
        // CoverageConfiguration (CoreRules)
        "coverage",
        // CppConfiguration (CcRules)
        "cpp",
        // J2ObjcConfiguration (ObjcRules)
        "j2objc",
        // JavaConfiguration (JavaRules)
        "java",
        // ObjcConfiguration (ObjcRules)
        "objc",
        // PlatformConfiguration (PlatformRules)
        "platform",
        // ProtoConfiguration (PROTO_RULES)
        "proto",
        // PythonConfiguration (PYTHON_RULES)
        "py",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect()
}

/// Registers the loading SkyFunctions (Java `SkyframeExecutor.skyFunctions()`, loading part).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:760 SkyframeExecutor.skyFunctions
pub fn register_loading_functions(
    builder: EvaluatorBuilder,
    config: &LoadingFunctionsConfig,
) -> EvaluatorBuilder {
    crate::debug_print::register_debug_prints();
    let external_files_helper = Arc::new(ExternalFilesHelper::create_with_knowledge(
        config.pkg_locator.clone(),
        config.external_file_action,
        config.directories.clone(),
        config.repo_contents_cache_path.clone(),
        config.external_files_knowledge.clone(),
    ));
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:778 SkyframeExecutor.newFileStateFunction
    let file_state_function = FileStateFunction::with_syscall_cache(
        external_files_helper.clone(),
        config.tsgm.clone(),
        config.syscall_cache.clone(),
    );
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:779 SkyframeExecutor.newDirectoryListingStateFunction
    let directory_listing_state_function = DirectoryListingStateFunction::with_syscall_cache(
        external_files_helper,
        config.syscall_cache.clone(),
    );
    let file_function = FileFunction::new(config.pkg_locator.clone(), &config.directories);
    let package_lookup_function = PackageLookupFunction::new(
        config.deleted_packages.clone(),
        config.cross_repository_label_violation_strategy,
        config.build_files_by_priority.clone(),
    );
    let bzl_compile_function = BzlCompileFunction::new(config.digest_function);
    let repository_mapping_function = RepositoryMappingFunction::new(
        config.tools_repository.clone(),
        config.external_repos.clone(),
    );
    let repository_directory_function =
        RepositoryDirectoryFunction::new(config.external_repos.clone());
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1013 SkyframeExecutor.newBzlLoadFunction
    let bzl_load_function = BzlLoadFunction::create(Arc::new(BzlLoadConfig {
        bazel_starlark_environment: config.bazel_starlark_environment.clone(),
        directories: config.directories.clone(),
        // Java: com/google/devtools/build/lib/skyframe/BzlLoadFunction.java:905 BzlLoadFunction.computeInternalWithCompiledBzl
        tools_repository: config.tools_repository.clone(),
        fragment_names: config.fragment_names.clone(),
        hash_function: config.digest_function,
    }));
    let starlark_builtins_function =
        StarlarkBuiltinsFunction::new(config.bazel_starlark_environment.clone());
    let eval_macro_function = crate::package_pieces::EvalMacroFunction {
        package_factory: config.package_factory.clone(),
        cpu_bound_semaphore: config.cpu_bound_semaphore.clone(),
    };
    let package_function = {
        PackageFunction::new(Arc::new(PackageFunctionConfig {
            package_factory: config.package_factory.clone(),
            package_locator: Arc::new(SkyframePackageLocator {
                pkg_locator: config.pkg_locator.clone(),
                deleted_packages: config.deleted_packages.clone(),
                syscall_cache: config.syscall_cache.clone(),
            }),
            bazel_starlark_environment: config.bazel_starlark_environment.clone(),
            show_loading_progress: config.show_loading_progress,
            // Java: com/google/devtools/build/lib/skyframe/BazelSkyframeExecutorConstants.java:43 BazelSkyframeExecutorConstants.USE_REPO_DOT_BAZEL
            should_use_repo_dot_bazel: true,
            globbing_strategy: config.globbing_strategy,
            cpu_bound_semaphore: config.cpu_bound_semaphore.clone(),
            package_progress: config.package_progress.clone(),
        }))
    };
    let recursive_pkg_function = RecursivePkgFunction::new(config.directories.clone());
    let collect_packages_under_directory_function =
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1000 SkyframeExecutor.newCollectPackagesUnderDirectoryFunction
        CollectPackagesUnderDirectoryFunction::new(config.directories.clone());
    let prepare_deps_of_targets_under_directory_function =
        PrepareDepsOfTargetsUnderDirectoryFunction::new(config.directories.clone());
    let prepare_deps_of_pattern_function =
        PrepareDepsOfPatternFunction::new(config.pkg_locator.clone());
    let repo_file_function = RepoFileFunction::new(
        config.native_registry.clone(),
        Root::from_path(config.directories.get_workspace().clone()),
    );
    let globs_function = config.globs_function.clone();
    let glob_function = config.glob_function.clone();

    builder
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:776 SkyframeExecutor.skyFunctions
        .typed_function::<crate::action_environment_function::ActionEnvironmentKey, _>(
            crate::action_environment_function::action_environment_function,
        )
        .typed_function::<FileStateKey, _>(move |k, env| file_state_function.compute(k, env))
        .typed_function::<DirectoryListingStateKey, _>(move |k, env| {
            directory_listing_state_function.compute(k, env)
        })
        .typed_function::<FileSymlinkCycleUniquenessKey, _>(file_symlink_cycle_uniqueness_function)
        .typed_function::<FileSymlinkInfiniteExpansionUniquenessKey, _>(
            file_symlink_infinite_expansion_uniqueness_function,
        )
        .typed_function::<FileKey, _>(move |k, env| file_function.compute(k, env))
        .typed_function::<DirectoryListingKey, _>(directory_listing_function)
        .typed_function::<PackageLookupKey, _>(move |k, env| {
            package_lookup_function.compute(k, env)
        })
        .typed_function::<ContainingPackageLookupKey, _>(containing_package_lookup_function)
        .typed_function::<BzlCompileKey, _>(move |k, env| bzl_compile_function.compute(k, env))
        .typed_function::<IgnoredSubdirectoriesKey, _>(ignored_subdirectories_function)
        .typed_function::<RepositoryDirectoryKey, _>(move |k, env| {
            repository_directory_function.compute(k, env)
        })
        .typed_function::<LocalRepositoryLookupKey, _>(local_repository_lookup_function)
        .typed_function::<RepositoryMappingKey, _>(move |k, env| {
            repository_mapping_function.compute(k, env)
        })
        .typed_function::<RepoPackageArgsKey, _>(repo_package_args_function)
        .typed_function::<RepoFileKey, _>(move |k, env| repo_file_function.compute(k, env))
        .typed_function::<BzlLoadKey, _>(move |k, env| bzl_load_function.compute(k, env))
        .typed_function::<StarlarkBuiltinsKey, _>(move |k, env| {
            starlark_builtins_function.compute(k, env)
        })
        .typed_function::<GlobsKey, _>(move |k, env| globs_function.compute(k, env))
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1004 SkyframeExecutor.newGlobFunction
        .typed_function::<GlobDescriptor, _>(move |k, env| glob_function.compute(k, env))
        .typed_function::<RecursivePkgKey, _>(move |k, env| recursive_pkg_function.compute(k, env))
        .typed_function::<PackageErrorMessageKey, _>(package_error_message_function)
        .typed_function::<PackageErrorKey, _>(package_error_function)
        .typed_function::<TargetPatternKey, _>(target_pattern_function)
        .function(
            <TransitiveTargetKey as blaze_skyframe::Key>::FUNCTION,
            blaze_skyframe::Tagged {
                function: blaze_skyframe::typed::<TransitiveTargetKey, _>(
                    transitive_target_function,
                ),
                // Java: com/google/devtools/build/lib/skyframe/TransitiveBaseTraversalFunction.java:159 TransitiveBaseTraversalFunction.extractTag
                tag: |k: &blaze_skyframe::SkyKey| {
                    k.downcast::<TransitiveTargetKey>()
                        .map(|k| blaze_cmdline::Label::print(Some(k.get_label())))
                },
            },
        )
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:760 SkyframeExecutor.skyFunctions (SkyQuery's universe)
        .function(
            <TransitiveTraversalKey as blaze_skyframe::Key>::FUNCTION,
            blaze_skyframe::Tagged {
                function: blaze_skyframe::typed::<TransitiveTraversalKey, _>(
                    transitive_traversal_function,
                ),
                // Java: com/google/devtools/build/lib/skyframe/TransitiveBaseTraversalFunction.java:159 TransitiveBaseTraversalFunction.extractTag
                tag: |k: &blaze_skyframe::SkyKey| {
                    k.downcast::<TransitiveTraversalKey>()
                        .map(|k| blaze_cmdline::Label::print(Some(k.get_label())))
                },
            },
        )
        .typed_function::<TargetPatternSequence, _>(prepare_deps_of_patterns_function)
        .typed_function::<PrepareDepsOfPatternKey, _>(move |k, env| {
            prepare_deps_of_pattern_function.compute(k, env)
        })
        .typed_function::<PrepareDepsOfTargetsUnderDirectoryKey, _>(move |k, env| {
            prepare_deps_of_targets_under_directory_function.compute(k, env)
        })
        .typed_function::<CollectTargetsInPackageKey, _>(collect_targets_in_package_function)
        .typed_function::<CollectPackagesUnderDirectoryKey, _>(move |k, env| {
            collect_packages_under_directory_function.compute(k, env)
        })
        // Java: PACKAGE takes a PackageIdentifier or a PackagePieceIdentifier.ForBuildFile.
        .function(crate::sky_functions::PACKAGE, {
            let f = Arc::new(package_function);
            move |key: &blaze_skyframe::SkyKey,
                  env: &mut blaze_skyframe::Environment<'_>|
                  -> blaze_skyframe::ComputeResult {
                if let Some(k) = key.downcast::<PackageKey>() {
                    return Ok(f
                        .compute(k, env)?
                        .map(|v| Arc::new(v) as blaze_skyframe::SkyValue));
                }
                let k = key
                    .downcast::<crate::package_pieces::PackagePieceForBuildFileKey>()
                    .expect("a PACKAGE key");
                Ok(f.compute_package_piece(k, env)?
                    .map(|v| Arc::new(v) as blaze_skyframe::SkyValue))
            }
        })
        .typed_function::<crate::package_pieces::PackageDeclarationsKey, _>(
            crate::package_pieces::package_declarations_function,
        )
        .typed_function::<crate::package_pieces::MacroInstanceKey, _>(
            crate::package_pieces::macro_instance_function,
        )
        .typed_function::<crate::package_pieces::NonFinalizerPackagePiecesKey, _>(
            crate::package_pieces::non_finalizer_package_pieces_function,
        )
        .typed_function::<crate::package_pieces::EvalMacroKey, _>(move |k, env| {
            eval_macro_function.compute(k, env)
        })
}

/// Injects the precomputed values the loading functions read (Java
/// `SkyframeExecutor.preparePackageLoading` / `setRepositoryOverrides` / `setStarlarkSemantics`),
/// with the `PackageOptions` defaults. Callers that have the command's `PackageOptions` use
/// [`inject_loading_precomputed_with_package_options`].
pub fn inject_loading_precomputed(
    builder: EvaluatorBuilder,
    config: &LoadingFunctionsConfig,
    starlark_semantics: StarlarkSemantics,
    repository_overrides: IndexMap<String, PathFragment>,
) -> EvaluatorBuilder {
    inject_loading_precomputed_impl(
        builder,
        config,
        starlark_semantics,
        repository_overrides,
        package_function::default_visibility(),
        package_function::config_setting_visibility_policy(true, false),
        crate::precomputed::LazyMacroExpansionPackages::Set(indexmap::IndexSet::new()),
    )
}

/// [`inject_loading_precomputed`] with the command's `PackageOptions`
/// (`--default_visibility`, `--incompatible_enforce_config_setting_visibility`,
/// `--incompatible_config_setting_private_default_visibility`,
/// `--experimental_lazy_macro_expansion_packages`). The options that are not precomputed values
/// are applied by [`LoadingFunctionsConfig::sync_package_loading`].
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1693 SkyframeExecutor.preparePackageLoading
pub fn inject_loading_precomputed_with_package_options(
    builder: EvaluatorBuilder,
    config: &LoadingFunctionsConfig,
    starlark_semantics: StarlarkSemantics,
    repository_overrides: IndexMap<String, PathFragment>,
    package_options: &PackageOptions,
) -> EvaluatorBuilder {
    // setDefaultVisibility(packageOptions.defaultVisibility);
    let default_visibility = if package_options.default_visibility
        == blaze_optdefs::command::rule_visibility::RuleVisibility::PUBLIC
    {
        RuleVisibility::Public
    } else {
        RuleVisibility::Private
    };
    // if (!packageOptions.enforceConfigSettingVisibility) { LEGACY_OFF } else { ... }
    let config_setting_visibility_policy = package_function::config_setting_visibility_policy(
        package_options.enforce_config_setting_visibility,
        package_options.config_setting_private_default_visibility,
    );
    // setLazyMacroExpansionPackages(packageOptions.lazyMacroExpansionPackages);
    let lazy_macro_expansion_packages = match &package_options.lazy_macro_expansion_packages {
        LazyMacroExpansionPackages::Set(ids) => {
            crate::precomputed::LazyMacroExpansionPackages::Set(
                ids.iter()
                    .map(|p| p.0.clone())
                    .collect::<indexmap::IndexSet<_>>(),
            )
        }
        LazyMacroExpansionPackages::All => crate::precomputed::LazyMacroExpansionPackages::All,
    };
    inject_loading_precomputed_impl(
        builder,
        config,
        starlark_semantics,
        repository_overrides,
        default_visibility,
        config_setting_visibility_policy,
        lazy_macro_expansion_packages,
    )
}

fn inject_loading_precomputed_impl(
    builder: EvaluatorBuilder,
    config: &LoadingFunctionsConfig,
    starlark_semantics: StarlarkSemantics,
    repository_overrides: IndexMap<String, PathFragment>,
    default_visibility: RuleVisibility,
    config_setting_visibility_policy: ConfigSettingVisibilityPolicy,
    lazy_macro_expansion_packages: crate::precomputed::LazyMacroExpansionPackages,
) -> EvaluatorBuilder {
    let autoload_symbols = AutoloadSymbols::new(
        config
            .bazel_starlark_environment
            .get_uninjected_build_bzl_env(),
        &starlark_semantics,
    );
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1525 SkyframeExecutor.setStarlarkSemantics
    let builder = STARLARK_SEMANTICS.set(builder, starlark_semantics);
    let builder = PATH_PACKAGE_LOCATOR.set(builder, config.pkg_locator.read().clone());
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1529 SkyframeExecutor.setAutoloadsConfiguration
    let builder = AUTOLOAD_SYMBOLS.set(builder, autoload_symbols);
    let builder = DEFAULT_VISIBILITY.set(builder, default_visibility);
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1521 SkyframeExecutor.setConfigSettingVisibilityPolicty
    let builder = CONFIG_SETTING_VISIBILITY_POLICY.set(builder, config_setting_visibility_policy);
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1533 SkyframeExecutor.setLazyMacroExpansionPackages
    let builder = LAZY_MACRO_EXPANSION_PACKAGES.set(builder, lazy_macro_expansion_packages);
    // Vendor mode is off unless the repository module (blaze_bzlmod's configuration) injected
    // the directory.
    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:745 BazelRepositoryModule.getPrecomputedValues
    let builder = if builder.has_injected(&blaze_skyframe::SkyKey::new(
        crate::precomputed::VENDOR_DIRECTORY.get_key(),
    )) {
        builder
    } else {
        crate::precomputed::VENDOR_DIRECTORY.set(builder, None)
    };
    REPOSITORY_OVERRIDES.set(builder, repository_overrides)
}
