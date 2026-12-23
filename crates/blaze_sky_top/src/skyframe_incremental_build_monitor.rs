//! Port of `SkyframeIncrementalBuildMonitor`.

use std::sync::Arc;

use blaze_events::ExtendedEventHandler;
use blaze_sky_exec::events::ChangedFilesMessage;
use blaze_sky_loading::file_state::FileStateKey;
use blaze_skyframe::{Key, SkyKey};
use blaze_util::java_hash_map::{JavaHashTable, JavaStringKey};
use blaze_vfs::PathFragment;
use parking_lot::Mutex;

/// The server's current monitor: replaced by each sync, taken (Java: set to null) by
/// `drainChangedFiles`. Every progress receiver and executor of a server holds the same cell.
pub type IncrementalBuildMonitorCell = Arc<Mutex<Option<SkyframeIncrementalBuildMonitor>>>;

/// A new cell holding a new monitor (Java's field initializer, SkyframeExecutor.java:448).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:448 SkyframeExecutor.incrementalBuildMonitor
pub fn new_incremental_build_monitor_cell() -> IncrementalBuildMonitorCell {
    Arc::new(Mutex::new(Some(SkyframeIncrementalBuildMonitor::default())))
}

/// Tracks a small number of modified files during the build. It stops recording changed files if
/// there are too many of them, instead of holding onto a large collection of files.
// Java: com/google/devtools/build/lib/skyframe/SkyframeIncrementalBuildMonitor.java:34 SkyframeIncrementalBuildMonitor
pub struct SkyframeIncrementalBuildMonitor {
    /// `files`: `None` once `MAX_FILES` were reached (Java: null). A `HashSet<PathFragment>`,
    /// whose iteration order is that of the paths' strings (`PathFragment.hashCode` is the
    /// normalized path's).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeIncrementalBuildMonitor.java:37 SkyframeIncrementalBuildMonitor.files
    files: Option<JavaHashTable<JavaStringKey, ()>>,
    // Java: com/google/devtools/build/lib/skyframe/SkyframeIncrementalBuildMonitor.java:38 SkyframeIncrementalBuildMonitor.fileCount
    file_count: i32,
    // Java: com/google/devtools/build/lib/skyframe/SkyframeIncrementalBuildMonitor.java:39 SkyframeIncrementalBuildMonitor.invalidatedFileValueCount
    invalidated_file_value_count: i64,
}

impl Default for SkyframeIncrementalBuildMonitor {
    fn default() -> SkyframeIncrementalBuildMonitor {
        SkyframeIncrementalBuildMonitor {
            files: Some(JavaHashTable::new()),
            file_count: 0,
            invalidated_file_value_count: 0,
        }
    }
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeIncrementalBuildMonitor.java:35 SkyframeIncrementalBuildMonitor.MAX_FILES
const MAX_FILES: usize = 100;

impl SkyframeIncrementalBuildMonitor {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeIncrementalBuildMonitor.java:41 SkyframeIncrementalBuildMonitor.accrue
    pub fn accrue<'a>(&mut self, invalidated_values: impl IntoIterator<Item = &'a SkyKey>) {
        for sky_key in invalidated_values {
            if sky_key.function_name() == <FileStateKey as Key>::FUNCTION {
                let file = sky_key
                    .downcast::<FileStateKey>()
                    .expect("a FILE_STATE key is a FileStateKey");
                self.maybe_add_file(file.0.get_root_relative_path());
            }
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeIncrementalBuildMonitor.java:50 SkyframeIncrementalBuildMonitor.maybeAddFile
    fn maybe_add_file(&mut self, path: &PathFragment) {
        if let Some(files) = &mut self.files {
            let key = JavaStringKey(path.get_path_string().to_owned());
            if !files.contains_key(&key) {
                files.put(key, ());
            }
            if files.len() >= MAX_FILES {
                self.files = None;
            }
        }

        self.file_count += 1;
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeIncrementalBuildMonitor.java:62 SkyframeIncrementalBuildMonitor.reportInvalidatedFileValue
    pub fn report_invalidated_file_value(&mut self) {
        self.invalidated_file_value_count += 1;
    }

    /// `alertListeners(eventBus)`: posts the `ChangedFilesMessage`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeIncrementalBuildMonitor.java:66 SkyframeIncrementalBuildMonitor.alertListeners
    pub fn alert_listeners(self, event_bus: &dyn ExtendedEventHandler) {
        event_bus.post(Arc::new(self.changed_files_message()));
    }

    /// The message `alertListeners` posts.
    fn changed_files_message(self) -> ChangedFilesMessage {
        let changed_files: Vec<PathFragment> = match self.files {
            Some(files) => files
                .into_entries()
                .into_iter()
                .map(|(k, ())| PathFragment::create(&k.0))
                .collect(),
            None => Vec::new(),
        };
        // LongAdder.intValue(): the sum narrowed to int.
        ChangedFilesMessage::create(
            changed_files,
            self.file_count,
            self.invalidated_file_value_count as i32,
        )
    }
}

#[cfg(test)]
mod tests {
    use blaze_sky_loading::file::FileKey;
    use blaze_vfs::{
        DigestHashFunction, FileSystemRef, InMemoryFileSystem, Path, Root, RootedPath,
    };

    use super::*;

    fn rooted(path: &str) -> RootedPath {
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        RootedPath::to_rooted_path(
            Root::from_path(Path::create_from_str("/ws", &fs)),
            &PathFragment::create(path),
        )
    }

    fn file_state_key(path: &str) -> SkyKey {
        SkyKey::new(FileStateKey(rooted(path)))
    }

    /// Only FILE_STATE keys are files; each accrued key counts, a path is listed once.
    #[test]
    fn accrue_counts_file_state_keys_and_lists_their_paths() {
        let mut monitor = SkyframeIncrementalBuildMonitor::default();
        monitor.accrue(&[
            file_state_key("a/BUILD"),
            SkyKey::new(FileKey(rooted("b/BUILD"))),
            file_state_key("c/c.cc"),
        ]);
        monitor.accrue(&[file_state_key("a/BUILD")]);
        monitor.report_invalidated_file_value();
        monitor.report_invalidated_file_value();
        let message = monitor.changed_files_message();
        assert_eq!(message.changed_file_count, 3);
        assert_eq!(message.invalidated_file_value_count, 2);
        let mut files: Vec<String> = message
            .changed_files
            .iter()
            .map(|f| f.get_path_string().to_owned())
            .collect();
        files.sort();
        assert_eq!(files, vec!["a/BUILD", "c/c.cc"]);
    }

    /// At `MAX_FILES` distinct paths the set is dropped: the message lists none, the count stays
    /// exact.
    #[test]
    fn too_many_files_drop_the_set_but_not_the_count() {
        let mut monitor = SkyframeIncrementalBuildMonitor::default();
        let keys: Vec<SkyKey> = (0..MAX_FILES + 5)
            .map(|i| file_state_key(&format!("f{i}")))
            .collect();
        monitor.accrue(&keys);
        let message = monitor.changed_files_message();
        assert!(message.changed_files.is_empty());
        assert_eq!(message.changed_file_count, (MAX_FILES + 5) as i32);
    }

    /// A monitor nothing accrued to posts an empty message.
    #[test]
    fn new_monitor_posts_an_empty_message() {
        let message = SkyframeIncrementalBuildMonitor::default().changed_files_message();
        assert_eq!(message, ChangedFilesMessage::create(Vec::new(), 0, 0));
    }
}
