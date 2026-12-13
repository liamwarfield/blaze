//! Port of `DiskCacheIntegrationTest`: builds with `--disk_cache` (alone, with Build without the
//! Bytes, with a remote cache or remote execution against Bazel's remote worker) and checks the
//! disk cache's hits, its entries and their modification times.
//!
//! PORT: Java's test class is parameterized by `TestParameterInjector`; each parameter value is
//! a function of its own here, named `<test>_<parameter>_<value>`.
//!
//! PORT: the Java test is in package `com.google.devtools.build.lib.remote`
//! (src/test/java/com/google/devtools/build/lib/remote). The Rust file sits in
//! `blaze_buildtool_testing`, not in `blaze_remote/tests`: a `blaze_remote` dev-dependency on
//! this crate would close a cycle and build a second feature variant of `blaze_runtime` and the
//! crates above it (root, 2026-12-13).
// Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:58 DiskCacheIntegrationTest

use std::any::Any;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_buildtool_testing::worker_instance::{WorkerInstance, create_worker};
use blaze_events::Event;
use blaze_events::handler::{EventHandler, ExtendedEventHandler, Postable};
use blaze_protos::build::bazel::remote::execution::v2::Digest;
use blaze_remote::store::Store;
use blaze_remote::upload_manifest::ActionUploadFinishedEvent;
use blaze_remote::util::digest_util::DigestUtil;
use blaze_runtime::bazel_modules::{
    BlockWaitingModule, BuildSummaryStatsModule, CredentialModule, RemoteModule,
};
use blaze_runtime::module::BlazeModule;
use blaze_vfs::DigestHashFunction;
use parking_lot::Mutex;

/// Collects digests of AC entries uploaded to the disk cache during the build. Filters out
/// actions other than genrules (e.g. WorkspaceStatusAction).
// Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:62 DiskCacheIntegrationTest.actionDigestCollector
struct ActionDigestCollector {
    /// Java `actionDigests` (a `HashSet<Digest>`).
    // PORT: `Digest` has no `Hash`; a vector that keeps each digest once.
    action_digests: Arc<Mutex<Vec<Digest>>>,
}

impl EventHandler for ActionDigestCollector {
    fn handle(&self, _event: &Event) {}

    fn as_extended_event_handler(&self) -> Option<&dyn ExtendedEventHandler> {
        Some(self)
    }
}

impl ExtendedEventHandler for ActionDigestCollector {
    fn post(&self, obj: Arc<dyn Postable>) {
        let obj: &dyn Any = &*obj;
        if let Some(event) = obj.downcast_ref::<ActionUploadFinishedEvent>() {
            if event.get_action_mnemonic() != "Genrule" || event.store() != Store::Ac {
                return;
            }
            let mut digests = self.action_digests.lock();
            if !digests.contains(event.digest()) {
                digests.push(event.digest().clone());
            }
        }
    }
}

/// The test class's fixture: the build integration test case, the worker and the collected
/// digests.
struct DiskCacheIntegrationTest {
    t: BuildIntegrationTestCase,
    /// Java's `@ClassRule @Rule WorkerInstance worker = IntegrationTestUtils.createWorker()`.
    ///
    /// PORT: Java starts one worker for the class and empties it after each test; here each test
    /// that sets a remote executor or cache starts a worker of its own (a fresh one is in the
    /// state `reset()` leaves), stopped when the test ends. Tests that never contact the worker
    /// start none.
    worker: Option<WorkerInstance>,
    action_digests: Arc<Mutex<Vec<Digest>>>,
    digest_util: DigestUtil,
    disk_cache_dir: PathBuf,
}

impl DiskCacheIntegrationTest {
    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:120 DiskCacheIntegrationTest.getRuntimeBuilder
    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:112 DiskCacheIntegrationTest.getSpawnModules
    // PORT: Java's `getSpawnModules()` adds a `StandaloneModule` after the fixture's; Blaze's
    // fixture already has Bazel's `StandaloneModule`, and a second one of the same name would
    // replace it, so none is added.
    fn new() -> DiskCacheIntegrationTest {
        let modules: Vec<Arc<dyn BlazeModule>> = vec![
            Arc::new(CredentialModule),
            Arc::new(RemoteModule::new()),
            Arc::new(BuildSummaryStatsModule),
            Arc::new(BlockWaitingModule::default()),
        ];
        let mut t = BuildIntegrationTestCase::new_with_modules(modules);
        // getDiskCacheDir(): `TestUtils.tmpDirFile()` + "disk_cache".
        // PORT: the test's temporary directory is the fixture's root (the parent of its
        // workspace), deleted with the fixture (Java's `tearDown` deletes the disk cache).
        let disk_cache_dir = t
            .get_workspace()
            .parent()
            .expect("the fixture's root")
            .join("disk_cache");
        // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:96 DiskCacheIntegrationTest.setupOptions
        let option = format!("--disk_cache={}", disk_cache_dir.display());
        t.set_setup_options_override(move |t| t.add_options(&[&option]));
        // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:103 DiskCacheIntegrationTest.setUp
        let action_digests = Arc::new(Mutex::new(Vec::new()));
        let collector: Arc<dyn EventHandler> = Arc::new(ActionDigestCollector {
            action_digests: action_digests.clone(),
        });
        // events.addHandler(actionDigestCollector)
        // PORT: Java's collector is a handler of the test's event apparatus, which gets every
        // command's posts; here it is added to each command's reporter.
        t.on_before_command(move |env| env.get_reporter().add_handler(collector.clone()));
        DiskCacheIntegrationTest {
            t,
            worker: None,
            action_digests,
            digest_util: DigestUtil::new(DigestHashFunction::Sha256),
            disk_cache_dir,
        }
    }

    /// The worker, started on first use.
    fn worker(&mut self) -> &WorkerInstance {
        if self.worker.is_none() {
            let mut worker = create_worker(&[]);
            worker.start().expect("start the remote worker");
            self.worker = Some(worker);
        }
        self.worker.as_ref().unwrap()
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:83 DiskCacheIntegrationTest.enableRemoteExec
    fn enable_remote_exec(&mut self, additional_options: &[&str]) {
        let port = self.worker().get_port();
        self.t
            .add_options(&[&format!("--remote_executor=grpc://localhost:{port}")]);
        self.t.add_options(additional_options);
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:88 DiskCacheIntegrationTest.enableRemoteCache
    fn enable_remote_cache(&mut self, additional_options: &[&str]) {
        let port = self.worker().get_port();
        self.t
            .add_options(&[&format!("--remote_cache=grpc://localhost:{port}")]);
        self.t.add_options(additional_options);
    }

    fn build_target(&mut self, target: &str) {
        let result = self.t.build_target(&[target]).clone();
        assert!(
            result.is_success(),
            "building {target} failed: {:?}\nevents:{}",
            result.get_failure_detail().map(|d| &d.message),
            self.t
                .events()
                .iter()
                .map(|e| format!("\n  {e}"))
                .collect::<String>()
        );
    }

    fn action_digests(&self) -> Vec<Digest> {
        self.action_digests.lock().clone()
    }

    fn delete_disk_cache_cas(&self) {
        // getWorkspace().getFileSystem().getPath(getDiskCacheDir().getRelative("cas")).deleteTree()
        let cas = self.disk_cache_dir.join("cas");
        match std::fs::remove_dir_all(&cas) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => panic!("{}: {e}", cas.display()),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:150 DiskCacheIntegrationTest.doBlobsReferencedInAcAreMissingFromCas
    fn do_blobs_referenced_in_ac_are_missing_from_cas(
        &mut self,
        rewind_lost_inputs: bool,
        additional_options: &[&str],
    ) {
        // Arrange: Prepare the workspace and populate disk cache.
        self.setup_workspace();
        self.t
            .add_options(&[&format!("--rewind_lost_inputs={rewind_lost_inputs}")]);
        self.t.add_options(additional_options);
        self.build_target("//:foobar");

        // Act: Delete blobs in CAS from disk cache and do a clean build.
        self.delete_disk_cache_cas();
        self.clean_and_restart_server();
        self.t
            .add_options(&[&format!("--rewind_lost_inputs={rewind_lost_inputs}")]);
        self.t.add_options(additional_options);
        self.build_target("//:foobar");
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:294 DiskCacheIntegrationTest.doRemoteExecWithDiskCache
    fn do_remote_exec_with_disk_cache(
        &mut self,
        rewind_lost_inputs: bool,
        additional_options: &[&str],
    ) {
        // Arrange: Prepare the workspace and populate disk cache.
        self.setup_workspace();
        self.t
            .add_options(&[&format!("--rewind_lost_inputs={rewind_lost_inputs}")]);
        self.enable_remote_exec(additional_options);
        self.build_target("//:foobar");

        // Act: Do a clean build with Build without the Bytes.
        self.clean_and_restart_server();
        self.t
            .add_options(&[&format!("--rewind_lost_inputs={rewind_lost_inputs}")]);
        self.enable_remote_exec(&["--remote_download_minimal"]);
        self.build_target("//:foobar");
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:434 DiskCacheIntegrationTest.cleanAndRestartServer
    fn clean_and_restart_server(&mut self) {
        // getOutputBase().getRelative("action_cache").deleteTreesBelow()
        let action_cache = self.t.get_output_base().join("action_cache");
        if let Ok(entries) = std::fs::read_dir(&action_cache) {
            for entry in entries {
                let path = entry.expect("action_cache entry").path();
                if path.is_dir() && !path.is_symlink() {
                    std::fs::remove_dir_all(&path)
                } else {
                    std::fs::remove_file(&path)
                }
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            }
        }
        // Simulates a server restart
        self.t.create_runtime_wrapper();
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:440 DiskCacheIntegrationTest.setupWorkspace
    fn setup_workspace(&self) {
        self.t.write(
            "BUILD",
            &[
                "genrule(",
                "  name = 'foo',",
                "  srcs = ['foo.in'],",
                "  outs = ['foo.out'],",
                "  cmd = 'echo -n foo > $@',",
                ")",
                "genrule(",
                "  name = 'foobar',",
                "  srcs = [':foo.out', 'bar.in'],",
                "  outs = ['foobar.out'],",
                "  cmd = 'echo -n out && echo -n err 1>&2 && echo -n foobar > $@',",
                ")",
            ],
        );
        self.t.write("foo.in", &["foo"]);
        self.t.write("bar.in", &["bar"]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:460 DiskCacheIntegrationTest.getBlobDigests
    fn get_blob_digests(&self, blobs: &[&str]) -> Vec<Digest> {
        // Uploaded CAS entries include the Action and Command protos which we don't care about,
        // so we can't collect them in the same manner as AC entries.
        let mut digests: Vec<Digest> = Vec::new();
        for blob in blobs {
            let digest = self.digest_util.compute(blob.as_bytes());
            if !digests.contains(&digest) {
                digests.push(digest);
            }
        }
        digests
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:470 DiskCacheIntegrationTest.resetRecentlyModified
    fn reset_recently_modified(&self) {
        let mut dirs: VecDeque<PathBuf> = VecDeque::new();
        dirs.push_back(self.disk_cache_dir.clone());
        while let Some(dir) = dirs.pop_front() {
            for child in
                std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            {
                let child = child.expect("directory entry").path();
                // child.setLastModifiedTime(0)
                std::fs::File::open(&child)
                    .and_then(|f| f.set_modified(UNIX_EPOCH))
                    .unwrap_or_else(|e| panic!("{}: {e}", child.display()));
                if child.is_dir() {
                    dirs.push_back(child);
                }
            }
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:484 DiskCacheIntegrationTest.assertRecentlyModified
    fn assert_recently_modified(&self, ac_digests: &[Digest], cas_digests: &[Digest]) {
        for digest in ac_digests {
            self.assert_recently_modified_entry(Store::Ac, digest);
        }
        for digest in cas_digests {
            self.assert_recently_modified_entry(Store::Cas, digest);
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:494 DiskCacheIntegrationTest.assertRecentlyModified
    fn assert_recently_modified_entry(&self, store: Store, digest: &Digest) {
        let path = self.get_disk_cache_entry_path(store, digest);
        assert!(
            path.exists(),
            "disk cache entry {store}/{} does not exist",
            digest.hash
        );
        let modified = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(
            modified > SystemTime::now() - Duration::from_secs(60),
            "disk cache entry {store}/{} is too old",
            digest.hash
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:505 DiskCacheIntegrationTest.getDiskCacheEntryPath
    fn get_disk_cache_entry_path(&self, store: Store, digest: &Digest) -> PathBuf {
        self.disk_cache_dir
            .join(store.to_string())
            .join(&digest.hash[0..2])
            .join(&digest.hash)
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:515 DiskCacheIntegrationTest.diskCacheEntryExists
    fn disk_cache_entry_exists(&self, store: Store, digest: &Digest) -> bool {
        self.get_disk_cache_entry_path(store, digest).exists()
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:519 DiskCacheIntegrationTest.remoteCacheEntryExists
    fn remote_cache_entry_exists(&self, digest: &Digest) -> bool {
        let worker = self.worker.as_ref().expect("the worker was started");
        Path::new(worker.get_cas_blob_path_of_digest(digest).get_path_string()).exists()
    }

    /// `FileSystemUtils.readContent(Iterables.getOnlyElement(getArtifacts(target)).getPath(),
    /// UTF_8)`.
    fn read_only_artifact(&self, target: &str) -> String {
        let artifacts = self.t.get_artifacts(target);
        assert_eq!(artifacts.len(), 1, "{target}: {artifacts:?}");
        read_content(&artifacts[0])
    }

    /// `getArtifacts(outputFile)` of the output file `name` of the rule `rule`: the one artifact
    /// of the generating rule's files to build with that name.
    ///
    /// PORT: Java's `getArtifacts` evaluates the output file's configured target when the build
    /// did not (`getConfiguredTargetForTesting`); Blaze's fixture evaluates nothing and finds
    /// only targets the last build analyzed or left in the graph, which an output file of a rule
    /// built as `//:foo` is not. An output file target's files to build are the one artifact of
    /// its generating rule (`OutputFileConfiguredTarget.getFilesToBuild`), which this takes.
    fn read_only_output_file_artifact(&self, rule: &str, name: &str) -> String {
        let artifacts: Vec<_> = self
            .t
            .get_artifacts(rule)
            .into_iter()
            .filter(|a| a.get_filename() == name)
            .collect();
        assert_eq!(artifacts.len(), 1, "{rule} {name}: {artifacts:?}");
        read_content(&artifacts[0])
    }
}

/// `FileSystemUtils.readContent(artifact.getPath(), UTF_8)`.
fn read_content(artifact: &blaze_actions::Artifact) -> String {
    let path = artifact.get_path();
    let bytes = std::fs::read(path.get_path_string())
        .unwrap_or_else(|e| panic!("{}: {e}", path.get_path_string()));
    String::from_utf8(bytes).expect("UTF-8 contents")
}

impl Drop for DiskCacheIntegrationTest {
    fn drop(&mut self) {
        if let Some(mut worker) = self.worker.take() {
            if let Err(e) = worker.stop() {
                eprintln!("stopping the remote worker: {e}");
            }
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:127 DiskCacheIntegrationTest.hitDiskCache
#[test]
fn hit_disk_cache() {
    let mut f = DiskCacheIntegrationTest::new();
    // Arrange: Prepare the workspace and populate disk cache.
    f.setup_workspace();
    f.build_target("//:foobar");
    assert_eq!(f.action_digests().len(), 2, "{:?}", f.action_digests());
    let blobs = f.get_blob_digests(&["foo", "foobar", "out", "err"]);
    f.assert_recently_modified(&f.action_digests(), &blobs);

    // Act: Reset mtime on cache entries and do a clean build.
    f.reset_recently_modified();
    f.clean_and_restart_server();
    f.build_target("//:foobar");

    // Assert: Should download action results from cache and refresh mtime on cache entries.
    f.t.assert_contains_info("2 disk cache hit");
    f.assert_recently_modified(&f.action_digests(), &blobs);
}

// Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:166 DiskCacheIntegrationTest.blobsReferencedInAcAreMissingFromCas
fn blobs_referenced_in_ac_are_missing_from_cas(rewind_lost_inputs: bool) {
    let mut f = DiskCacheIntegrationTest::new();
    f.do_blobs_referenced_in_ac_are_missing_from_cas(
        rewind_lost_inputs,
        &["--remote_download_all"],
    );

    f.t.assert_does_not_contain_event("disk cache hit");
}

#[test]
fn blobs_referenced_in_ac_are_missing_from_cas_rewind_lost_inputs_false() {
    blobs_referenced_in_ac_are_missing_from_cas(false);
}

#[test]
fn blobs_referenced_in_ac_are_missing_from_cas_rewind_lost_inputs_true() {
    blobs_referenced_in_ac_are_missing_from_cas(true);
}

// Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:174 DiskCacheIntegrationTest.bwob_blobsReferencedInAcAreMissingFromCas
fn bwob_blobs_referenced_in_ac_are_missing_from_cas(rewind_lost_inputs: bool) {
    let mut f = DiskCacheIntegrationTest::new();
    f.do_blobs_referenced_in_ac_are_missing_from_cas(
        rewind_lost_inputs,
        &["--remote_download_minimal"],
    );

    if rewind_lost_inputs {
        f.t.assert_contains_info("1 disk cache hit");
    } else {
        f.t.assert_does_not_contain_event("disk cache hit");
    }
}

#[test]
fn bwob_blobs_referenced_in_ac_are_missing_from_cas_rewind_lost_inputs_false() {
    bwob_blobs_referenced_in_ac_are_missing_from_cas(false);
}

#[test]
fn bwob_blobs_referenced_in_ac_are_missing_from_cas_rewind_lost_inputs_true() {
    bwob_blobs_referenced_in_ac_are_missing_from_cas(true);
}

// Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:186 DiskCacheIntegrationTest.bwobAndRemoteExec_blobsReferencedInAcAreMissingFromCas
fn bwob_and_remote_exec_blobs_referenced_in_ac_are_missing_from_cas(rewind_lost_inputs: bool) {
    let mut f = DiskCacheIntegrationTest::new();
    f.enable_remote_exec(&["--remote_download_minimal"]);
    f.do_blobs_referenced_in_ac_are_missing_from_cas(rewind_lost_inputs, &[]);

    if rewind_lost_inputs {
        f.t.assert_contains_info("1 disk cache hit");
    } else {
        f.t.assert_does_not_contain_event("disk cache hit");
    }
}

#[test]
fn bwob_and_remote_exec_blobs_referenced_in_ac_are_missing_from_cas_rewind_lost_inputs_false() {
    bwob_and_remote_exec_blobs_referenced_in_ac_are_missing_from_cas(false);
}

#[test]
fn bwob_and_remote_exec_blobs_referenced_in_ac_are_missing_from_cas_rewind_lost_inputs_true() {
    bwob_and_remote_exec_blobs_referenced_in_ac_are_missing_from_cas(true);
}

// Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:200 DiskCacheIntegrationTest.bwobAndRemoteCache_blobsReferencedInAcAreMissingFromCas
fn bwob_and_remote_cache_blobs_referenced_in_ac_are_missing_from_cas(rewind_lost_inputs: bool) {
    let mut f = DiskCacheIntegrationTest::new();
    f.enable_remote_cache(&["--remote_download_minimal"]);
    f.do_blobs_referenced_in_ac_are_missing_from_cas(rewind_lost_inputs, &[]);

    if rewind_lost_inputs {
        f.t.assert_contains_info("1 disk cache hit");
    } else {
        f.t.assert_does_not_contain_event("disk cache hit");
    }
}

#[test]
fn bwob_and_remote_cache_blobs_referenced_in_ac_are_missing_from_cas_rewind_lost_inputs_false() {
    bwob_and_remote_cache_blobs_referenced_in_ac_are_missing_from_cas(false);
}

#[test]
fn bwob_and_remote_cache_blobs_referenced_in_ac_are_missing_from_cas_rewind_lost_inputs_true() {
    bwob_and_remote_cache_blobs_referenced_in_ac_are_missing_from_cas(true);
}

// Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:214 DiskCacheIntegrationTest.bwob_symlinkToOutputWhoseBlobIsMissingFromCas_rewindsProducer
fn bwob_symlink_to_output_whose_blob_is_missing_from_cas_rewinds_producer(download_option: &str) {
    let mut f = DiskCacheIntegrationTest::new();
    // Arrange: Populate the disk cache with the output of an action that a symlink points to.
    f.t.write(
        "defs.bzl",
        &["def _impl(ctx):
    out = ctx.actions.declare_file(ctx.label.name)
    ctx.actions.symlink(output = out, target_file = ctx.file.target)
    return DefaultInfo(files = depset([out]))

symlink = rule(_impl, attrs = {\"target\": attr.label(allow_single_file = True)})
"],
    );
    f.t.write(
        "BUILD",
        &["load(\":defs.bzl\", \"symlink\")

genrule(
    name = \"foo\",
    srcs = [\"foo.in\"],
    outs = [\"foo.out\"],
    cmd = \"echo -n foo > $@\",
)

symlink(
    name = \"link\",
    target = \":foo.out\",
)
"],
    );
    f.t.write("foo.in", &["foo"]);
    f.t.add_options(&["--remote_download_minimal"]);
    f.build_target("//:foo");

    // Act: Delete blobs in CAS from disk cache and do a clean build that downloads the symlink,
    // which is the first read of the blob referenced by the AC entry.
    f.delete_disk_cache_cas();
    f.clean_and_restart_server();
    f.t.add_options(&["--remote_download_minimal", download_option]);
    f.build_target("//:link");

    // Assert: The AC entry was accepted and the action that created the lost output was rewound.
    f.t.assert_contains_info("1 disk cache hit");
    assert_eq!(f.read_only_artifact("//:link"), "foo");
}

#[test]
fn bwob_symlink_to_output_whose_blob_is_missing_from_cas_rewinds_producer_remote_download_toplevel()
{
    bwob_symlink_to_output_whose_blob_is_missing_from_cas_rewinds_producer(
        "--remote_download_toplevel",
    );
}

#[test]
fn bwob_symlink_to_output_whose_blob_is_missing_from_cas_rewinds_producer_remote_download_regex_link()
 {
    bwob_symlink_to_output_whose_blob_is_missing_from_cas_rewinds_producer(
        "--remote_download_regex=.*/link$",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:258 DiskCacheIntegrationTest.bwob_outputSymlinkToOutputWhoseBlobIsMissingFromCas_reexecutesAction
fn bwob_output_symlink_to_output_whose_blob_is_missing_from_cas_reexecutes_action(
    download_option: &str,
) {
    // Disable on Windows since ln -s copies the file there.
    // PORT: assumeFalse(OS.getCurrent() == OS.WINDOWS) always holds on Linux.
    let mut f = DiskCacheIntegrationTest::new();

    // Arrange: Populate the disk cache with the result of an action with an output that is a
    // symlink to another of its outputs.
    f.t.write(
        "BUILD",
        &["genrule(
    name = \"foo\",
    srcs = [\"foo.in\"],
    outs = [\"foo.out\", \"foo-link\"],
    cmd = \"echo -n foo > $(location foo.out) && ln -s foo.out $(location foo-link)\",
)
"],
    );
    f.t.write("foo.in", &["foo"]);
    f.t.add_options(&["--remote_download_minimal"]);
    f.build_target("//:foo");

    // Act: Delete blobs in CAS from disk cache and do a clean build that downloads only the
    // symlink, which is the first read of the blob of the other output.
    f.delete_disk_cache_cas();
    f.clean_and_restart_server();
    f.t.add_options(&["--remote_download_minimal", download_option]);
    f.build_target(if download_option == "--remote_download_toplevel" {
        "//:foo-link"
    } else {
        "//:foo"
    });

    // Assert: The AC entry was accepted and the action was executed again instead of accepting it
    // a second time.
    f.t.assert_contains_info("1 disk cache hit");
    // var link = Iterables.getOnlyElement(getArtifacts("//:foo-link"))
    // PORT: with `--remote_download_toplevel` the build analyzed `//:foo-link`; otherwise it
    // built `//:foo`, and the output file's artifact is taken from the rule (see
    // `read_only_output_file_artifact`). This deviation ends when the fixture's `get_artifacts`
    // evaluates a configured target the build did not analyze, as Java's
    // `getConfiguredTargetForTesting` does (a harness row of the execution thread): then both
    // values go back to Java's `getArtifacts("//:foo-link")` (root, 2026-12-13).
    let link = if download_option == "--remote_download_toplevel" {
        f.read_only_artifact("//:foo-link")
    } else {
        f.read_only_output_file_artifact("//:foo", "foo-link")
    };
    assert_eq!(link, "foo");
}

#[test]
fn bwob_output_symlink_to_output_whose_blob_is_missing_from_cas_reexecutes_action_remote_download_toplevel()
 {
    bwob_output_symlink_to_output_whose_blob_is_missing_from_cas_reexecutes_action(
        "--remote_download_toplevel",
    );
}

#[test]
fn bwob_output_symlink_to_output_whose_blob_is_missing_from_cas_reexecutes_action_remote_download_regex_foo_link()
 {
    bwob_output_symlink_to_output_whose_blob_is_missing_from_cas_reexecutes_action(
        "--remote_download_regex=.*/foo-link$",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:309 DiskCacheIntegrationTest.remoteExecWithDiskCache_hitDiskCache
fn remote_exec_with_disk_cache_hit_disk_cache(rewind_lost_inputs: bool) {
    let mut f = DiskCacheIntegrationTest::new();
    // Download all outputs to populate the disk cache.
    f.do_remote_exec_with_disk_cache(rewind_lost_inputs, &["--remote_download_all"]);

    // Assert: Should hit the disk cache.
    f.t.assert_contains_info("2 disk cache hit");
}

#[test]
fn remote_exec_with_disk_cache_hit_disk_cache_rewind_lost_inputs_false() {
    remote_exec_with_disk_cache_hit_disk_cache(false);
}

#[test]
fn remote_exec_with_disk_cache_hit_disk_cache_rewind_lost_inputs_true() {
    remote_exec_with_disk_cache_hit_disk_cache(true);
}

// Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:319 DiskCacheIntegrationTest.bwob_remoteExecWithDiskCache_hitRemoteCache
fn bwob_remote_exec_with_disk_cache_hit_remote_cache(rewind_lost_inputs: bool) {
    let mut f = DiskCacheIntegrationTest::new();
    f.do_remote_exec_with_disk_cache(rewind_lost_inputs, &["--remote_download_minimal"]);

    if rewind_lost_inputs {
        // Assert: Should hit the disk cache because AC entries with blobs missing from the disk
        // cache due to BwoB are accepted with action rewinding enabled.
        f.t.assert_contains_info("2 disk cache hit");
    } else {
        // Assert: Should hit the remote cache because blobs referenced by the AC are missing from
        // disk cache due to BwoB.
        f.t.assert_contains_info("2 remote cache hit");
    }
}

#[test]
fn bwob_remote_exec_with_disk_cache_hit_remote_cache_rewind_lost_inputs_false() {
    bwob_remote_exec_with_disk_cache_hit_remote_cache(false);
}

#[test]
fn bwob_remote_exec_with_disk_cache_hit_remote_cache_rewind_lost_inputs_true() {
    bwob_remote_exec_with_disk_cache_hit_remote_cache(true);
}

// Java: src/test/java/com/google/devtools/build/lib/remote/DiskCacheIntegrationTest.java:335 DiskCacheIntegrationTest.remoteExecWithDiskCache_inputsNotUploadedToDiskCache
#[test]
fn remote_exec_with_disk_cache_inputs_not_uploaded_to_disk_cache() {
    let mut f = DiskCacheIntegrationTest::new();
    // Arrange: Set up workspace with tree artifact, runfiles, and source file as inputs.
    f.t.write(
        "defs.bzl",
        &["def _tree_impl(ctx):
    out = ctx.actions.declare_directory(ctx.attr.name + \"_tree\")
    ctx.actions.run_shell(
        mnemonic = \"TreeGen\",
        outputs = [out],
        command = \"mkdir -p {0}/subdir && echo -n tree_content > {0}/subdir/file.txt\".format(
            out.path
        ),
    )
    return DefaultInfo(files = depset([out]))

tree = rule(implementation = _tree_impl)

def _runfiles_lib_impl(ctx):
    out = ctx.actions.declare_file(ctx.attr.name + \".txt\")
    ctx.actions.write(out, \"runfiles_content\")
    return DefaultInfo(
        files = depset([out]),
        runfiles = ctx.runfiles(files = [out]),
    )

runfiles_lib = rule(implementation = _runfiles_lib_impl)

def _consumer_impl(ctx):
    out = ctx.actions.declare_file(ctx.attr.name + \".out\")
    tree_input = ctx.attr.tree[DefaultInfo].files.to_list()[0]
    runfiles_input = ctx.attr.runfiles_lib[DefaultInfo].files.to_list()[0]
    source_input = ctx.file.src
    ctx.actions.run_shell(
        mnemonic = \"Consumer\",
        inputs = depset(
            [tree_input, runfiles_input, source_input],
            transitive = [ctx.attr.runfiles_lib[DefaultInfo].default_runfiles.files],
        ),
        outputs = [out],
        command = \"cat {0}/subdir/file.txt {1} {2} > {3}\".format(
            tree_input.path, runfiles_input.path, source_input.path, out.path
        ),
    )
    return DefaultInfo(files = depset([out]))

consumer = rule(
    implementation = _consumer_impl,
    attrs = {
        \"tree\": attr.label(mandatory = True),
        \"runfiles_lib\": attr.label(mandatory = True),
        \"src\": attr.label(mandatory = True, allow_single_file = True),
    },
)
"],
    );
    f.t.write("source_input.txt", &["source_content"]);
    f.t.write(
        "BUILD",
        &[
            "load(\":defs.bzl\", \"tree\", \"runfiles_lib\", \"consumer\")
tree(name = \"my_tree\")
runfiles_lib(name = \"my_runfiles\")
consumer(
    name = \"my_consumer\",
    tree = \":my_tree\",
    runfiles_lib = \":my_runfiles\",
    src = \"source_input.txt\",
)
",
        ],
    );

    f.enable_remote_exec(&[]);
    f.build_target("//:my_consumer");

    // Assert: The tree artifact content, runfiles content, and source content should be in the
    // remote cache but NOT in the disk cache (inputs should only be uploaded to remote, not disk
    // cache).
    let tree_content_digest = f.digest_util.compute(b"tree_content");
    let runfiles_content_digest = f.digest_util.compute(b"runfiles_content");
    let source_content_digest = f.digest_util.compute(b"source_content\n");

    // Verify inputs are in the remote cache (so the remote action could execute).
    assert!(f.remote_cache_entry_exists(&tree_content_digest));
    assert!(f.remote_cache_entry_exists(&runfiles_content_digest));
    assert!(f.remote_cache_entry_exists(&source_content_digest));

    // Verify inputs are NOT in the disk cache.
    assert!(!f.disk_cache_entry_exists(Store::Cas, &tree_content_digest));
    assert!(!f.disk_cache_entry_exists(Store::Cas, &runfiles_content_digest));
    assert!(!f.disk_cache_entry_exists(Store::Cas, &source_content_digest));
}
