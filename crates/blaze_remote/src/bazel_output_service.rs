//! Port of `BazelOutputService`: the output service of `--experimental_remote_output_service`,
//! a gRPC client of `bazel_output_service.BazelOutputService` (a server that manages the output
//! path, for example a FUSE file system holding the outputs as digests).
//!
//! The service plants the output path as a symlink to the location the server gives at the
//! start of the build, stages downloaded files, finalizes the outputs of each action (in
//! requests that stay under the outbound message size), answers stats of the output path from
//! the server, and cleans the output base's state on the server.
//!
//! [`BazelOutputService`] has the methods of Java's `OutputService` implementation in the forms
//! the callers need. The execution layer reaches them through
//! `blaze_exec::exec::module_output_service::ModuleOutputService` (`startBuild`, `finalizeBuild`,
//! `clean`, the batch statter, the xattr provider) and `ActionFinalizer` (`finalizeAction`);
//! `RemoteExecutionService.downloadOutputs` calls `stageArtifacts`.
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:76 BazelOutputService

use std::io;
use std::sync::{Arc, Mutex};

use blaze_exec::actions::ActionInputRef;
use blaze_exec::actions::cache::output_metadata_store::{
    IoOrInterruptedException, OutputMetadataStore,
};
use blaze_exec::actions::exec_exception::EnvironmentalExecException;
use blaze_exec::exec::module_output_service::AbruptExitOrInterrupted;
use blaze_exec::exec::spawn_strategy_registry::AbruptExitException;
use blaze_protos::bazel_output_service::{
    BatchStatRequest, BatchStatResponse, CleanRequest, CleanResponse, FinalizeArtifactsRequest,
    FinalizeArtifactsResponse, FinalizeBuildRequest, FinalizeBuildResponse, StageArtifactsRequest,
    StageArtifactsResponse, StartBuildRequest, StartBuildResponse, batch_stat_response,
    finalize_artifacts_request, stage_artifacts_request, start_build_request,
};
use blaze_protos::bazel_output_service_rev2::{FileArtifactLocator, StartBuildArgs};
use blaze_protos::failure_details::{self, FailureDetail, failure_detail};
use blaze_protos::google::protobuf::Any;
use blaze_vfs::{ModifiedFileSet, Path, PathFragment};
use prost::Message as _;

use crate::common::errors::{io_exception, status_to_io_error};
use crate::grpc::ReferenceCountedChannel;
use crate::grpc::channel::{CallOptions, Method};
use crate::reapi::{Digest, digest_function};
use crate::remote_retrier::RemoteRetrier;
use crate::runtime::get_from_future;
use crate::util::digest_util::DigestUtil;
use crate::util::utils::grpc_aware_error_message;

/// `BazelOutputServiceGrpc.get*Method()`.
mod methods {
    use super::Method;

    pub const CLEAN: Method = Method::new("/bazel_output_service.BazelOutputService/Clean");
    pub const START_BUILD: Method =
        Method::new("/bazel_output_service.BazelOutputService/StartBuild");
    pub const STAGE_ARTIFACTS: Method =
        Method::new("/bazel_output_service.BazelOutputService/StageArtifacts");
    pub const FINALIZE_ARTIFACTS: Method =
        Method::new("/bazel_output_service.BazelOutputService/FinalizeArtifacts");
    pub const FINALIZE_BUILD: Method =
        Method::new("/bazel_output_service.BazelOutputService/FinalizeBuild");
    pub const BATCH_STAT: Method =
        Method::new("/bazel_output_service.BazelOutputService/BatchStat");
}

/// The path of the execution root or of the output path, computed when asked (Java's
/// `Supplier<Path>`).
pub type PathSupplier = Arc<dyn Fn() -> Path + Send + Sync>;

/// What `getBatchStatter()` gives for one path (Java's `FileStatusWithDigest` records): a file
/// with its digest, a symlink with its target, or a directory.
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:509 BazelOutputService.BazelOutputServiceFile
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:557 BazelOutputService.BazelOutputServiceSymlink
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:605 BazelOutputService.BazelOutputServiceDirectory
// The records' accessors are the variants and their data: the kind (isFile, isDirectory,
// isSymbolicLink, isSpecialFile), a file's size and digest, a directory's mtime (0); the
// conversion that reads them is blaze_sky_exec's file_artifact_value_from_output_service_stat.
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:511 BazelOutputService.BazelOutputServiceFile.isFile
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:516 BazelOutputService.BazelOutputServiceFile.isDirectory
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:521 BazelOutputService.BazelOutputServiceFile.isSymbolicLink
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:526 BazelOutputService.BazelOutputServiceFile.isSpecialFile
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:531 BazelOutputService.BazelOutputServiceFile.getSize
// PORT: skipped, Java throws UnsupportedOperationException and no caller asks this kind: BazelOutputService.BazelOutputServiceFile.getLastModifiedTime
// PORT: skipped, Java throws UnsupportedOperationException; its caller on these records (FilesystemValueChecker.java:403) catches it and uses -1, which blaze_sky_exec's output_checker.rs ports inline, and FileStateValue.java:163 asks it only of a regular file without a digest, which these records never are: BazelOutputService.BazelOutputServiceFile.getLastChangeTime
// PORT: skipped, Java throws UnsupportedOperationException and no caller asks this kind: BazelOutputService.BazelOutputServiceFile.getNodeId
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:551 BazelOutputService.BazelOutputServiceFile.getDigest
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:559 BazelOutputService.BazelOutputServiceSymlink.isFile
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:564 BazelOutputService.BazelOutputServiceSymlink.isDirectory
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:569 BazelOutputService.BazelOutputServiceSymlink.isSymbolicLink
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:574 BazelOutputService.BazelOutputServiceSymlink.isSpecialFile
// PORT: skipped, Java throws UnsupportedOperationException and no caller asks this kind: BazelOutputService.BazelOutputServiceSymlink.getSize
// PORT: skipped, Java throws UnsupportedOperationException and no caller asks this kind: BazelOutputService.BazelOutputServiceSymlink.getLastModifiedTime
// PORT: skipped, Java throws UnsupportedOperationException; its caller on these records (FilesystemValueChecker.java:403) catches it and uses -1, which blaze_sky_exec's output_checker.rs ports inline, and FileStateValue.java:163 asks it only of a regular file without a digest, which these records never are: BazelOutputService.BazelOutputServiceSymlink.getLastChangeTime
// PORT: skipped, Java throws UnsupportedOperationException and no caller asks this kind: BazelOutputService.BazelOutputServiceSymlink.getNodeId
// PORT: skipped, Java throws UnsupportedOperationException and no caller asks this kind: BazelOutputService.BazelOutputServiceSymlink.getDigest
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:607 BazelOutputService.BazelOutputServiceDirectory.isFile
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:612 BazelOutputService.BazelOutputServiceDirectory.isDirectory
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:617 BazelOutputService.BazelOutputServiceDirectory.isSymbolicLink
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:622 BazelOutputService.BazelOutputServiceDirectory.isSpecialFile
// PORT: skipped, Java throws UnsupportedOperationException and no caller asks this kind: BazelOutputService.BazelOutputServiceDirectory.getSize
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:632 BazelOutputService.BazelOutputServiceDirectory.getLastModifiedTime
// PORT: skipped, Java throws UnsupportedOperationException; its caller on these records (FilesystemValueChecker.java:403) catches it and uses -1, which blaze_sky_exec's output_checker.rs ports inline, and FileStateValue.java:163 asks it only of a regular file without a digest, which these records never are: BazelOutputService.BazelOutputServiceDirectory.getLastChangeTime
// PORT: skipped, Java throws UnsupportedOperationException and no caller asks this kind: BazelOutputService.BazelOutputServiceDirectory.getNodeId
// PORT: skipped, Java throws UnsupportedOperationException and no caller asks this kind: BazelOutputService.BazelOutputServiceDirectory.getDigest
#[derive(Debug, Clone, PartialEq)]
pub enum BazelOutputServiceStat {
    /// `BazelOutputServiceFile(digest)`: `getSize()` is the digest's size, `getDigest()` its
    /// binary hash; the times and node id throw UnsupportedOperationException.
    File(Digest),
    /// `BazelOutputServiceSymlink(target)`.
    Symlink(String),
    /// `BazelOutputServiceDirectory()`: `getLastModifiedTime()` is 0.
    Directory,
}

/// What `getFastDigest(path)` of the service's `XattrProvider` gives.
#[derive(Debug, Clone, PartialEq)]
pub enum FastDigest {
    /// The path is not under the output path or its target: `super.getFastDigest(path)`.
    Delegate,
    /// The server's answer: the binary digest of a file with a locator, else `null`.
    Answer(Option<Vec<u8>>),
}

/// `buildId` and `outputPathTarget`, set by `startBuild` and cleared by `finalizeBuild`.
#[derive(Default)]
struct BuildState {
    build_id: Option<String>,
    output_path_target: Option<PathFragment>,
}

/// Output service implementation for the remote build without local output service daemon.
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:76 BazelOutputService
pub struct BazelOutputService {
    output_base_id: String,
    exec_root_supplier: PathSupplier,
    output_path_supplier: PathSupplier,
    digest_function: digest_function::Value,
    remote_cache: String,
    remote_instance_name: String,
    remote_output_service_output_path_prefix: String,
    max_outbound_message_size: i32,
    stage_artifacts_request_artifact_without_path_size: i32,
    finalize_artifacts_request_artifact_without_path_size: i32,
    verbose_failures: bool,
    retrier: Arc<RemoteRetrier>,
    channel: ReferenceCountedChannel,
    last_build_id: Option<String>,
    state: Mutex<BuildState>,
}

/// `Any.pack(FileArtifactLocator.newBuilder().setDigest(digest).build())`.
fn file_artifact_locator(digest: &Digest) -> Any {
    Any {
        type_url: "type.googleapis.com/bazel_output_service_rev2.FileArtifactLocator".to_string(),
        value: FileArtifactLocator {
            digest: Some(digest.clone()),
        }
        .encode_to_vec(),
    }
}

/// `e.getMessage()`: a failed call is `new IOException(statusRuntimeException)`, whose message
/// is the cause's `toString()` (the error's text); a file system error has its reason without
/// Rust's " (os error N)".
fn java_message(e: &io::Error) -> String {
    blaze_util::io::io_exception_message(e)
}

/// `String.length()`: the UTF-16 length.
fn java_length(s: &str) -> i32 {
    s.encode_utf16().count() as i32
}

/// `new AbruptExitException(DetailedExitCode.of(FailureDetail{message, Execution{code}}))`.
fn execution_failure(
    message: String,
    code: failure_details::execution::Code,
) -> AbruptExitException {
    AbruptExitException::new(FailureDetail {
        message,
        category: Some(failure_detail::Category::Execution(
            failure_details::Execution { code: code as i32 },
        )),
    })
}

impl BazelOutputService {
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:96 BazelOutputService.<init>
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        output_base: &Path,
        exec_root_supplier: PathSupplier,
        output_path_supplier: PathSupplier,
        digest_util: &DigestUtil,
        remote_cache: String,
        remote_instance_name: String,
        remote_output_service_output_path_prefix: String,
        max_outbound_message_size: i32,
        verbose_failures: bool,
        retrier: Arc<RemoteRetrier>,
        channel: ReferenceCountedChannel,
        last_build_id: Option<String>,
    ) -> BazelOutputService {
        use md5::Digest as _;
        // DigestUtil.hashCodeToString(md5().hashString(outputBase.toString(), UTF_8))
        let output_base_id = md5::Md5::digest(output_base.get_path_string().as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        BazelOutputService {
            output_base_id,
            exec_root_supplier,
            output_path_supplier,
            digest_function: digest_util.get_digest_function(),
            remote_cache,
            remote_instance_name,
            remote_output_service_output_path_prefix,
            max_outbound_message_size,
            stage_artifacts_request_artifact_without_path_size:
                Self::compute_request_artifact_without_path_size(digest_util, true),
            finalize_artifacts_request_artifact_without_path_size:
                Self::compute_request_artifact_without_path_size(digest_util, false),
            verbose_failures,
            retrier,
            channel,
            last_build_id,
            state: Mutex::new(BuildState::default()),
        }
    }

    /// `computeStageArtifactsRequestArtifactWithoutPathSize` /
    /// `computeFinalizeArtifactsRequestArtifactWithoutPathSize`: the size of an artifact with
    /// the path "p" and the locator of the digest of `{1}`, plus an overhead of 7 (the path's
    /// own bytes are added per artifact).
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:334 BazelOutputService.computeStageArtifactsRequestArtifactWithoutPathSize
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:408 BazelOutputService.computeFinalizeArtifactsRequestArtifactWithoutPathSize
    fn compute_request_artifact_without_path_size(digest_util: &DigestUtil, stage: bool) -> i32 {
        let overhead = 7;
        let locator = Some(file_artifact_locator(&digest_util.compute(&[1])));
        let size = if stage {
            stage_artifacts_request::Artifact {
                path: "p".to_string(),
                locator,
            }
            .encoded_len()
        } else {
            finalize_artifacts_request::Artifact {
                path: "p".to_string(),
                locator,
            }
            .encoded_len()
        };
        overhead + size as i32
    }

    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:127 BazelOutputService.shutdown
    pub fn shutdown(&self) {
        self.channel.release();
    }

    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:132 BazelOutputService.getFileSystemName
    pub fn get_file_system_name(&self, _output_base_file_system_name: &str) -> String {
        "BazelOutputService".to_string()
    }

    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:272 BazelOutputService.startBuild
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:355 BazelOutputService.stageArtifacts
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:395 BazelOutputService.finalizeBuild
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:494 BazelOutputService.finalizeArtifacts
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:743 BazelOutputService.clean
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:756 BazelOutputService.batchStat
    /// A unary call through the retrier (`retrier.execute(() -> channel.withChannelBlocking(
    /// channel -> stub.call(request)))`), under the profiler task of its name; a failed call is
    /// `new IOException(statusRuntimeException)`.
    fn call<Req, Resp>(&self, method: Method, task: &str, request: &Req) -> io::Result<Resp>
    where
        Req: prost::Message + Clone + Send + Sync + 'static,
        Resp: prost::Message + Default + Send + Sync + 'static,
    {
        self.retrier.execute(|| {
            get_from_future(async {
                let _profile = blaze_util::profiler::Profiler::instance().profile_info(task);
                self.channel
                    .unary::<Req, Resp>(method, request.clone(), CallOptions::new())
                    .await
                    .map_err(status_to_io_error)
            })
        })
    }

    /// `prepareOutputPath(outputPath, target)`: the output path becomes a symlink to `target`
    /// (a directory there is deleted first).
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:136 BazelOutputService.prepareOutputPath
    fn prepare_output_path(
        output_path: &Path,
        target: &PathFragment,
    ) -> Result<(), AbruptExitException> {
        let prepare = || -> io::Result<()> {
            if !output_path.is_symbolic_link() {
                output_path.delete_tree()?;
            }
            blaze_exec::analysis::actions::file_system_utils::ensure_symbolic_link(
                output_path,
                target,
            )
        };
        prepare().map_err(|e| {
            execution_failure(
                format!("Failed to plant output path symlink: {}", java_message(&e)),
                failure_details::execution::Code::LocalOutputDirectorySymlinkFailure,
            )
        })
    }

    /// `constructOutputPathTarget(outputPathPrefix, response)`: the prefix joined with the
    /// response's relative suffix (or the absolute suffix when there is no prefix).
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:157 BazelOutputService.constructOutputPathTarget
    fn construct_output_path_target(
        output_path_prefix: &PathFragment,
        response: &StartBuildResponse,
    ) -> Result<PathFragment, AbruptExitException> {
        let unknown = failure_details::execution::Code::ExecutionUnknown;
        let output_path_suffix = PathFragment::create(&response.output_path_suffix);
        if output_path_prefix.is_empty() && !output_path_suffix.is_absolute() {
            return Err(execution_failure(
                format!(
                    "Expect StartBuildResponse.output_path_suffix to be an absolute path (because StartBuildRequest.output_path_prefix is empty), got {}.",
                    if output_path_suffix.is_empty() {
                        "an empty string"
                    } else {
                        &response.output_path_suffix
                    }
                ),
                unknown,
            ));
        } else if output_path_suffix.is_absolute() {
            return Err(execution_failure(
                format!(
                    "Expect StartBuildResponse.output_path_suffix to be a relative path, got {}.",
                    response.output_path_suffix
                ),
                unknown,
            ));
        } else if output_path_suffix.contains_uplevel_references() {
            return Err(execution_failure(
                format!(
                    "Expect normalized StartBuildResponse.output_path_suffix to not contain uplevel references, got {output_path_suffix}."
                ),
                unknown,
            ));
        }
        let output_path_target = output_path_prefix.get_relative(&output_path_suffix);
        blaze_util::check_state!(output_path_target.is_absolute());
        Ok(output_path_target)
    }

    /// `startBuild(buildId, workspaceName, eventHandler, finalizeActions)`: StartBuild, then the
    /// output path planted as a symlink to the server's output path; everything is modified, or
    /// deleted when the server's initial contents are of another build than the last one. An
    /// interruption of the call is `AbruptExitOrInterrupted::Interrupted`.
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:203 BazelOutputService.startBuild
    ///
    /// `build_id` is the build's `UUID` as a string (Java's `buildId.toString()`).
    pub fn start_build(
        &self,
        build_id: &str,
        _workspace_name: &str,
        finalize_actions: bool,
    ) -> Result<ModifiedFileSet, AbruptExitOrInterrupted> {
        let build_id = build_id.to_string();
        {
            let mut state = self.state.lock().unwrap();
            blaze_util::check_state!(state.build_id.is_none(), "this.buildId must be null");
            state.build_id = Some(build_id.clone());
        }
        let output_path_prefix =
            PathFragment::create(&self.remote_output_service_output_path_prefix);
        if !output_path_prefix.is_empty() && !output_path_prefix.is_absolute() {
            return Err(execution_failure(
                format!(
                    "--experimental_remote_output_service_path_prefix must be an absolute path, got '{output_path_prefix}'"
                ),
                failure_details::execution::Code::ExecutionUnknown,
            )
            .into());
        }
        let output_path = (self.output_path_supplier)();
        let request = StartBuildRequest {
            version: 1,
            output_base_id: self.output_base_id.clone(),
            build_id,
            args: Some(Any {
                type_url: "type.googleapis.com/bazel_output_service_rev2.StartBuildArgs"
                    .to_string(),
                value: StartBuildArgs {
                    remote_cache: self.remote_cache.clone(),
                    instance_name: self.remote_instance_name.clone(),
                    digest_function: self.digest_function as i32,
                }
                .encode_to_vec(),
            }),
            output_path_prefix: output_path_prefix.to_string(),
            output_path_aliases: vec![start_build_request::OutputPathAliasesEntry {
                key: output_path.get_path_string().to_string(),
                value: ".".to_string(),
            }],
        };
        let response: StartBuildResponse = self
            .call(
                methods::START_BUILD,
                "BazelOutputService.StartBuild",
                &request,
            )
            .map_err(|e| {
                // `catch (IOException e)` only: an InterruptedException passes it, as startBuild
                // declares (BazelOutputService.java:205, :241-252).
                if crate::common::errors::is_interrupted(&e) {
                    return AbruptExitOrInterrupted::Interrupted;
                }
                AbruptExitOrInterrupted::Abrupt(execution_failure(
                    format!(
                        "StartBuild failed: {}",
                        grpc_aware_error_message(&e, self.verbose_failures)
                    ),
                    failure_details::execution::Code::ExecutionUnknown,
                ))
            })?;
        let output_path_target = {
            let state = self.state.lock().unwrap();
            blaze_util::check_state!(
                state.output_path_target.is_none(),
                "outputPathTarget must be null"
            );
            drop(state);
            Self::construct_output_path_target(&output_path_prefix, &response)?
        };
        self.state.lock().unwrap().output_path_target = Some(output_path_target.clone());
        Self::prepare_output_path(&output_path, &output_path_target)?;
        if finalize_actions
            && let Some(initial_output_path_contents) = &response.initial_output_path_contents
            && Some(&initial_output_path_contents.build_id) != self.last_build_id.as_ref()
        {
            return Ok(ModifiedFileSet::EVERYTHING_DELETED);
        }
        Ok(ModifiedFileSet::EVERYTHING_MODIFIED)
    }

    /// `stageArtifacts(files)`: StageArtifacts requests of the files (their paths relative to
    /// the output path and their digests), each request under the outbound message size (a
    /// request has at least one file); every file must be staged.
    ///
    /// PORT: Java takes `List<FileMetadata>` and reads only `path()` and `digest()`.
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:285 BazelOutputService.stageArtifacts
    pub fn stage_artifacts(&self, files: &[(Path, Digest)]) -> io::Result<()> {
        let output_path = (self.output_path_supplier)();
        let build_id = self
            .state
            .lock()
            .unwrap()
            .build_id
            .clone()
            .unwrap_or_default();
        let initial_request_size = StageArtifactsRequest {
            build_id: build_id.clone(),
            artifacts: Vec::new(),
        }
        .encoded_len() as i32;
        let mut files = files;
        while !files.is_empty() {
            let mut request = StageArtifactsRequest {
                build_id: build_id.clone(),
                artifacts: Vec::new(),
            };
            let mut request_size = initial_request_size;
            let mut end_idx = 0;
            while end_idx < files.len() {
                let (path, digest) = &files[end_idx];
                let path = path.relative_to(&output_path).to_string();
                request_size +=
                    self.stage_artifacts_request_artifact_without_path_size + java_length(&path);
                if end_idx > 0 && request_size > self.max_outbound_message_size {
                    break;
                }
                request.artifacts.push(stage_artifacts_request::Artifact {
                    path,
                    locator: Some(file_artifact_locator(digest)),
                });
                end_idx += 1;
            }
            let files_in_request = &files[..end_idx];
            files = &files[end_idx..];
            let response: StageArtifactsResponse = self.call(
                methods::STAGE_ARTIFACTS,
                "BazelOutputService.StageArtifacts",
                &request,
            )?;
            if response.responses.len() != files_in_request.len() {
                return Err(io_exception(format!(
                    "StageArtifacts failed: expect {} responses from StageArtifactsResponse, got {}",
                    files_in_request.len(),
                    response.responses.len()
                )));
            }
            for (i, file_response) in response.responses.iter().enumerate() {
                let status = file_response.status.clone().unwrap_or_default();
                if status.code != tonic::Code::Ok as i32 {
                    return Err(io_exception(format!(
                        "Failed to stage {}, code: {}",
                        files_in_request[i].0.relative_to(&output_path),
                        crate::text_format::printer().print_to_string(&status)
                    )));
                }
            }
        }
        Ok(())
    }

    /// `finalizeBuild(buildSuccessful)`: FinalizeBuild; the build's state is cleared whatever
    /// the outcome. An interruption of the call is `AbruptExitOrInterrupted::Interrupted`.
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:369 BazelOutputService.finalizeBuild
    pub fn finalize_build(&self, build_successful: bool) -> Result<(), AbruptExitOrInterrupted> {
        let build_id = self
            .state
            .lock()
            .unwrap()
            .build_id
            .clone()
            .unwrap_or_else(|| panic!("NullPointerException"));
        let request = FinalizeBuildRequest {
            build_id,
            build_successful,
        };
        let result: io::Result<FinalizeBuildResponse> = self.call(
            methods::FINALIZE_BUILD,
            "BazelOutputService.FinalizeBuild",
            &request,
        );
        {
            let mut state = self.state.lock().unwrap();
            state.build_id = None;
            state.output_path_target = None;
        }
        result.map(|_| ()).map_err(|e| {
            // `catch (IOException e)` only: an InterruptedException passes it, as finalizeBuild
            // declares (BazelOutputService.java:370, :376-388); the `finally` above has run.
            if crate::common::errors::is_interrupted(&e) {
                return AbruptExitOrInterrupted::Interrupted;
            }
            execution_failure(
                format!(
                    "FinalizeBuild failed: {}",
                    grpc_aware_error_message(&e, self.verbose_failures)
                ),
                failure_details::execution::Code::ExecutionUnknown,
            )
            .into()
        })
    }

    /// `finalizeAction(action, outputMetadataStore)`: FinalizeArtifacts requests of the
    /// action's file outputs (tree artifacts by their children; omitted outputs skipped), each
    /// under the outbound message size unless one artifact alone exceeds it; the last request
    /// is sent even when it is empty.
    ///
    /// PORT: Java takes the `Action` and reads only `getOutputs()`.
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:429 BazelOutputService.finalizeAction
    pub fn finalize_action(
        &self,
        outputs: &[ActionInputRef],
        output_metadata_store: &dyn OutputMetadataStore,
    ) -> Result<(), IoOrInterruptedException> {
        let exec_root = (self.exec_root_supplier)();
        let output_path = (self.output_path_supplier)();
        let build_id = self
            .state
            .lock()
            .unwrap()
            .build_id
            .clone()
            .unwrap_or_default();
        let mut finalizer = RequestSizeLimitingActionFinalizer {
            service: self,
            builder: FinalizeArtifactsRequest {
                build_id: build_id.clone(),
                artifacts: Vec::new(),
            },
            request_size: 0,
            initial_request_size: FinalizeArtifactsRequest {
                build_id,
                artifacts: Vec::new(),
            }
            .encoded_len() as i32,
            exec_root,
            output_path,
            output_metadata_store,
        };
        finalizer.request_size = finalizer.initial_request_size;
        for output in outputs {
            if output_metadata_store.artifact_omitted(output) {
                continue;
            }
            let is_tree = output
                .0
                .as_artifact()
                .is_some_and(|artifact| artifact.is_tree_artifact());
            if is_tree {
                let children = output_metadata_store
                    .get_tree_artifact_value(output)?
                    .get_children();
                for child in &children {
                    finalizer.add_artifact(child)?;
                }
            } else {
                finalizer.add_artifact(output)?;
            }
        }
        finalizer.send_pending_request()?;
        Ok(())
    }

    /// `getBatchStatter()`'s `batchStat(paths)`: one BatchStat request for the exec paths under
    /// the output path (or its target); the others (and the paths the server does not know)
    /// are `None`.
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:654 BazelOutputService.getBatchStatter
    pub fn batch_stat(
        &self,
        paths: &[PathFragment],
    ) -> io::Result<Vec<Option<BazelOutputServiceStat>>> {
        let output_path = (self.output_path_supplier)().as_fragment().clone();
        let exec_root = (self.exec_root_supplier)();
        let (build_id, output_path_target) = {
            let state = self.state.lock().unwrap();
            (state.build_id.clone(), state.output_path_target.clone())
        };
        let mut request = BatchStatRequest {
            build_id: build_id.unwrap_or_else(|| panic!("NullPointerException")),
            paths: Vec::new(),
        };
        let mut unsupported = std::collections::HashSet::new();
        for (index, exec_path) in paths.iter().enumerate() {
            let path = exec_root.get_relative(exec_path).as_fragment().clone();
            let path_string = if path.starts_with(&output_path) {
                Some(path.relative_to(&output_path).to_string())
            } else {
                let target = output_path_target
                    .as_ref()
                    .unwrap_or_else(|| panic!("NullPointerException"));
                path.starts_with(target)
                    .then(|| path.relative_to(target).to_string())
            };
            match path_string {
                Some(path_string) => request.paths.push(path_string),
                None => {
                    unsupported.insert(index);
                }
            }
        }
        let response: BatchStatResponse = self.call(
            methods::BATCH_STAT,
            "BazelOutputService.BatchStat",
            &request,
        )?;
        if response.responses.len() != request.paths.len() {
            return Err(io_exception(format!(
                "BatchStat failed: expect {} responses, got {}",
                request.paths.len(),
                response.responses.len()
            )));
        }
        // `response.getResponses(i)` with `i` the index among all the paths, as Java does (past
        // the responses it is an IndexOutOfBoundsException).
        let mut result = Vec::with_capacity(paths.len());
        for i in 0..paths.len() {
            if unsupported.contains(&i) {
                result.push(None);
                continue;
            }
            let Some(stat) = response.responses[i].stat.as_ref() else {
                result.push(None);
                continue;
            };
            result.push(stat_of(stat)?);
        }
        Ok(result)
    }

    /// `clean()`: Clean of the output base's state on the server; a failure is an
    /// `EnvironmentalExecException` (`UNEXPECTED_EXCEPTION`), an interruption is
    /// `ExecException::Interrupted` (`InterruptedException`).
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:733 BazelOutputService.clean
    pub fn clean(&self) -> Result<(), blaze_exec::actions::ExecException> {
        let request = CleanRequest {
            output_base_id: self.output_base_id.clone(),
        };
        let result: io::Result<CleanResponse> =
            self.call(methods::CLEAN, "BazelOutputService.Clean", &request);
        result.map(|_| ()).map_err(|e| {
            // `catch (IOException e)` only: an InterruptedException passes it, as clean()
            // declares (BazelOutputService.java:733-739).
            if crate::common::errors::is_interrupted(&e) {
                return blaze_exec::actions::ExecException::Interrupted;
            }
            // new EnvironmentalExecException(e, code): super(cause), so the message is the
            // cause's toString(); the failure detail gets that message when it is read
            // (getFailureDetail(message)).
            let message = crate::common::errors::java_to_string(&e);
            blaze_exec::actions::ExecException::Environmental(EnvironmentalExecException {
                message: message.clone(),
                failure_detail: FailureDetail {
                    message,
                    category: Some(failure_detail::Category::Execution(
                        failure_details::Execution {
                            code: failure_details::execution::Code::UnexpectedException as i32,
                        },
                    )),
                },
                lost_inputs: None,
            })
        })
    }

    /// `getXattrProvider(delegate).getFastDigest(path)`: for a path under the output path (or its
    /// target), a BatchStat of it; a path the server does not know is FileNotFoundException.
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:770 BazelOutputService.getXattrProvider
    pub fn get_fast_digest(&self, path: &Path) -> io::Result<FastDigest> {
        let output_path = (self.output_path_supplier)();
        let (build_id, output_path_target) = {
            let state = self.state.lock().unwrap();
            (
                state
                    .build_id
                    .clone()
                    .unwrap_or_else(|| panic!("NullPointerException")),
                state
                    .output_path_target
                    .clone()
                    .unwrap_or_else(|| panic!("NullPointerException")),
            )
        };
        let path_string = if path.starts_with(&output_path) {
            Some(path.relative_to(&output_path).to_string())
        } else if path.as_fragment().starts_with(&output_path_target) {
            Some(
                path.as_fragment()
                    .relative_to(&output_path_target)
                    .to_string(),
            )
        } else {
            None
        };
        let Some(path_string) = path_string else {
            return Ok(FastDigest::Delegate);
        };
        let request = BatchStatRequest {
            build_id,
            paths: vec![path_string],
        };
        let response: BatchStatResponse = self.call(
            methods::BATCH_STAT,
            "BazelOutputService.BatchStat",
            &request,
        )?;
        if response.responses.len() != 1 {
            return Err(io_exception(format!(
                "BatchStat failed: expect 1 response, got {}",
                response.responses.len()
            )));
        }
        let Some(stat) = &response.responses[0].stat else {
            // new FileNotFoundException(path.getPathString())
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                path.get_path_string().to_string(),
            ));
        };
        if let Some(batch_stat_response::stat::Type::File(file)) = &stat.r#type
            && let Some(locator) = &file.locator
        {
            let locator = unpack_file_artifact_locator(locator)?;
            return Ok(FastDigest::Answer(Some(DigestUtil::to_binary_digest(
                &locator.digest.unwrap_or_default(),
            ))));
        }
        Ok(FastDigest::Answer(None))
    }
}

/// `locator.unpack(FileArtifactLocator.class)`: an `InvalidProtocolBufferException` (an
/// `IOException`) when the `Any` holds another type.
fn unpack_file_artifact_locator(locator: &Any) -> io::Result<FileArtifactLocator> {
    if locator.type_url.rsplit('/').next() != Some("bazel_output_service_rev2.FileArtifactLocator")
    {
        return Err(io_exception(
            "Type of the Any message does not match the given class.",
        ));
    }
    FileArtifactLocator::decode(locator.value.as_slice()).map_err(|e| io_exception(e.to_string()))
}

/// The `FileStatusWithDigest` of a stat the server answered.
fn stat_of(stat: &batch_stat_response::Stat) -> io::Result<Option<BazelOutputServiceStat>> {
    use batch_stat_response::stat::Type;
    Ok(match &stat.r#type {
        Some(Type::File(file)) if file.locator.is_some() => {
            let locator =
                unpack_file_artifact_locator(file.locator.as_ref().expect("checked above"))?;
            Some(BazelOutputServiceStat::File(
                locator.digest.unwrap_or_default(),
            ))
        }
        Some(Type::Symlink(symlink)) => {
            Some(BazelOutputServiceStat::Symlink(symlink.target.clone()))
        }
        Some(Type::Directory(_)) => Some(BazelOutputServiceStat::Directory),
        _ => None,
    })
}

/// `finalizeAction`'s local class: the request being filled and its size.
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:435 BazelOutputService.finalizeAction.RequestSizeLimitingActionFinalizer
struct RequestSizeLimitingActionFinalizer<'a> {
    service: &'a BazelOutputService,
    builder: FinalizeArtifactsRequest,
    request_size: i32,
    initial_request_size: i32,
    exec_root: Path,
    output_path: Path,
    output_metadata_store: &'a dyn OutputMetadataStore,
}

impl RequestSizeLimitingActionFinalizer<'_> {
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:447 RequestSizeLimitingActionFinalizer.addArtifact
    fn add_artifact(&mut self, output: &ActionInputRef) -> Result<(), IoOrInterruptedException> {
        blaze_util::check_state!(
            !output
                .0
                .as_artifact()
                .is_some_and(|artifact| artifact.is_tree_artifact())
        );
        let metadata = self
            .output_metadata_store
            .get_output_metadata(output)?
            .unwrap_or_else(|| panic!("NullPointerException"));
        if metadata.get_type().is_file() {
            let digest = DigestUtil::build_digest_from_bytes(
                metadata
                    .get_digest()
                    .unwrap_or_else(|| panic!("NullPointerException")),
                metadata.get_size(),
            );
            let path = self
                .exec_root
                .get_relative(output.0.get_exec_path())
                .relative_to(&self.output_path)
                .to_string();
            let entry_size = self
                .service
                .finalize_artifacts_request_artifact_without_path_size
                + java_length(&path);
            if !self.builder.artifacts.is_empty()
                && self.request_size + entry_size > self.service.max_outbound_message_size
            {
                self.send_pending_request()?;
            }
            self.request_size += entry_size;
            self.builder
                .artifacts
                .push(finalize_artifacts_request::Artifact {
                    path,
                    locator: Some(file_artifact_locator(&digest)),
                });
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:467 RequestSizeLimitingActionFinalizer.sendPendingRequest
    fn send_pending_request(&mut self) -> Result<(), IoOrInterruptedException> {
        let _unused: FinalizeArtifactsResponse = self.service.call(
            methods::FINALIZE_ARTIFACTS,
            "BazelOutputService.FinalizeArtifacts",
            &self.builder,
        )?;
        self.builder.artifacts.clear();
        self.request_size = self.initial_request_size;
        Ok(())
    }
}

/// The symlink-tree part of `OutputService`, which `SymlinkTreeStrategy` reads.
impl blaze_exec::exec::symlink_tree_strategy::OutputService for BazelOutputService {
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:722 BazelOutputService.canCreateSymlinkTree
    fn can_create_symlink_tree(&self) -> bool {
        false
    }

    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:727 BazelOutputService.createSymlinkTree
    fn create_symlink_tree(
        &self,
        _symlinks: &std::collections::BTreeMap<PathFragment, Option<PathFragment>>,
        _symlink_tree_root: &PathFragment,
    ) -> Result<(), blaze_exec::actions::ExecException> {
        panic!("UnsupportedOperationException")
    }
}

impl blaze_exec::exec::module_output_service::ModuleOutputService for BazelOutputService {
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:132 BazelOutputService.getFileSystemName
    fn get_file_system_name(&self, output_base_file_system_name: &str) -> String {
        BazelOutputService::get_file_system_name(self, output_base_file_system_name)
    }

    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:203 BazelOutputService.startBuild
    fn start_build(
        &self,
        build_id: &str,
        workspace_name: &str,
        finalize_actions: bool,
    ) -> Result<ModifiedFileSet, AbruptExitOrInterrupted> {
        BazelOutputService::start_build(self, build_id, workspace_name, finalize_actions)
    }

    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:369 BazelOutputService.finalizeBuild
    fn finalize_build(&self, build_successful: bool) -> Result<(), AbruptExitOrInterrupted> {
        BazelOutputService::finalize_build(self, build_successful)
    }

    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:733 BazelOutputService.clean
    fn clean(&self) -> Result<(), blaze_exec::actions::ExecException> {
        BazelOutputService::clean(self)
    }

    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:654 BazelOutputService.getBatchStatter
    fn batch_stat(
        &self,
        exec_paths: &[PathFragment],
    ) -> io::Result<Vec<Option<blaze_exec::exec::module_output_service::OutputServiceFileStatus>>>
    {
        use blaze_exec::exec::module_output_service::OutputServiceFileStatus;
        Ok(BazelOutputService::batch_stat(self, exec_paths)?
            .into_iter()
            .map(|stat| {
                stat.map(|stat| match stat {
                    // getDigest(): DigestUtil.toBinaryDigest(digest); getSize():
                    // digest.getSizeBytes().
                    BazelOutputServiceStat::File(digest) => OutputServiceFileStatus::File {
                        digest: DigestUtil::to_binary_digest(&digest),
                        size: digest.size_bytes,
                    },
                    BazelOutputServiceStat::Symlink(target) => {
                        OutputServiceFileStatus::Symlink { target }
                    }
                    BazelOutputServiceStat::Directory => OutputServiceFileStatus::Directory,
                })
            })
            .collect())
    }

    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:770 BazelOutputService.getXattrProvider
    fn get_xattr_provider(
        self: Arc<Self>,
        delegate: Arc<dyn blaze_vfs::syscall_cache::XattrProvider>,
    ) -> Arc<dyn blaze_vfs::syscall_cache::XattrProvider> {
        Arc::new(BazelOutputServiceXattrProvider {
            service: self,
            delegate,
        })
    }
}

/// The `DelegatingXattrProvider` that `getXattrProvider(delegate)` returns: the fast digest of a
/// path under the output path (or its target) is the server's; any other path, and every
/// extended attribute, is the delegate's.
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:771 BazelOutputService.getXattrProvider
struct BazelOutputServiceXattrProvider {
    service: Arc<BazelOutputService>,
    delegate: Arc<dyn blaze_vfs::syscall_cache::XattrProvider>,
}

impl blaze_vfs::syscall_cache::XattrProvider for BazelOutputServiceXattrProvider {
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:774 BazelOutputService.getXattrProvider
    fn get_fast_digest(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        match self.service.get_fast_digest(path)? {
            // super.getFastDigest(path): the delegate's.
            FastDigest::Delegate => self.delegate.get_fast_digest(path),
            FastDigest::Answer(digest) => Ok(digest),
        }
    }

    // Java: com/google/devtools/build/lib/vfs/XattrProvider.java:56 XattrProvider.DelegatingXattrProvider.getxattr
    fn getxattr(&self, path: &Path, xattr_name: &str) -> io::Result<Option<Vec<u8>>> {
        self.delegate.getxattr(path, xattr_name)
    }

    // Java: com/google/devtools/build/lib/vfs/XattrProvider.java:61 XattrProvider.DelegatingXattrProvider.getxattr
    fn getxattr_with(
        &self,
        path: &Path,
        xattr_name: &str,
        follow_symlinks: blaze_vfs::Symlinks,
    ) -> io::Result<Option<Vec<u8>>> {
        self.delegate
            .getxattr_with(path, xattr_name, follow_symlinks)
    }
}

/// `finalizeAction(action, outputMetadataStore)` as the executor calls it with
/// `--experimental_remote_output_service`'s `finalizeActions`.
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:429 BazelOutputService.finalizeAction
impl blaze_exec::exec::action_execution_context::ActionFinalizer for BazelOutputService {
    fn finalize_action(
        &self,
        _action: &dyn blaze_exec::actions::ActionExecutionMetadata,
        _action_ref: &blaze_actions::actions::action::ActionRef,
        outputs: &[ActionInputRef],
        output_metadata_store: &dyn OutputMetadataStore,
    ) -> Result<(), blaze_exec::exec::action_execution_context::SpawnCacheError> {
        use blaze_exec::exec::action_execution_context::SpawnCacheError;
        BazelOutputService::finalize_action(self, outputs, output_metadata_store).map_err(|e| {
            match e {
                IoOrInterruptedException::Io(e) => SpawnCacheError::Io(e),
                IoOrInterruptedException::Interrupted(_) => {
                    SpawnCacheError::Exec(blaze_exec::actions::ExecException::Interrupted)
                }
            }
        })
    }
}
