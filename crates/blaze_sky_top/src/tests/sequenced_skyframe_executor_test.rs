//! Port of the four diff tests of
//! src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java (a
//! `BuildViewTestCase`): what the sync records for external files and listings. The class's other
//! tests are in blaze_runtime's `sequenced_skyframe_executor_test` (the multi-command fixture).
//!
//! The "external" root is a directory of the test's own directory beside the workspace (Java's
//! `/external` on its in-memory file system): it is outside the package path, as Java's is.

use std::sync::Arc;

use blaze_sky_loading::actions::FileStateValue;
use blaze_sky_loading::diff_awareness::{
    BrokenDiffAwarenessException, DiffAwareness, DiffAwarenessFactory, DiffError, View,
};
use blaze_sky_loading::directory_listing::{DirectoryListingStateKey, DirectoryListingStateValue};
use blaze_sky_loading::file_state::FileStateKey;
use blaze_sky_loading::ignored_subdirectories::IgnoredSubdirectories;
use blaze_skyframe::{SkyKey, SkyValue};
use blaze_vfs::{ModifiedFileSet, Path, Root, RootedPath, Symlinks};
use indexmap::IndexMap;

use crate::testing::BuildViewTestCase;

/// Java's `/external`: `<test directory>/external`.
fn external_dir(t: &BuildViewTestCase) -> Path {
    t.root_directory
        .get_parent_directory()
        .expect("the workspace's parent")
        .get_child("external")
}

/// The view of [`nothing_changed_diff_awareness_factory`]'s diff awareness.
struct NothingChangedView;

impl std::fmt::Display for NothingChangedView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Java's anonymous View has Object.toString.
        write!(f, "View")
    }
}

impl View for NothingChangedView {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

struct NothingChangedDiffAwareness;

impl DiffAwareness for NothingChangedDiffAwareness {
    fn get_current_view(
        &mut self,
        _options: &blaze_optdefs::command::local_diff_awareness::LocalDiffAwarenessOptions,
    ) -> Result<Arc<dyn View>, BrokenDiffAwarenessException> {
        Ok(Arc::new(NothingChangedView))
    }

    fn get_diff(
        &mut self,
        _old_view: Option<&Arc<dyn View>>,
        _new_view: &Arc<dyn View>,
    ) -> Result<ModifiedFileSet, DiffError> {
        Ok(ModifiedFileSet::nothing_modified())
    }

    fn name(&self) -> &'static str {
        // Java's returns null, which the manager's log line prints as "null".
        "null"
    }

    fn close(&mut self) {}
}

struct NothingChangedDiffAwarenessFactory;

impl DiffAwarenessFactory for NothingChangedDiffAwarenessFactory {
    fn maybe_create(
        &self,
        _path_entry: &Root,
        _ignored_paths: &IgnoredSubdirectories,
        _options: &blaze_optdefs::command::local_diff_awareness::LocalDiffAwarenessOptions,
    ) -> Option<Box<dyn DiffAwareness>> {
        Some(Box::new(NothingChangedDiffAwareness))
    }
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:462 SequencedSkyframeExecutorTest.nothingChangedDiffAwarenessFactory
fn nothing_changed_diff_awareness_factory() -> Arc<dyn DiffAwarenessFactory> {
    Arc::new(NothingChangedDiffAwarenessFactory)
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:485 SequencedSkyframeExecutorTest.getRecordedDiff
fn get_recorded_diff(t: &mut BuildViewTestCase) -> (Vec<SkyKey>, IndexMap<SkyKey, SkyValue>) {
    t.skyframe_executor().get_recorded_diff_for_testing()
}

fn file_key(file: &RootedPath) -> SkyKey {
    SkyKey::new(FileStateKey(file.clone()))
}

/// `skyframeExecutor.injectable().inject(file, Delta.justNew(FileStateValue.create(file,
/// SyscallCache.NO_CACHE, null)))`.
fn inject_file_state(t: &mut BuildViewTestCase, file: &RootedPath) {
    let value = FileStateValue::create(file).expect("FileStateValue.create");
    t.skyframe_executor()
        .get_evaluator()
        .inject(FileStateKey(file.clone()), value);
}

/// The directory `/external/foo` with its file state and listing injected (the two listing
/// tests' setup up to `handleDiffsForTesting`).
fn set_up_external_listing(t: &mut BuildViewTestCase) -> (RootedPath, DirectoryListingStateKey) {
    let external = external_dir(t);
    let external_root = Root::from_path(t.scratch.dir(external.get_path_string()));
    let dir = RootedPath::to_rooted_path_from_path(
        external_root,
        &t.scratch.dir(external.get_child("foo").get_path_string()),
    );
    let value = DirectoryListingStateValue::create(
        dir.as_path()
            .readdir(Symlinks::Nofollow)
            .expect("readdir /external/foo"),
    );
    let dir_listing_key = DirectoryListingStateKey::key(dir.clone());
    // doPackageLoadingChecks = true (see `initialize_skyframe_executor`).
    t.initialize_skyframe_executor(vec![nothing_changed_diff_awareness_factory()]);
    inject_file_state(t, &dir);
    t.skyframe_executor()
        .get_evaluator()
        .inject(dir_listing_key.clone(), value);
    t.skyframe_executor()
        .external_files_helper()
        .get_and_note_file_type(&dir);
    // Initial sync to establish the baseline DiffAwareness.View.
    t.handle_diffs_for_testing();
    (dir, dir_listing_key)
}

/// The file `/external/file` with its file state injected (the two file tests' setup up to
/// `handleDiffsForTesting`).
fn set_up_external_file(t: &mut BuildViewTestCase) -> RootedPath {
    let external = external_dir(t);
    let external_root = Root::from_path(t.scratch.dir(external.get_path_string()));
    let file = RootedPath::to_rooted_path_from_path(
        external_root,
        &t.scratch
            .file(external.get_child("file").get_path_string(), &[]),
    );
    // doPackageLoadingChecks = true (see `initialize_skyframe_executor`).
    t.initialize_skyframe_executor(vec![nothing_changed_diff_awareness_factory()]);
    inject_file_state(t, &file);
    t.skyframe_executor()
        .external_files_helper()
        .get_and_note_file_type(&file);
    // Initial sync to establish the baseline DiffAwareness.View.
    t.handle_diffs_for_testing();
    file
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:359 SequencedSkyframeExecutorTest.sync_onlyExternalFileChanged_reportsAffectedFile
#[test]
fn sync_only_external_file_changed_reports_affected_file() {
    let mut t = BuildViewTestCase::new();
    let file = set_up_external_file(&mut t);
    t.scratch.overwrite_file(
        external_dir(&t).get_child("file").get_path_string(),
        &["new content"],
    );

    t.sync_skyframe_executor();

    let (_, changed_keys_with_new_values) = get_recorded_diff(&mut t);
    assert!(
        changed_keys_with_new_values.contains_key(&file_key(&file)),
        "changedKeysWithNewValues does not contain {file:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:381 SequencedSkyframeExecutorTest.sync_nothingChangedWithExternalFile_reportsNoExternalKeysInDiff
#[test]
fn sync_nothing_changed_with_external_file_reports_no_external_keys_in_diff() {
    let mut t = BuildViewTestCase::new();
    let file = set_up_external_file(&mut t);

    t.sync_skyframe_executor();

    let (changed_keys_without_new_values, changed_keys_with_new_values) = get_recorded_diff(&mut t);
    assert!(
        !changed_keys_without_new_values.contains(&file_key(&file)),
        "changedKeysWithoutNewValues contains {file:?}"
    );
    assert!(
        !changed_keys_with_new_values.contains_key(&file_key(&file)),
        "changedKeysWithNewValues contains {file:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:403 SequencedSkyframeExecutorTest.sync_onlyExternalListingChanged_reportsAffectedListing
#[test]
fn sync_only_external_listing_changed_reports_affected_listing() {
    let mut t = BuildViewTestCase::new();
    let (dir, dir_listing_key) = set_up_external_listing(&mut t);
    t.scratch.file(
        external_dir(&t)
            .get_child("foo")
            .get_child("new_file")
            .get_path_string(),
        &[],
    );

    t.sync_skyframe_executor();

    let (changed_keys_without_new_values, changed_keys_with_new_values) = get_recorded_diff(&mut t);
    let listing = SkyKey::new(dir_listing_key);
    let without = &changed_keys_without_new_values;
    assert!(
        !without.contains(&file_key(&dir)) && !without.contains(&listing),
        "changedKeysWithoutNewValues contains {dir:?} or its listing"
    );
    assert!(
        !changed_keys_with_new_values.contains_key(&file_key(&dir)),
        "changedKeysWithNewValues contains {dir:?}"
    );
    assert!(
        changed_keys_with_new_values.contains_key(&listing),
        "changedKeysWithNewValues does not contain the listing of {dir:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:433 SequencedSkyframeExecutorTest.sync_nothingChangedWithExternalListing_reportsNoExternalKeysInDiff
#[test]
fn sync_nothing_changed_with_external_listing_reports_no_external_keys_in_diff() {
    let mut t = BuildViewTestCase::new();
    let (dir, dir_listing_key) = set_up_external_listing(&mut t);

    t.sync_skyframe_executor();

    let (changed_keys_without_new_values, changed_keys_with_new_values) = get_recorded_diff(&mut t);
    let listing = SkyKey::new(dir_listing_key);
    let without = &changed_keys_without_new_values;
    assert!(
        !without.contains(&file_key(&dir)) && !without.contains(&listing),
        "changedKeysWithoutNewValues contains {dir:?} or its listing"
    );
    assert!(
        !changed_keys_with_new_values.contains_key(&file_key(&dir)),
        "changedKeysWithNewValues contains {dir:?}"
    );
    assert!(
        !changed_keys_with_new_values.contains_key(&listing),
        "changedKeysWithNewValues contains the listing of {dir:?}"
    );
}
