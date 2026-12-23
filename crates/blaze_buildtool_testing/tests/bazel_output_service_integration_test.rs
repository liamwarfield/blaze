//! Blaze-only end-to-end test of `--experimental_remote_output_service`: builds against the
//! remote worker (the CAS) and a fake Bazel output service, both on 127.0.0.1, and checks the
//! calls the service gets: StartBuild, FinalizeArtifacts, BatchStat, StageArtifacts and
//! FinalizeBuild of each build, and Clean of `clean`. Bazel has no such integration test at the
//! pin. Every check is pinned to the oracle record below; the cites at the checks name the lines
//! of BazelOutputService.java that make each call.
//!
//! The record: scripts/remote/output-service-probe ran Bazel at the pin against
//! scripts/remote/fake-output-service.py on 2026-12-23 (side `oracle-1223`), in
//! ~/.cache/blaze/work/remote-9/ofs-probe/oracle-1223: the requests in `log/requests.jsonl`
//! (normalised by scripts/remote/output-service-compare) and the output path
//! `ur/<md5>/execroot/_main/bazel-out`, a symbolic link to the prefix joined with the suffix the
//! service answered. As there: StartBuild's fields (args, prefix, the one alias of the output
//! path to "."), a new build id per build under one output base id, StartBuild first and
//! FinalizeBuild last in each build, the content digests of the finalized and staged outputs,
//! and one Clean with the output base id for `clean`.
//!
//! The calls for the genrule's output in each build: for `//:a` in the record, the step `build`
//! has one BatchStat path and one FinalizeArtifacts entry; `nothing` has one BatchStat path, no
//! FinalizeArtifacts entry; `cached` (after `clean`) has one StageArtifacts entry, one BatchStat
//! path and one FinalizeArtifacts entry. No build stages anything else. BatchStat calls run
//! concurrently, so their order is not checked. The workspace status files are left out: the
//! harness's status action is the dummy of AnalysisTestUtil.java:225, not the action the oracle
//! runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_buildtool_testing::worker_instance::{WorkerInstance, create_worker};
use blaze_protos::bazel_output_service::{
    BatchStatRequest, BatchStatResponse, CleanRequest, CleanResponse, FinalizeArtifactsRequest,
    FinalizeArtifactsResponse, FinalizeBuildRequest, FinalizeBuildResponse, StageArtifactsRequest,
    StageArtifactsResponse, StartBuildRequest, StartBuildResponse, batch_stat_response,
    stage_artifacts_response, start_build_request,
};
use blaze_protos::bazel_output_service_rev2::{FileArtifactLocator, StartBuildArgs};
use blaze_protos::build::bazel::remote::execution::v2::{Digest, digest_function};
use blaze_protos::google::protobuf::Any;
use blaze_remote::grpc::stubs::bazel_output_service_server::{
    BazelOutputService, BazelOutputServiceServer,
};
use blaze_remote::reapi::rpc;
use blaze_remote::util::digest_util::DigestUtil;
use blaze_runtime::bazel_modules::{
    BlockWaitingModule, BuildSummaryStatsModule, CredentialModule, RemoteModule,
};
use blaze_runtime::module::BlazeModule;
use blaze_vfs::DigestHashFunction;
use parking_lot::Mutex;
use prost::Message as _;
use tonic::{Request, Response, Status};

/// The suffix the fake answers StartBuild with: the output path becomes a symbolic link to
/// `<prefix>/<suffix>` (BazelOutputService.java:157-195).
const OUTPUT_PATH_SUFFIX: &str = "out";

/// One call the fake service got, or the command the test ran next.
#[derive(Clone, Debug)]
enum Call {
    Command(String),
    StartBuild(StartBuildRequest),
    StageArtifacts(StageArtifactsRequest),
    FinalizeArtifacts(FinalizeArtifactsRequest),
    FinalizeBuild(FinalizeBuildRequest),
    BatchStat(BatchStatRequest),
    Clean(CleanRequest),
}

/// A Bazel output service that keeps its output tree in a plain directory
/// (`<prefix>/<OUTPUT_PATH_SUFFIX>`): StageArtifacts copies each blob from the worker's CAS
/// there, BatchStat answers from the files there, and every call is recorded.
#[derive(Clone)]
struct FakeBazelOutputService {
    calls: Arc<Mutex<Vec<Call>>>,
    output_path_target: PathBuf,
    /// The worker's CAS directory (`WorkerInstance.getCasPath()`).
    cas_path: PathBuf,
}

impl FakeBazelOutputService {
    fn record(&self, call: Call) {
        self.calls.lock().push(call);
    }

    fn locator(digest: Digest) -> Any {
        Any {
            type_url: "type.googleapis.com/bazel_output_service_rev2.FileArtifactLocator"
                .to_string(),
            value: FileArtifactLocator {
                digest: Some(digest),
            }
            .encode_to_vec(),
        }
    }
}

fn ok_status() -> rpc::Status {
    rpc::Status {
        code: 0,
        ..Default::default()
    }
}

#[tonic::codegen::async_trait]
impl BazelOutputService for FakeBazelOutputService {
    async fn clean(
        &self,
        request: Request<CleanRequest>,
    ) -> Result<Response<CleanResponse>, Status> {
        self.record(Call::Clean(request.into_inner()));
        Ok(Response::new(CleanResponse::default()))
    }

    async fn start_build(
        &self,
        request: Request<StartBuildRequest>,
    ) -> Result<Response<StartBuildResponse>, Status> {
        self.record(Call::StartBuild(request.into_inner()));
        std::fs::create_dir_all(&self.output_path_target)
            .map_err(|e| Status::internal(e.to_string()))?;
        Ok(Response::new(StartBuildResponse {
            output_path_suffix: OUTPUT_PATH_SUFFIX.to_string(),
            ..Default::default()
        }))
    }

    async fn stage_artifacts(
        &self,
        request: Request<StageArtifactsRequest>,
    ) -> Result<Response<StageArtifactsResponse>, Status> {
        let request = request.into_inner();
        let mut responses = Vec::new();
        for artifact in &request.artifacts {
            let locator = artifact
                .locator
                .as_ref()
                .ok_or_else(|| Status::invalid_argument("no locator"))?;
            let digest = FileArtifactLocator::decode(locator.value.as_slice())
                .map_err(|e| Status::invalid_argument(e.to_string()))?
                .digest
                .ok_or_else(|| Status::invalid_argument("no digest"))?;
            let blob = self
                .cas_path
                .join("cas")
                .join(&digest.hash[0..2])
                .join(&digest.hash);
            let dest = self.output_path_target.join(&artifact.path);
            let staged = dest
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::copy(&blob, &dest).map(|_| ()));
            responses.push(stage_artifacts_response::Response {
                status: Some(match staged {
                    Ok(()) => ok_status(),
                    Err(e) => rpc::Status {
                        // NOT_FOUND
                        code: 5,
                        message: format!("{}: {e}", blob.display()),
                        ..Default::default()
                    },
                }),
            });
        }
        self.record(Call::StageArtifacts(request));
        Ok(Response::new(StageArtifactsResponse { responses }))
    }

    async fn finalize_artifacts(
        &self,
        request: Request<FinalizeArtifactsRequest>,
    ) -> Result<Response<FinalizeArtifactsResponse>, Status> {
        self.record(Call::FinalizeArtifacts(request.into_inner()));
        Ok(Response::new(FinalizeArtifactsResponse::default()))
    }

    async fn finalize_build(
        &self,
        request: Request<FinalizeBuildRequest>,
    ) -> Result<Response<FinalizeBuildResponse>, Status> {
        self.record(Call::FinalizeBuild(request.into_inner()));
        Ok(Response::new(FinalizeBuildResponse::default()))
    }

    async fn batch_stat(
        &self,
        request: Request<BatchStatRequest>,
    ) -> Result<Response<BatchStatResponse>, Status> {
        let request = request.into_inner();
        let digest_util = DigestUtil::new(DigestHashFunction::Sha256);
        let responses = request
            .paths
            .iter()
            .map(|path| {
                let file = self.output_path_target.join(path);
                let stat = match std::fs::symlink_metadata(&file) {
                    Err(_) => None,
                    Ok(m) if m.is_dir() => Some(batch_stat_response::Stat {
                        r#type: Some(batch_stat_response::stat::Type::Directory(
                            batch_stat_response::stat::Directory {},
                        )),
                    }),
                    Ok(m) if m.is_file() => {
                        let contents = std::fs::read(&file).unwrap_or_default();
                        Some(batch_stat_response::Stat {
                            r#type: Some(batch_stat_response::stat::Type::File(
                                batch_stat_response::stat::File {
                                    locator: Some(Self::locator(digest_util.compute(&contents))),
                                },
                            )),
                        })
                    }
                    Ok(_) => Some(batch_stat_response::Stat { r#type: None }),
                };
                batch_stat_response::StatResponse { stat }
            })
            .collect();
        self.record(Call::BatchStat(request));
        Ok(Response::new(BatchStatResponse { responses }))
    }
}

/// The fake service, serving on 127.0.0.1 until it is dropped.
struct FakeServer {
    port: u16,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl FakeServer {
    fn start(service: FakeBazelOutputService) -> FakeServer {
        let listener =
            std::net::TcpListener::bind("127.0.0.1:0").expect("bind the fake output service");
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        blaze_remote::runtime::runtime().spawn(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            tonic::transport::Server::builder()
                .add_service(BazelOutputServiceServer::new(service))
                .serve_with_incoming_shutdown(
                    tonic::transport::server::TcpIncoming::from(listener),
                    async move {
                        let _ = stopped.await;
                    },
                )
                .await
                .expect("fake output service failed");
        });
        FakeServer {
            port,
            stop: Some(stop),
        }
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

struct Fixture {
    t: BuildIntegrationTestCase,
    calls: Arc<Mutex<Vec<Call>>>,
    output_path_prefix: PathBuf,
    worker_port: u16,
    // Dropped after the fixture's commands: the server, then the worker.
    _server: FakeServer,
    _worker: WorkerInstance,
}

impl Fixture {
    fn new() -> Fixture {
        let modules: Vec<Arc<dyn BlazeModule>> = vec![
            Arc::new(CredentialModule),
            Arc::new(RemoteModule::new()),
            Arc::new(BuildSummaryStatsModule),
            Arc::new(BlockWaitingModule::default()),
        ];
        let mut t = BuildIntegrationTestCase::new_with_modules(modules);
        let mut worker = create_worker(&[]);
        worker.start().expect("start the remote worker");
        let worker_port = worker.get_port();
        let root = t
            .get_workspace()
            .parent()
            .expect("the fixture's root")
            .to_path_buf();
        let output_path_prefix = root.join("output_service");
        let calls = Arc::new(Mutex::new(Vec::new()));
        let server = FakeServer::start(FakeBazelOutputService {
            calls: calls.clone(),
            output_path_target: output_path_prefix.join(OUTPUT_PATH_SUFFIX),
            cas_path: PathBuf::from(worker.get_cas_path().get_path_string()),
        });
        t.add_options(&[
            &format!("--remote_cache=grpc://127.0.0.1:{worker_port}"),
            &format!(
                "--experimental_remote_output_service=grpc://127.0.0.1:{}",
                server.port
            ),
            &format!(
                "--experimental_remote_output_service_output_path_prefix={}",
                output_path_prefix.display()
            ),
        ]);
        t.write(
            "BUILD",
            &[
                "genrule(",
                "  name = 'foo',",
                "  srcs = ['foo.in'],",
                "  outs = ['foo.out'],",
                "  cmd = 'echo -n foo > $@',",
                ")",
            ],
        );
        t.write("foo.in", &["foo"]);
        Fixture {
            t,
            calls,
            output_path_prefix,
            worker_port,
            _server: server,
            _worker: worker,
        }
    }

    fn command(&mut self, command: &str, args: &[&str]) {
        self.calls
            .lock()
            .push(Call::Command(format!("{command} {}", args.join(" "))));
        let result = self.t.run_command(command, args).clone();
        assert!(
            result.is_success(),
            "{command} {args:?} failed: {:?}\nevents:{}",
            result.get_failure_detail().map(|d| &d.message),
            self.t
                .events()
                .iter()
                .map(|e| format!("\n  {e}"))
                .collect::<String>()
        );
    }

    /// The service's calls, one list per command the test ran.
    fn calls_by_command(&self) -> Vec<(String, Vec<Call>)> {
        let mut out: Vec<(String, Vec<Call>)> = Vec::new();
        for call in self.calls.lock().iter() {
            match call {
                Call::Command(c) => out.push((c.clone(), Vec::new())),
                other => out
                    .last_mut()
                    .expect("a call before the first command")
                    .1
                    .push(other.clone()),
            }
        }
        out
    }
}

fn digest_of(contents: &str) -> Digest {
    DigestUtil::new(DigestHashFunction::Sha256).compute(contents.as_bytes())
}

fn file_digest(locator: Option<&Any>) -> Digest {
    let locator = locator.expect("a locator");
    assert_eq!(
        locator.type_url,
        "type.googleapis.com/bazel_output_service_rev2.FileArtifactLocator"
    );
    FileArtifactLocator::decode(locator.value.as_slice())
        .unwrap()
        .digest
        .expect("a digest")
}

/// The calls of one build: StartBuild first, FinalizeBuild(successful) last, every call in
/// between with the same build id (BazelOutputService.java:198-268, :395-410). Returns the
/// StartBuild request and the calls in between.
fn check_build_calls(fixture: &Fixture, calls: &[Call]) -> (StartBuildRequest, Vec<Call>) {
    let Some(Call::StartBuild(start)) = calls.first() else {
        panic!("a build starts with StartBuild: {calls:#?}");
    };
    let Some(Call::FinalizeBuild(finalize)) = calls.last() else {
        panic!("a build ends with FinalizeBuild: {calls:#?}");
    };
    assert_eq!(finalize.build_id, start.build_id);
    assert!(finalize.build_successful);
    // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:220 BazelOutputService.startBuild
    assert_eq!(start.version, 1);
    assert!(!start.output_base_id.is_empty());
    assert!(!start.build_id.is_empty());
    assert_eq!(
        start.output_path_prefix,
        fixture.output_path_prefix.display().to_string()
    );
    assert_eq!(
        start.output_path_aliases,
        vec![start_build_request::OutputPathAliasesEntry {
            key: fixture.t.get_output_path().display().to_string(),
            value: ".".to_string(),
        }]
    );
    let args = start.args.as_ref().expect("StartBuildArgs");
    assert_eq!(
        args.type_url,
        "type.googleapis.com/bazel_output_service_rev2.StartBuildArgs"
    );
    let args = StartBuildArgs::decode(args.value.as_slice()).unwrap();
    assert_eq!(
        args.remote_cache,
        format!("grpc://127.0.0.1:{}", fixture.worker_port)
    );
    assert_eq!(args.instance_name, "");
    assert_eq!(args.digest_function, digest_function::Value::Sha256 as i32);
    let middle = calls[1..calls.len() - 1].to_vec();
    for call in &middle {
        let build_id = match call {
            Call::StageArtifacts(r) => &r.build_id,
            Call::FinalizeArtifacts(r) => &r.build_id,
            Call::BatchStat(r) => &r.build_id,
            other => panic!("unexpected call within a build: {other:#?}"),
        };
        assert_eq!(build_id, &start.build_id);
    }
    (start.clone(), middle)
}

/// The paths of one build's BatchStat calls, in the order received.
fn batch_stat_paths(middle: &[Call]) -> Vec<String> {
    middle
        .iter()
        .filter_map(|c| match c {
            Call::BatchStat(r) => Some(r.paths.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

/// The paths of one build's FinalizeArtifacts entries, in the order received.
fn finalize_paths(middle: &[Call]) -> Vec<String> {
    middle
        .iter()
        .filter_map(|c| match c {
            Call::FinalizeArtifacts(r) => Some(r.artifacts.iter().map(|a| a.path.clone())),
            _ => None,
        })
        .flatten()
        .collect()
}

/// The paths of one build's StageArtifacts entries, in the order received.
fn stage_paths(middle: &[Call]) -> Vec<String> {
    middle
        .iter()
        .filter_map(|c| match c {
            Call::StageArtifacts(r) => Some(r.artifacts.iter().map(|a| a.path.clone())),
            _ => None,
        })
        .flatten()
        .collect()
}

/// The paths under a `bin` directory (the genrule's outputs, not the workspace status files),
/// sorted.
fn under_bin(paths: Vec<String>) -> Vec<String> {
    let mut paths: Vec<String> = paths.into_iter().filter(|p| p.contains("/bin/")).collect();
    paths.sort();
    paths
}

/// The path of `foo.out` relative to the output path, as the service sees it
/// (`execRoot.getRelative(execPath).relativeTo(outputPath)`, BazelOutputService.java:449).
fn foo_out(paths: impl Iterator<Item = String>) -> Option<String> {
    paths.into_iter().find(|p| p.ends_with("/bin/foo.out"))
}

// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:198 BazelOutputService.startBuild
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:429 BazelOutputService.finalizeAction
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:355 BazelOutputService.stageArtifacts
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:395 BazelOutputService.finalizeBuild
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:743 BazelOutputService.clean
// Java: com/google/devtools/build/lib/remote/BazelOutputService.java:756 BazelOutputService.batchStat
#[test]
fn blaze_only_build_rebuild_clean_and_cached_build_call_the_output_service() {
    let mut f = Fixture::new();
    f.command("build", &["//:foo"]);
    f.command("build", &["//:foo"]);
    f.command("clean", &[]);
    f.command("build", &["//:foo"]);

    let by_command = f.calls_by_command();
    let commands: Vec<&str> = by_command.iter().map(|(c, _)| c.as_str()).collect();
    assert_eq!(
        commands,
        ["build //:foo", "build //:foo", "clean ", "build //:foo"]
    );

    // The output path is a symbolic link to the service's directory
    // (BazelOutputService.java:136-155).
    let target = f.output_path_prefix.join(OUTPUT_PATH_SUFFIX);
    assert_eq!(std::fs::read_link(f.t.get_output_path()).unwrap(), target);

    // First build: the genrule runs locally and its output is finalized with its digest.
    let (start1, middle1) = check_build_calls(&f, &by_command[0].1);
    let finalized: BTreeMap<String, Digest> = middle1
        .iter()
        .filter_map(|c| match c {
            Call::FinalizeArtifacts(r) => Some(r.artifacts.clone()),
            _ => None,
        })
        .flatten()
        .map(|a| (a.path.clone(), file_digest(a.locator.as_ref())))
        .collect();
    let foo_path = foo_out(finalized.keys().cloned())
        .unwrap_or_else(|| panic!("foo.out is not finalized: {finalized:#?}"));
    assert_eq!(finalized[&foo_path], digest_of("foo"));
    assert_eq!(
        std::fs::read_to_string(target.join(&foo_path)).unwrap(),
        "foo"
    );
    // The oracle's step `build`.
    assert_eq!(under_bin(batch_stat_paths(&middle1)), [foo_path.clone()]);
    assert_eq!(under_bin(finalize_paths(&middle1)), [foo_path.clone()]);
    assert_eq!(stage_paths(&middle1), Vec::<String>::new());

    // Second build: the output files of the first are checked through BatchStat.
    let (start2, middle2) = check_build_calls(&f, &by_command[1].1);
    assert_ne!(start2.build_id, start1.build_id);
    assert_eq!(start2.output_base_id, start1.output_base_id);
    let stat_paths: Vec<String> = middle2
        .iter()
        .filter_map(|c| match c {
            Call::BatchStat(r) => Some(r.paths.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(
        stat_paths.contains(&foo_path),
        "foo.out is not stat-ed: {stat_paths:#?}"
    );
    // The oracle's step `nothing`.
    assert_eq!(under_bin(batch_stat_paths(&middle2)), [foo_path.clone()]);
    assert_eq!(under_bin(finalize_paths(&middle2)), Vec::<String>::new());
    assert_eq!(stage_paths(&middle2), Vec::<String>::new());

    // clean: one Clean with the output base id.
    let clean_calls = &by_command[2].1;
    assert_eq!(clean_calls.len(), 1, "{clean_calls:#?}");
    let Call::Clean(clean) = &clean_calls[0] else {
        panic!("clean calls Clean: {clean_calls:#?}");
    };
    assert_eq!(clean.output_base_id, start1.output_base_id);

    // Third build: a remote cache hit; the output is staged, not downloaded.
    let (start3, middle3) = check_build_calls(&f, &by_command[3].1);
    assert_ne!(start3.build_id, start2.build_id);
    let staged: BTreeMap<String, Digest> = middle3
        .iter()
        .filter_map(|c| match c {
            Call::StageArtifacts(r) => Some(r.artifacts.clone()),
            _ => None,
        })
        .flatten()
        .map(|a| (a.path.clone(), file_digest(a.locator.as_ref())))
        .collect();
    assert_eq!(
        staged.get(&foo_path),
        Some(&digest_of("foo")),
        "{staged:#?}"
    );
    // The oracle's step `cached`.
    assert_eq!(stage_paths(&middle3), [foo_path.clone()]);
    assert_eq!(under_bin(batch_stat_paths(&middle3)), [foo_path.clone()]);
    assert_eq!(under_bin(finalize_paths(&middle3)), [foo_path.clone()]);
    assert_eq!(
        std::fs::read_to_string(Path::new(&f.t.get_output_path()).join(&foo_path)).unwrap(),
        "foo"
    );
}
