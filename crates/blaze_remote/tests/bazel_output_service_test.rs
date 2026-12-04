//! Port of `BazelOutputServiceTest`: the batching of StageArtifacts and FinalizeArtifacts under
//! the outbound message size.
// Java: com/google/devtools/build/lib/remote/BazelOutputServiceTest.java BazelOutputServiceTest

mod util;

use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use blaze_actions::{
    ActionLookupKey, ActionLookupKeyRef, Artifact, ArtifactOwner, ArtifactRoot, RootType,
};
use blaze_cmdline::Label;
use blaze_exec::actions::action_adapters::artifact_input;
use blaze_exec::actions::cache::output_metadata_store::{
    IoOrInterruptedException, OutputMetadataStore,
};
use blaze_exec::actions::{ActionInputRef, FileArtifactValue, TreeArtifactValue};
use blaze_optdefs::misc::remote_options::RemoteOptions;
use blaze_protos::bazel_output_service::{
    BatchStatRequest, BatchStatResponse, CleanRequest, CleanResponse, FinalizeArtifactsRequest,
    FinalizeArtifactsResponse, FinalizeBuildRequest, FinalizeBuildResponse, StageArtifactsRequest,
    StageArtifactsResponse, StartBuildRequest, StartBuildResponse, stage_artifacts_response,
};
use blaze_remote::bazel_output_service::BazelOutputService;
use blaze_remote::grpc::stubs::bazel_output_service_server;
use blaze_remote::reapi::rpc;
use blaze_remote::remote_retrier::{GRPC_RESULT_CLASSIFIER, RemoteRetrier};
use blaze_remote::retrier::{ALLOW_ALL_CALLS, RejectedExecutionException, RetryScheduler};
use blaze_remote::util::digest_util::DigestUtil;
use blaze_vfs::{DigestHashFunction, Path, UnixFileSystem};
use prost::Message as _;
use tonic::{Request, Response, Status};
use util::grpc_server::FakeServer;

/// `FakeBazelOutputService`: answers StartBuild with the suffix "suffix", every staged artifact
/// with OK, and records the StageArtifacts and FinalizeArtifacts requests.
#[derive(Clone, Default)]
struct FakeBazelOutputService {
    stage_requests: Arc<Mutex<Vec<StageArtifactsRequest>>>,
    finalize_requests: Arc<Mutex<Vec<FinalizeArtifactsRequest>>>,
}

#[async_trait]
impl bazel_output_service_server::BazelOutputService for FakeBazelOutputService {
    async fn clean(
        &self,
        _request: Request<CleanRequest>,
    ) -> Result<Response<CleanResponse>, Status> {
        Err(Status::unimplemented("Clean"))
    }

    async fn start_build(
        &self,
        _request: Request<StartBuildRequest>,
    ) -> Result<Response<StartBuildResponse>, Status> {
        Ok(Response::new(StartBuildResponse {
            output_path_suffix: "suffix".to_string(),
            ..Default::default()
        }))
    }

    async fn stage_artifacts(
        &self,
        request: Request<StageArtifactsRequest>,
    ) -> Result<Response<StageArtifactsResponse>, Status> {
        let request = request.into_inner();
        let responses = (0..request.artifacts.len())
            .map(|_| stage_artifacts_response::Response {
                // OK
                status: Some(rpc::Status {
                    code: 0,
                    ..Default::default()
                }),
                ..Default::default()
            })
            .collect();
        self.stage_requests.lock().unwrap().push(request);
        Ok(Response::new(StageArtifactsResponse { responses }))
    }

    async fn finalize_artifacts(
        &self,
        request: Request<FinalizeArtifactsRequest>,
    ) -> Result<Response<FinalizeArtifactsResponse>, Status> {
        self.finalize_requests
            .lock()
            .unwrap()
            .push(request.into_inner());
        Ok(Response::new(FinalizeArtifactsResponse::default()))
    }

    async fn finalize_build(
        &self,
        _request: Request<FinalizeBuildRequest>,
    ) -> Result<Response<FinalizeBuildResponse>, Status> {
        Err(Status::unimplemented("FinalizeBuild"))
    }

    async fn batch_stat(
        &self,
        _request: Request<BatchStatRequest>,
    ) -> Result<Response<BatchStatResponse>, Status> {
        Err(Status::unimplemented("BatchStat"))
    }
}

/// The retrier of the tests calls once (Java mocks it to call the callable directly).
struct ZeroDelayRetryScheduler;

#[async_trait]
impl RetryScheduler for ZeroDelayRetryScheduler {
    async fn schedule(&self, _delay_millis: i64) -> Result<(), RejectedExecutionException> {
        Ok(())
    }
}

/// `ActionsTestUtil.NULL_ARTIFACT_OWNER`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct NullArtifactOwner;

impl fmt::Display for NullArtifactOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NULL_ARTIFACT_OWNER")
    }
}

impl ActionLookupKey for NullArtifactOwner {
    fn get_label(&self) -> Option<Label> {
        Some(Label::parse_canonical_unchecked("//null/action:owner"))
    }
    fn get_configuration_checksum(&self) -> Option<String> {
        None
    }
    fn function_name(&self) -> &'static str {
        "NULL_ARTIFACT_OWNER"
    }
    fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
        other.as_any().is::<NullArtifactOwner>()
    }
    fn key_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

// Java: ActionsTestUtil.createArtifact(ArtifactRoot root, String path)
fn create_artifact(root: &ArtifactRoot, path: &str) -> ActionInputRef {
    let exec_path = root.get_exec_path().get_relative_str(path);
    artifact_input(&Artifact::create_derived_artifact(
        root.clone(),
        exec_path,
        ActionLookupKeyRef::new(NullArtifactOwner),
    ))
}

/// The `OutputMetadataStore` mock of the tests: the metadata of each output by exec path.
#[derive(Default)]
struct FakeOutputMetadataStore {
    metadata: HashMap<String, FileArtifactValue>,
}

impl OutputMetadataStore for FakeOutputMetadataStore {
    fn inject_file(&self, _output: &ActionInputRef, _metadata: FileArtifactValue) {
        unreachable!()
    }
    fn inject_tree(&self, _output: &ActionInputRef, _tree: TreeArtifactValue) {
        unreachable!()
    }
    fn get_output_metadata(
        &self,
        output: &ActionInputRef,
    ) -> Result<Option<FileArtifactValue>, IoOrInterruptedException> {
        Ok(self
            .metadata
            .get(output.0.get_exec_path().get_path_string())
            .cloned())
    }
    fn get_tree_artifact_value(
        &self,
        _tree_artifact: &ActionInputRef,
    ) -> Result<TreeArtifactValue, IoOrInterruptedException> {
        unreachable!()
    }
    fn mark_omitted(&self, _output: &ActionInputRef) {
        unreachable!()
    }
    // Mockito's default: false.
    fn artifact_omitted(&self, _artifact: &ActionInputRef) -> bool {
        false
    }
    fn reset_outputs(&self, _outputs: &[ActionInputRef]) {
        unreachable!()
    }
}

struct Fixture {
    fake_service: FakeBazelOutputService,
    _fake_server: FakeServer,
    channel: blaze_remote::grpc::ReferenceCountedChannel,
    _dir: tempfile::TempDir,
    output_base: Path,
    exec_root: Path,
    output_path: Path,
    digest_util: DigestUtil,
    artifact_root: ArtifactRoot,
}

impl Fixture {
    // Java: setUp
    fn set_up() -> Fixture {
        let fake_service = FakeBazelOutputService::default();
        let mut fake_server = FakeServer::new();
        fake_server
            .service_registry
            .add_bazel_output_service(fake_service.clone());
        fake_server.start();
        let channel = fake_server.channel(Vec::new(), None);
        // PORT: InMemoryFileSystem: a temporary directory of the local file system.
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path())
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let output_base = Path::create_from_str(&format!("{root}/output_base"), &fs);
        let exec_root = Path::create_from_str(&format!("{root}/workspace"), &fs);
        let output_path = exec_root.get_relative_str("outputs");
        let digest_util = DigestUtil::new(DigestHashFunction::Sha256);
        let artifact_root =
            ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["outputs"]);
        artifact_root
            .get_root()
            .as_path()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        Fixture {
            fake_service,
            _fake_server: fake_server,
            channel,
            _dir: dir,
            output_base,
            exec_root,
            output_path,
            digest_util,
            artifact_root,
        }
    }

    fn create_service(&self, max_outbound_message_size: i32) -> BazelOutputService {
        let mut options = RemoteOptions::default();
        options.remote_max_retry_attempts = 0;
        let retrier = Arc::new(RemoteRetrier::new(
            &options,
            GRPC_RESULT_CLASSIFIER.clone(),
            Arc::new(ZeroDelayRetryScheduler),
            ALLOW_ALL_CALLS.clone(),
        ));
        let exec_root = self.exec_root.clone();
        let output_path = self.output_path.clone();
        let service = BazelOutputService::new(
            &self.output_base,
            Arc::new(move || exec_root.clone()),
            Arc::new(move || output_path.clone()),
            &self.digest_util,
            "cache".to_string(),
            "instance".to_string(),
            "/prefix".to_string(),
            max_outbound_message_size,
            /* verbose_failures= */ false,
            retrier,
            self.channel.clone(),
            /* last_build_id= */ None,
        );
        let _unused = service
            .start_build(
                &uuid::Uuid::new_v4(),
                "workspace",
                /* finalize_actions= */ true,
            )
            .unwrap();
        service
    }

    fn stage_requests(&self) -> Vec<StageArtifactsRequest> {
        self.fake_service.stage_requests.lock().unwrap().clone()
    }

    fn finalize_requests(&self) -> Vec<FinalizeArtifactsRequest> {
        self.fake_service.finalize_requests.lock().unwrap().clone()
    }

    /// A regular file of `size` bytes with the digest `digest` (Java mocks the
    /// `FileArtifactValue`: type REGULAR_FILE, `getDigest()`, `getSize()`).
    fn file_metadata(digest: Vec<u8>, size: i64) -> FileArtifactValue {
        FileArtifactValue::create_for_virtual_action_input(digest, size)
    }
}

#[test]
fn stage_artifacts_small_message_single_batch() {
    let t = Fixture::set_up();
    let service = t.create_service(10000); // large limit
    let files: Vec<_> = (0..5)
        .map(|i| {
            (
                t.output_path.get_relative_str(&format!("file{i}")),
                t.digest_util.compute(&[i as u8]),
            )
        })
        .collect();

    service.stage_artifacts(&files).unwrap();

    assert_eq!(t.stage_requests().len(), 1);
    assert_eq!(t.stage_requests()[0].artifacts.len(), 5);
}

#[test]
fn stage_artifacts_large_message_multiple_batches() {
    let t = Fixture::set_up();
    // Set a small limit to force splitting.
    let service = t.create_service(300);
    let files: Vec<_> = (0..10)
        .map(|i| {
            (
                // Use a relatively long path to increase size
                t.output_path
                    .get_relative_str(&format!("very/long/path/to/file/number/{i}")),
                t.digest_util.compute(&[i as u8]),
            )
        })
        .collect();

    service.stage_artifacts(&files).unwrap();

    // Verify that we split into multiple requests
    assert!(t.stage_requests().len() > 1);
    let mut total_staged = 0;
    for request in t.stage_requests() {
        total_staged += request.artifacts.len();
        // Protobuf serialized size should be within limit.
        assert!(request.encoded_len() <= 300);
    }
    assert_eq!(total_staged, 10);
}

#[test]
fn finalize_artifacts_small_message_single_batch() {
    let t = Fixture::set_up();
    let service = t.create_service(10000); // large limit
    let mut store = FakeOutputMetadataStore::default();
    let mut outputs = Vec::new();
    for i in 0..5u8 {
        let artifact = create_artifact(&t.artifact_root, &format!("out{i}"));
        store.metadata.insert(
            artifact.0.get_exec_path().get_path_string().to_string(),
            Fixture::file_metadata(vec![i], 100),
        );
        outputs.push(artifact);
    }

    service.finalize_action(&outputs, &store).unwrap();

    assert_eq!(t.finalize_requests().len(), 1);
    assert_eq!(t.finalize_requests()[0].artifacts.len(), 5);
}

#[test]
fn finalize_artifacts_large_message_multiple_batches() {
    let t = Fixture::set_up();
    let service = t.create_service(300); // small limit
    let mut store = FakeOutputMetadataStore::default();
    let mut outputs = Vec::new();
    for i in 0..10u8 {
        let artifact = create_artifact(
            &t.artifact_root,
            &format!("very/long/path/to/output/file/number/{i}"),
        );
        store.metadata.insert(
            artifact.0.get_exec_path().get_path_string().to_string(),
            Fixture::file_metadata(vec![i], 100),
        );
        outputs.push(artifact);
    }

    service.finalize_action(&outputs, &store).unwrap();

    assert!(t.finalize_requests().len() > 1);
    let mut total_finalized = 0;
    for request in t.finalize_requests() {
        total_finalized += request.artifacts.len();
        assert!(request.encoded_len() <= 300);
    }
    assert_eq!(total_finalized, 10);
}

#[test]
fn finalize_artifacts_giant_artifact_no_empty_request() {
    let t = Fixture::set_up();
    // Limit is small (150), but the base request size (with buildId) plus one giant artifact
    // will definitely exceed it.
    // We want to verify that we don't send an empty request first.
    let service = t.create_service(150);
    let mut store = FakeOutputMetadataStore::default();

    // Add one giant artifact
    let artifact = create_artifact(
        &t.artifact_root,
        &format!("a/very/{}path/to/giant/artifact", "long/".repeat(20)),
    );
    store.metadata.insert(
        artifact.0.get_exec_path().get_path_string().to_string(),
        Fixture::file_metadata(vec![1, 2, 3], 100),
    );
    let outputs = vec![artifact];

    service.finalize_action(&outputs, &store).unwrap();

    // We expect exactly 1 request (the one containing the giant artifact).
    assert_eq!(t.finalize_requests().len(), 1);
    assert_eq!(t.finalize_requests()[0].artifacts.len(), 1);
}
