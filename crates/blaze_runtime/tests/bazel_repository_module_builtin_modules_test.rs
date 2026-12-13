//! `new BazelRepositoryModule(builtinModules)` (BazelRepositoryModule.java:177) and its use at
//! `workspaceInit` (:228-242): the modules given as built-in reach the `ModuleFileFunction` of the
//! command's executor, where they are implicit dependencies of every module
//! (ModuleThreadContext.java:384 `buildModule`) with their non-registry overrides at the root
//! (:440 `buildOverrides`). Without them the default is `ModuleFileFunction.getBuiltinModules()`
//! (`bazel_tools` only, :1011).
//!
//! PORT: no JUnit test of the constructor at the pin. Java's tests use it through
//! `AnalysisMock.getBazelRepositoryModule` (BazelAnalysisMock.java:903) with the mock's local-path
//! modules, and consult no registry. The case here is that use, reduced to one module beside a
//! mock `bazel_tools` (BazelAnalysisMock.setupMockToolsRepository).
//! The registry is a `file:` URL of a directory that does not exist, so the command fails if any
//! registry is consulted.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use blaze_events::io::RecordingOutErr;
use blaze_protos::blaze::invocation_policy::InvocationPolicy;
use blaze_runtime::bazel_modules::{BazelRepositoryModule, bazel_modules};
use blaze_runtime::command::BlazeCommandResult;
use blaze_runtime::dispatcher::{BlazeCommandDispatcher, LockingMode, UiVerbosity};
use blaze_runtime::exit_code::ExitCode;
use blaze_runtime::module::BlazeModule;
use blaze_runtime::runtime::BlazeRuntime;
use blaze_runtime::workspace::BuiltinModules;
use blaze_vfs::FileSystemExt;

/// One runtime per process at a time (the runtime sets process-wide state).
static SERIAL: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// `LocalPathRepoSpecs.create(path)` as a non-registry override.
fn local_path(path: &Path) -> blaze_bzlmod_model::module::NonRegistryOverride {
    blaze_bzlmod_model::module::NonRegistryOverride::new(
        blaze_sky_top::testing::analysis_mock::local_path_repo_spec(path.to_str().unwrap()),
    )
}

struct Scratch {
    _dir: tempfile::TempDir,
    root: PathBuf,
    workspace: PathBuf,
}

/// A workspace with an empty `MODULE.bazel`, a mock `bazel_tools` and a module `my_mod` with one
/// target, the last two outside the workspace.
fn scratch() -> Scratch {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let workspace = root.join("workspace");
    write(&workspace.join("MODULE.bazel"), "");
    write(&workspace.join("BUILD"), "");
    // AnalysisMock.setupMockToolsRepository: the mock `bazel_tools` under `embedded_tools`
    // (BuildIntegrationTestCase.java:275, `new MockToolsConfig(workspace, realFileSystem())`).
    let fs = blaze_vfs::UnixFileSystem::create(blaze_vfs::DigestHashFunction::Sha256);
    let config =
        blaze_sky_top::testing::mock_tools_config::MockToolsConfig::new_with_real_file_system(
            fs.get_path(root.to_str().unwrap()),
            true,
        );
    blaze_sky_top::testing::analysis_mock::BazelAnalysisMock.setup_mock_tools_repository(&config);
    write(
        &root.join("my_mod/MODULE.bazel"),
        "module(name = 'my_mod')\n",
    );
    write(
        &root.join("my_mod/BUILD"),
        "filegroup(name = 'files', srcs = ['a.txt'])\n",
    );
    write(&root.join("my_mod/a.txt"), "a\n");
    for d in ["install_base", "output_base"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    Scratch {
        _dir: dir,
        root,
        workspace,
    }
}

fn runtime(scratch: &Scratch, repository_module: BazelRepositoryModule) -> Arc<BlazeRuntime> {
    let mut modules: Vec<Arc<dyn BlazeModule>> = bazel_modules();
    let index = modules
        .iter()
        .position(|m| m.name() == "BazelRepositoryModule")
        .expect("Bazel's modules have BazelRepositoryModule");
    modules[index] = Arc::new(repository_module);
    let root = scratch.root.display();
    let args = vec![
        format!("--install_base={root}/install_base"),
        format!("--output_base={root}/output_base"),
        format!("--output_user_root={root}"),
        format!("--workspace_directory={}", scratch.workspace.display()),
        format!("--failure_detail_out={root}/output_base/failure_detail.rawproto"),
    ];
    match BlazeRuntime::new_runtime(modules, &args, None) {
        Ok(runtime) => runtime,
        Err(_) => panic!("BlazeRuntime.newRuntime failed"),
    }
}

fn run(
    runtime: &Arc<BlazeRuntime>,
    scratch: &Scratch,
    args: &[&str],
) -> (BlazeCommandResult, RecordingOutErr) {
    let dispatcher = BlazeCommandDispatcher::new(runtime.clone(), std::process::id() as i32);
    let out_err = RecordingOutErr::new();
    let mut args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    args.push(format!("--client_cwd={}", scratch.workspace.display()));
    let result = dispatcher
        .exec(
            InvocationPolicy::default(),
            args,
            out_err.out_err().clone(),
            LockingMode::WAIT,
            UiVerbosity::NORMAL,
            "test",
            None,
        )
        .expect("not interrupted while waiting for the command lock");
    (result, out_err)
}

// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:177 BazelRepositoryModule.<init>
#[test]
fn a_builtin_module_resolves_from_its_local_path_without_a_registry() {
    let _serial = SERIAL.lock();
    let scratch = scratch();
    let builtin_modules: BuiltinModules = [
        (
            "bazel_tools".to_string(),
            local_path(&scratch.root.join("embedded_tools")),
        ),
        (
            "my_mod".to_string(),
            local_path(&scratch.root.join("my_mod")),
        ),
    ]
    .into_iter()
    .collect();
    let runtime = runtime(
        &scratch,
        BazelRepositoryModule::with_builtin_modules(builtin_modules.clone()),
    );
    assert_eq!(
        runtime
            .get_workspace()
            .get_module_file_function_builtin_modules(),
        Some(&builtin_modules)
    );

    let no_registry = format!("--registry=file://{}/no_registry", scratch.root.display());
    // PORT: the command's executor derives the default repository cache only for the client's
    // default output base (SkyframeExecutor::create_with_output_user_root); the harness passes
    // one as well.
    let repository_cache = format!("--repository_cache={}/repo_cache", scratch.root.display());
    // @bazel_tools comes from the install base unless overridden (RepoDefinitionFunction.java:102);
    // Java's harness overrides it with the mock tools (BuildIntegrationTestCase.java:679).
    let bazel_tools = format!(
        "--override_repository=bazel_tools={}/embedded_tools",
        scratch.root.display()
    );
    let (result, out_err) = run(
        &runtime,
        &scratch,
        &[
            "query",
            "@my_mod//:files",
            &no_registry,
            &repository_cache,
            &bazel_tools,
            // TestConstants.PRODUCT_SPECIFIC_BUILD_LANG_OPTIONS: not every autoloaded repository
            // is there.
            "--incompatible_autoload_externally=",
            "--color=no",
            "--curses=no",
        ],
    );
    assert_eq!(
        result.get_exit_code(),
        ExitCode::SUCCESS,
        "{}",
        out_err.err_as_latin1()
    );
    assert!(
        out_err
            .out_as_latin1()
            .lines()
            .any(|l| l.ends_with("//:files")),
        "{}",
        out_err.out_as_latin1()
    );
}

// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:228 BazelRepositoryModule.workspaceInit
#[test]
fn without_builtin_modules_the_workspace_gets_bazel_tools_only() {
    let _serial = SERIAL.lock();
    let scratch = scratch();
    let runtime = runtime(&scratch, BazelRepositoryModule::default());
    let expected: BuiltinModules = [(
        "bazel_tools".to_string(),
        blaze_bzlmod_model::module::NonRegistryOverride::bazel_tools_override(),
    )]
    .into_iter()
    .collect();
    assert_eq!(
        runtime
            .get_workspace()
            .get_module_file_function_builtin_modules(),
        Some(&expected)
    );
}
