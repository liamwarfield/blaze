//! Port of `com.google.devtools.build.lib.util.FileSystemLockTest`.
//!
//! PORT: Java's `ExternalFileSystemLock` starts the helper binary
//! `external_file_system_lock_helper`. Here this test binary is started again with
//! [`HELPER_ENV`] set, running only `try_get_shared_when_not_locked_succeeds`; that test function
//! then acts as the helper (`external_file_system_lock_helper_main`) and never returns. The
//! helper takes its lock with `fcntl` directly, as `FileChannel.tryLock` does on Linux, not with
//! the code under test.

use std::fs::OpenOptions;
use std::io::{BufRead, BufReader};
use std::os::fd::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use blaze_repo_fetch::errors::IoException;
use blaze_repo_fetch::file_system_lock::{FileSystemLock, LockMode};
use blaze_vfs::{DigestHashFunction, Path, UnixFileSystem};

/// Names the helper's arguments, `<path>\n<shared|exclusive>\n<sleep|exit>`.
const HELPER_ENV: &str = "BLAZE_FILE_SYSTEM_LOCK_TEST_HELPER";

/// The test function that acts as the helper in the helper process.
const HELPER_HOST_TEST: &str = "try_get_shared_when_not_locked_succeeds";

/// The helper's signal that it holds the lock (Java: the single byte `!`).
///
/// PORT: the test harness writes to stdout before the test function runs, so the signal is a
/// line of its own that the parent looks for, instead of the first byte.
const LOCK_HELD_MARKER: &str = "!external-file-system-lock-held!";

/// Java: `testutil/ExternalFileSystemLockHelper.main`, with its arguments taken from
/// [`HELPER_ENV`].
fn external_file_system_lock_helper_main(args: &str) -> ! {
    let args: Vec<&str> = args.split('\n').collect();
    if args.len() != 3
        || !(args[1] == "shared" || args[1] == "exclusive")
        || !(args[2] == "sleep" || args[2] == "exit")
    {
        eprintln!("invalid arguments");
        std::process::exit(2);
    }
    let path = std::path::Path::new(args[0]);
    let shared = args[1] == "shared";
    let sleep = args[2] == "sleep";

    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .unwrap();
    // SAFETY: flock is plain-old-data; zeroed is a valid initial value.
    let mut fl: libc::flock = unsafe { std::mem::zeroed() };
    fl.l_type = if shared {
        libc::F_RDLCK as libc::c_short
    } else {
        libc::F_WRLCK as libc::c_short
    };
    fl.l_whence = libc::SEEK_SET as libc::c_short;
    fl.l_start = 0;
    // The whole file: Java's size Long.MAX_VALUE.
    fl.l_len = 0;
    // SAFETY: a valid descriptor and a valid pointer to an initialized flock struct.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETLK, &fl) } != 0 {
        eprintln!("lock already held");
        std::process::exit(3);
    }

    println!("\n{LOCK_HELD_MARKER}");

    if sleep {
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    std::process::exit(0);
}

/// Java: `testutil/ExternalFileSystemLock`, a lock held by another process until
/// [`close`](ExternalFileSystemLock::close) or drop.
struct ExternalFileSystemLock {
    subprocess: Option<Child>,
}

impl ExternalFileSystemLock {
    fn get_shared(lock_path: &Path) -> Result<ExternalFileSystemLock, IoException> {
        Self::new(lock_path, true)
    }

    fn get_exclusive(lock_path: &Path) -> Result<ExternalFileSystemLock, IoException> {
        Self::new(lock_path, false)
    }

    fn new(lock_path: &Path, shared: bool) -> Result<ExternalFileSystemLock, IoException> {
        let args = format!(
            "{}\n{}\nsleep",
            lock_path.get_path_string(),
            if shared { "shared" } else { "exclusive" }
        );
        let mut subprocess = Command::new(std::env::current_exe().unwrap())
            .args([
                HELPER_HOST_TEST,
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(HELPER_ENV, args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = BufReader::new(subprocess.stdout.take().unwrap());
        let mut external_lock = ExternalFileSystemLock {
            subprocess: Some(subprocess),
        };
        // Waits for the helper to report that it holds the lock; its output ends without the
        // marker when it exits.
        let mut held = false;
        for line in stdout.lines() {
            match line {
                Ok(line) if line.contains(LOCK_HELD_MARKER) => {
                    held = true;
                    break;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        if !held {
            external_lock.close();
            return Err(IoException::new("external helper process failed"));
        }
        Ok(external_lock)
    }

    /// Java: `close`, which ends the helper and waits for it, releasing the lock.
    fn close(&mut self) {
        if let Some(mut subprocess) = self.subprocess.take() {
            let _ = subprocess.kill();
            let _ = subprocess.wait();
        }
    }
}

impl Drop for ExternalFileSystemLock {
    fn drop(&mut self) {
        self.close();
    }
}

struct Fixture {
    _tmp: tempfile::TempDir,
    lock_path: Path,
}

// Java: FileSystemLockTest.setUp
fn set_up() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let root_dir = Path::create_from_str(tmp.path().to_str().unwrap(), &fs);
    let lock_path = root_dir.get_relative_str("subdir/lock");
    Fixture {
        _tmp: tmp,
        lock_path,
    }
}

#[test]
fn try_get_shared_when_not_locked_succeeds() {
    if let Ok(args) = std::env::var(HELPER_ENV) {
        external_file_system_lock_helper_main(&args);
    }

    let f = set_up();
    let lock = FileSystemLock::try_get(&f.lock_path, LockMode::SHARED).unwrap();
    assert!(lock.is_shared());
}

#[test]
fn get_shared_when_not_locked_succeeds() {
    let f = set_up();
    let lock = FileSystemLock::get(&f.lock_path, LockMode::SHARED).unwrap();
    assert!(lock.is_shared());
}

#[test]
fn try_get_shared_when_locked_for_shared_use_succeeds() {
    let f = set_up();
    let _external_lock = ExternalFileSystemLock::get_shared(&f.lock_path).unwrap();
    let lock = FileSystemLock::try_get(&f.lock_path, LockMode::SHARED).unwrap();
    assert!(lock.is_shared());
}

#[test]
fn get_shared_when_locked_for_shared_use_succeeds() {
    let f = set_up();
    let _external_lock = ExternalFileSystemLock::get_shared(&f.lock_path).unwrap();
    let lock = FileSystemLock::get(&f.lock_path, LockMode::SHARED).unwrap();
    assert!(lock.is_shared());
}

#[test]
fn try_get_shared_when_locked_for_exclusive_use_fails() {
    let f = set_up();
    let _external_lock = ExternalFileSystemLock::get_exclusive(&f.lock_path).unwrap();
    let e = FileSystemLock::try_get(&f.lock_path, LockMode::SHARED).unwrap_err();
    assert!(
        e.to_string()
            .contains("failed to acquire shared filesystem lock"),
        "{e}"
    );
}

#[test]
fn get_shared_when_locked_for_exclusive_use_blocks() {
    let f = set_up();
    test_blocks(
        &f,
        ExternalFileSystemLock::get_exclusive(&f.lock_path).unwrap(),
        LockMode::SHARED,
    );
}

#[test]
fn try_get_exclusive_when_not_locked_succeeds() {
    let f = set_up();
    let lock = FileSystemLock::try_get(&f.lock_path, LockMode::EXCLUSIVE).unwrap();
    assert!(lock.is_exclusive());
}

#[test]
fn get_exclusive_when_not_locked_succeeds() {
    let f = set_up();
    let lock = FileSystemLock::get(&f.lock_path, LockMode::EXCLUSIVE).unwrap();
    assert!(lock.is_exclusive());
}

#[test]
fn try_get_exclusive_when_locked_for_shared_use_fails() {
    let f = set_up();
    let _external_lock = ExternalFileSystemLock::get_shared(&f.lock_path).unwrap();
    let e = FileSystemLock::try_get(&f.lock_path, LockMode::EXCLUSIVE).unwrap_err();
    assert!(
        e.to_string()
            .contains("failed to acquire exclusive filesystem lock"),
        "{e}"
    );
}

#[test]
fn get_exclusive_when_locked_for_shared_use_blocks() {
    let f = set_up();
    test_blocks(
        &f,
        ExternalFileSystemLock::get_shared(&f.lock_path).unwrap(),
        LockMode::EXCLUSIVE,
    );
}

#[test]
fn try_get_exclusive_when_locked_for_exclusive_use_fails() {
    let f = set_up();
    let _lock = ExternalFileSystemLock::get_exclusive(&f.lock_path).unwrap();
    let e = FileSystemLock::try_get(&f.lock_path, LockMode::EXCLUSIVE).unwrap_err();
    assert!(
        e.to_string()
            .contains("failed to acquire exclusive filesystem lock"),
        "{e}"
    );
}

#[test]
fn get_exclusive_when_locked_for_exclusive_use_blocks() {
    let f = set_up();
    test_blocks(
        &f,
        ExternalFileSystemLock::get_exclusive(&f.lock_path).unwrap(),
        LockMode::EXCLUSIVE,
    );
}

#[test]
fn try_get_when_locked_does_not_release_later_lock_on_gc() {
    let f = set_up();
    {
        let _external_lock = ExternalFileSystemLock::get_shared(&f.lock_path).unwrap();
        assert!(FileSystemLock::try_get(&f.lock_path, LockMode::EXCLUSIVE).is_err());
    }

    let _lock = FileSystemLock::get(&f.lock_path, LockMode::SHARED).unwrap();
    // PORT: Java runs the garbage collector ten times here, so that a channel left open by the
    // failed attempt above would be closed by its cleaner. Rust has no collector: the failed
    // attempt's descriptor was closed when it returned. The waits are kept.
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(100));
    }
    let e = ExternalFileSystemLock::get_exclusive(&f.lock_path)
        .map(|mut external_lock| external_lock.close())
        .unwrap_err();
    assert!(
        e.to_string().contains("external helper process failed"),
        "{e}"
    );
}

// Java: FileSystemLockTest.testBlocks
fn test_blocks(f: &Fixture, mut external_lock: ExternalFileSystemLock, mode: LockMode) {
    let (latch_sender, latch) = mpsc::channel::<()>();
    let external_lock_released = Arc::new(AtomicBool::new(false));
    let future = {
        let lock_path = f.lock_path.clone();
        let external_lock_released = external_lock_released.clone();
        std::thread::spawn(move || {
            latch_sender.send(()).unwrap();
            let _lock = FileSystemLock::get(&lock_path, mode).unwrap();
            external_lock_released.load(Ordering::SeqCst)
        })
    };
    latch.recv().unwrap();
    std::thread::sleep(Duration::from_millis(1));
    external_lock_released.store(true, Ordering::SeqCst);
    external_lock.close();
    assert!(future.join().unwrap());
}
