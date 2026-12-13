//! A remote worker for integration tests: Bazel's own remote worker (`//src/tools/remote:worker`,
//! the Remote Execution API v2 server: cache and execution) started on a free local port.
//!
//! PORT: Java starts the worker binary from the test's runfiles as a child process. Here it is
//! the worker built from the pinned source (`worker_deploy.jar`) run by the oracle's embedded JDK,
//! as `scripts/remote/worker` and blaze_sky_exec's rewinding_test run it, in a transient systemd
//! user unit in the agents' slice with a memory cap, so that it counts against the agents'
//! limits; the unit is stopped by [`WorkerInstance::stop`] and on drop, and ends by itself after
//! `RuntimeMaxSec` if the test process is killed before either.

// Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:42 IntegrationTestUtils

use std::io;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use blaze_protos::build::bazel::remote::execution::v2::Digest;
use blaze_vfs::{DigestHashFunction, PathFragment};

/// The longest a worker unit may run when nothing stops it (the default of
/// `scripts/remote/worker`); `BLAZE_REMOTE_WORKER_MAX_SECS` overrides it.
// PORT: no Java counterpart (Java's child process dies with the test JVM).
const DEFAULT_WORKER_RUNTIME_MAX_SEC: u64 = 1800;

/// The memory cap of one worker unit (as `scripts/remote/worker`).
// PORT: no Java counterpart.
const WORKER_MEMORY_MAX: &str = "6G";

/// The worker's executable: the oracle's embedded JDK and the worker built from the pinned source
/// (the same files `scripts/remote/worker` runs).
// Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:45 IntegrationTestUtils.WORKER_RLOCATIONPATH
// PORT: Java's WORKER_RLOCATIONPATH ("io_bazel/src/tools/remote/worker") resolved through the
// runfiles; here fixed paths under ~/.cache/blaze.
fn worker_command() -> (PathBuf, PathBuf) {
    let home = home();
    (
        home.join(
            ".cache/blaze/oracle-out/ur/install/58cf1ecbff441bac762b0050d6da21e9/embedded_tools/jdk/bin/java",
        ),
        home.join(".cache/blaze/work/upstream-src/bazel-bin/src/tools/remote/worker_deploy.jar"),
    )
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("HOME"))
}

/// Manages a remote worker instance.
///
/// PORT: Java's `WorkerInstance` is a JUnit `TestRule` kept in a static `@ClassRule @Rule` field:
/// started once for the test class, `reset()` after each test. Rust tests have no rules: the
/// caller calls [`WorkerInstance::start`], and [`WorkerInstance::reset`] after each test case if
/// it shares the worker between cases; dropping the instance stops the worker.
// Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:55 IntegrationTestUtils.createWorker
pub fn create_worker(extra_args: &[&str]) -> WorkerInstance {
    create_worker_with_http(/* use_http= */ false, extra_args)
}

/// [`create_worker`] serving HTTP (`--http_listen_port`) instead of gRPC when `use_http`.
// Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:65 IntegrationTestUtils.createWorker
pub fn create_worker_with_http(use_http: bool, extra_args: &[&str]) -> WorkerInstance {
    // The worker directory must not be a subdirectory of the test temporary directory for two
    // reasons:
    // 1. It should be preserved between individual tests so that the worker can be kept running.
    // 2. Even if that wasn't needed, JUnit runs "after" methods of rules after those of
    //    superclasses, which means that BuildIntegrationtestCase's cleanup method would attempt
    //    to delete the worker directory before the worker is stopped, which fails on Windows.
    let base = system_tmp_dir();
    let worker_tmp_dir = std::fs::create_dir_all(&base)
        .and_then(|()| tempfile::Builder::new().prefix("remote.").tempdir_in(&base))
        .map(|dir| dir.keep())
        .unwrap_or_else(|e| panic!("{}: {e}", base.display()));
    WorkerInstance::new(
        use_http,
        worker_tmp_dir,
        extra_args.iter().map(|a| a.to_string()).collect(),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:81 IntegrationTestUtils.systemTmpDir
// PORT: Java uses $TMPDIR (else /tmp). /tmp is RAM-backed on this machine and run outputs belong
// under ~/.cache/blaze/work (AGENTS.md), so the worker directories go to
// ~/.cache/blaze/work/remote-workers.
fn system_tmp_dir() -> PathBuf {
    home().join(".cache/blaze/work/remote-workers")
}

// Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:92 IntegrationTestUtils.ensureMkdir
fn ensure_mkdir(path: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(path).is_ok() {
        return Err(io::Error::other(format!(
            "{} already exists",
            path.display()
        )));
    }
    std::fs::create_dir_all(path)
}

/// A running (or not yet started) remote worker.
// Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:99 IntegrationTestUtils.WorkerInstance
pub struct WorkerInstance {
    use_http: bool,
    std_path: PathBuf,
    stdout_path: PathBuf,
    stderr_path: PathBuf,
    work_path: PathBuf,
    cas_path: PathBuf,
    extra_args: Vec<String>,

    /// The directory made by `createWorker` (Java leaves it behind, empty, in `$TMPDIR`).
    dir: PathBuf,
    port: Option<u16>,
    /// The worker's systemd unit while it runs (Java: the `Subprocess`).
    process: Option<String>,
}

impl WorkerInstance {
    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:111 WorkerInstance.<init>
    fn new(use_http: bool, dir: PathBuf, extra_args: Vec<String>) -> WorkerInstance {
        let std_path = dir.join("std");
        WorkerInstance {
            use_http,
            stdout_path: std_path.join("stdout"),
            stderr_path: std_path.join("stderr"),
            std_path,
            work_path: dir.join("work_path"),
            cas_path: dir.join("cas_path"),
            extra_args,
            dir,
            port: None,
            process: None,
        }
    }

    /// Starts the worker and waits until its port accepts connections.
    ///
    /// PORT: Java returns `this::stop` as an `AutoCloseable` for try-with-resources; here
    /// [`WorkerInstance::stop`] is public and dropping the instance stops a running worker.
    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:148 WorkerInstance.start
    pub fn start(&mut self) -> io::Result<()> {
        assert!(self.process.is_none(), "checkState(process == null)");
        assert!(self.port.is_none(), "checkState(port == null)");

        ensure_mkdir(&self.work_path)?;
        ensure_mkdir(&self.cas_path)?;
        ensure_mkdir(&self.std_path)?;
        std::fs::File::create_new(&self.stdout_path)?;
        std::fs::File::create_new(&self.stderr_path)?;
        // PORT: the worker's ExecutionServer resolves its (macOS-only) xcode-locator through the
        // runfiles (Java: `runfiles.getEnvVars()`); an empty runfiles directory is enough.
        let runfiles = self.dir.join("runfiles");
        std::fs::create_dir_all(runfiles.join(
            "io_bazel/src/tools/remote/src/main/java/com/google/devtools/build/remote/worker",
        ))?;
        // FreePortFinder.pickUnusedRandomPort()
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        self.port = Some(port);

        let unit = format!(
            "blaze-remote-worker-{}",
            self.dir
                .file_name()
                .map(|n| n.to_string_lossy().replace('.', "-"))
                .unwrap_or_default()
        );
        let runtime_max_sec = std::env::var("BLAZE_REMOTE_WORKER_MAX_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(DEFAULT_WORKER_RUNTIME_MAX_SEC);
        let (java, jar) = worker_command();
        let mut argv: Vec<String> = vec![
            format!("--work_path={}", self.work_path.display()),
            format!("--cas_path={}", self.cas_path.display()),
            format!(
                "{}{port}",
                if self.use_http {
                    "--http_listen_port="
                } else {
                    "--listen_port="
                }
            ),
        ];
        argv.extend(self.extra_args.iter().cloned());
        let status = Command::new("systemd-run")
            .args([
                "--user",
                "--collect",
                "--quiet",
                &format!("--unit={unit}"),
                "--slice=app-t3code-agents-jobs.slice",
                "-p",
                &format!("MemoryMax={WORKER_MEMORY_MAX}"),
                "-p",
                "MemorySwapMax=0",
                "-p",
                &format!("RuntimeMaxSec={runtime_max_sec}"),
                &format!("--setenv=HOME={}", home().display()),
                "--setenv=PATH=/usr/bin:/bin",
                &format!("--setenv=RUNFILES_DIR={}", runfiles.display()),
                "-p",
                &format!("StandardOutput=append:{}", self.stdout_path.display()),
                "-p",
                &format!("StandardError=append:{}", self.stderr_path.display()),
            ])
            .arg(&java)
            .arg("-jar")
            .arg(&jar)
            .args(&argv)
            .status()?;
        if !status.success() {
            return Err(io::Error::other(format!(
                "systemd-run of {unit} failed: {status}"
            )));
        }
        self.process = Some(unit);
        self.wait_for_port_open(port)
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:183 WorkerInstance.waitForPortOpen
    fn wait_for_port_open(&self, port: u16) -> io::Result<()> {
        let mut suppressed: Vec<io::Error> = Vec::new();
        for _ in 0..20 {
            if !self.is_alive() {
                return Err(io::Error::other(format!(
                    "Worker died while trying to connect\n\
                     ----- STDOUT -----\n{}\n\
                     ----- STDERR -----\n{}\n",
                    self.get_stdout(),
                    self.get_stderr()
                )));
            }

            match TcpStream::connect(("localhost", port)) {
                Ok(_) => return Ok(()),
                Err(e) => {
                    suppressed.push(e);
                    std::thread::sleep(Duration::from_millis(1000));
                }
            }
        }
        // PORT: Java adds each attempt's exception as suppressed; here they follow the message.
        Err(io::Error::other(format!(
            "Timed out while trying to connect to worker (suppressed: {suppressed:?})"
        )))
    }

    /// `process.isAlive()`: the worker's unit is active.
    fn is_alive(&self) -> bool {
        self.process.as_deref().is_some_and(unit_is_active)
    }

    /// Stops the worker and deletes its directories.
    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:211 WorkerInstance.stop
    pub fn stop(&mut self) -> io::Result<()> {
        let unit = self.process.take().expect("checkNotNull(process)");
        // process.destroyAndWait(): `systemctl stop` returns when the unit has stopped. A worker
        // that died by itself is no longer loaded (`--collect`) and `stop` fails for it; only a
        // unit still active afterwards is an error.
        let status = Command::new("systemctl")
            .args(["--user", "stop", &unit])
            .status()?;
        if unit_is_active(&unit) {
            return Err(io::Error::other(format!(
                "systemctl stop {unit} failed: {status}"
            )));
        }

        delete_tree(&self.std_path)?;
        delete_tree(&self.work_path)?;
        delete_tree(&self.cas_path)?;
        // PORT: Java leaves the (now empty) worker directory in $TMPDIR; here it is under
        // ~/.cache/blaze/work, so it goes too, with the runfiles stand-in made by `start`.
        delete_tree(&self.dir.join("runfiles"))?;
        std::fs::remove_dir(&self.dir)
    }

    /// Empties the worker's CAS (and action cache) between tests, keeping its top-level
    /// directories.
    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:221 WorkerInstance.reset
    pub fn reset(&self) -> io::Result<()> {
        // The DiskCacheClient in the worker expects the CAS subdirectories to exist.
        let to_clear: Vec<PathBuf> = std::fs::read_dir(&self.cas_path)?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<io::Result<_>>()?;
        for path in to_clear {
            delete_tree(&path)?;
            ensure_mkdir(&path)?;
        }
        Ok(())
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:233 WorkerInstance.getStdout
    pub fn get_stdout(&self) -> String {
        match std::fs::read(&self.stdout_path) {
            Ok(out) => String::from_utf8_lossy(&out).into_owned(),
            Err(e) => panic!("{e}"),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:242 WorkerInstance.getStderr
    pub fn get_stderr(&self) -> String {
        match std::fs::read(&self.stderr_path) {
            Ok(out) => String::from_utf8_lossy(&out).into_owned(),
            Err(e) => panic!("{e}"),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:261 WorkerInstance.getPort
    pub fn get_port(&self) -> u16 {
        self.port.expect("port")
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:265 WorkerInstance.getCasPath
    pub fn get_cas_path(&self) -> PathFragment {
        PathFragment::create(&self.cas_path.to_string_lossy())
    }

    /// Returns the path of the blob with the given contents in the worker's CAS.
    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:270 WorkerInstance.getCasBlobPath
    pub fn get_cas_blob_path(&self, contents: &[u8]) -> PathFragment {
        self.get_cas_blob_path_of_digest(&Digest {
            hash: hex(&DigestHashFunction::Sha256.hash_bytes(contents)),
            size_bytes: contents.len() as i64,
        })
    }

    /// Returns the path of the blob with the given digest in the worker's CAS.
    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:279 WorkerInstance.getCasBlobPath
    pub fn get_cas_blob_path_of_digest(&self, digest: &Digest) -> PathFragment {
        PathFragment::create(&self.cas_blob_path(digest).to_string_lossy())
    }

    /// Returns whether the blob with the given contents is present in the worker's CAS.
    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:284 WorkerInstance.hasCasBlob
    pub fn has_cas_blob(&self, contents: &[u8]) -> bool {
        Path::new(self.get_cas_blob_path(contents).get_path_string()).exists()
    }

    /// Deletes every blob from the worker's CAS, while leaving the AC entries that reference them
    /// intact.
    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:292 WorkerInstance.evictAllCasBlobs
    pub fn evict_all_cas_blobs(&self) -> io::Result<()> {
        let to_clear: Vec<PathBuf> = std::fs::read_dir(self.cas_path.join("cas"))?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<io::Result<_>>()?;
        for path in to_clear {
            delete_tree(&path)?;
        }
        Ok(())
    }

    /// Deletes the blob with the given contents from the worker's CAS, leaving all other state (in
    /// particular action cache entries referencing the blob) intact.
    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:306 WorkerInstance.evictBlob
    pub fn evict_blob(&self, contents: &[u8]) -> io::Result<()> {
        std::fs::remove_file(self.get_cas_blob_path(contents).get_path_string())
    }

    // Mirrors the on-disk layout of DiskCacheClient.
    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:311 WorkerInstance.casBlobPath
    fn cas_blob_path(&self, digest: &Digest) -> PathBuf {
        let hash = &digest.hash;
        self.cas_path.join("cas").join(&hash[0..2]).join(hash)
    }
}

/// PORT: no Java counterpart: Java stops the worker through the class rule's try-with-resources;
/// here a worker that is still running when the instance goes away (a test that failed or
/// panicked before `stop`) is stopped, so that no worker outlives its test.
impl Drop for WorkerInstance {
    fn drop(&mut self) {
        if self.process.is_some() {
            let _ = self.stop();
        }
    }
}

/// Deletes `path` and everything under it.
///
/// PORT: Java deletes each entry with `Files.delete` (bottom-up). The worker leaves read-only
/// directories in its CAS and work directories, whose entries `remove_dir_all` cannot delete, so
/// directories are made writable first (symbolic links are not followed).
// Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:251 WorkerInstance.deleteTree
fn delete_tree(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    fn make_writable(path: &Path) -> io::Result<()> {
        let metadata = std::fs::symlink_metadata(path)?;
        if metadata.is_dir() {
            let mut permissions = metadata.permissions();
            permissions.set_mode(permissions.mode() | 0o700);
            std::fs::set_permissions(path, permissions)?;
            for entry in std::fs::read_dir(path)? {
                make_writable(&entry?.path())?;
            }
        }
        Ok(())
    }
    make_writable(path)?;
    if std::fs::symlink_metadata(path)?.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// Whether the systemd user unit `unit` is active.
fn unit_is_active(unit: &str) -> bool {
    Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", unit])
        .status()
        .is_ok_and(|s| s.success())
}

/// Lower-case hex (Guava's `HashCode.toString()`).
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    // PORT: no Java counterpart (IntegrationTestUtils has no test of its own); the checks root
    // asked for (2026-12-13): the worker starts and its port answers, a blob uploaded by Blaze's
    // remote client appears at getCasBlobPath, reset empties the CAS, stop ends the unit.

    use super::*;
    use crate::BuildIntegrationTestCase;

    #[test]
    fn blaze_worker_instance_start_upload_reset_stop() {
        let mut worker = create_worker(&[]);
        worker.start().unwrap();
        let unit = worker.process.clone().unwrap();
        assert!(unit_is_active(&unit), "{unit} is not active");
        TcpStream::connect(("localhost", worker.get_port())).unwrap();

        // A blob written through Blaze's remote client: the output of a locally executed genrule,
        // uploaded to the worker's cache (--remote_cache, remote_upload_local_results).
        let contents = b"worker-instance-test-output";
        let mut t = BuildIntegrationTestCase::new();
        t.add_options(&[
            &format!("--remote_cache=grpc://localhost:{}", worker.get_port()),
            "--jobs=4",
        ]);
        t.write(
            "a/BUILD",
            &[
                "genrule(",
                "    name = 'foo',",
                "    srcs = [],",
                "    outs = ['foo.out'],",
                "    cmd = 'echo -n worker-instance-test-output > $@',",
                ")",
            ],
        );
        let result = t.build_target(&["//a:foo"]).clone();
        assert!(
            result.is_success(),
            "{:?}",
            result.get_failure_detail().map(|d| &d.message)
        );
        let blob = PathBuf::from(worker.get_cas_blob_path(contents).get_path_string());
        assert!(blob.is_file(), "{} is missing", blob.display());
        assert!(worker.has_cas_blob(contents));
        assert_eq!(std::fs::read(&blob).unwrap(), contents);

        worker.reset().unwrap();
        assert!(!worker.has_cas_blob(contents));
        let cas = PathBuf::from(worker.get_cas_path().get_path_string());
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&cas)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert!(!entries.is_empty(), "reset removed the CAS subdirectories");
        entries.sort();
        for entry in &entries {
            assert!(entry.is_dir(), "{}", entry.display());
            assert_eq!(
                std::fs::read_dir(entry).unwrap().count(),
                0,
                "{} is not empty",
                entry.display()
            );
        }

        let dir = worker.dir.clone();
        worker.stop().unwrap();
        assert!(!unit_is_active(&unit), "{unit} still runs after stop");
        assert!(!dir.exists(), "{} still exists after stop", dir.display());
    }

    #[test]
    fn blaze_dropping_a_started_worker_stops_it() {
        let unit;
        let dir;
        {
            let mut worker = create_worker(&[]);
            worker.start().unwrap();
            unit = worker.process.clone().unwrap();
            dir = worker.dir.clone();
            assert!(unit_is_active(&unit));
        }
        assert!(!unit_is_active(&unit), "{unit} still runs after drop");
        assert!(!dir.exists(), "{} still exists after drop", dir.display());
    }
}
