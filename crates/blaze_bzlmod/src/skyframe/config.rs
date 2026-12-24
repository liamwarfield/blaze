//! What the bzlmod SkyFunctions need from the server and the command: directories, the
//! precomputed values `BazelRepositoryModule` injects, the client environment, the downloader
//! and the repository-directory seam.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use blaze_bzlmod_model::{
    BazelCompatibilityMode, CheckDirectDepsMode, LockfileMode, ModuleOverride, NonRegistryOverride,
    RegistryFactory, RegistryFactoryImpl, RegistryFetcher, local_path_repo_spec,
};
use blaze_cmdline::RepositoryName;
use blaze_optdefs::misc::repository_options as ro;
use blaze_skyframe::{ComputeError, Environment};
use blaze_vfs::PathFragment;
use indexmap::{IndexMap, IndexSet};

use super::module_file_function::PackageLookup;
// The test stand-in BuiltinRepositoryDirectoryLookup.
#[cfg(any(test, feature = "testing"))]
use {
    super::keys::ModuleFileKey, blaze_bzlmod_model::AttributeValue,
    blaze_bzlmod_model::repo_spec::LOCAL_REPOSITORY, blaze_cmdline::repository_name::BAZEL_TOOLS,
};

/// The Bazel version modules' `bazel_compatibility` is checked against
/// (`BlazeVersionInfo.instance().getVersion()`): the release at the pin (`UPSTREAM.json`).
// Java: com/google/devtools/build/lib/analysis/BlazeVersionInfo.java:132 BlazeVersionInfo.getVersion
pub const BAZEL_VERSION: &str = "9.3.2";

/// What `ModuleFileFunction` and `BazelLockFileFunction` read of a `FileValue`.
#[derive(Clone, Copy, Debug)]
pub struct FileValueFacts {
    /// `fileValue.exists()`.
    pub exists: bool,
    /// `fileValue.isFile()`.
    pub is_file: bool,
}

/// `env.getValue(FileValue.key(RootedPath.toRootedPath(root, relative)))`: the dependency through
/// which an edit of a module file, an included file, a patch or the lockfile invalidates the
/// function that read it.
///
/// PORT: the `FILE` key lives in blaze_sky_loading, which this crate cannot name (I2 item X3); the
/// repository setup installs a lookup that requests it (blaze_repo_rules `setup`). The default,
/// [`DirectFileValueLookup`], serves the evaluators of the dev binaries and tests, which have no
/// `FILE` function.
pub trait FileValueLookup: Send + Sync {
    /// `None` when the value is missing or in error (Java's `getValue` returns null).
    fn file_value(
        &self,
        root: &Path,
        relative: &PathFragment,
        env: &mut Environment<'_>,
    ) -> Result<Option<FileValueFacts>, ComputeError>;
}

/// The facts of a direct stat (following symbolic links, as `FileValue` does), for evaluators
/// without a `FILE` function (dev binaries, tests). Not used by a Bazel command.
pub struct DirectFileValueLookup;

impl FileValueLookup for DirectFileValueLookup {
    fn file_value(
        &self,
        root: &Path,
        relative: &PathFragment,
        _env: &mut Environment<'_>,
    ) -> Result<Option<FileValueFacts>, ComputeError> {
        let path = root.join(super::platform_path(relative.get_path_string()));
        Ok(Some(FileValueFacts {
            exists: path.exists(),
            is_file: path.is_file(),
        }))
    }
}

/// Finds the directory of a fetched repository (Java: `RepositoryDirectoryValue` of
/// `RepositoryDirectoryValue.key(name)`, cast to `Success`, `.root()`). `Ok(None)` when a
/// dependency is unavailable (Java returns null).
///
/// PORT: REPOSITORY_DIRECTORY (`RepositoryFetchFunction`) is ported in blaze_repo_rules, which
/// this crate cannot see. This seam lets `ModuleFileFunction` read the MODULE.bazel of modules
/// with non-registry overrides: the binary installs blaze_repo_rules setup.rs
/// RepositoryDirectoryFunctionLookup, tests [`BuiltinRepositoryDirectoryLookup`].
pub trait RepositoryDirectoryLookup: Send + Sync {
    fn repo_root(
        &self,
        name: &RepositoryName,
        env: &mut Environment<'_>,
    ) -> Result<Option<PathBuf>, ComputeError>;
}

/// The repositories Blaze can locate without fetching: `@bazel_tools` (the install base's
/// `embedded_tools`) and modules with a `local_path_override` (from MODULE.bazel or
/// `--override_module`, whose `local_repository` path is relative to the workspace root).
/// Every other repository panics.
///
/// A test and dev-binary stand-in; the product type is blaze_repo_rules
/// `RepositoryDirectoryFunctionLookup`.
#[derive(Debug, Clone)]
// PORT: test stand-in for RepositoryDirectoryFunction (RepoDefinitionFunction, RepositoryFetchFunction), the binary uses blaze_repo_rules setup.rs RepositoryDirectoryFunctionLookup.
#[cfg(any(test, feature = "testing"))]
pub struct BuiltinRepositoryDirectoryLookup {
    /// `<install_base>/embedded_tools`.
    pub embedded_tools: PathBuf,
    pub workspace_root: PathBuf,
}

#[cfg(any(test, feature = "testing"))]
impl RepositoryDirectoryLookup for BuiltinRepositoryDirectoryLookup {
    fn repo_root(
        &self,
        name: &RepositoryName,
        env: &mut Environment<'_>,
    ) -> Result<Option<PathBuf>, ComputeError> {
        if name == &*BAZEL_TOOLS {
            return Ok(Some(self.embedded_tools.clone()));
        }
        // Java: RepoDefinitionFunction looks the repo up in the root module's non-registry
        // overrides (ModuleFileValue.KEY_FOR_ROOT_MODULE) to avoid a cycle through
        // BAZEL_DEP_GRAPH. The overrides include --override_module.
        let Some(root) = env.get_value(ModuleFileKey::key_for_root_module())? else {
            return Ok(None);
        };
        let root = root.as_root();
        let override_ = root
            .non_registry_override_canonical_repo_to_module_name
            .get(name)
            .and_then(|module_name| root.overrides.get(module_name));
        let Some(ModuleOverride::NonRegistry(non_registry_override)) = override_ else {
            panic!(
                "BuiltinRepositoryDirectoryLookup (test and dev-binary stand-in) locates only \
                 @bazel_tools and local_path_override modules, not repository {name}: \
                 RepositoryFetchFunction.compute is covered by \
                 blaze_repo_rules setup.rs RepositoryDirectoryFunctionLookup"
            );
        };
        let repo_spec = non_registry_override.repo_spec();
        if repo_spec.repo_rule_id() != Some(&*LOCAL_REPOSITORY) {
            panic!(
                "BuiltinRepositoryDirectoryLookup (test and dev-binary stand-in) locates only \
                 local_repository overrides, not repository {name} defined by {:?}: \
                 RepositoryFetchFunction.compute is covered by \
                 blaze_repo_rules setup.rs RepositoryDirectoryFunctionLookup",
                repo_spec.repo_rule_id().map(|id| id.to_string())
            );
        }
        let Some(AttributeValue::String(path)) = repo_spec.attributes().get("path") else {
            panic!(
                "BuiltinRepositoryDirectoryLookup (test and dev-binary stand-in) reads only a \
                 string path, not the one of local_repository {name}: \
                 RepositoryFetchFunction.compute is covered by \
                 blaze_repo_rules setup.rs RepositoryDirectoryFunctionLookup"
            );
        };
        // local_repository: a relative path is relative to the main repository's root.
        Ok(Some(self.workspace_root.join(super::platform_path(path))))
    }
}

/// Everything the bzlmod SkyFunctions need. Build it with
/// [`BzlmodConfig::from_repository_options`] (what `BazelRepositoryModule.beforeCommand` and
/// `getPrecomputedValues` compute) or fill it in directly (tests).
pub struct BzlmodConfig {
    /// The workspace directory (`BlazeDirectories.getWorkspace()`).
    pub workspace_root: PathBuf,
    /// The output base (holds the hidden lockfile).
    pub output_base: PathBuf,
    /// The install base (holds `embedded_tools`, the `@bazel_tools` repo).
    pub install_base: PathBuf,
    /// `ModuleFileFunction.REGISTRIES` (never empty).
    pub registries: IndexSet<String>,
    /// `RegistryFunction.MODULE_MIRRORS`.
    pub module_mirrors: IndexMap<String, IndexSet<String>>,
    /// `ModuleFileFunction.IGNORE_DEV_DEPS`.
    pub ignore_dev_deps: bool,
    /// `ModuleFileFunction.MODULE_OVERRIDES` (from `--override_module`).
    pub module_overrides: IndexMap<String, ModuleOverride>,
    /// `ModuleFileFunction.INJECTED_REPOSITORIES` (from `--inject_repository`).
    pub injected_repositories: IndexMap<String, PathFragment>,
    /// `BazelModuleResolutionFunction.CHECK_DIRECT_DEPENDENCIES`.
    pub check_direct_dependencies: CheckDirectDepsMode,
    /// `BazelModuleResolutionFunction.BAZEL_COMPATIBILITY_MODE`.
    pub bazel_compatibility_mode: BazelCompatibilityMode,
    /// `BazelLockFileFunction.LOCKFILE_MODE`.
    pub lockfile_mode: LockfileMode,
    /// `YankedVersionsUtil.ALLOWED_YANKED_VERSIONS`.
    pub allowed_yanked_versions: Vec<String>,
    /// `RepositoryDirectoryValue.VENDOR_DIRECTORY` (absolute).
    pub vendor_directory: Option<PathBuf>,
    /// `RegistryFunction.LAST_INVALIDATION`.
    pub last_registry_invalidation: SystemTime,
    /// The client environment (`ClientEnvironmentFunction`).
    pub client_env: Arc<IndexMap<String, String>>,
    /// Downloads registry files (`DownloadManager.downloadAndReadOneUrlForBzlmod`).
    pub registry_fetcher: Arc<dyn RegistryFetcher>,
    /// Creates registries for `RegistryFunction` (`RegistryFactoryImpl` in Bazel).
    pub registry_factory: Arc<dyn RegistryFactory>,
    /// `BlazeVersionInfo.instance().getVersion()`; empty disables `bazel_compatibility` checks.
    pub bazel_version: String,
    /// `ModuleFileFunction`'s built-in modules (see [`builtin_modules`]).
    pub builtin_modules: IndexMap<String, NonRegistryOverride>,
    /// `FileValue` dependencies (FILE seam).
    pub file_value_lookup: Arc<dyn FileValueLookup>,
    /// Where fetched repositories are (REPOSITORY_DIRECTORY seam).
    pub repository_directory_lookup: Arc<dyn RepositoryDirectoryLookup>,
    /// Whether a package exists and under which root (PACKAGE_LOOKUP seam). The default,
    /// [`BuiltinPackageLookup`], is only right with the default `--package_path` and no
    /// `--deleted_packages`.
    pub package_lookup: Arc<dyn PackageLookup>,
}

/// An `AbruptExitException` raised while computing the configuration.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct BzlmodConfigError {
    pub message: String,
    /// `FailureDetails.ExternalRepository.Code` name, e.g. "UNKNOWN_REGISTRY".
    pub code: &'static str,
}

/// The modules treated as implicit dependencies of every other module, as non-registry
/// overrides.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleFileFunction.java:1011 ModuleFileFunction.getBuiltinModules
pub fn builtin_modules() -> IndexMap<String, NonRegistryOverride> {
    IndexMap::from([(
        "bazel_tools".to_string(),
        NonRegistryOverride::bazel_tools_override(),
    )])
}

/// `RepositoryOptions.CheckDirectDepsMode` as the model's enum.
pub fn check_direct_deps_mode(mode: ro::CheckDirectDepsMode) -> CheckDirectDepsMode {
    match mode {
        ro::CheckDirectDepsMode::OFF => CheckDirectDepsMode::Off,
        ro::CheckDirectDepsMode::WARNING => CheckDirectDepsMode::Warning,
        ro::CheckDirectDepsMode::ERROR => CheckDirectDepsMode::Error,
    }
}

/// `RepositoryOptions.BazelCompatibilityMode` as the model's enum.
pub fn bazel_compatibility_mode(mode: ro::BazelCompatibilityMode) -> BazelCompatibilityMode {
    match mode {
        ro::BazelCompatibilityMode::ERROR => BazelCompatibilityMode::Error,
        ro::BazelCompatibilityMode::WARNING => BazelCompatibilityMode::Warning,
        ro::BazelCompatibilityMode::OFF => BazelCompatibilityMode::Off,
    }
}

/// `RepositoryOptions.LockfileMode` as the model's enum.
pub fn lockfile_mode(mode: ro::LockfileMode) -> LockfileMode {
    match mode {
        ro::LockfileMode::OFF => LockfileMode::Off,
        ro::LockfileMode::UPDATE => LockfileMode::Update,
        ro::LockfileMode::REFRESH => LockfileMode::Refresh,
        ro::LockfileMode::ERROR => LockfileMode::Error,
    }
}

/// Ensures that base URLs aren't duplicated even after /-delimited segments are appended.
// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:683 BazelRepositoryModule.normalizeBaseUrl
fn normalize_base_url(base_url: &str) -> String {
    base_url.trim_end_matches('/').to_string()
}

// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:689 BazelRepositoryModule.normalizeBaseUrls
fn normalize_base_urls(base_urls: &[String]) -> IndexSet<String> {
    base_urls.iter().map(|u| normalize_base_url(u)).collect()
}

/// If the given path is absolute, leave it as it is. If relative, it is relative to the current
/// working directory. If it starts with `%workspace%`, it is relative to the workspace root.
// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:700 BazelRepositoryModule.getAbsolutePath
fn get_absolute_path(path: &str, workspace_root: &Path, working_directory: &Path) -> String {
    // `Path.getPathString()`: the internal string of the platform path.
    let mut path = path.replace("%workspace%", &super::path_string(workspace_root));
    if !PathFragment::is_absolute_str(&path) {
        path = PathFragment::create(&super::path_string(working_directory))
            .get_relative_str(&path)
            .get_path_string()
            .to_string();
    }
    path
}

/// The registries of `--registries` (Bazel's default ones when it is empty) and the mirrors of
/// each from `--module_mirrors`; a mirror for a registry that is not among them is refused
/// (UNKNOWN_REGISTRY). The runtime's module calls this in its `beforeCommand` (blaze_runtime
/// `bazel_modules.rs`), [`BzlmodConfig::from_repository_options`] for the values.
// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:618 BazelRepositoryModule.beforeCommand
#[allow(clippy::type_complexity)]
pub fn registries_and_module_mirrors(
    repo_options: &ro::RepositoryOptions,
) -> Result<(IndexSet<String>, IndexMap<String, IndexSet<String>>), BzlmodConfigError> {
    let registries: IndexSet<String> = if !repo_options.registries.is_empty() {
        normalize_base_urls(&repo_options.registries)
    } else {
        blaze_bzlmod_model::DEFAULT_REGISTRIES
            .iter()
            .map(|s| s.to_string())
            .collect()
    };
    let module_mirrors: IndexMap<String, IndexSet<String>> =
        if !repo_options.module_mirrors.is_empty() {
            // Last wins semantics allow previous settings to be overridden.
            let mut registry_to_mirrors: IndexMap<String, IndexSet<String>> = IndexMap::new();
            for (registry, mirrors) in &repo_options.module_mirrors {
                registry_to_mirrors
                    .insert(normalize_base_url(registry), normalize_base_urls(mirrors));
            }
            // The key "" returned by the option conversion defines mirrors for all registries
            // that don't have their own explicitly defined.
            let unknown_registries: Vec<&str> = registry_to_mirrors
                .keys()
                .filter(|k| !k.is_empty() && !registries.contains(*k))
                .map(|k| k.as_str())
                .collect();
            if !unknown_registries.is_empty() {
                return Err(BzlmodConfigError {
                    message: format!(
                        "--module_mirrors references registries not listed in --registries: {}",
                        unknown_registries.join(", ")
                    ),
                    code: "UNKNOWN_REGISTRY",
                });
            }
            let default_mirrors = registry_to_mirrors.get("").cloned().unwrap_or_default();
            registries
                .iter()
                .map(|registry| {
                    (
                        registry.clone(),
                        registry_to_mirrors
                            .get(registry)
                            .cloned()
                            .unwrap_or_else(|| default_mirrors.clone()),
                    )
                })
                .collect()
        } else {
            // DEFAULT_MODULE_MIRRORS
            IndexMap::new()
        };
    Ok((registries, module_mirrors))
}

impl BzlmodConfig {
    /// The parts of `BazelRepositoryModule.beforeCommand` and `getPrecomputedValues` that
    /// produce the values the bzlmod functions read.
    ///
    /// `nonstrict_repo_env` is `CommandEnvironment.getNonstrictRepoEnv()` (the environment
    /// registries see); `client_env` is the client environment.
    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:276 BazelRepositoryModule.beforeCommand
    pub fn from_repository_options(
        repo_options: &ro::RepositoryOptions,
        workspace_root: &Path,
        working_directory: &Path,
        output_base: &Path,
        install_base: &Path,
        client_env: IndexMap<String, String>,
        nonstrict_repo_env: IndexMap<String, String>,
        registry_fetcher: Arc<dyn RegistryFetcher>,
        repository_directory_lookup: Arc<dyn RepositoryDirectoryLookup>,
        package_lookup: Arc<dyn PackageLookup>,
    ) -> Result<BzlmodConfig, BzlmodConfigError> {
        // PORT: --override_repository (REPOSITORY_OVERRIDES) belongs to RepoDefinitionFunction,
        // which is not ported here.
        let mut injection_map: IndexMap<String, PathFragment> = IndexMap::new();
        for injection in &repo_options.repository_injections {
            if injection.path.is_empty() {
                injection_map.shift_remove(&injection.apparent_name);
                continue;
            }
            let repo_path = get_absolute_path(&injection.path, workspace_root, working_directory);
            injection_map.insert(
                injection.apparent_name.clone(),
                PathFragment::create(&repo_path),
            );
        }

        let mut module_override_map: IndexMap<String, ModuleOverride> = IndexMap::new();
        for override_ in &repo_options.module_overrides {
            if override_.path.is_empty() {
                module_override_map.shift_remove(&override_.module_name);
                continue;
            }
            let module_path = get_absolute_path(&override_.path, workspace_root, working_directory);
            module_override_map.insert(
                override_.module_name.clone(),
                ModuleOverride::NonRegistry(NonRegistryOverride::new(local_path_repo_spec(
                    &module_path,
                ))),
            );
        }

        let vendor_directory = repo_options
            .vendor_directory
            .as_ref()
            .map(|v| workspace_root.join(super::platform_path(v.get().get_path_string())));
        // The external and vendor symlinks of beforeCommand are made by the runtime's module
        // (blaze_runtime bazel_modules.rs, BazelRepositoryModule::before_command).

        let (registries, module_mirrors) = registries_and_module_mirrors(repo_options)?;

        // PORT: skipped (rust-idiom): a server-lifetime settable holder; the repository functions are made per command and capture its value (BazelRepositoryModule.java:138/:140); IncludeScanningModule's two holders: see crates/blaze_rules/src/includescanning: MutableSupplier.<init>, MutableSupplier.get, MutableSupplier.set, MutableSupplier.toString
        // Java: com/google/devtools/build/lib/skyframe/MutableSupplier.java:24 MutableSupplier
        let nonstrict_repo_env = Arc::new(nonstrict_repo_env);
        let registry_factory: Arc<dyn RegistryFactory> =
            Arc::new(RegistryFactoryImpl::new(Box::new(move || {
                (*nonstrict_repo_env).clone()
            })));

        Ok(BzlmodConfig {
            workspace_root: workspace_root.to_path_buf(),
            output_base: output_base.to_path_buf(),
            install_base: install_base.to_path_buf(),
            registries,
            module_mirrors,
            ignore_dev_deps: repo_options.ignore_dev_dependency,
            module_overrides: module_override_map,
            injected_repositories: injection_map,
            check_direct_dependencies: check_direct_deps_mode(
                repo_options.check_direct_dependencies,
            ),
            bazel_compatibility_mode: bazel_compatibility_mode(
                repo_options.bazel_compatibility_mode,
            ),
            lockfile_mode: lockfile_mode(repo_options.lockfile_mode),
            allowed_yanked_versions: repo_options.allowed_yanked_versions.clone(),
            vendor_directory,
            // PORT: Java keeps the previous command's value unless an hour has passed; the
            // executor replaces this one with that value when the server keeps a graph
            // (blaze_sky_top incremental.rs, last_registry_invalidation).
            last_registry_invalidation: clock_now(),
            client_env: Arc::new(client_env),
            registry_fetcher,
            registry_factory,
            bazel_version: BAZEL_VERSION.to_string(),
            builtin_modules: builtin_modules(),
            file_value_lookup: Arc::new(DirectFileValueLookup),
            repository_directory_lookup,
            package_lookup,
        })
    }
}

/// `clock.now()` of the command's clock: `Instant.ofEpochMilli(currentTimeMillis())`, a time in
/// whole milliseconds (`RegistryFunction.LAST_INVALIDATION` prints it).
// Java: com/google/devtools/build/lib/clock/Clock.java:35 Clock.now
pub fn clock_now() -> SystemTime {
    use blaze_events::Clock as _;
    let millis = blaze_events::JavaClock.current_time_millis();
    std::time::UNIX_EPOCH + std::time::Duration::from_millis(u64::try_from(millis).unwrap_or(0))
}
