//! Assembling an evaluator that can fetch repositories and evaluate module extensions: the part
//! of `BazelRepositoryModule.beforeCommand` and `SkyframeExecutor` setup that the dev driver
//! (`blaze-fetch-dev`) and the tests share.
//!
//! PORT: not a Bazel class. The runtime's `fetch` / `sync` / `build` commands will do the same
//! from their `CommandEnvironment`.

use std::os::unix::ffi::OsStrExt as _;
use std::path::Path as StdPath;
use std::path::PathBuf;
use std::sync::Arc;

use blaze_bzlmod::registry_fetcher::DownloadManagerRegistryFetcher;
use blaze_bzlmod::skyframe::BzlmodConfig;
use blaze_bzlmod::skyframe::register_bzlmod_functions;
use blaze_bzlmod_model::LockfileMode;
use blaze_events::Event;
use blaze_events::ExtendedEventHandler;
use blaze_optdefs::command::common_command_options::CommonCommandOptions;
use blaze_optdefs::misc::auth_and_tls_options::AuthAndTLSOptions;
use blaze_optdefs::misc::local_execution_options::LocalExecutionOptions;
use blaze_optdefs::misc::repository_options::RepositoryOptions;
use blaze_repo_fetch::authandtls::Credentials;
use blaze_repo_fetch::cache::local_repo_contents_cache::LocalRepoContentsCache;
use blaze_repo_fetch::cache::repository_cache::RepositoryCache;
use blaze_repo_fetch::downloader::download_manager::CredentialFactory;
use blaze_repo_fetch::downloader::download_manager::DownloadManager;
use blaze_repo_fetch::downloader::http_downloader::DelegatingDownloader;
use blaze_repo_fetch::downloader::http_downloader::HttpDownloader;
use blaze_repo_fetch::downloader::url_rewriter::UrlRewriter;
use blaze_sky_loading::directories::LoadingDirectories;
use blaze_sky_loading::skyframe_executor::LoadingFunctionsConfig;
use blaze_sky_loading::skyframe_executor::inject_loading_precomputed;
use blaze_sky_loading::skyframe_executor::register_loading_functions;
use blaze_skyframe::Evaluator;
use blaze_skyframe::EvaluatorBuilder;
use blaze_starlark::StarlarkSemantics;
use blaze_util::string_encoding::internal_to_platform;
use blaze_util::string_encoding::platform_to_internal;
use blaze_vfs::DigestHashFunction;
use blaze_vfs::FileSystemRef;
use blaze_vfs::Path;
use blaze_vfs::PathFragment;
use blaze_vfs::unix_file_system::UnixFileSystem;
use indexmap::IndexMap;

use crate::external_repos::BzlmodExternalRepos;
use crate::registration::RepoPrecomputedValues;
use crate::registration::bazel_starlark_environment;
use crate::registration::inject_repo_precomputed;
use crate::registration::register_repo_rules_functions;
use crate::registration::repository_fetch_function;
use crate::services::RepoServices;

/// Everything [`create_evaluator`] needs.
pub struct FetchSetup<'a> {
    pub workspace: &'a StdPath,
    pub working_directory: &'a StdPath,
    pub output_base: &'a StdPath,
    pub install_base: &'a StdPath,
    pub repo_options: &'a RepositoryOptions,
    pub client_env: IndexMap<String, String>,
    /// Java `CommandEnvironment.getRepoEnv()`.
    pub repo_env: IndexMap<String, String>,
    /// Java `CommandEnvironment.getNonstrictRepoEnv()`.
    pub nonstrict_repo_env: IndexMap<String, String>,
    pub precomputed: RepoPrecomputedValues,
    pub reporter: Arc<dyn ExtendedEventHandler>,
}

/// The command inputs of `BazelRepositoryModule.beforeCommand` and `CommandEnvironment.<init>`
/// that [`FetchSetup`] does not carry (it was written before they were wired): pass them to
/// [`prepare_repository_functions_with`] / [`create_evaluator_with`].
///
/// `Default` is a command without these inputs: no output user root (see
/// [`CommandInputs::output_user_root`]), the option defaults of `CommonCommandOptions` and
/// `AuthAndTLSOptions`, and no `LocalExecutionOptions`.
#[derive(Clone, Copy, Default)]
pub struct CommandInputs<'a> {
    /// Java `env.getDirectories().getServerDirectories().getOutputUserRoot()`
    /// (`--output_user_root`), under which the default repository cache lives.
    ///
    /// PORT: `None` is for callers of the older entry points, which have no output user root.
    /// The default cache location is then derived only when the output base is the client's
    /// default `<output_user_root>/<md5(workspace)>` (blaze.cc `GetOutputBase`), whose parent is
    /// the output user root; with any other `--output_base` and no `--repository_cache` the
    /// setup fails instead of guessing.
    pub output_user_root: Option<&'a StdPath>,
    /// Java `CommandEnvironment`'s `CommonCommandOptions` (the `--http_*` options of the
    /// `HttpDownloader`); `None` is the options' defaults.
    pub common_command_options: Option<&'a CommonCommandOptions>,
    /// Java `env.getOptions().getOptions(AuthAndTLSOptions.class)` (`--credential_helper`);
    /// `None` is the options' defaults.
    pub auth_and_tls_options: Option<&'a AuthAndTLSOptions>,
    /// Java `cmdEnv.getOptions().getOptions(LocalExecutionOptions.class)`, which is null for a
    /// command without these options (`ProcessWrapper.fromCommandEnvironment`).
    pub local_execution_options: Option<&'a LocalExecutionOptions>,
}

/// The evaluator and the lockfile mode (for `blaze_bzlmod::skyframe::after_command`).
pub struct FetchEvaluator {
    pub evaluator: Evaluator,
    pub lockfile_mode: LockfileMode,
}

fn to_path(fs: &FileSystemRef, p: &StdPath) -> Path {
    // The client hands the server platform strings; Java holds them as internal strings.
    Path::create(
        PathFragment::create(&platform_to_internal(p.as_os_str())),
        fs,
    )
}

/// Java `BazelRepositoryModule.beforeCommand` (caches, download manager, repo env, process
/// wrapper, overrides) plus the Skyframe function registrations of the bzlmod, loading and
/// repository functions. `rule_set_objects`: the rule sets' objects of the Starlark
/// environment.
///
/// `starlark_semantics`: PORT: this stand-alone evaluator's own injection of
/// `PrecomputedValue.STARLARK_SEMANTICS`; it stands for SkyframeExecutor.preparePackageLoading's
/// (SkyframeExecutor.java:1723 calls setStarlarkSemantics, :1525) for that evaluator.
pub fn create_evaluator(
    setup: FetchSetup<'_>,
    starlark_semantics: StarlarkSemantics,
    rule_set_objects: blaze_packages::builtins::RuleSetObjects,
) -> Result<FetchEvaluator, String> {
    create_evaluator_with(
        setup,
        &CommandInputs::default(),
        starlark_semantics,
        rule_set_objects,
    )
}

/// [`create_evaluator`] with the command inputs [`FetchSetup`] does not carry.
pub fn create_evaluator_with(
    setup: FetchSetup<'_>,
    inputs: &CommandInputs<'_>,
    starlark_semantics: StarlarkSemantics,
    rule_set_objects: blaze_packages::builtins::RuleSetObjects,
) -> Result<FetchEvaluator, String> {
    let RepositoryFunctions {
        directories,
        services,
        bzlmod_config,
        repository_overrides,
        repo_contents_cache_path,
    } = prepare_repository_functions_with(
        &setup,
        inputs,
        UnixFileSystem::create(DigestHashFunction::Sha256),
    )
    .map_err(|e| e.message)?;
    let lockfile_mode = bzlmod_config.lockfile_mode;
    let rule_class_provider =
        Arc::new(blaze_packages::native_rules::RuleClassProvider::create_bazel());
    let starlark_environment = bazel_starlark_environment(&rule_class_provider, rule_set_objects);
    let fetch_function = repository_fetch_function(services.clone());
    let external_repos = Arc::new(BzlmodExternalRepos::new(fetch_function));
    let mut loading_config = LoadingFunctionsConfig::for_bazel(
        directories,
        external_repos,
        Arc::new(LoadingFunctionsConfig::default_native_registry()),
        starlark_environment,
        rule_class_provider,
    );
    loading_config.repo_contents_cache_path = repo_contents_cache_path;

    let builder = register_bzlmod_functions(EvaluatorBuilder::new(), Arc::new(bzlmod_config));
    let builder = register_loading_functions(builder, &loading_config);
    let builder = inject_loading_precomputed(
        builder,
        &loading_config,
        starlark_semantics,
        repository_overrides,
    );
    let builder = register_repo_rules_functions(builder, services);
    let builder = inject_repo_precomputed(builder, &setup.precomputed);
    Ok(FetchEvaluator {
        evaluator: builder.build(),
        lockfile_mode,
    })
}

/// What `BazelRepositoryModule.beforeCommand` sets up for a command's evaluator: the
/// repository services (caches, download manager, repo env, process wrapper), the Bzlmod
/// configuration and `--override_repository`.
pub struct RepositoryFunctions {
    pub directories: LoadingDirectories,
    pub services: Arc<RepoServices>,
    pub bzlmod_config: BzlmodConfig,
    pub repository_overrides: IndexMap<String, PathFragment>,
    pub repo_contents_cache_path: Option<Path>,
}

/// The `BazelRepositoryModule.beforeCommand` part of [`create_evaluator`], shared with the
/// runtime's `SkyframeExecutor`.
pub fn prepare_repository_functions(setup: &FetchSetup<'_>) -> Result<RepositoryFunctions, String> {
    prepare_repository_functions_in(setup, UnixFileSystem::create(DigestHashFunction::Sha256))
}

/// [`prepare_repository_functions`] with the paths on `fs` (the runtime's file system: paths of
/// different file system instances never compare equal or nest).
pub fn prepare_repository_functions_in(
    setup: &FetchSetup<'_>,
    fs: FileSystemRef,
) -> Result<RepositoryFunctions, String> {
    prepare_repository_functions_with(setup, &CommandInputs::default(), fs).map_err(|e| e.message)
}

/// The `AbruptExitException` of `BazelRepositoryModule.beforeCommand`: its message and the
/// `FailureDetails.ExternalRepository.Code` name of its detailed exit code (`None` for the
/// Blaze-only setup error that has no Java counterpart).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositorySetupError {
    pub message: String,
    pub code: Option<&'static str>,
}

impl RepositorySetupError {
    fn new(message: impl Into<String>, code: &'static str) -> Self {
        RepositorySetupError {
            message: message.into(),
            code: Some(code),
        }
    }
}

impl std::fmt::Display for RepositorySetupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// What `BazelRepositoryModule.beforeCommand` gives the command's download manager
/// (`setNetrcCreds`, `setUrlRewriter`, `setCredentialFactory`) and its repository functions
/// (`setTimeoutScaling`).
///
/// PORT: Java's module makes them once per command and sets them on functions that live as long
/// as the server. Blaze makes the functions with each executor a command creates (a build-phase
/// command creates two), after the module's `beforeCommand` ran; so the runtime's module
/// (blaze_runtime `bazel_modules.rs`, `BazelRepositoryModule::before_command`) leaves them in
/// [`set_command_downloads`], and every executor of the command reads them
/// ([`prepare_repository_functions_with`]).
#[derive(Clone)]
pub struct CommandDownloads {
    pub timeout_scaling: f64,
    pub netrc_creds: Option<Arc<dyn Credentials>>,
    pub url_rewriter: UrlRewriter,
    pub credential_factory: CredentialFactory,
}

/// The current command's [`CommandDownloads`] of each server, keyed by the server's output base
/// (one process may hold several servers' runtimes, as the test harnesses do): set by the
/// runtime's module once its `beforeCommand` got through the checks; removed at the start of its
/// `beforeCommand` and at the end of its `afterCommand`, so that no command reads what another
/// command's `beforeCommand` made.
static COMMAND_DOWNLOADS: parking_lot::Mutex<std::collections::BTreeMap<String, CommandDownloads>> =
    parking_lot::Mutex::new(std::collections::BTreeMap::new());

/// Sets (with `None`: removes) the current command's [`CommandDownloads`] of the server whose
/// output base is `output_base`.
pub fn set_command_downloads(output_base: &Path, downloads: Option<CommandDownloads>) {
    let key = output_base.get_path_string().to_owned();
    let mut slots = COMMAND_DOWNLOADS.lock();
    match downloads {
        Some(downloads) => {
            slots.insert(key, downloads);
        }
        None => {
            slots.remove(&key);
        }
    }
}

/// The current command's [`CommandDownloads`] of the server whose output base is `output_base`,
/// if the runtime's module set them.
pub fn command_downloads(output_base: &Path) -> Option<CommandDownloads> {
    COMMAND_DOWNLOADS
        .lock()
        .get(output_base.get_path_string())
        .cloned()
}

/// The scale of the repository functions' timeouts (`--experimental_scale_timeouts`), with the
/// warning for a factor that is not positive.
// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:310 BazelRepositoryModule.beforeCommand
pub fn repository_timeout_scaling(
    repo_options: &RepositoryOptions,
    reporter: &dyn blaze_events::EventHandler,
) -> f64 {
    if repo_options.experimental_scale_timeouts > 0.0 {
        repo_options.experimental_scale_timeouts
    } else {
        reporter.handle(&Event::warn(
            "Ignoring request to scale timeouts for repositories by a non-positive factor",
        ));
        1.0
    }
}

/// The checks of the repo contents cache's path once `repository_cache` has its paths: both the
/// output base and the cache's path must resolve, the output base must not be inside the cache,
/// and the cache must not be inside the main repo (`workspace`); in that last case the repo
/// contents cache is disabled before the exception, as Java does.
// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:338 BazelRepositoryModule.beforeCommand
pub fn check_repo_contents_cache_path(
    repository_cache: &mut RepositoryCache,
    output_base: &Path,
    workspace: Option<&Path>,
) -> Result<(), RepositorySetupError> {
    let Some(repo_contents_cache_path) = repository_cache
        .get_repo_contents_cache()
        .get_path()
        .cloned()
    else {
        return Ok(());
    };
    // Check that the repo contents cache directory, which is managed by a garbage collecting
    // idle task, does not contain the output base. Since the specified output base path may be
    // a symlink, we resolve it fully. Intermediate symlinks do not have to be checked as the
    // garbage collector ignores symlinks. We also resolve the repo contents cache directory,
    // where intermediate symlinks also don't matter since deletion only occurs under the fully
    // resolved path.
    let resolved_output_base = match output_base.resolve_symbolic_links() {
        Ok(p) => p,
        // Will be created later.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => output_base.clone(),
        Err(e) => {
            return Err(RepositorySetupError::new(
                format!("could not resolve output base: {}", io_message(e)),
                "BAD_REPO_CONTENTS_CACHE",
            ));
        }
    };
    let resolved_repo_contents_cache = match repo_contents_cache_path.resolve_symbolic_links() {
        Ok(p) => p,
        // Will be created later.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => repo_contents_cache_path.clone(),
        Err(e) => {
            return Err(RepositorySetupError::new(
                format!(
                    "could not resolve repo contents cache path: {}",
                    io_message(e)
                ),
                "BAD_REPO_CONTENTS_CACHE",
            ));
        }
    };
    if resolved_output_base.starts_with(&resolved_repo_contents_cache) {
        // This is dangerous as the repo contents cache GC may delete files in the output base.
        return Err(RepositorySetupError::new(
            format!(
                "The output base [{}] is inside the repo contents cache [{}]. This can cause \
                 spurious failures. Disable the repo contents cache with \
                 `--repo_contents_cache=`, or specify `--repo_contents_cache=<path that doesn't \
                 contain the output base>`.\n",
                resolved_output_base.get_path_string(),
                resolved_repo_contents_cache.get_path_string()
            ),
            "BAD_REPO_CONTENTS_CACHE",
        ));
    }
    if let Some(workspace) = workspace
        && repo_contents_cache_path.starts_with(workspace)
    {
        // Having the repo contents cache inside the main repo is very dangerous. During the
        // lifetime of a Bazel invocation, we treat files inside the main repo as immutable. This
        // can cause mysterious failures if we write files inside the main repo during the
        // invocation, as is often the case with the repo contents cache.
        // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:392 BazelRepositoryModule.beforeCommand
        repository_cache
            .get_repo_contents_cache_mut()
            .set_path(None);
        return Err(RepositorySetupError::new(
            format!(
                "The repo contents cache [{}] is inside the main repo [{}]. This can cause \
                 spurious failures. Disable the repo contents cache with \
                 `--repo_contents_cache=`, or specify `--repo_contents_cache=<path outside the \
                 main repo>`.\n",
                repo_contents_cache_path.get_path_string(),
                workspace.get_path_string()
            ),
            "BAD_REPO_CONTENTS_CACHE",
        ));
    }
    Ok(())
}

/// How [`prepare_command_downloads`] failed.
pub enum CommandDownloadsError {
    /// The `AbruptExitException` that `beforeCommand` throws (an unusable downloader config).
    Thrown(RepositorySetupError),
    /// The credential helpers could not be set up. The error event is reported already; Java
    /// hands the exception to `env.getBlazeModuleEnvironment().exit(...)` and returns.
    CredentialHelper(RepositorySetupError),
}

/// The netrc credentials, the URL rewriter of `--downloader_config` and the credential helpers'
/// factory of the command's download manager; `timeout_scaling` (from
/// [`repository_timeout_scaling`], which comes first in `beforeCommand`) is carried along.
/// `working_directory` is the netrc file's base (`env.getDirectories().getWorkingDirectory()`).
// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:421 BazelRepositoryModule.beforeCommand
#[allow(clippy::too_many_arguments)]
pub fn prepare_command_downloads(
    repo_options: &RepositoryOptions,
    auth_and_tls_options: &AuthAndTLSOptions,
    client_env: &IndexMap<String, String>,
    workspace: Option<&Path>,
    working_directory: Option<&Path>,
    install_base: &Path,
    fs: &FileSystemRef,
    reporter: Arc<dyn blaze_events::EventHandler>,
    timeout_scaling: f64,
) -> Result<CommandDownloads, CommandDownloadsError> {
    // The client environment holds internal strings, as in Java.
    let client_env_map: std::collections::HashMap<String, String> = client_env
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let netrc_creds =
        match UrlRewriter::new_credentials_from_netrc(&client_env_map, working_directory) {
            Ok(netrc_creds) => netrc_creds,
            Err(e) => {
                // If the credentials extraction failed, we're letting bazel try without
                // credentials.
                reporter.handle(&Event::warn(format!(
                    "Error parsing the .netrc file: {}.",
                    e.message
                )));
                None
            }
        };
    let downloader_config = repo_options.downloader_config.as_ref().map(|p| p.get());
    let url_rewriter = match workspace {
        Some(workspace) => UrlRewriter::get_downloader_url_rewriter(workspace, downloader_config),
        // Outside a workspace Java passes the null workspace on; UrlRewriter.java:91-93 returns
        // the empty rewriter without reading it when there is no config file (the root given
        // here is not read either), and UrlRewriter.java:104 dereferences it for a config file:
        // the server crashes with a NullPointerException (exit 37), as the oracle record
        // ~/.cache/blaze/work/server-5/probe-p1/oracle-p2.txt (sha256
        // e1411bf806c85c654f70b0e91881cbb72f0bc9beefd100136af252871c9ca5df, case (b): `version
        // --downloader_config=x.cfg` outside any workspace) shows.
        None => match downloader_config.filter(|p| !p.is_empty()) {
            None => UrlRewriter::get_downloader_url_rewriter(install_base, None),
            Some(_) => panic!("NullPointerException"),
        },
    };
    let url_rewriter = match url_rewriter {
        Ok(rewriter) => rewriter,
        Err(e) => {
            // It's important that the build stops ASAP, because this config file may be required
            // for security purposes, and the build must not proceed ignoring it.
            return Err(CommandDownloadsError::Thrown(RepositorySetupError::new(
                format!(
                    "Failed to parse downloader config{}: {}",
                    match &e.location {
                        Some(location) => format!(" at {location}"),
                        None => String::new(),
                    },
                    e.message
                ),
                "BAD_DOWNLOADER_CONFIG",
            )));
        }
    };

    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:448 BazelRepositoryModule.beforeCommand
    let credential_factory: CredentialFactory = {
        use blaze_repo_fetch::authandtls::credentialhelper::{
            CommandLinePathFactory, CredentialHelperCredentials, CredentialHelperEnvironment,
            CredentialHelperProvider, credential_module,
        };
        let credential_helper_environment = CredentialHelperEnvironment {
            event_reporter: reporter.clone(),
            workspace_path: workspace.cloned(),
            client_environment: client_env.clone(),
            helper_execution_timeout: auth_and_tls_options.credential_helper_timeout,
        };
        // env.getCommandLinePathFactory(): the workspace and install base roots.
        let path_factory = CommandLinePathFactory::create_for(
            fs.clone(),
            workspace.cloned(),
            Some(install_base.clone()),
        );
        // GoogleAuthUtils.newCredentialHelperProvider(environment, pathFactory, helpers).
        // Java: com/google/devtools/build/lib/authandtls/GoogleAuthUtils.java:416 GoogleAuthUtils.newCredentialHelperProvider
        let mut builder = CredentialHelperProvider::builder();
        let mut provider_error = None;
        for helper in &auth_and_tls_options.credential_helpers {
            let added = path_factory
                .create(
                    &credential_helper_environment.client_environment,
                    &helper.path,
                )
                .and_then(|path| match &helper.scope {
                    Some(scope) => builder.add(scope, path).map(|_| ()),
                    None => builder.add_default(path).map(|_| ()),
                });
            if let Err(e) = added {
                provider_error = Some(e);
                break;
            }
        }
        if let Some(e) = provider_error {
            reporter.handle(&Event::error(e.get_message()));
            return Err(CommandDownloadsError::CredentialHelper(
                RepositorySetupError::new(
                    "Error initializing credential helper",
                    "CREDENTIALS_INIT_FAILURE",
                ),
            ));
        }
        let credential_helper_provider = builder.build();
        let credential_cache = credential_module().get_credential_cache().clone();
        Arc::new(move |headers| {
            Arc::new(CredentialHelperCredentials::<
                dyn blaze_repo_fetch::authandtls::Credentials,
            >::new(
                credential_helper_provider.clone(),
                credential_helper_environment.clone(),
                credential_cache.clone(),
                Some(Arc::new(
                    blaze_repo_fetch::authandtls::StaticCredentials::new(headers.clone()),
                )),
            ))
        })
    };
    Ok(CommandDownloads {
        timeout_scaling,
        netrc_creds,
        url_rewriter,
        credential_factory,
    })
}

/// `BazelRepositoryModule.DEFAULT_CACHE_LOCATION`.
// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:138 BazelRepositoryModule.DEFAULT_CACHE_LOCATION
const DEFAULT_CACHE_LOCATION: &str = "cache/repos/v1";

/// An empty path fragment is turned into `None`; otherwise, it's treated as relative to the
/// workspace root.
// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:715 BazelRepositoryModule.toPath
fn to_workspace_path(path: &PathFragment, workspace: &Path) -> Option<Path> {
    if path.is_empty() {
        return None;
    }
    // It is important to use getWorkspace() here, not getWorkingDirectory(). (Blaze has one file
    // system for both.)
    Some(workspace.get_relative(path))
}

/// If the given path is absolute path, leave it as it is. If the given path is a relative path,
/// it is relative to the current working directory. If the given path starts with '%workspace%,
/// it is relative to the workspace root, which is the output of `bazel info workspace`.
// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:700 BazelRepositoryModule.getAbsolutePath
fn get_absolute_path(path: &str, workspace: &Path, working_directory: &Path) -> String {
    let path = path.replace("%workspace%", workspace.get_path_string());
    if !PathFragment::is_absolute_str(&path) {
        return working_directory
            .get_relative_str(&path)
            .get_path_string()
            .to_string();
    }
    path
}

/// The message of an `IOException` of the file system (Java `e.getMessage()`).
fn io_message(e: std::io::Error) -> String {
    blaze_repo_fetch::errors::IoException::from(e).get_message()
}

/// The output user root of a command whose caller did not pass one (see
/// [`CommandInputs::output_user_root`]): the parent of the client's default output base
/// `<output_user_root>/<md5(workspace)>`, and nothing for any other output base.
// Java: src/main/cpp/blaze.cc GetOutputBase / blaze_util_posix.cc:509 GetHashedBaseDir
fn output_user_root_of_default_output_base(
    workspace: &StdPath,
    output_base: &StdPath,
) -> Option<PathBuf> {
    // The C++ hashes the workspace path's bytes.
    let hashed = blaze_util::fingerprint::Fingerprint::with_digest_function(
        blaze_util::fingerprint::DigestHashFunction::Md5,
    )
    .add_bytes(workspace.as_os_str().as_bytes())
    .hex_digest_and_reset();
    if output_base.file_name().map(|n| n.as_bytes()) == Some(hashed.as_bytes()) {
        output_base.parent().map(StdPath::to_path_buf)
    } else {
        None
    }
}

/// The `HttpDownloader` of a command. The warning for a non-positive
/// `--http_timeout_scaling` is the command environment's (crates/blaze_runtime
/// `command_environment.rs`, at Java's place); here only the factor falls back to 1.
// Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:302 CommandEnvironment.<init>
fn http_downloader_from_options(
    command_options: &CommonCommandOptions,
) -> Result<HttpDownloader, RepositorySetupError> {
    let mut http_timeout_scaling = command_options.http_timeout_scaling as f32;
    if command_options.http_timeout_scaling <= 0.0 {
        http_timeout_scaling = 1.0;
    }
    if command_options.http_max_parallel_downloads <= 0 {
        // Java: blazeModuleEnvironment.exit(new AbruptExitException(... BAD_DOWNLOADER_CONFIG)).
        return Err(RepositorySetupError::new(
            "The maximum number of parallel downloads needs to be a positive number",
            "BAD_DOWNLOADER_CONFIG",
        ));
    }
    Ok(HttpDownloader::new(
        command_options.http_connector_attempts,
        command_options.http_connector_retry_max_timeout,
        command_options.http_max_parallel_downloads,
        http_timeout_scaling,
    ))
}

/// [`prepare_repository_functions_in`] with the command inputs [`FetchSetup`] does not carry.
/// An `Err` is the message of Java's `AbruptExitException`.
// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:276 BazelRepositoryModule.beforeCommand
pub fn prepare_repository_functions_with(
    setup: &FetchSetup<'_>,
    inputs: &CommandInputs<'_>,
    fs: FileSystemRef,
) -> Result<RepositoryFunctions, RepositorySetupError> {
    let repo_options = setup.repo_options;
    let reporter = &setup.reporter;
    let workspace = to_path(&fs, setup.workspace);
    let working_directory = to_path(&fs, setup.working_directory);
    let output_base = to_path(&fs, setup.output_base);

    // Java: new DownloadManager(repositoryCache.getDownloadCache(), env.getDownloaderDelegate(),
    // env.getHttpDownloader(), env.getReporter()). The download cache is taken once the
    // repository cache has its path (below); the setters keep Java's order.
    let default_command_options;
    let command_options = match inputs.common_command_options {
        Some(o) => o,
        None => {
            default_command_options =
                blaze_options::Options::<CommonCommandOptions>::get_defaults();
            &default_command_options
        }
    };
    let http_downloader = Arc::new(http_downloader_from_options(command_options)?);

    // Java: ProcessWrapper.fromCommandEnvironment(env).
    // Java: com/google/devtools/build/lib/runtime/ProcessWrapper.java:72 ProcessWrapper.fromCommandEnvironment
    let process_wrapper_kill_delay = inputs
        .local_execution_options
        .map(LocalExecutionOptions::get_local_sigkill_grace_seconds);
    let process_wrapper_graceful_sigterm = inputs
        .local_execution_options
        .is_some_and(|o| o.process_wrapper_graceful_sigterm);

    // if (repoOptions.repositoryDownloaderRetries >= 0) downloadManager.setRetries(...)
    let retries = (repo_options.repository_downloader_retries >= 0)
        .then_some(repo_options.repository_downloader_retries);

    // What the runtime's module made in this command's beforeCommand (see [`CommandDownloads`]).
    // A caller without the module (the fetch evaluator, tests) runs the same code here instead.
    let command_downloads = command_downloads(&output_base);
    let timeout_scaling = match &command_downloads {
        Some(downloads) => downloads.timeout_scaling,
        None => repository_timeout_scaling(repo_options, &**reporter),
    };

    // The repository cache (Java `repositoryCache.setPath(...)`): `--repository_cache` (relative
    // to the workspace), else `<output_user_root>/cache/repos/v1`.
    // PORT: the runtime's commands always pass the server's output user root (blaze_runtime
    // query.rs and info.rs). Only a caller without one (blaze_repo_rules' blaze-fetch-dev and
    // create_evaluator, the test harnesses that build an executor or a fetch evaluator
    // directly) takes it from a default output base, and otherwise gets the Blaze-only refusal
    // below; no shipped command reaches it.
    let mut repository_cache = RepositoryCache::new();
    match &repo_options.repository_cache {
        Some(p) => repository_cache.set_path(to_workspace_path(p.get(), &workspace)),
        None => {
            let output_user_root = match inputs.output_user_root {
                Some(root) => root.to_path_buf(),
                None => output_user_root_of_default_output_base(setup.workspace, setup.output_base)
                    .ok_or_else(|| RepositorySetupError {
                        code: None,
                        message: format!(
                            "blaze: the default repository cache is \
                         <output_user_root>/{DEFAULT_CACHE_LOCATION}, but this command was set \
                         up without an output user root and its output base [{}] is not the \
                         default one. Pass --repository_cache=<path> (or --repository_cache= to \
                         disable the cache).",
                            platform_to_internal(setup.output_base.as_os_str())
                        ),
                    })?,
            };
            repository_cache.set_path(Some(
                to_path(&fs, &output_user_root).get_relative_str(DEFAULT_CACHE_LOCATION),
            ));
        }
    }
    repository_cache
        .get_download_cache_mut()
        .set_hardlink(repo_options.use_hardlinks);
    // Note that the repo contents cache stuff has to happen _after_ the repo cache stuff, because
    // the specific settings about the repo contents cache might overwrite the repo cache
    // settings. In particular, if `--repo_contents_cache` is not set (it's null), we use whatever
    // default set by `repositoryCache.setPath(...)`.
    if let Some(p) = &repo_options.repo_contents_cache {
        repository_cache
            .get_repo_contents_cache_mut()
            .set_path(to_workspace_path(p.get(), &workspace));
    }
    // The module made the checks in this command's beforeCommand when it left the command's
    // downloads.
    if command_downloads.is_none() {
        check_repo_contents_cache_path(&mut repository_cache, &output_base, Some(&workspace))?;
    }
    let repo_contents_cache_path = repository_cache
        .get_repo_contents_cache()
        .get_path()
        .cloned();
    // PORT: BazelRepositoryModule.java:560-610 (the symlinks under the external directory) runs
    // in the module's beforeCommand for every command (blaze_runtime bazel_modules.rs
    // BazelRepositoryModule::before_command), not with the executor.
    let mut repo_contents_cache = LocalRepoContentsCache::new();
    repo_contents_cache.set_path(repo_contents_cache_path.clone());
    // PORT: the shared lock of the repo contents cache (acquireSharedLock) and its garbage
    // collection idle task belong to the runtime's BazelRepositoryModule.beforeCommand, which
    // takes the lock for the command, and afterCommand, which releases it (blaze_runtime
    // `bazel_modules.rs`); the repository functions do not hold it, so a graph kept between
    // commands does not keep it either.

    // env.getDownloaderDelegate(): the remote downloader when the remote module set one.
    let delegating_downloader = DelegatingDownloader::new(http_downloader.clone());
    if let Some(remote_downloader) = crate::repository::remote_helpers::remote_downloader() {
        delegating_downloader.set_delegate(Some(remote_downloader(http_downloader.clone())));
    }
    let mut download_manager = DownloadManager::new(
        repository_cache.get_download_cache().clone(),
        Arc::new(delegating_downloader),
        http_downloader,
        reporter.clone(),
    );
    download_manager.set_disable_download(repo_options.disable_download);
    if let Some(retries) = retries {
        download_manager.set_retries(retries);
    }

    let downloads = match command_downloads {
        Some(downloads) => downloads,
        None => {
            let default_auth_and_tls_options;
            let auth_and_tls_options = match inputs.auth_and_tls_options {
                Some(o) => o,
                None => {
                    default_auth_and_tls_options =
                        blaze_options::Options::<AuthAndTLSOptions>::get_defaults();
                    &default_auth_and_tls_options
                }
            };
            let event_reporter: Arc<dyn blaze_events::EventHandler> = reporter.clone();
            prepare_command_downloads(
                repo_options,
                auth_and_tls_options,
                &setup.client_env,
                Some(&workspace),
                Some(&working_directory),
                &to_path(&fs, setup.install_base),
                &fs,
                event_reporter,
                timeout_scaling,
            )
            .map_err(|e| match e {
                CommandDownloadsError::Thrown(e) | CommandDownloadsError::CredentialHelper(e) => e,
            })?
        }
    };
    download_manager.set_netrc_creds(downloads.netrc_creds);
    download_manager.set_url_rewriter(Some(downloads.url_rewriter));
    download_manager.set_credential_factory(downloads.credential_factory);

    download_manager.set_distdir(
        repo_options
            .experimental_distdir
            .iter()
            .map(|path| {
                let path = path.get();
                if path.is_absolute() {
                    Path::create(path.clone(), &fs)
                } else {
                    workspace.get_relative(path)
                }
            })
            .collect(),
    );
    let download_manager = Arc::new(download_manager);

    let install_base = to_path(&fs, setup.install_base);
    // Java ProcessWrapper.fromCommandEnvironment: `<install_base>/process-wrapper`.
    let process_wrapper = install_base.get_child("process-wrapper");
    let directories = LoadingDirectories {
        workspace: workspace.clone(),
        output_base,
        install_base,
    };
    let services = Arc::new(RepoServices {
        syscall_cache: Default::default(),
        directories: directories.clone(),
        repo_env: Arc::new(setup.repo_env.clone()),
        nonstrict_repo_env: Arc::new(setup.nonstrict_repo_env.clone()),
        download_manager: Some(download_manager.clone()),
        timeout_scaling,
        process_wrapper: process_wrapper.exists().then_some(process_wrapper),
        process_wrapper_kill_delay,
        process_wrapper_graceful_sigterm,
        repo_contents_cache: Arc::new(repo_contents_cache),
        // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:654 BazelRepositoryModule.beforeCommand
        remote_repo_contents_cache:
            crate::repository::remote_helpers::create_remote_repo_contents_cache(),
        // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:658 BazelRepositoryModule.beforeCommand
        remote_executor: crate::repository::remote_helpers::create_repository_remote_executor(),
    });

    // Java: moduleFileFunction / repoSpecFunction / yankedVersionsFunction
    // .setDownloadManager(downloadManager): the registries download through the same manager.
    // Java: com/google/devtools/build/lib/bazel/bzlmod/RepoSpecFunction.java:77 RepoSpecFunction.setDownloadManager
    // Java: com/google/devtools/build/lib/bazel/bzlmod/YankedVersionsFunction.java:65 YankedVersionsFunction.setDownloadManager
    let fetcher = Arc::new(DownloadManagerRegistryFetcher::new(download_manager));
    let bzlmod_config = BzlmodConfig::from_repository_options(
        repo_options,
        setup.workspace,
        setup.working_directory,
        setup.output_base,
        setup.install_base,
        setup.client_env.clone(),
        setup.nonstrict_repo_env.clone(),
        fetcher,
        Arc::new(RepositoryDirectoryFunctionLookup),
        Arc::new(PackageLookupFunctionLookup),
    )
    .map_err(|e| RepositorySetupError::new(e.message.clone(), e.code))?;
    let mut bzlmod_config = bzlmod_config;
    bzlmod_config.file_value_lookup = Arc::new(FileValueFunctionLookup { fs: fs.clone() });

    // `--override_repository` (Java BazelRepositoryModule.beforeCommand overrideMap).
    // To get the usual latest-wins semantics, we need a mutable map, as the builder of an
    // immutable map does not allow redefining the values of existing keys.
    let mut repository_overrides: IndexMap<String, PathFragment> = IndexMap::new();
    for o in &repo_options.repository_overrides {
        if o.path.is_empty() {
            repository_overrides.shift_remove(&o.repository_name);
            continue;
        }
        let repo_path = get_absolute_path(&o.path, &workspace, &working_directory);
        repository_overrides.insert(o.repository_name.clone(), PathFragment::create(&repo_path));
    }

    Ok(RepositoryFunctions {
        directories,
        services,
        bzlmod_config,
        repository_overrides,
        repo_contents_cache_path,
    })
}

/// `ModuleFileFunction`'s lookup of a non-registry override's repository directory through
/// REPOSITORY_DIRECTORY (Java: `env.getValue(RepositoryDirectoryValue.key(canonicalRepoName))`,
/// then `((Success) repoDir).root()`), replacing bzlmod's builtin local-only lookup.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleFileFunction.java:756 ModuleFileFunction.getModuleFile
pub struct RepositoryDirectoryFunctionLookup;

impl blaze_bzlmod::skyframe::RepositoryDirectoryLookup for RepositoryDirectoryFunctionLookup {
    fn repo_root(
        &self,
        name: &blaze_cmdline::RepositoryName,
        env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<Option<PathBuf>, blaze_skyframe::ComputeError> {
        use blaze_sky_loading::repos::{RepositoryDirectoryKey, RepositoryDirectoryValue};
        let Some(repo_dir) = env.get_value(RepositoryDirectoryKey::key(name.clone()))? else {
            return Ok(None);
        };
        // This repo _definitely_ exists, since it has a non-registry override, which directly
        // gets "translated" into a repo spec. So we can cast `repoDir` to `Success`.
        match &*repo_dir {
            RepositoryDirectoryValue::Success { root, .. } => Ok(Some(PathBuf::from(
                internal_to_platform(
                    root.as_path()
                        .expect("repository root is a path")
                        .get_path_string(),
                )
                .into_owned(),
            ))),
            // PORT: Java's cast throws ClassCastException here.
            RepositoryDirectoryValue::Failure { error_msg } => panic!(
                "class RepositoryDirectoryValue$Failure cannot be cast to class \
                 RepositoryDirectoryValue$Success ({name}: {error_msg})"
            ),
        }
    }
}

/// The `FileValue` dependencies of `ModuleFileFunction` and `BazelLockFileFunction`, answered by
/// the loading phase's `FILE` function.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleFileFunction.java:296 ModuleFileFunction.computeForRootModule
// Java: com/google/devtools/build/lib/bazel/bzlmod/BazelLockFileFunction.java:82 BazelLockFileFunction.compute
pub struct FileValueFunctionLookup {
    fs: FileSystemRef,
}

impl blaze_bzlmod::skyframe::config::FileValueLookup for FileValueFunctionLookup {
    fn file_value(
        &self,
        root: &std::path::Path,
        relative: &PathFragment,
        env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<Option<blaze_bzlmod::skyframe::config::FileValueFacts>, blaze_skyframe::ComputeError>
    {
        let rooted_path = blaze_vfs::RootedPath::to_rooted_path(
            blaze_vfs::Root::from_path(to_path(&self.fs, root)),
            relative,
        );
        Ok(env
            .get_value(blaze_sky_loading::file::FileKey::key(rooted_path))?
            .map(
                |file_value| blaze_bzlmod::skyframe::config::FileValueFacts {
                    exists: file_value.exists(),
                    is_file: file_value.is_file(),
                },
            ))
    }
}

/// `ModuleFileFunction`'s PACKAGE_LOOKUP requests (the packages of `include()`d files and of
/// `single_version_override` patches), answered by the loading phase's `PackageLookupFunction`
/// (which honours `--package_path`, `--deleted_packages`, `.bazelignore` and `REPO.bazel`),
/// replacing bzlmod's builtin stand-in.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleFileFunction.java:466 ModuleFileFunction.advanceHorizon
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleFileFunction.java:896 ModuleFileFunction.getModuleFile
pub struct PackageLookupFunctionLookup;

impl blaze_bzlmod::skyframe::PackageLookup for PackageLookupFunctionLookup {
    fn lookup(
        &self,
        package_id: &blaze_cmdline::PackageIdentifier,
        env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<Option<blaze_bzlmod::skyframe::PackageLookupResult>, blaze_skyframe::ComputeError>
    {
        use blaze_bzlmod::skyframe::PackageLookupResult;
        use blaze_sky_loading::package_lookup::{PackageLookupKey, PackageLookupValue};
        let Some(value) = env.get_value(PackageLookupKey::key(package_id.clone()))? else {
            return Ok(None);
        };
        Ok(Some(match &*value {
            PackageLookupValue::Success {
                root,
                build_file_name,
            } => PackageLookupResult::success(
                PathBuf::from(
                    internal_to_platform(
                        root.as_path()
                            .expect("package roots are path roots")
                            .get_path_string(),
                    )
                    .into_owned(),
                ),
                build_file_name.get_filename_fragment().get_path_string(),
            ),
            PackageLookupValue::NoBuildFile => PackageLookupResult::no_build_file(),
            unsuccessful => PackageLookupResult::unsuccessful(unsuccessful.get_error_msg()),
        }))
    }

    fn explain_no_build_file_value(
        &self,
        package_id: &blaze_cmdline::PackageIdentifier,
        env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<Option<String>, blaze_skyframe::ComputeError> {
        Ok(Some(
            blaze_sky_loading::package_lookup::PackageLookupFunction::explain_no_build_file_value(
                package_id, env,
            )?,
        ))
    }
}
