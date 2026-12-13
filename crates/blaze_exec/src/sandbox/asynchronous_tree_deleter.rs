//! Port of `lib/sandbox/AsynchronousTreeDeleter.java`.
//!
//! Java's pool is a `ThreadPoolExecutor` with one core thread and an unbounded
//! `LinkedBlockingQueue`: such a pool never starts more than its core threads, so
//! `setMaximumPoolSize` (from `setThreads`) changes nothing it does, and the moved trees are
//! deleted one after the other on one daemon thread, `tree-deleter`, started with the first
//! deletion. That is what this port runs.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc;

use blaze_vfs::Path;

use crate::exec::tree_deleter::TreeDeleter;

/// `AsynchronousTreeDeleter.MOVED_TRASH_DIR`.
// Java: com/google/devtools/build/lib/sandbox/AsynchronousTreeDeleter.java:44 AsynchronousTreeDeleter.MOVED_TRASH_DIR
pub const MOVED_TRASH_DIR: &str = "_moved_trash_dir";

/// Executes file system tree deletions "asynchronously" (synchronously, see the module docs).
const CLASS: &str = "com.google.devtools.build.lib.sandbox.AsynchronousTreeDeleter";

// Java: com/google/devtools/build/lib/sandbox/AsynchronousTreeDeleter.java:42 AsynchronousTreeDeleter
#[derive(Debug)]
pub struct AsynchronousTreeDeleter {
    trash_count: AtomicI32,
    trash_base: Path,
    trash_base_created: AtomicBool,
    shut_down: AtomicBool,
    /// `service.getTaskCount()`: the deletions ever handed to the pool.
    task_count: AtomicI32,
    /// The pool's queue (`None` after `shutdown`); its thread starts with the first task.
    service: parking_lot::Mutex<PoolState>,
}

/// The pool's queue and its thread.
#[derive(Debug, Default)]
struct PoolState {
    sender: Option<mpsc::Sender<Box<dyn FnOnce() + Send>>>,
    shut_down: bool,
}

impl PoolState {
    /// `service.execute(task)`: queues `task`, starting the pool's thread on first use.
    // Java: java/util/concurrent/ThreadPoolExecutor.java ThreadPoolExecutor.execute
    fn execute(&mut self, task: Box<dyn FnOnce() + Send>) {
        if self.sender.is_none() {
            let (sender, receiver) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
            // ThreadFactoryBuilder().setNameFormat("tree-deleter").setDaemon(true)
            //   .setPriority(Thread.MIN_PRIORITY): a daemon thread that the server's exit does not
            // wait for. PORT: the JVM ignores thread priorities on Linux (ThreadPriorityPolicy
            // 0), so the thread runs at the normal priority, as Java's does.
            std::thread::Builder::new()
                .name("tree-deleter".to_owned())
                .spawn(move || {
                    // Takes one task after another; ends once the sender is gone and nothing
                    // is left to take.
                    while let Ok(task) = receiver.recv() {
                        task();
                    }
                })
                .expect("failed to start the tree-deleter thread");
            self.sender = Some(sender);
        }
        let _ = self.sender.as_ref().expect("the pool's queue").send(task);
    }
}

impl AsynchronousTreeDeleter {
    /// Constructs a new asynchronous tree deleter.
    // Java: com/google/devtools/build/lib/sandbox/AsynchronousTreeDeleter.java:58 AsynchronousTreeDeleter.<init>
    pub fn new(trash_base: Path) -> AsynchronousTreeDeleter {
        blaze_util::server_logger::info(
            CLASS,
            "<init>",
            "Starting async tree deletion pool with 1 thread",
        );
        AsynchronousTreeDeleter {
            trash_count: AtomicI32::new(0),
            trash_base,
            trash_base_created: AtomicBool::new(false),
            shut_down: AtomicBool::new(false),
            task_count: AtomicI32::new(0),
            service: parking_lot::Mutex::new(PoolState::default()),
        }
    }

    /// Resizes the thread pool to the given number of threads (`setMaximumPoolSize`, which does
    /// not change a pool with an unbounded queue, see the module docs).
    // Java: com/google/devtools/build/lib/sandbox/AsynchronousTreeDeleter.java:84 AsynchronousTreeDeleter.setThreads
    pub fn set_threads(&self, threads: i32) {
        blaze_util::check_state!(
            threads > 0,
            "Use SynchronousTreeDeleter if no async behavior is desired"
        );
        blaze_util::server_logger::info(
            CLASS,
            "setThreads",
            &format!("Resizing async tree deletion pool to {threads} threads"),
        );
        blaze_util::check_state!(
            !self.shut_down.load(Ordering::SeqCst),
            "Cannot call setThreads after shutdown"
        );
    }

    /// `getTrashBase()`.
    pub fn get_trash_base(&self) -> &Path {
        &self.trash_base
    }
}

impl TreeDeleter for AsynchronousTreeDeleter {
    // Java: com/google/devtools/build/lib/sandbox/AsynchronousTreeDeleter.java:91 AsynchronousTreeDeleter.deleteTree
    fn delete_tree(&self, path: &Path) -> std::io::Result<()> {
        if !self.trash_base_created.load(Ordering::SeqCst) {
            self.trash_base.create_directory()?;
            self.trash_base_created.store(true, Ordering::SeqCst);
        }
        if !path.exists() {
            return Ok(());
        }
        let trash_path = self
            .trash_base
            .get_relative_str(&self.trash_count.fetch_add(1, Ordering::SeqCst).to_string());
        if let Err(e) = path.rename_to(&trash_path) {
            // PORT: the cause is the first line of the trace Java prints, the exception's
            // `toString()`.
            blaze_util::server_logger::warning(
                CLASS,
                "deleteTree",
                &format!(
                    "Failed to rename {} -> {} for asynchronous removal. Removing synchronously.",
                    path, trash_path
                ),
                Some(&blaze_vfs::java_exception_class::vfs_exception_to_string(
                    &e,
                )),
            );
            return path.delete_tree();
        }
        blaze_util::check_state!(
            !self.shut_down.load(Ordering::SeqCst),
            "Cannot call deleteTree after shutdown"
        );
        self.task_count.fetch_add(1, Ordering::SeqCst);
        let path = path.clone();
        let mut service = self.service.lock();
        blaze_util::check_state!(!service.shut_down, "Cannot call deleteTree after shutdown");
        service.execute(Box::new(move || {
            let _c =
                blaze_util::profiler::Profiler::instance().profile_info("trashPath.deleteTree");
            if let Err(e) = trash_path.delete_tree() {
                blaze_util::server_logger::warning(
                    CLASS,
                    "lambda$deleteTree$0",
                    &format!("Failed to delete tree {} asynchronously", path),
                    Some(&blaze_vfs::java_exception_class::vfs_exception_to_string(
                        &e,
                    )),
                );
            }
        }));
        Ok(())
    }

    // Java: com/google/devtools/build/lib/sandbox/AsynchronousTreeDeleter.java:122 AsynchronousTreeDeleter.shutdown
    fn shutdown(&self) {
        // `if (service != null)`: the first shutdown only.
        if !self.shut_down.swap(true, Ordering::SeqCst) {
            blaze_util::server_logger::info(
                CLASS,
                "shutdown",
                &format!(
                    "Finishing {} pending async tree deletions",
                    self.task_count.load(Ordering::SeqCst)
                ),
            );
            // service.shutdown(): the queued deletions still run; nothing waits for them.
            let mut service = self.service.lock();
            service.shut_down = true;
            service.sender = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, UnixFileSystem};

    use super::*;

    // The tree is moved to the trash base at once and deleted later by the pool's thread; after
    // `shutdown` no deletion is accepted (Java's `checkNotNull(service, ...)`).
    #[test]
    fn deletes_moved_trees_on_the_pool_thread() {
        let tmp = tempfile::tempdir().unwrap();
        let fs: FileSystemRef = Arc::new(UnixFileSystem::new(DigestHashFunction::Sha256));
        let root = fs.get_path(tmp.path().to_str().unwrap());
        let tree = root.get_relative_str("tree");
        tree.get_relative_str("sub")
            .create_directory_and_parents()
            .unwrap();
        let deleter = AsynchronousTreeDeleter::new(root.get_relative_str("trash"));
        deleter.set_threads(4);
        deleter.delete_tree(&tree).unwrap();
        assert!(!tree.exists());
        let moved = root.get_relative_str("trash/0");
        let deadline = Instant::now() + Duration::from_secs(10);
        while moved.exists() {
            assert!(Instant::now() < deadline, "the moved tree was not deleted");
            std::thread::sleep(Duration::from_millis(10));
        }
        deleter.shutdown();
        let other = root.get_relative_str("other");
        other.create_directory_and_parents().unwrap();
        let after_shutdown =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| deleter.delete_tree(&other)));
        assert!(after_shutdown.is_err());
    }
}

#[cfg(test)]
mod failure_cause_tests {
    use std::sync::{Arc, Mutex};

    use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, UnixFileSystem};

    use super::*;

    static CAUSES: Mutex<Vec<(String, String, Option<String>)>> = Mutex::new(Vec::new());

    fn capture(
        _level: blaze_util::server_logger::Level,
        _class: &str,
        method: &str,
        message: &str,
        cause: Option<&str>,
    ) {
        CAUSES.lock().unwrap().push((
            method.to_owned(),
            message.to_owned(),
            cause.map(str::to_owned),
        ));
    }

    /// A failed rename to the trash is logged with the exception's `toString()` (ENOENT:
    /// `FileNotFoundException`, unix_jni.cc PostException), then the tree is deleted at once.
    /// Before: "java.io.IOException: ...".
    // Java: com/google/devtools/build/lib/sandbox/AsynchronousTreeDeleter.java:103 AsynchronousTreeDeleter.deleteTree
    #[test]
    fn failed_rename_names_the_native_exception_class() {
        blaze_util::server_logger::set_sink(capture);
        let tmp = tempfile::tempdir().unwrap();
        let fs: FileSystemRef = Arc::new(UnixFileSystem::new(DigestHashFunction::Sha256));
        let root = fs.get_path(tmp.path().to_str().unwrap());
        let trash = root.get_relative_str("trash");
        let deleter = AsynchronousTreeDeleter::new(trash.clone());
        // The first call creates the trash base (nothing to delete); then it goes away, so the
        // rename of the next tree fails with ENOENT.
        deleter
            .delete_tree(&root.get_relative_str("absent"))
            .unwrap();
        assert!(trash.delete().unwrap());
        let tree = root.get_relative_str("tree");
        tree.create_directory_and_parents().unwrap();
        deleter.delete_tree(&tree).unwrap();
        assert!(!tree.exists());
        let causes = CAUSES.lock().unwrap().clone();
        let rename = causes
            .iter()
            .find(|(method, _, _)| method == "deleteTree")
            .expect("the rename failure is logged");
        assert_eq!(
            rename.1,
            format!(
                "Failed to rename {tree} -> {trash}/0 for asynchronous removal. Removing \
                 synchronously."
            )
        );
        let cause = rename.2.as_deref().unwrap();
        assert!(
            cause.starts_with("java.io.FileNotFoundException: ")
                && cause.ends_with(" (No such file or directory)"),
            "{cause}"
        );
        deleter.shutdown();
    }
}
