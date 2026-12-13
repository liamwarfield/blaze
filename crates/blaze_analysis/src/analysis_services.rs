//! What analysis SkyFunctions read from the `SkyframeExecutor` / `SkyframeBuildView` (Java: the
//! fields of `SkyframeBuildView`, `ConfiguredRuleClassProvider`, `BlazeDirectories` and the
//! precomputed values `ConfiguredTargetFunction` and `ConfiguredTargetFactory` use).
//!
//! `blaze_sky_top` builds one [`AnalysisServices`] per command; the analysis functions capture
//! it in their registration closures (the evaluator's single client is the configuration
//! functions' `ConfigurationEnvironment`).

use std::sync::Arc;

use blaze_actions::ActionKeyContext;
use blaze_actions::actions::artifact_factory::ArtifactFactory;
use blaze_actions::{ActionLookupData, ActionLookupKeyRef, ArtifactOwner, ArtifactRoot, RootType};
use blaze_vfs::PathFragment;

use crate::rule::analysis_environment::WorkspaceStatusArtifacts;
use blaze_cmdline::RepositoryMapping;
use blaze_packages::builtins::BazelStarlarkEnvironment;
use blaze_starlark::StarlarkSemantics;
use blaze_vfs::Path;
use parking_lot::RwLock;

use crate::configured_rule_class_provider::ConfiguredRuleClassProvider;

/// Directory facts analysis needs (Java `BlazeDirectories`).
#[derive(Clone, Debug)]
pub struct AnalysisDirectories {
    pub workspace: Path,
    pub output_base: Path,
    /// `<output_base>/execroot/_main`.
    pub exec_root: Path,
    /// Java `getWorkspaceName()` / `ruleClassProvider.getRunfilesPrefix()` (`_main`).
    pub workspace_name: String,
    /// `bazel` (`BlazeDirectories.getProductName`).
    pub product_name: String,
}

impl AnalysisDirectories {
    /// Returns the output directory where build data artifacts are kept (`bazel-out`).
    ///
    /// PORT: `exec_root` is the main repository's (`getExecRoot(workspaceName)` with the
    /// workspace name the callers pass, `ruleClassProvider.getRunfilesPrefix()`).
    // Java: com/google/devtools/build/lib/analysis/BlazeDirectories.java:230 BlazeDirectories.getBuildDataDirectory
    pub fn get_build_data_directory(&self, _workspace_name: &str) -> ArtifactRoot {
        ArtifactRoot::as_derived_root(
            &self.exec_root,
            RootType::OUTPUT,
            &[&format!("{}-out", self.product_name)],
        )
    }
}

/// Services shared by every analysis SkyFunction of one command.
pub struct AnalysisServices {
    pub rule_class_provider: Arc<ConfiguredRuleClassProvider>,
    /// The `conflictFinder` supplier `SkyframeBuildView` hands its `ConfiguredTargetFactory`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:181 SkyframeBuildView.<init>
    pub conflict_finder: crate::rule::action_conflict_exception::ConflictFinderSupplier,
    /// Java `ruleClassProvider.getBazelStarlarkEnvironment()` (the analysis-capable one).
    pub bazel_starlark_environment: Arc<BazelStarlarkEnvironment>,
    /// Java `SkyframeBuildView.artifactFactory` (shared across configured targets).
    pub artifact_factory: Arc<ArtifactFactory>,
    pub action_key_context: Arc<ActionKeyContext>,
    /// `PrecomputedValue.STARLARK_SEMANTICS`.
    pub starlark_semantics: Arc<StarlarkSemantics>,
    pub directories: AnalysisDirectories,
    /// The main repository's mapping (Java `getMainRepoMapping`), filled once loading synced.
    pub main_repo_mapping: RwLock<Option<RepositoryMapping>>,
    /// Java `--keep_going`.
    pub keep_going: bool,
    /// The workspace status artifacts (Java `WorkspaceStatusValue`, computed once per build by
    /// `WorkspaceStatusFunction`); see [`AnalysisServices::get_workspace_status_artifacts`].
    pub workspace_status: std::sync::OnceLock<WorkspaceStatusArtifacts>,
    /// The workspace's `WorkspaceStatusAction.Factory` (`WorkspaceBuilder
    /// .setWorkspaceStatusActionFactory`), set by the runtime when a module set one; unset is
    /// `BazelWorkspaceStatusModule`'s `BazelStatusActionFactory`.
    pub workspace_status_action_factory: std::sync::OnceLock<
        Arc<dyn blaze_actions::analysis::workspace_status_action::WorkspaceStatusActionFactory>,
    >,
    /// The action the factory of [`AnalysisServices::workspace_status_action_factory`] made.
    pub workspace_status_action: std::sync::OnceLock<blaze_actions::ActionRef>,
    /// What `BazelStatusActionFactory` passes to the `BazelWorkspaceStatusAction`: the client's
    /// user name (`StandardSystemProperty.USER_NAME`) and `NetUtil.getCachedShortHostName()`.
    pub workspace_status_user_name: String,
    pub workspace_status_host_name: String,
    /// `--experimental_extra_action_filter` of the current build (`AnalysisOptions
    /// .extraActionFilter`, the supplier `BuildDriverFunction` reads); `None` until a build sets
    /// it (the default filter includes everything).
    pub extra_action_filter:
        parking_lot::RwLock<Option<blaze_optdefs::common::regex_filter::RegexFilter>>,
    /// Java `AspectFunction.baseTargetPrerequisitesSupplier`
    /// (`SkyframeExecutor.BaseTargetPrerequisitesSupplierImpl`): set by `blaze_sky_top` once
    /// its evaluator exists; see [`AnalysisServices::get_base_target_prerequisites_supplier`].
    pub base_target_prerequisites_supplier: std::sync::OnceLock<
        crate::base_target_prerequisites_supplier::BaseTargetPrerequisitesSupplier,
    >,
    /// Java `PrerequisitePackageFunction` (`SkyframeExecutor::getExistingPackage`): a package
    /// already loaded in the graph, read without a dependency edge; set by `blaze_sky_top` once
    /// its evaluator exists.
    pub prerequisite_packages: std::sync::OnceLock<PrerequisitePackageFunction>,
    /// Java `SkyframeExecutor.cpuBoundSemaphore` as `sync` sets it for the command
    /// (`getUpdatedSkyFunctionsSemaphore`): a semaphore limiting the in-flight computations of
    /// the CPU-bound SkyFunctions (CONFIGURED_TARGET, PACKAGE, EVAL_MACRO); `None` when
    /// `--experimental_oom_sensitive_skyfunctions_semaphore_size` is 0.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:473 SkyframeExecutor.cpuBoundSemaphore
    pub cpu_bound_semaphore: Option<Arc<blaze_util::semaphore::Semaphore>>,
    /// Java `SkyframeBuildView.enableAnalysis`: whether configured targets may be created now
    /// (see [`AnalysisServices::enable_analysis`]). False until a scope switches it on.
    ///
    /// PORT: Blaze has no `SkyframeBuildView` object (its functions take the executor, see
    /// skyframe_executor.rs); the flag lives here, where `ConfiguredTargetFunction` reads it.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:144 SkyframeBuildView.enableAnalysis
    pub enable_analysis: std::sync::atomic::AtomicBool,
}

/// Java `PrerequisitePackageFunction.getExistingPackage`: the done package of the graph, if any.
// Java: com/google/devtools/build/lib/skyframe/PrerequisitePackageFunction.java:29 PrerequisitePackageFunction.getExistingPackage
pub type PrerequisitePackageFunction = Arc<
    dyn Fn(
            &blaze_cmdline::PackageIdentifier,
        ) -> Option<Arc<blaze_packages::package::package::Package>>
        + Send
        + Sync,
>;

/// `WorkspaceStatusValue.BUILD_INFO_KEY` as a Skyframe key: the node of the workspace status
/// action (`WorkspaceStatusFunction`), requested by analysis when a rule reads the workspace
/// status artifacts (`CachingAnalysisEnvironment.getWorkspaceStatusValue`).
// Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusValue.java:55 WorkspaceStatusValue.BuildInfoKey
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorkspaceStatusKey;

/// `BuildInfoKey` has no `toString`: Java prints `Object.toString()`, the class name, `@` and the
/// object's identity hash code in hex, which differs from one server to the next.
///
/// PORT: Java has one object (`BUILD_INFO_KEY`) behind both Rust types, so this prints through
/// `BuildInfoKey`'s `Display`, which owns the address-derived identity hash (one per process).
// Java: java/lang/Object.java Object.toString
impl std::fmt::Debug for WorkspaceStatusKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(
            &blaze_actions::analysis::workspace_status_action::BUILD_INFO_KEY,
            f,
        )
    }
}

impl blaze_skyframe::Key for WorkspaceStatusKey {
    type Value = WorkspaceStatusValue;
    // Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusValue.java:55 WorkspaceStatusValue.BuildInfoKey (an ActionLookupKey: CPUHeavySkyKey, ActionLookupKey.java:33)
    const CPU_HEAVY: bool = true;
    // Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java SkyFunctions.BUILD_INFO
    const FUNCTION: blaze_skyframe::SkyFunctionName = blaze_skyframe::SkyFunctionName(
        blaze_actions::analysis::workspace_status_action::BUILD_INFO_FUNCTION_NAME,
    );
    // Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:128 SkyFunctions.BUILD_INFO (createHermetic)
    const HERMETICITY: blaze_skyframe::FunctionHermeticity =
        blaze_skyframe::FunctionHermeticity::Hermetic;
    // Default `values_equal` (never equal): Java's `WorkspaceStatusValue` (a
    // `BasicActionLookupValue`) has no `equals`.
    // Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusValue.java:33 WorkspaceStatusValue
}

/// Value that stores the workspace status artifacts and their generating action. There should be
/// only one of these values in the graph at any time.
// Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusValue.java:33 WorkspaceStatusValue
#[derive(Debug)]
pub struct WorkspaceStatusValue {
    /// `BasicActionLookupValue.actions`: the single `WorkspaceStatusAction`.
    pub actions: Vec<blaze_actions::ActionRef>,
    pub stable_artifact: blaze_actions::Artifact,
    pub volatile_artifact: blaze_actions::Artifact,
}

/// Registers the value's `debugPrint` for `blaze dump --skyframe=value`.
pub fn register_workspace_status_value_debug_print() {
    blaze_skyframe::dump::register_to_string::<WorkspaceStatusValue>(|value| {
        // Java's class has no `toString` (`BasicActionLookupValue.getStringHelper` is not one), so
        // `Object.toString`.
        crate::java_hash_codes::object_to_string(
            "com.google.devtools.build.lib.skyframe.WorkspaceStatusValue",
            value,
        )
    });
}

impl AnalysisServices {
    /// Switches the creation of configured targets on or off; off, creating one is an
    /// `IllegalStateException` "Already in execution phase" unless remote analysis cache
    /// retrieval is on (`createConfiguredTarget`'s `crashIfExecutionPhase`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1453 SkyframeBuildView.enableAnalysis
    pub fn enable_analysis(&self, enable: bool) {
        self.enable_analysis
            .store(enable, std::sync::atomic::Ordering::SeqCst);
    }

    /// Whether configured targets may be created now ([`AnalysisServices::enable_analysis`]).
    ///
    /// PORT: Java reads the field directly (SkyframeBuildView.java:1378).
    pub fn is_analysis_enabled(&self) -> bool {
        self.enable_analysis
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The supplier `AspectFunction` passes to `DependencyResolver.computeDependencies` and to
    /// the `UnloadedToolchainContextsProducer` of the base target.
    // Java: com/google/devtools/build/lib/skyframe/AspectFunction.java:168 AspectFunction.baseTargetPrerequisitesSupplier
    pub fn get_base_target_prerequisites_supplier(
        &self,
    ) -> &crate::base_target_prerequisites_supplier::BaseTargetPrerequisitesSupplier {
        self.base_target_prerequisites_supplier
            .get()
            .expect("NullPointerException: baseTargetPrerequisitesSupplier (set by blaze_sky_top)")
    }

    /// `WorkspaceStatusFunction.compute`: the workspace status action over the artifacts of
    /// [`AnalysisServices::get_workspace_status_artifacts`] (which carry its generating action key).
    // Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusFunction.java:38 WorkspaceStatusFunction.compute
    pub fn compute_workspace_status_value(&self) -> WorkspaceStatusValue {
        let artifacts = self.get_workspace_status_artifacts();
        if let Some(action) = self.workspace_status_action.get() {
            return WorkspaceStatusValue {
                actions: vec![action.clone()],
                stable_artifact: artifacts.stable_artifact.clone(),
                volatile_artifact: artifacts.volatile_artifact.clone(),
            };
        }
        // Java: com/google/devtools/build/lib/bazel/BazelWorkspaceStatusModule.java:278 BazelStatusActionFactory.createWorkspaceStatusAction
        let action: blaze_actions::ActionRef = Arc::new(
            blaze_actions::bazel::bazel_workspace_status_module::BazelWorkspaceStatusAction::new(
                artifacts.stable_artifact.clone(),
                artifacts.volatile_artifact.clone(),
                self.workspace_status_user_name.clone(),
                self.workspace_status_host_name.clone(),
            ),
        );
        WorkspaceStatusValue {
            actions: vec![action],
            stable_artifact: artifacts.stable_artifact.clone(),
            volatile_artifact: artifacts.volatile_artifact.clone(),
        }
    }

    /// Java `env.getValue(WorkspaceStatusValue.BUILD_INFO_KEY)`: the stable and volatile
    /// workspace status artifacts.
    ///
    /// PORT: Java's `WorkspaceStatusFunction` asks `SkyframeExecutor.createWorkspaceStatusAction`
    /// for the action (`BazelStatusActionFactory`, which names the files) and keeps its outputs.
    /// Analysis reads only the two artifacts, so they are made here exactly as the action
    /// factory's environment makes them; the action (it needs the client's user and host) is
    /// the build command's.
    // Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusFunction.java:38 WorkspaceStatusFunction.compute
    pub fn get_workspace_status_artifacts(&self) -> &WorkspaceStatusArtifacts {
        self.workspace_status.get_or_init(|| {
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1491 SkyframeExecutor.createWorkspaceStatusAction
            // (directories.getBuildDataDirectory(ruleClassProvider.getRunfilesPrefix())).
            let root = ArtifactRoot::as_derived_root(
                &self.directories.exec_root,
                RootType::OUTPUT,
                &[&format!("{}-out", self.directories.product_name)],
            );
            let owner = || {
                ArtifactOwner::ActionLookupKey(ActionLookupKeyRef::new(
                    blaze_actions::analysis::workspace_status_action::BUILD_INFO_KEY,
                ))
            };
            let generating_action_key = ActionLookupData::create(
                ActionLookupKeyRef::new(
                    blaze_actions::analysis::workspace_status_action::BUILD_INFO_KEY,
                ),
                0,
            );
            if let Some(factory) = self.workspace_status_action_factory.get() {
                // workspaceStatusActionFactory.createWorkspaceStatusAction(new
                // WorkspaceStatusAction.Environment() { createStableArtifact,
                // createVolatileArtifact }).
                struct Environment<'a> {
                    services: &'a AnalysisServices,
                    root: &'a ArtifactRoot,
                    owner: &'a dyn Fn() -> ArtifactOwner,
                }
                impl blaze_actions::analysis::workspace_status_action::WorkspaceStatusActionEnvironment
                    for Environment<'_>
                {
                    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1500 SkyframeExecutor.createWorkspaceStatusAction
                    fn create_stable_artifact(&self, name: &str) -> blaze_actions::Artifact {
                        self.services.artifact_factory.get_derived_artifact(
                            &PathFragment::create(name),
                            self.root,
                            (self.owner)(),
                        )
                    }

                    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1506 SkyframeExecutor.createWorkspaceStatusAction
                    fn create_volatile_artifact(&self, name: &str) -> blaze_actions::Artifact {
                        self.services.artifact_factory.get_constant_metadata_artifact(
                            &PathFragment::create(name),
                            self.root,
                            (self.owner)(),
                        )
                    }
                }
                let action = factory.create_workspace_status_action(&Environment {
                    services: self,
                    root: &root,
                    owner: &owner,
                });
                let stable_artifact = action.get_stable_status();
                let volatile_artifact = action.get_volatile_status();
                for output in [&stable_artifact, &volatile_artifact] {
                    output.set_generating_action_key(generating_action_key.clone());
                }
                let action: blaze_actions::ActionRef = action;
                let _ = self.workspace_status_action.set(action);
                return WorkspaceStatusArtifacts {
                    stable_artifact,
                    volatile_artifact,
                };
            }
            // Java: com/google/devtools/build/lib/bazel/BazelWorkspaceStatusModule.java:278 BazelStatusActionFactory.createWorkspaceStatusAction
            let stable_artifact = self.artifact_factory.get_derived_artifact(
                &PathFragment::create("stable-status.txt"),
                &root,
                owner(),
            );
            let volatile_artifact = self.artifact_factory.get_constant_metadata_artifact(
                &PathFragment::create("volatile-status.txt"),
                &root,
                owner(),
            );
            for output in [&stable_artifact, &volatile_artifact] {
                output.set_generating_action_key(generating_action_key.clone());
            }
            WorkspaceStatusArtifacts {
                stable_artifact,
                volatile_artifact,
            }
        })
    }
}
