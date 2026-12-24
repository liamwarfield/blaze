//! Blaze-only tests of `SpawnLogModule.getOutputServiceAwareXattrProvider`
//! (SpawnLogModule.java:152): the provider `executorInit` hands both log formats. With a module
//! output service the digest of an output file comes from the service's `getXattrProvider`; with
//! none it comes from the command's syscall cache (the path's own fast digest, else its
//! contents). Bazel has no JUnit test of this method at the pin.

mod spawn_log_test_base;

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex};

use blaze_events::EventHandler;
use blaze_exec::actions::ExecException;
use blaze_exec::exec::io::{BinaryInputStreamWrapper, MessageInputStream};
use blaze_exec::exec::module_output_service::AbruptExitOrInterrupted;
use blaze_exec::exec::module_output_service::{ModuleOutputService, OutputServiceFileStatus};
use blaze_exec::exec::spawn_log_context::SpawnLogContext;
use blaze_exec::exec::spawn_log_module::{
    SpawnLogModule, SpawnLogModuleEnv, create_spawn_log_context,
};
use blaze_exec::exec::spawn_log_reconstructor::SpawnLogReconstructor;
use blaze_exec::exec::symlink_tree_strategy::OutputService;
use blaze_optdefs::command::execution_options::ExecutionOptions;
use blaze_optdefs::misc::remote_options::RemoteOptions;
use blaze_options::{Foreign, Options};
use blaze_protos::tools::protos::{Digest, SpawnExec};
use blaze_vfs::syscall_cache::{NoCache, XattrProvider};
use blaze_vfs::{ModifiedFileSet, Path, PathFragment};
use spawn_log_test_base::{
    Fixture, OutputsMode, PRODUCT_NAME, WORKSPACE_NAME, create_artifact, default_spawn_builder,
    default_spawn_exec, default_spawn_result, default_timeout, file, write_file,
};

/// A module output service that answers the fast digest of a path with one fixed digest and
/// records the paths it was asked about. With `answers_under`, a path outside that directory
/// gets the delegate's answer, as `BazelOutputService` does for a path outside its output path
/// (BazelOutputService.java:770-790). The spawn log calls no other method.
struct RecordingOutputService {
    digest: Vec<u8>,
    answers_under: Option<Path>,
    asked: Mutex<Vec<String>>,
}

/// The command's `XattrProvider` (the delegate): answers every fast digest with one fixed
/// digest and records the paths it was asked about.
struct RecordingXattrProvider {
    digest: Vec<u8>,
    asked: Mutex<Vec<String>>,
}

impl XattrProvider for RecordingXattrProvider {
    fn get_fast_digest(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        self.asked
            .lock()
            .unwrap()
            .push(path.get_path_string().to_string());
        Ok(Some(self.digest.clone()))
    }
}

impl OutputService for RecordingOutputService {
    fn can_create_symlink_tree(&self) -> bool {
        panic!("the spawn log does not call canCreateSymlinkTree")
    }

    fn create_symlink_tree(
        &self,
        _symlinks: &BTreeMap<PathFragment, Option<PathFragment>>,
        _symlink_tree_root: &PathFragment,
    ) -> Result<(), ExecException> {
        panic!("the spawn log does not call createSymlinkTree")
    }
}

impl ModuleOutputService for RecordingOutputService {
    fn get_file_system_name(&self, _output_base_file_system_name: &str) -> String {
        panic!("the spawn log does not call getFileSystemName")
    }

    fn start_build(
        &self,
        _build_id: &str,
        _workspace_name: &str,
        _finalize_actions: bool,
    ) -> Result<ModifiedFileSet, AbruptExitOrInterrupted> {
        panic!("the spawn log does not call startBuild")
    }

    fn finalize_build(&self, _build_successful: bool) -> Result<(), AbruptExitOrInterrupted> {
        panic!("the spawn log does not call finalizeBuild")
    }

    fn clean(&self) -> Result<(), ExecException> {
        panic!("the spawn log does not call clean")
    }

    fn batch_stat(
        &self,
        _exec_paths: &[PathFragment],
    ) -> io::Result<Vec<Option<OutputServiceFileStatus>>> {
        panic!("the spawn log does not call getBatchStatter")
    }

    fn get_xattr_provider(
        self: Arc<Self>,
        delegate: Arc<dyn XattrProvider>,
    ) -> Arc<dyn XattrProvider> {
        Arc::new(RecordingServiceXattrProvider {
            service: self,
            delegate,
        })
    }
}

/// The provider `RecordingOutputService.getXattrProvider(delegate)` returns.
struct RecordingServiceXattrProvider {
    service: Arc<RecordingOutputService>,
    delegate: Arc<dyn XattrProvider>,
}

impl XattrProvider for RecordingServiceXattrProvider {
    fn get_fast_digest(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        self.service
            .asked
            .lock()
            .unwrap()
            .push(path.get_path_string().to_string());
        match &self.service.answers_under {
            Some(root) if !path.starts_with(root) => self.delegate.get_fast_digest(path),
            _ => Ok(Some(self.service.digest.clone())),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    /// `--execution_log_compact_file`.
    Compact,
    /// `--execution_log_binary_file` with `--noexecution_log_sort`.
    Binary,
}

/// The command environment `executorInit` reads, with the log written to `f.scratch_path("log")`.
fn module_env<'a>(
    f: &'a Fixture,
    execution_options: &'a ExecutionOptions,
    output_service: Option<Arc<dyn ModuleOutputService>>,
    xattr_provider: Arc<dyn XattrProvider>,
) -> SpawnLogModuleEnv<'a> {
    let reporter: Arc<dyn EventHandler> = f.stored_event_handler.clone();
    SpawnLogModuleEnv {
        execution_options: Some(execution_options),
        remote_options: Some(Arc::new(Options::<RemoteOptions>::get_defaults())),
        sibling_repository_layout: f.sibling_repository_layout,
        file_system: &f.fs,
        output_base: &f.output_base,
        exec_root: &f.exec_root,
        workspace: None,
        working_directory: &f.root,
        workspace_name: WORKSPACE_NAME,
        command_id: "00000000-0000-0000-0000-000000000000",
        reporter,
        xattr_provider,
        output_service,
    }
}

fn execution_options(f: &Fixture, format: Format) -> ExecutionOptions {
    let mut options = Options::<ExecutionOptions>::get_defaults();
    let log = Some(Foreign(PathFragment::create(
        f.scratch_path("log").get_path_string(),
    )));
    match format {
        Format::Compact => options.execution_log_compact_file = log,
        Format::Binary => {
            options.execution_log_binary_file = log;
            options.execution_log_sort = false;
        }
    }
    options
}

/// The log's spawns, read back as `SpawnExec`s.
fn close_and_read_log(
    f: &Fixture,
    format: Format,
    context: &dyn SpawnLogContext,
) -> Vec<SpawnExec> {
    context.close().unwrap();
    let mut actual = Vec::new();
    match format {
        Format::Compact => {
            let mut reconstructor =
                SpawnLogReconstructor::new(f.scratch_path("log").get_input_stream().unwrap())
                    .unwrap();
            while let Some(ex) = reconstructor.read().unwrap() {
                actual.push(ex);
            }
            reconstructor.close().unwrap();
        }
        Format::Binary => {
            let mut input = BinaryInputStreamWrapper::<SpawnExec>::new(
                f.scratch_path("log").get_input_stream().unwrap(),
            );
            while let Some(ex) = input.read().unwrap() {
                actual.push(ex);
            }
        }
    }
    actual
}

/// Logs one spawn with the output file `file` (contents "abc") through the context that
/// `executorInit` creates, and checks the logged digest of that output.
fn check_output_digest(format: Format, with_output_service: bool) {
    let f = Fixture::new(false);
    let file_output = create_artifact(&f.output_dir, "file");
    write_file(&f.path_of(&file_output), "abc");

    let service_digest = f.digest_hash_function.hash_bytes(b"xyz");
    let service = Arc::new(RecordingOutputService {
        digest: service_digest.clone(),
        answers_under: None,
        asked: Mutex::new(Vec::new()),
    });
    let output_service: Option<Arc<dyn ModuleOutputService>> =
        with_output_service.then(|| Arc::clone(&service) as Arc<dyn ModuleOutputService>);

    let options = execution_options(&f, format);
    let env = module_env(&f, &options, output_service, Arc::new(NoCache));
    let mut module = SpawnLogModule::new();
    let context = create_spawn_log_context(&mut module, &env)
        .unwrap()
        .expect("a log was requested");

    let spawn = default_spawn_builder()
        .with_outputs(&[&file_output])
        .build();
    f.log_spawn(
        &*context,
        &spawn,
        &f.create_input_metadata_provider(&[]),
        f.create_input_map(&[]),
        &f.get_action_file_system(OutputsMode::WithBytes),
        default_timeout(),
        &default_spawn_result(),
    );

    let expected_digest = if with_output_service {
        Digest {
            hash: hex::encode(&service_digest),
            // The size is the file's (its stat), not the service's.
            size_bytes: 3,
            hash_function_name: f.digest_hash_function.to_string(),
        }
    } else {
        f.get_digest("abc")
    };
    let bin_file = format!("{PRODUCT_NAME}-out/k8-fastbuild/bin/file");
    let mut expected = default_spawn_exec();
    expected.listed_outputs.push(bin_file.clone());
    expected
        .actual_outputs
        .push(file(&bin_file, Some(expected_digest), false));
    assert_eq!(close_and_read_log(&f, format, &*context), vec![expected]);

    let asked = service.asked.lock().unwrap().clone();
    if with_output_service {
        assert_eq!(
            asked,
            vec![f.path_of(&file_output).get_path_string().to_string()]
        );
    } else {
        assert!(asked.is_empty(), "{asked:?}");
    }
}

// Java: com/google/devtools/build/lib/bazel/SpawnLogModule.java:152 SpawnLogModule.getOutputServiceAwareXattrProvider
#[test]
fn blaze_only_compact_log_takes_the_digest_from_the_output_service() {
    check_output_digest(Format::Compact, true);
}

// Java: com/google/devtools/build/lib/bazel/SpawnLogModule.java:152 SpawnLogModule.getOutputServiceAwareXattrProvider
#[test]
fn blaze_only_compact_log_takes_the_digest_from_the_path_without_an_output_service() {
    check_output_digest(Format::Compact, false);
}

// Java: com/google/devtools/build/lib/bazel/SpawnLogModule.java:152 SpawnLogModule.getOutputServiceAwareXattrProvider
#[test]
fn blaze_only_expanded_log_takes_the_digest_from_the_output_service() {
    check_output_digest(Format::Binary, true);
}

// Java: com/google/devtools/build/lib/bazel/SpawnLogModule.java:152 SpawnLogModule.getOutputServiceAwareXattrProvider
#[test]
fn blaze_only_expanded_log_takes_the_digest_from_the_path_without_an_output_service() {
    check_output_digest(Format::Binary, false);
}

/// Logs one spawn with the source input `src` (contents "def") and the output file `file`
/// (contents "abc"), with a module output service that answers only under the output root.
/// The input, outside the output path, gets its digest from the command's provider through
/// the service's delegate; the output gets the service's.
fn check_delegate_fallback(format: Format) {
    let f = Fixture::new(false);
    let src_input = create_artifact(&f.root_dir, "src");
    let file_output = create_artifact(&f.output_dir, "file");
    write_file(&f.path_of(&src_input), "def");
    write_file(&f.path_of(&file_output), "abc");

    let service_digest = f.digest_hash_function.hash_bytes(b"xyz");
    let delegate_digest = f.digest_hash_function.hash_bytes(b"uvw");
    let service = Arc::new(RecordingOutputService {
        digest: service_digest.clone(),
        answers_under: Some(f.root_path(&f.output_dir)),
        asked: Mutex::new(Vec::new()),
    });
    let delegate = Arc::new(RecordingXattrProvider {
        digest: delegate_digest.clone(),
        asked: Mutex::new(Vec::new()),
    });

    let options = execution_options(&f, format);
    let env = module_env(
        &f,
        &options,
        Some(Arc::clone(&service) as Arc<dyn ModuleOutputService>),
        Arc::clone(&delegate) as Arc<dyn XattrProvider>,
    );
    let mut module = SpawnLogModule::new();
    let context = create_spawn_log_context(&mut module, &env)
        .unwrap()
        .expect("a log was requested");

    let spawn = default_spawn_builder()
        .with_inputs(&[&src_input])
        .with_outputs(&[&file_output])
        .build();
    f.log_spawn(
        &*context,
        &spawn,
        // No metadata: both digests come from the provider.
        &f.create_input_metadata_provider(&[]),
        f.create_input_map(&[&src_input]),
        &f.get_action_file_system(OutputsMode::WithBytes),
        default_timeout(),
        &default_spawn_result(),
    );

    let digest = |hash: &[u8]| Digest {
        hash: hex::encode(hash),
        size_bytes: 3,
        hash_function_name: f.digest_hash_function.to_string(),
    };
    let bin_file = format!("{PRODUCT_NAME}-out/k8-fastbuild/bin/file");
    let mut expected = default_spawn_exec();
    expected
        .inputs
        .push(file("src", Some(digest(&delegate_digest)), false));
    expected.listed_outputs.push(bin_file.clone());
    expected
        .actual_outputs
        .push(file(&bin_file, Some(digest(&service_digest)), false));
    assert_eq!(close_and_read_log(&f, format, &*context), vec![expected]);

    let src_path = f.path_of(&src_input).get_path_string().to_string();
    let file_path = f.path_of(&file_output).get_path_string().to_string();
    let mut service_asked = service.asked.lock().unwrap().clone();
    service_asked.sort();
    let mut both = vec![src_path.clone(), file_path];
    both.sort();
    assert_eq!(service_asked, both);
    assert_eq!(delegate.asked.lock().unwrap().clone(), vec![src_path]);
}

// Java: com/google/devtools/build/lib/bazel/SpawnLogModule.java:152 SpawnLogModule.getOutputServiceAwareXattrProvider
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:770 BazelOutputService.getXattrProvider
#[test]
fn blaze_only_compact_log_takes_the_digest_outside_the_output_path_from_the_delegate() {
    check_delegate_fallback(Format::Compact);
}

// Java: com/google/devtools/build/lib/bazel/SpawnLogModule.java:152 SpawnLogModule.getOutputServiceAwareXattrProvider
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:770 BazelOutputService.getXattrProvider
#[test]
fn blaze_only_expanded_log_takes_the_digest_outside_the_output_path_from_the_delegate() {
    check_delegate_fallback(Format::Binary);
}
