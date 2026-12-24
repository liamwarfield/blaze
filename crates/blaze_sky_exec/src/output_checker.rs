//! The output part of `FilesystemValueChecker`: finding the `ACTION_EXECUTION` values whose
//! outputs were modified outside the build (`getDirtyActionValues`).
//!
//! PORT: Java's `FilesystemValueChecker` is one class; its key part (`getDirtyKeys`) is in
//! blaze_sky_loading (`filesystem_value_checker`), below the crate that knows
//! `ActionExecutionValue`. Java shards the values over a fixed thread pool; here the actions are
//! checked by a scoped pool of at most `num_threads` threads, in no particular order, and the
//! result is sorted by the order of the scanned map's iteration. The check is not interruptible.
//! Bazel's local and remote output services have no `BatchStat` (`getBatchStatter()` returns
//! null): their outputs are checked by `outputStatJob`. A module's output service
//! (`BazelOutputService`) has one: [`get_dirty_action_values_with_output_service`] then checks
//! the outputs by `batchStatJob`.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use blaze_actions::Artifact;
use blaze_exec::actions::FileArtifactValue;
use blaze_exec::actions::action_adapters::as_blaze_artifact;
use blaze_exec::actions::action_cache_checker::OutputChecker;
use blaze_exec::actions::input_metadata_provider::TreeArtifactValue;
use blaze_skyframe::{Key, SkyKey, SkyValue};
use blaze_util::io::timestamp_granularity_monitor::TimestampGranularityMonitor;
use blaze_vfs::{DirentType, ModifiedFileSet, PathFragment, Symlinks};
use indexmap::IndexSet;

use crate::action_execution_value::ActionExecutionValue;
use crate::keys::ActionExecutionKey;

/// Callback for modified output files for logging/metrics.
// Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:198 FilesystemValueChecker.ModifiedOutputsReceiver
pub trait ModifiedOutputsReceiver: Sync {
    /// Called on every modified artifact detected by [`get_dirty_action_values`].
    ///
    /// `maybe_modified_time`: best effort modified time, -1 when not available/missing.
    fn report_modified_output_file(&self, maybe_modified_time: i64, artifact: &Artifact);
}

/// Returns the action values which have output files that are not in-sync with the on-disk file
/// value (were modified externally).
///
/// `syscall_cache` is the checker's (`new FilesystemValueChecker(tsgm, syscallCache, ...)`);
/// without a module output service its `XattrProvider` is the syscall cache itself
/// (`XattrProviderOverrider.NO_OVERRIDE`, FilesystemValueChecker.java:92).
// Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:213 FilesystemValueChecker.getDirtyActionValues
pub fn get_dirty_action_values(
    values_map: &HashMap<SkyKey, Option<SkyValue>>,
    syscall_cache: Arc<dyn blaze_vfs::syscall_cache::SyscallCache>,
    modified_output_files: &ModifiedFileSet,
    output_checker: &dyn OutputChecker,
    modified_outputs_receiver: &dyn ModifiedOutputsReceiver,
    tsgm: Option<&TimestampGranularityMonitor>,
    num_threads: usize,
) -> Vec<SkyKey> {
    get_dirty_action_values_with_output_service(
        values_map,
        None,
        syscall_cache,
        modified_output_files,
        output_checker,
        modified_outputs_receiver,
        tsgm,
        num_threads,
    )
}

/// [`get_dirty_action_values`] of a command whose output service is a module's:
/// `batch_statter` is its `getBatchStatter()` and its `getXattrProvider(syscallCache)` is the
/// `XattrProvider` of the checks (`xattrProviderOverrider`, SequencedSkyframeExecutor.java:492).
/// `None` is the local and remote output services (no `BatchStat`; their `getXattrProvider`
/// is the syscall cache itself).
///
/// PORT: Java groups the action values into `availableProcessors() * 4` shards at random
/// (`ThreadLocalRandom`) and runs one job per shard; with a `BatchStat`, each shard is one
/// `batchStatJob` (one BatchStat request), so the requests' grouping of the paths is random in
/// Java. Here the shards are dealt in turn in the scan order of the map.
// Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:213 FilesystemValueChecker.getDirtyActionValues
pub fn get_dirty_action_values_with_output_service(
    values_map: &HashMap<SkyKey, Option<SkyValue>>,
    batch_statter: Option<&Arc<dyn blaze_exec::exec::module_output_service::ModuleOutputService>>,
    syscall_cache: Arc<dyn blaze_vfs::syscall_cache::SyscallCache>,
    modified_output_files: &ModifiedFileSet,
    output_checker: &dyn OutputChecker,
    modified_outputs_receiver: &dyn ModifiedOutputsReceiver,
    tsgm: Option<&TimestampGranularityMonitor>,
    num_threads: usize,
) -> Vec<SkyKey> {
    if modified_output_files.is_nothing_modified() {
        blaze_util::server_logger::info(
            "com.google.devtools.build.lib.skyframe.FilesystemValueChecker",
            "getDirtyActionValues",
            "Not checking for dirty actions since nothing was modified",
        );
        return Vec::new();
    }

    blaze_util::server_logger::info(
        "com.google.devtools.build.lib.skyframe.FilesystemValueChecker",
        "getDirtyActionValues",
        "Accumulating dirty actions and batching them into shards",
    );

    // Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:229 FilesystemValueChecker.getDirtyActionValues
    // PORT: the keys are filtered here and sharded by the stat jobs below.
    // A key without a value (an action that failed, or was never completed) is in the map with
    // `None`, Java's null; the stat jobs mark it dirty.
    let action_keys: Vec<(&SkyKey, Option<&SkyValue>)> = {
        let _c = blaze_util::profiler::Profiler::instance()
            .profile_info("getDirtyActionValues/filterAndBatchActions");
        values_map
            .iter()
            .filter(|(k, _)| k.function_name() == ActionExecutionKey::FUNCTION)
            .map(|(k, v)| (k, v.as_ref()))
            .collect()
    };

    let known_modified_output_files: Option<&IndexSet<PathFragment>> =
        if modified_output_files.treat_everything_as_modified() {
            None
        } else {
            Some(modified_output_files.modified_source_files())
        };
    // Initialized lazily in Java (a memoizing supplier) because it is only used to check
    // modified TreeArtifacts.
    let sorted_known_modified_output_files: Option<Vec<PathFragment>> = known_modified_output_files
        .map(|set| {
            let mut v: Vec<PathFragment> = set.iter().cloned().collect();
            v.sort();
            v
        });

    let dirty_keys: Mutex<HashSet<SkyKey>> = Mutex::new(HashSet::new());
    // Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:313 FilesystemValueChecker.batchStatJob
    // Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:520 FilesystemValueChecker.artifactIsDirtyWithDirectSystemCalls
    // `xattrProviderOverrider.getXattrProvider(syscallCache)`, called at :398 and :533.
    let xattr_provider: Arc<dyn blaze_vfs::syscall_cache::XattrProvider> = match batch_statter {
        Some(service) => Arc::clone(service).get_xattr_provider(syscall_cache),
        None => syscall_cache,
    };
    let context = OutputStatContext {
        tsgm,
        output_checker,
        xattr_provider: Some(&*xattr_provider),
        known_modified_output_files,
        sorted_known_modified_output_files: sorted_known_modified_output_files.as_deref(),
        modified_outputs_receiver,
    };
    // Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:264 FilesystemValueChecker.getDirtyActionValues
    let stat_files =
        blaze_util::profiler::Profiler::instance().profile_info("getDirtyActionValues/statFiles");
    match batch_statter {
        Some(batch_statter) => {
            // int numShards = Runtime.getRuntime().availableProcessors() * 4;
            let num_shards = std::thread::available_parallelism().map_or(1, |n| n.get()) * 4;
            let mut shards: Vec<Vec<(&SkyKey, Option<&SkyValue>)>> = vec![Vec::new(); num_shards];
            for (i, entry) in action_keys.iter().enumerate() {
                shards[i % num_shards].push(*entry);
            }
            std::thread::scope(|scope| {
                for shard in shards.iter().filter(|s| !s.is_empty()) {
                    let context = &context;
                    let dirty_keys = &dirty_keys;
                    scope.spawn(move || {
                        batch_stat_job(dirty_keys, shard, &**batch_statter, context)
                    });
                }
            });
        }
        None => output_stat_job(&dirty_keys, &action_keys, num_threads, &context),
    }
    drop(stat_files);
    let dirty_keys = dirty_keys.into_inner().unwrap();
    let result: Vec<SkyKey> = action_keys
        .into_iter()
        .map(|(k, _)| k)
        .filter(|k| dirty_keys.contains(*k))
        .cloned()
        .collect();
    if result.is_empty() {
        blaze_util::server_logger::info(
            "com.google.devtools.build.lib.skyframe.FilesystemValueChecker",
            "getDirtyActionValues",
            "Completed output file stat checks, no modified outputs found",
        );
    } else {
        // PORT: java-hash-order. Java's dirtyKeys is a concurrent hash set (the first ten in its
        // iteration order); these are the first ten of the scan order.
        blaze_util::server_logger::info(
            "com.google.devtools.build.lib.skyframe.FilesystemValueChecker",
            "getDirtyActionValues",
            &format!(
                "Completed output file stat checks, {} actions' outputs changed, first few: [{}]",
                result.len(),
                result
                    .iter()
                    .take(10)
                    .map(|k| format!("{k:?}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
    }
    result
}

/// What the stat jobs of one `getDirtyActionValues` share.
struct OutputStatContext<'a> {
    tsgm: Option<&'a TimestampGranularityMonitor>,
    output_checker: &'a dyn OutputChecker,
    /// `xattrProviderOverrider.getXattrProvider(syscallCache)`; `None` is the syscall cache.
    xattr_provider: Option<&'a dyn blaze_vfs::syscall_cache::XattrProvider>,
    known_modified_output_files: Option<&'a IndexSet<PathFragment>>,
    sorted_known_modified_output_files: Option<&'a [PathFragment]>,
    modified_outputs_receiver: &'a dyn ModifiedOutputsReceiver,
}

/// The `outputStatJob`s of the action values, as a pool of at most `num_threads` threads that
/// check one action value at a time.
// Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:444 FilesystemValueChecker.outputStatJob
fn output_stat_job(
    dirty_keys: &Mutex<HashSet<SkyKey>>,
    action_keys: &[(&SkyKey, Option<&SkyValue>)],
    num_threads: usize,
    context: &OutputStatContext<'_>,
) {
    let next = AtomicUsize::new(0);
    let threads = num_threads.max(1).min(action_keys.len().max(1));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some((key, value)) = action_keys.get(i) else {
                        break;
                    };
                    let dirty = match value.and_then(|v| v.downcast_ref::<ActionExecutionValue>()) {
                        None => true,
                        Some(value) => {
                            action_value_is_dirty_with_direct_system_calls(value, context)
                        }
                    };
                    if dirty {
                        dirty_keys.lock().unwrap().insert((*key).clone());
                    }
                }
            });
        }
    });
}

/// `batchStatJob`: one `BatchStat` of the output files of the shard's action values (and of
/// their tree artifacts' children and archived representations); a failed `BatchStat` falls back
/// to the shard's `outputStatJob`. The tree artifacts' directories are listed directly.
///
/// PORT: java-hash-order. Java collects the files in a `HashMap` (the request lists them in its
/// iteration order); here they are in the order of the shard's values and of their outputs.
// Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:313 FilesystemValueChecker.batchStatJob
fn batch_stat_job(
    dirty_keys: &Mutex<HashSet<SkyKey>>,
    shard: &[(&SkyKey, Option<&SkyValue>)],
    batch_statter: &dyn blaze_exec::exec::module_output_service::ModuleOutputService,
    context: &OutputStatContext<'_>,
) {
    // fileToKeyAndValue: each file with its key and the value it last had (Java reads it back
    // with actionValue.getExistingFileArtifactValue(artifact)).
    // (key, action value, the file's value in it): Java's `Map.Entry<SkyKey,
    // ActionExecutionValue>` and the `lastKnownData` it reads from the value.
    #[allow(clippy::type_complexity)]
    let mut file_to_key_and_value: indexmap::IndexMap<
        Artifact,
        (&SkyKey, &ActionExecutionValue, FileArtifactValue),
    > = indexmap::IndexMap::new();
    let mut tree_artifacts_to_key_and_value: indexmap::IndexMap<
        Artifact,
        (&SkyKey, &ActionExecutionValue),
    > = indexmap::IndexMap::new();
    let known = context.known_modified_output_files;
    for (key, value) in shard {
        let Some(action_value) = value.and_then(|v| v.downcast_ref::<ActionExecutionValue>())
        else {
            dirty_keys.lock().unwrap().insert((*key).clone());
            continue;
        };
        for (artifact, value) in action_value.get_all_file_values() {
            if !artifact.is_runfiles_tree() && should_check_file(known, artifact) {
                file_to_key_and_value.insert(artifact.clone(), (*key, action_value, value.clone()));
            }
        }
        for (tree_artifact, tree) in action_value.get_all_tree_artifact_values() {
            for (child, child_value) in &tree.child_values {
                // A tree's children are TreeFileArtifacts (blaze_actions artifacts).
                let child = as_blaze_artifact(child).expect("TreeFileArtifact");
                if should_check_file(known, child) {
                    file_to_key_and_value
                        .insert(child.clone(), (*key, action_value, child_value.clone()));
                }
            }
            if let Some((archived, archived_value)) = &tree.archived_representation {
                let archived = as_blaze_artifact(archived).expect("ArchivedTreeArtifact");
                if should_check_file(known, archived) {
                    file_to_key_and_value.insert(
                        archived.clone(),
                        (*key, action_value, archived_value.clone()),
                    );
                }
            }
            if should_check_tree_artifact(context.sorted_known_modified_output_files, tree_artifact)
            {
                tree_artifacts_to_key_and_value.insert(tree_artifact.clone(), (*key, action_value));
            }
        }
    }

    let artifacts: Vec<&Artifact> = file_to_key_and_value.keys().collect();
    let paths: Vec<PathFragment> = artifacts
        .iter()
        .map(|a| a.get_exec_path().clone())
        .collect();
    let stats = match batch_statter.batch_stat(&paths) {
        Ok(stats) => stats,
        Err(e) => {
            // The batch statter's failures are IOExceptions (the gRPC failures of the output
            // service wrapped in `new IOException(e)`), whose message is the error's.
            blaze_util::server_logger::warning(
                "com.google.devtools.build.lib.skyframe.FilesystemValueChecker",
                "lambda$batchStatJob$0",
                "Unable to process batch stat, falling back to individual stats",
                Some(&format!("java.io.IOException: {e}")),
            );
            output_stat_job(dirty_keys, shard, 1, context);
            return;
        }
    };

    blaze_util::check_state!(
        artifacts.len() == stats.len(),
        "artifacts.size() == {} stats.size() == {}",
        artifacts.len(),
        stats.len()
    );
    for (i, artifact) in artifacts.iter().enumerate() {
        let stat = stats[i].as_ref();
        let (key, action_value, last_known_data) = &file_to_key_and_value[*artifact];
        match crate::skyframe_action_executor::file_artifact_value_from_output_service_stat(
            artifact,
            stat,
            context.xattr_provider,
            context.tsgm,
        ) {
            Ok(new_data) => {
                if new_data.could_be_modified_since(last_known_data) {
                    // stat.getLastChangeTime(): the output service's FileStatusWithDigest records
                    // throw UnsupportedOperationException, which falls back to -1.
                    let maybe_modified_time = -1;
                    context
                        .modified_outputs_receiver
                        .report_modified_output_file(maybe_modified_time, artifact);
                    dirty_keys.lock().unwrap().insert((*key).clone());
                }
            }
            Err(e) => {
                blaze_util::server_logger::warning(
                    "com.google.devtools.build.lib.skyframe.FilesystemValueChecker",
                    "lambda$batchStatJob$0",
                    &error_for_message(artifact, stat, key, action_value, last_known_data),
                    Some(&blaze_vfs::java_exception_class::vfs_exception_to_string(
                        &e,
                    )),
                );
                // This is an unexpected failure getting a digest or symlink target.
                context
                    .modified_outputs_receiver
                    .report_modified_output_file(-1, artifact);
                dirty_keys.lock().unwrap().insert((*key).clone());
            }
        }
    }

    // Unfortunately, there exists no facility to batch list directories.
    // We must use direct filesystem calls.
    for (artifact, (key, action_value)) in &tree_artifacts_to_key_and_value {
        let tree = action_value
            .get_tree_artifact_value(artifact)
            .expect("the tree artifact's value");
        if tree_artifact_is_dirty(artifact, tree) {
            // Count the changed directory as one "file".
            context
                .modified_outputs_receiver
                .report_modified_output_file(get_best_effort_modified_time(artifact), artifact);
            dirty_keys.lock().unwrap().insert((*key).clone());
        }
    }
}

/// `"Error for %s (%s %s %s)"` of `batchStatJob`: the artifact, the stat (the output service's
/// record, `null` for a missing path), the `Map.Entry<SkyKey, ActionExecutionValue>` (`key=value`)
/// and the last known `FileArtifactValue`, each by its `toString()`.
// The log call at :412.
// Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:313 FilesystemValueChecker.batchStatJob
fn error_for_message(
    artifact: &Artifact,
    stat: Option<&blaze_exec::exec::module_output_service::OutputServiceFileStatus>,
    key: &SkyKey,
    action_value: &ActionExecutionValue,
    last_known_data: &FileArtifactValue,
) -> String {
    format!(
        "Error for {artifact} ({} {key:?}={} {})",
        stat.map_or_else(|| "null".to_owned(), |s| s.java_to_string()),
        crate::debug_print::action_execution_value_to_string(action_value),
        blaze_exec::actions::cache::metadata_digest_utils::file_artifact_value_to_string(
            last_known_data
        ),
    )
}

/// The exec paths of the files present now under a tree artifact's directory, against the local
/// children of its value.
// Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:478 FilesystemValueChecker.treeArtifactIsDirty
fn tree_artifact_is_dirty(artifact: &Artifact, value: &TreeArtifactValue) -> bool {
    let path = artifact.get_path();
    if path.is_symbolic_link() {
        return true; // TreeArtifacts may not be symbolic links.
    }

    // This could be improved by short-circuiting as soon as we see a child that is not present
    // in the TreeArtifactValue, but it doesn't seem to be a major source of overhead.
    let mut current_local_children: HashSet<PathFragment> = HashSet::new();
    if TreeArtifactValue::visit_tree(&path, &mut |child, type_, _traversed_symlink| {
        if type_ != DirentType::Directory {
            current_local_children.insert(child.clone());
        }
        Ok(())
    })
    .is_err()
    {
        return true;
    }

    if current_local_children.is_empty() && value.is_entirely_remote() {
        return false;
    }

    let tree_exec_path = artifact.get_exec_path();
    let last_known_local_children: HashSet<PathFragment> = value
        .child_values
        .iter()
        .filter(|(_, metadata)| {
            // For remote metadata, a non-null contents proxy indicates that the file has been
            // materialized in the local filesystem.
            !metadata.is_remote() || metadata.get_contents_proxy().is_some()
        })
        .map(|(child, _)| child.get_exec_path().relative_to(tree_exec_path))
        .collect();

    current_local_children != last_known_local_children
}

// Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:520 FilesystemValueChecker.artifactIsDirtyWithDirectSystemCalls
fn artifact_is_dirty_with_direct_system_calls(
    context: &OutputStatContext<'_>,
    file: &Artifact,
    last_known_data: &FileArtifactValue,
) -> bool {
    let output_checker = context.output_checker;
    let modified_outputs_receiver = context.modified_outputs_receiver;
    if file.is_runfiles_tree() || !should_check_file(context.known_modified_output_files, file) {
        return false;
    }
    match crate::skyframe_action_executor::file_artifact_value_for_output_check(
        file,
        context.xattr_provider,
        context.tsgm,
    ) {
        Ok(file_metadata) => {
            // Remote metadata may record that the file has been materialized in the local
            // filesystem as a requested top-level output without its generating action having
            // been reexecuted (e.g. by the completion function after an action cache hit). If the
            // file is missing now, the action has to be invalidated so that its reevaluation can
            // restore the file in case the current invocation wants it locally.
            let deleted_after_materialization = file_metadata.get_type()
                == blaze_exec::actions::file_artifact_value::FileStateType::Nonexistent
                && last_known_data.is_remote()
                && last_known_data.was_materialized_as_toplevel_output();
            let is_trusted_remote_value = !deleted_after_materialization
                && file_metadata.get_type()
                    == blaze_exec::actions::file_artifact_value::FileStateType::Nonexistent
                && last_known_data.is_remote()
                && output_checker.should_trust_metadata(
                    &*blaze_exec::actions::action_adapters::artifact_input(file).0,
                    last_known_data,
                );
            if !is_trusted_remote_value && file_metadata.could_be_modified_since(last_known_data) {
                if deleted_after_materialization {
                    // Clear the record so that a reevaluation that chooses not to rematerialize
                    // the file doesn't invalidate the action again on every subsequent
                    // invocation.
                    last_known_data.set_materialized_as_toplevel_output(false);
                }
                let maybe_modified_time = if file_metadata.get_type()
                    != blaze_exec::actions::file_artifact_value::FileStateType::Nonexistent
                {
                    // file.getPath().getLastModifiedTime(Symlinks.FOLLOW); its IOException is
                    // caught below in Java (the catch reports -1 and dirty).
                    match file
                        .get_path()
                        .get_last_modified_time_with(Symlinks::Follow)
                    {
                        Ok(t) => t,
                        Err(_) => {
                            modified_outputs_receiver.report_modified_output_file(-1, file);
                            return true;
                        }
                    }
                } else {
                    -1
                };
                modified_outputs_receiver.report_modified_output_file(maybe_modified_time, file);
                return true;
            }
            false
        }
        Err(_) => {
            // This is an unexpected failure getting a digest or symlink target.
            modified_outputs_receiver.report_modified_output_file(-1, file);
            true
        }
    }
}

// Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:569 FilesystemValueChecker.actionValueIsDirtyWithDirectSystemCalls
fn action_value_is_dirty_with_direct_system_calls(
    action_value: &ActionExecutionValue,
    context: &OutputStatContext<'_>,
) -> bool {
    let sorted_known_modified_output_files = context.sorted_known_modified_output_files;
    let modified_outputs_receiver = context.modified_outputs_receiver;
    let mut is_dirty = false;
    for (artifact, value) in action_value.get_all_file_values() {
        if artifact_is_dirty_with_direct_system_calls(context, artifact, value) {
            is_dirty = true;
        }
    }

    for (tree_artifact, tree) in action_value.get_all_tree_artifact_values() {
        for (child, child_value) in &tree.child_values {
            // A tree's children are TreeFileArtifacts (blaze_actions artifacts).
            let child = as_blaze_artifact(child).expect("TreeFileArtifact");
            if artifact_is_dirty_with_direct_system_calls(context, child, child_value) {
                is_dirty = true;
            }
        }
        is_dirty = is_dirty
            || tree
                .archived_representation
                .as_ref()
                .is_some_and(|(archived, archived_value)| {
                    artifact_is_dirty_with_direct_system_calls(
                        context,
                        as_blaze_artifact(archived).expect("ArchivedTreeArtifact"),
                        archived_value,
                    )
                });

        if should_check_tree_artifact(sorted_known_modified_output_files, tree_artifact)
            && tree_artifact_is_dirty(tree_artifact, tree)
        {
            // Count the changed directory as one "file".
            modified_outputs_receiver.report_modified_output_file(
                get_best_effort_modified_time(tree_artifact),
                tree_artifact,
            );
            is_dirty = true;
        }
    }

    is_dirty
}

/// `logger.atWarning().atMostEvery(1, MINUTES).withCause(e)` of `getBestEffortModifiedTime`.
static BEST_EFFORT_MODIFIED_TIME_RATE_LIMIT: blaze_util::rate_limit::RateLimitPeriod =
    blaze_util::rate_limit::RateLimitPeriod::new(1, blaze_util::rate_limit::TimeUnit::MINUTES);

// Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:622 FilesystemValueChecker.getBestEffortModifiedTime
fn get_best_effort_modified_time(artifact: &Artifact) -> i64 {
    let path = artifact.get_path();
    if !path.exists() {
        return -1;
    }
    match path.get_last_modified_time() {
        Ok(time) => time,
        Err(e) => {
            // Flogger's `atWarning()` does nothing for a level the logger does not log, so the
            // rate limit counts only records that would be written.
            const CLASS: &str = "com.google.devtools.build.lib.skyframe.FilesystemValueChecker";
            if blaze_util::server_logger::is_loggable(
                blaze_util::server_logger::Level::Warning,
                CLASS,
            ) && let Some(skipped) =
                BEST_EFFORT_MODIFIED_TIME_RATE_LIMIT.check(std::time::Instant::now())
            {
                // Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:626 FilesystemValueChecker.getBestEffortModifiedTime
                blaze_util::server_logger::warning(
                    CLASS,
                    "getBestEffortModifiedTime",
                    &format!(
                        "Failed to get modified time for output at: {}{}",
                        path.get_path_string(),
                        BEST_EFFORT_MODIFIED_TIME_RATE_LIMIT.log_context(skipped)
                    ),
                    Some(&blaze_vfs::java_exception_class::vfs_exception_to_string(
                        &e,
                    )),
                );
            }
            -1
        }
    }
}

// Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:632 FilesystemValueChecker.shouldCheckFile
fn should_check_file(
    known_modified_output_files: Option<&IndexSet<PathFragment>>,
    artifact: &Artifact,
) -> bool {
    known_modified_output_files.is_none_or(|known| known.contains(artifact.get_exec_path()))
}

// Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:638 FilesystemValueChecker.shouldCheckTreeArtifact
fn should_check_tree_artifact(
    known_modified_output_files: Option<&[PathFragment]>,
    tree_artifact: &Artifact,
) -> bool {
    // If null, everything needs to be checked.
    let Some(known_modified_output_files) = known_modified_output_files else {
        return true;
    };

    // Here we do the following to see whether a TreeArtifact is modified:
    // 1. Sort the set of modified file paths in lexicographical order using TreeSet.
    // 2. Get the first modified output file path that is greater than or equal to the exec path
    //    of the TreeArtifact to check.
    // 3. Check whether the returned file path contains the exec path of the TreeArtifact as a
    //    prefix path.
    let artifact_exec_path = tree_artifact.get_exec_path();
    let i = known_modified_output_files.partition_point(|p| p < artifact_exec_path);
    known_modified_output_files
        .get(i)
        .is_some_and(|head_path| head_path.starts_with(artifact_exec_path))
}

#[cfg(test)]
mod tests {
    //! The `getDirtyActionValues` tests of
    //! src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java (the
    //! output part of `FilesystemValueChecker`; the key part's tests are in blaze_sky_loading).
    //! Java injects the values into an evaluator and reads `evaluator.getValues()`; here the map
    //! is built directly (the evaluation has no function to run).
    //!
    //! Not ported yet: the archived tree artifact tests (`*ArchivedFile*`, `*WithArchivedFile*`)
    //! and the remote metadata tests other than the materialization one.

    use std::any::Any;
    use std::fmt;
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::sync::Arc;

    /// The map `evaluator.getValues()` gives for the injected values (every key has a value).
    fn with_values(values: &HashMap<SkyKey, SkyValue>) -> HashMap<SkyKey, Option<SkyValue>> {
        values
            .iter()
            .map(|(k, v)| (k.clone(), Some(v.clone())))
            .collect()
    }

    use blaze_actions::actions::action_lookup::ActionLookupKey;
    use blaze_actions::{ActionLookupData, ActionLookupKeyRef, ArtifactRoot, RootType};
    use blaze_cmdline::Label;
    use blaze_exec::actions::ActionInputRef;
    use blaze_exec::actions::action_cache_checker::{TrustAll, TrustLocalOnly};
    use blaze_exec::actions::file_artifact_value::FileContentsProxy;
    use blaze_util::profiler::Clock;
    use blaze_vfs::{DigestHashFunction, FileSystemExt, Path, UnixFileSystem};
    use indexmap::IndexMap;

    use super::*;

    const FSVC_THREADS_FOR_TEST: usize = 200;

    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    struct Key(String);

    impl fmt::Display for Key {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "ConfiguredTargetKey{{label={}}}", self.0)
        }
    }

    impl ActionLookupKey for Key {
        fn get_label(&self) -> Option<Label> {
            Some(Label::parse_canonical(&self.0).unwrap())
        }
        fn get_configuration_checksum(&self) -> Option<String> {
            None
        }
        fn function_name(&self) -> &'static str {
            "CONFIGURED_TARGET"
        }
        fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
            other.as_any().downcast_ref::<Key>() == Some(self)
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

    /// `BlazeClock.instance()`.
    struct SystemClock;

    impl Clock for SystemClock {
        fn current_time_millis(&self) -> i64 {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64
        }
        fn nano_time(&self) -> i64 {
            self.current_time_millis() * 1_000_000
        }
    }

    struct NoReceiver;

    impl ModifiedOutputsReceiver for NoReceiver {
        fn report_modified_output_file(&self, _: i64, _: &Artifact) {}
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        root: Path,
        action_lookup_key: ActionLookupKeyRef,
    }

    impl Fixture {
        /// PORT: Java's `MockFileSystem` is an `InMemoryFileSystem`, whose files have no fast
        /// digest (`InMemoryFileInfo.getFastDigest` returns null), so its dirty check of a local
        /// file compares contents proxies; a rewrite of a file of the same size is seen because
        /// `writeFile` advances the file system's `ManualClock` by one millisecond. On the Unix file
        /// system of a temporary directory two writes within one millisecond keep the proxy, so
        /// this fixture gives the files a fast digest (the file's digest, a hook of
        /// `blaze_vfs::testing`) instead, which tells the same changes apart for last-known local
        /// values. A remote last-known value differs: with a local digest an identical file is
        /// unchanged, while Java (no digest) compares the proxies. The remote metadata tests
        /// therefore use [`Fixture::without_fast_digest`], Java's file system.
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:218 MockFileSystem
        fn new() -> Fixture {
            Fixture::create(true)
        }

        /// The fixture on a file system without fast digests (Java's `InMemoryFileSystem`).
        fn without_fast_digest() -> Fixture {
            Fixture::create(false)
        }

        fn create(fast_digest: bool) -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let unix = UnixFileSystem::create(DigestHashFunction::Sha256);
            let digests = unix.clone();
            let fs = blaze_vfs::testing::FaultInjectingFileSystem::new(
                unix,
                blaze_vfs::testing::Hooks {
                    get_fast_digest: fast_digest.then(|| {
                        Box::new(move |path: &str| {
                            Some(
                                digests
                                    .get_digest(&blaze_vfs::PathFragment::create(path))
                                    .map(Some),
                            )
                        }) as _
                    }),
                    ..Default::default()
                },
            ) as blaze_vfs::FileSystemRef;
            let root = fs.get_path(dir.path().to_str().unwrap());
            Fixture {
                _dir: dir,
                root,
                action_lookup_key: ActionLookupKeyRef(Arc::new(Key("//foo:foo".to_string()))),
            }
        }

        // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1275 FilesystemValueCheckerTest.createDerivedArtifact
        fn create_derived_artifact(&self, rel_path: &str) -> Artifact {
            let output_path = self.root.get_child("bin");
            let _ = output_path.create_directory();
            let root = ArtifactRoot::as_derived_root(&self.root, RootType::OUTPUT, &["bin"]);
            let exec_path = root.get_exec_path().get_relative_str(rel_path);
            Artifact::create_derived_artifact(root, exec_path, self.action_lookup_key.clone())
        }

        fn action_key(&self, index: i32) -> SkyKey {
            SkyKey::new(ActionExecutionKey(ActionLookupData::create(
                self.action_lookup_key.clone(),
                index,
            )))
        }
    }

    fn write(path: &Path, content: &str) {
        std::fs::write(path.get_path_string(), content).unwrap();
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1347 FilesystemValueCheckerTest.actionValue
    fn action_value(outputs: &[&Artifact]) -> SkyValue {
        let mut artifact_data = IndexMap::new();
        for output in outputs {
            // fileArtifactValueFromArtifact(output, stat, NO_CACHE, null), then
            // createFromInjectedDigest(noDigest, path.getDigest()).
            let no_digest = crate::skyframe_action_executor::file_artifact_value_for_output_check(
                output, None, None,
            )
            .unwrap();
            let path = output.get_path();
            let with_digest = FileArtifactValue::create_for_normal_file(
                Some(path.get_digest().unwrap()),
                no_digest.get_contents_proxy(),
                no_digest.get_size(),
            );
            artifact_data.insert((*output).clone(), with_digest);
        }
        Arc::new(ActionExecutionValue::create(
            artifact_data,
            IndexMap::new(),
            None,
        ))
    }

    fn dirty(
        values: &HashMap<SkyKey, SkyValue>,
        modified: &ModifiedFileSet,
        output_checker: &dyn OutputChecker,
        tsgm: Option<&TimestampGranularityMonitor>,
    ) -> Vec<SkyKey> {
        get_dirty_action_values(
            &with_values(values),
            // SyscallCache.NO_CACHE
            blaze_vfs::syscall_cache::no_cache(),
            modified,
            output_checker,
            &NoReceiver,
            tsgm,
            FSVC_THREADS_FOR_TEST,
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:734 FilesystemValueCheckerTest.checkDirtyActions
    fn check_dirty_actions() {
        let t = Fixture::new();
        let out1 = t.create_derived_artifact("fiz");
        let out2 = t.create_derived_artifact("pop");

        write(&out1.get_path(), "hello");
        write(&out2.get_path(), "fizzlepop");

        let tsgm = TimestampGranularityMonitor::new(Arc::new(SystemClock));
        let action_key1 = t.action_key(0);
        let action_key2 = t.action_key(1);

        let mut values = HashMap::new();
        pretend_build_two_artifacts(&mut values, &out1, &action_key1, &out2, &action_key2, &tsgm);

        // Change the file but not its size
        write(&out1.get_path(), "hallo");
        check_action_dirtied_by_file(&values, &out1, &action_key1, &tsgm);
        pretend_build_two_artifacts(&mut values, &out1, &action_key1, &out2, &action_key2, &tsgm);

        // Now try with a different size
        write(&out1.get_path(), "hallo2");
        check_action_dirtied_by_file(&values, &out1, &action_key1, &tsgm);
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:757 FilesystemValueCheckerTest.pretendBuildTwoArtifacts
    fn pretend_build_two_artifacts(
        values: &mut HashMap<SkyKey, SkyValue>,
        out1: &Artifact,
        action_key1: &SkyKey,
        out2: &Artifact,
        action_key2: &SkyKey,
        tsgm: &TimestampGranularityMonitor,
    ) {
        tsgm.set_command_start_time();
        values.insert(action_key1.clone(), action_value(&[out1]));
        values.insert(action_key2.clone(), action_value(&[out2]));
        assert!(
            dirty(
                values,
                &ModifiedFileSet::EVERYTHING_MODIFIED,
                &TrustLocalOnly,
                None
            )
            .is_empty()
        );
        tsgm.wait_for_timestamp_granularity();
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:807 FilesystemValueCheckerTest.checkActionDirtiedByFile
    fn check_action_dirtied_by_file(
        values: &HashMap<SkyKey, SkyValue>,
        file: &Artifact,
        action_key: &SkyKey,
        tsgm: &TimestampGranularityMonitor,
    ) {
        let tsgm = Some(tsgm);
        assert_eq!(
            dirty(
                values,
                &ModifiedFileSet::EVERYTHING_MODIFIED,
                &TrustLocalOnly,
                tsgm
            ),
            vec![action_key.clone()]
        );
        assert_eq!(
            dirty(
                values,
                &ModifiedFileSet::EVERYTHING_DELETED,
                &TrustLocalOnly,
                tsgm
            ),
            vec![action_key.clone()]
        );
        let single = ModifiedFileSet::builder()
            .modify(file.get_exec_path().clone())
            .build();
        assert_eq!(
            dirty(values, &single, &TrustLocalOnly, tsgm),
            vec![action_key.clone()]
        );
        let parent = ModifiedFileSet::builder()
            .modify(file.get_exec_path().get_parent_directory().unwrap())
            .build();
        assert!(dirty(values, &parent, &TrustLocalOnly, tsgm).is_empty());
        assert!(
            dirty(
                values,
                &ModifiedFileSet::nothing_modified(),
                &TrustLocalOnly,
                tsgm
            )
            .is_empty()
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1287 FilesystemValueCheckerTest.testDirtyActions
    #[test]
    fn test_dirty_actions() {
        check_dirty_actions();
    }

    /// Blaze-only test (review F1.1, docs/reviews/2026-12-04-ports-55.md): an action key without
    /// a value (Java's `getValues()` maps it to null, e.g. after the action failed) is dirty, by
    /// `outputStatJob`'s `value == null` and by `batchStatJob`'s `actionValue == null`; the
    /// latter still calls `batchStat` with its shard's (empty) list of files
    /// (FilesystemValueChecker.java:325-363).
    #[test]
    fn action_key_without_a_value_is_dirty() {
        use blaze_exec::exec::module_output_service::{
            ModuleOutputService, OutputServiceFileStatus,
        };
        use std::sync::Mutex;

        struct RecordingService(Mutex<Vec<Vec<PathFragment>>>);
        impl blaze_exec::exec::symlink_tree_strategy::OutputService for RecordingService {
            fn can_create_symlink_tree(&self) -> bool {
                unreachable!("only batch_stat is called by getDirtyActionValues")
            }
            fn create_symlink_tree(
                &self,
                _symlinks: &std::collections::BTreeMap<PathFragment, Option<PathFragment>>,
                _symlink_tree_root: &PathFragment,
            ) -> Result<(), blaze_exec::actions::ExecException> {
                unreachable!("only batch_stat is called by getDirtyActionValues")
            }
        }
        impl ModuleOutputService for RecordingService {
            fn get_file_system_name(&self, _output_base_file_system_name: &str) -> String {
                unreachable!("only batch_stat is called by getDirtyActionValues")
            }
            fn start_build(
                &self,
                _build_id: &str,
                _workspace_name: &str,
                _finalize_actions: bool,
            ) -> Result<
                ModifiedFileSet,
                blaze_exec::exec::module_output_service::AbruptExitOrInterrupted,
            > {
                unreachable!("only batch_stat is called by getDirtyActionValues")
            }
            fn finalize_build(
                &self,
                _build_successful: bool,
            ) -> Result<(), blaze_exec::exec::module_output_service::AbruptExitOrInterrupted>
            {
                unreachable!("only batch_stat is called by getDirtyActionValues")
            }
            fn clean(&self) -> Result<(), blaze_exec::actions::ExecException> {
                unreachable!("only batch_stat is called by getDirtyActionValues")
            }
            fn batch_stat(
                &self,
                exec_paths: &[PathFragment],
            ) -> std::io::Result<Vec<Option<OutputServiceFileStatus>>> {
                self.0.lock().unwrap().push(exec_paths.to_vec());
                Ok(vec![None; exec_paths.len()])
            }
        }

        let t = Fixture::new();
        let key = t.action_key(0);
        let values: HashMap<SkyKey, Option<SkyValue>> = [(key.clone(), None)].into();
        assert_eq!(
            get_dirty_action_values(
                &values,
                blaze_vfs::syscall_cache::no_cache(),
                &ModifiedFileSet::EVERYTHING_MODIFIED,
                &TrustLocalOnly,
                &NoReceiver,
                None,
                FSVC_THREADS_FOR_TEST,
            ),
            vec![key.clone()]
        );
        let service = Arc::new(RecordingService(Mutex::new(Vec::new())));
        let module_service: Arc<dyn blaze_exec::exec::module_output_service::ModuleOutputService> =
            service.clone();
        assert_eq!(
            get_dirty_action_values_with_output_service(
                &values,
                Some(&module_service),
                blaze_vfs::syscall_cache::no_cache(),
                &ModifiedFileSet::EVERYTHING_MODIFIED,
                &TrustLocalOnly,
                &NoReceiver,
                None,
                FSVC_THREADS_FOR_TEST,
            ),
            vec![key]
        );
        assert_eq!(*service.0.lock().unwrap(), vec![Vec::<PathFragment>::new()]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1294 FilesystemValueCheckerTest.testDirtyActionsBatchStat
    #[test]
    #[ignore = "not applicable (root, 2026-12-04, java-ignored): @Ignore(\"b/154337187\") in Java"]
    fn test_dirty_actions_batch_stat() {}

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1314 FilesystemValueCheckerTest.testDirtyActionsBatchStatWithDigest
    #[test]
    #[ignore = "not applicable (root, 2026-12-04, java-ignored): @Ignore(\"b/154337187\") in Java"]
    fn test_dirty_actions_batch_stat_with_digest() {}

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1333 FilesystemValueCheckerTest.testDirtyActionsBatchStatFallback
    #[test]
    #[ignore = "not applicable (root, 2026-12-04, java-ignored): @Ignore(\"b/154337187\") in Java"]
    fn test_dirty_actions_batch_stat_fallback() {}

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1525 FilesystemValueCheckerTest.testRemoteArtifactMaterializedAsToplevelOutputThenDeleted
    #[test]
    fn test_remote_artifact_materialized_as_toplevel_output_then_deleted() {
        // Test that a remote artifact recorded as materialized in the local filesystem as a
        // top-level output invalidates the generating action when the local file is deleted, even
        // if remote metadata is otherwise trusted - but only once: the record is cleared so that a
        // reevaluation that doesn't rematerialize the file isn't invalidated again.
        let t = Fixture::new();
        let action_key = t.action_key(0);

        let out = t.create_derived_artifact("foo");
        // createRemoteMetadata("foo-content")
        let data = b"foo-content";
        let out_metadata = FileArtifactValue::create_for_remote_file_with_materialization_data(
            sha2_digest(data),
            data.len() as i64,
            -1,
            None,
            false,
        );
        let mut artifact_data = IndexMap::new();
        artifact_data.insert(out.clone(), out_metadata.clone());
        let mut values: HashMap<SkyKey, SkyValue> = HashMap::new();
        values.insert(
            action_key.clone(),
            Arc::new(ActionExecutionValue::create(
                artifact_data,
                IndexMap::new(),
                None,
            )),
        );

        // Materialize the file without reexecuting the action, then delete it.
        write(&out.get_path(), "foo-content");
        out_metadata.set_contents_proxy(FileContentsProxy::create(&out.get_path().stat().unwrap()));
        out_metadata.set_materialized_as_toplevel_output(true);
        out.get_path().delete().unwrap();

        assert_eq!(
            dirty(
                &values,
                &ModifiedFileSet::EVERYTHING_MODIFIED,
                &TrustAll,
                None
            ),
            vec![action_key]
        );

        // The materialization record has been cleared, so the still-missing file is trusted
        // again.
        assert!(
            dirty(
                &values,
                &ModifiedFileSet::EVERYTHING_MODIFIED,
                &TrustAll,
                None
            )
            .is_empty()
        );
    }

    /// `createRemoteMetadata(contents, expirationTime)`: the file system's digest (SHA-256).
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1383 FilesystemValueCheckerTest.createRemoteMetadata
    fn remote_metadata(contents: &str, expiration_time_millis: Option<i64>) -> FileArtifactValue {
        let data = contents.as_bytes();
        FileArtifactValue::create_for_remote_file_with_materialization_data(
            sha2_digest(data),
            data.len() as i64,
            -1,
            expiration_time_millis,
            /* in_memory_output= */ false,
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1374 FilesystemValueCheckerTest.actionValueWithMetadata
    fn value_with_metadata(output: &Artifact, value: &FileArtifactValue) -> SkyValue {
        let mut artifact_data = IndexMap::new();
        artifact_data.insert(output.clone(), value.clone());
        Arc::new(ActionExecutionValue::create(
            artifact_data,
            IndexMap::new(),
            None,
        ))
    }

    /// `TreeArtifactValue.newBuilder(tree).putChild(...)...build()` as `actionValueWithTreeArtifact`.
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1368 FilesystemValueCheckerTest.actionValueWithTreeArtifact
    fn value_with_tree(
        tree: &Artifact,
        children: &[(&str, &FileArtifactValue)],
        archived: Option<(&Artifact, FileArtifactValue)>,
    ) -> SkyValue {
        let children = children
            .iter()
            .map(|(name, value)| {
                (
                    blaze_exec::actions::action_adapters::artifact_input(
                        &Artifact::create_tree_output_str(tree, name),
                    ),
                    (*value).clone(),
                )
            })
            .collect();
        let archived = archived.map(|(artifact, value)| {
            (
                blaze_exec::actions::action_adapters::artifact_input(artifact),
                value,
            )
        });
        let mut tree_artifact_data = IndexMap::new();
        tree_artifact_data.insert(
            tree.clone(),
            Arc::new(TreeArtifactValue::build(children, archived, None)),
        );
        Arc::new(ActionExecutionValue::create(
            IndexMap::new(),
            tree_artifact_data,
            None,
        ))
    }

    /// `CHECK_TTL`: trusts metadata without an expiration time or one after now.
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:118 FilesystemValueCheckerTest.CHECK_TTL
    struct CheckTtl;

    impl OutputChecker for CheckTtl {
        fn should_trust_metadata(
            &self,
            _file: &dyn blaze_exec::actions::ActionInput,
            metadata: &FileArtifactValue,
        ) -> bool {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;
            metadata
                .get_expiration_time()
                .is_none_or(|expiration| expiration > now)
        }
    }

    fn everything(values: &HashMap<SkyKey, SkyValue>, checker: &dyn OutputChecker) -> Vec<SkyKey> {
        let mut keys = dirty(values, &ModifiedFileSet::EVERYTHING_MODIFIED, checker, None);
        keys.sort_by_key(|k| format!("{k:?}"));
        keys
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1392 FilesystemValueCheckerTest.testRemoteAndLocalArtifacts
    #[test]
    fn test_remote_and_local_artifacts() {
        for set_contents_proxy in [false, true] {
            let t = Fixture::without_fast_digest();
            let (action_key1, action_key2) = (t.action_key(0), t.action_key(1));
            let out1 = t.create_derived_artifact("foo");
            let out2 = t.create_derived_artifact("bar");
            let out1_metadata = remote_metadata("foo-content", None);
            let values: HashMap<SkyKey, SkyValue> = [
                (
                    action_key1.clone(),
                    value_with_metadata(&out1, &out1_metadata),
                ),
                (
                    action_key2,
                    value_with_metadata(&out2, &remote_metadata("bar-content", None)),
                ),
            ]
            .into();
            assert!(everything(&values, &TrustAll).is_empty());

            if set_contents_proxy {
                write(&out1.get_path(), "foo-content");
                out1_metadata.set_contents_proxy(FileContentsProxy::create(
                    &out1.get_path().stat().unwrap(),
                ));
            }

            // Create the "out1" artifact on the filesystem and test that it invalidates the
            // generating action's SkyKey.
            write(&out1.get_path(), "new-foo-content");
            assert_eq!(
                everything(&values, &TrustAll),
                vec![action_key1],
                "{set_contents_proxy}"
            );
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1458 FilesystemValueCheckerTest.testRemoteAndLocalArtifacts_identicalContent
    #[test]
    fn test_remote_and_local_artifacts_identical_content() {
        for set_contents_proxy in [false, true] {
            let t = Fixture::without_fast_digest();
            let (action_key1, action_key2) = (t.action_key(0), t.action_key(1));
            let out1 = t.create_derived_artifact("foo");
            let out2 = t.create_derived_artifact("bar");
            let out1_metadata = remote_metadata("foo-content", None);
            let values: HashMap<SkyKey, SkyValue> = [
                (
                    action_key1.clone(),
                    value_with_metadata(&out1, &out1_metadata),
                ),
                (
                    action_key2,
                    value_with_metadata(&out2, &remote_metadata("bar-content", None)),
                ),
            ]
            .into();
            assert!(everything(&values, &TrustAll).is_empty());

            // Create identical "out1" artifact on the filesystem and test that it doesn't
            // invalidate the generating action's SkyKey if contents proxy is set.
            write(&out1.get_path(), "foo-content");
            if set_contents_proxy {
                out1_metadata.set_contents_proxy(FileContentsProxy::create(
                    &out1.get_path().stat().unwrap(),
                ));
            }
            let dirty_action_keys = everything(&values, &TrustAll);
            if set_contents_proxy {
                assert!(dirty_action_keys.is_empty());
            } else {
                assert_eq!(dirty_action_keys, vec![action_key1]);
            }
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1582 FilesystemValueCheckerTest.testRemoteArtifactsExpired
    #[test]
    fn test_remote_artifacts_expired() {
        // Test that if injected remote artifacts expired, they are considered as dirty.
        let t = Fixture::without_fast_digest();
        let (action_key1, action_key2) = (t.action_key(0), t.action_key(1));
        let out1 = t.create_derived_artifact("foo");
        let out2 = t.create_derived_artifact("bar");
        let values: HashMap<SkyKey, SkyValue> = [
            (
                action_key1,
                value_with_metadata(&out1, &remote_metadata("foo-content", None)),
            ),
            (
                action_key2.clone(),
                // Instant.ofEpochMilli(1)
                value_with_metadata(&out2, &remote_metadata("bar-content", Some(1))),
            ),
        ]
        .into();
        assert_eq!(everything(&values, &CheckTtl), vec![action_key2]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1625 FilesystemValueCheckerTest.testRemoteAndLocalTreeArtifacts
    #[test]
    fn test_remote_and_local_tree_artifacts() {
        // Test that change to local tree files invalidates generating action.
        let t = Fixture::without_fast_digest();
        let action_key = t.action_key(0);
        let tree = t.create_tree_artifact("dir");
        tree.get_path().create_directory_and_parents().unwrap();
        let values: HashMap<SkyKey, SkyValue> = [(
            action_key.clone(),
            value_with_tree(
                &tree,
                &[
                    ("foo", &remote_metadata("foo-content", None)),
                    ("bar", &remote_metadata("bar-content", None)),
                ],
                None,
            ),
        )]
        .into();
        assert!(everything(&values, &TrustAll).is_empty());
        // Create dir/foo on the local disk and test that it invalidates the associated sky key.
        let foo = Artifact::create_tree_output_str(&tree, "foo");
        write(&foo.get_path(), "new-foo-content");
        assert_eq!(everything(&values, &TrustLocalOnly), vec![action_key]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1684 FilesystemValueCheckerTest.testRemoteAndLocalTreeArtifacts_partiallyDownloaded
    #[test]
    fn test_remote_and_local_tree_artifacts_partially_downloaded() {
        for set_contents_proxy in [false, true] {
            let t = Fixture::without_fast_digest();
            let action_key = t.action_key(0);
            let tree = t.create_tree_artifact("dir");
            tree.get_path().create_directory_and_parents().unwrap();
            let foo_metadata = remote_metadata("foo-content", None);
            let values: HashMap<SkyKey, SkyValue> = [(
                action_key.clone(),
                value_with_tree(
                    &tree,
                    &[
                        ("foo", &foo_metadata),
                        ("bar", &remote_metadata("bar-content", None)),
                    ],
                    None,
                ),
            )]
            .into();
            assert!(everything(&values, &TrustAll).is_empty());
            // Create identical dir/foo on the local disk and test that it doesn't invalidate the
            // associated sky key.
            let foo = Artifact::create_tree_output_str(&tree, "foo");
            write(&foo.get_path(), "foo-content");
            if set_contents_proxy {
                foo_metadata
                    .set_contents_proxy(FileContentsProxy::create(&foo.get_path().stat().unwrap()));
            }
            let dirty_action_keys = everything(&values, &TrustAll);
            if set_contents_proxy {
                assert!(dirty_action_keys.is_empty());
            } else {
                assert_eq!(dirty_action_keys, vec![action_key]);
            }
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1752 FilesystemValueCheckerTest.testRemoteAndLocalTreeArtifacts_identicalContent
    #[test]
    fn test_remote_and_local_tree_artifacts_identical_content() {
        for set_contents_proxy in [false, true] {
            let t = Fixture::without_fast_digest();
            let action_key = t.action_key(0);
            let tree = t.create_tree_artifact("dir");
            tree.get_path().create_directory_and_parents().unwrap();
            let foo_metadata = remote_metadata("foo-content", None);
            let bar_metadata = remote_metadata("bar-content", None);
            let values: HashMap<SkyKey, SkyValue> = [(
                action_key.clone(),
                value_with_tree(
                    &tree,
                    &[("foo", &foo_metadata), ("bar", &bar_metadata)],
                    None,
                ),
            )]
            .into();
            assert!(everything(&values, &TrustAll).is_empty());
            // Create identical dir/foo and dir/bar on the local disk and test that it doesn't
            // invalidate the associated sky key.
            let foo = Artifact::create_tree_output_str(&tree, "foo");
            write(&foo.get_path(), "foo-content");
            let bar = Artifact::create_tree_output_str(&tree, "bar");
            write(&bar.get_path(), "bar-content");
            if set_contents_proxy {
                foo_metadata
                    .set_contents_proxy(FileContentsProxy::create(&foo.get_path().stat().unwrap()));
                bar_metadata
                    .set_contents_proxy(FileContentsProxy::create(&bar.get_path().stat().unwrap()));
            }
            let dirty_action_keys = everything(&values, &TrustAll);
            if set_contents_proxy {
                assert!(dirty_action_keys.is_empty());
            } else {
                assert_eq!(dirty_action_keys, vec![action_key]);
            }
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1822 FilesystemValueCheckerTest.testRemoteTreeArtifactsExpired
    #[test]
    fn test_remote_tree_artifacts_expired() {
        // Test that if injected remote tree artifacts are expired, they are considered as dirty.
        let t = Fixture::without_fast_digest();
        let action_key = t.action_key(0);
        let tree = t.create_tree_artifact("dir");
        tree.get_path().create_directory_and_parents().unwrap();
        let values: HashMap<SkyKey, SkyValue> = [(
            action_key.clone(),
            value_with_tree(
                &tree,
                &[
                    ("foo", &remote_metadata("foo-content", None)),
                    ("bar", &remote_metadata("bar-content", Some(1))),
                ],
                None,
            ),
        )]
        .into();
        assert_eq!(everything(&values, &CheckTtl), vec![action_key]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1864 FilesystemValueCheckerTest.testRemoteTreeArtifacts_archivedRepresentationExpired
    #[test]
    fn test_remote_tree_artifacts_archived_representation_expired() {
        // Test that if archived representation of injected remote tree artifacts are expired,
        // they are considered as dirty.
        let t = Fixture::without_fast_digest();
        let action_key = t.action_key(0);
        let tree = t.create_tree_artifact("dir");
        tree.get_path().create_directory_and_parents().unwrap();
        let archived = archived_with_content(&tree, "");
        let values: HashMap<SkyKey, SkyValue> = [(
            action_key.clone(),
            value_with_tree(
                &tree,
                &[
                    ("foo", &remote_metadata("foo-content", None)),
                    ("bar", &remote_metadata("bar-content", None)),
                ],
                Some((&archived, remote_metadata("archived", Some(1)))),
            ),
        )]
        .into();
        assert_eq!(everything(&values, &CheckTtl), vec![action_key]);
    }

    /// Blaze-only test (review finding F1.3): the warning of a `batchStatJob` whose value could not
    /// be computed, one stat of each kind the output service's batch statter returns. The stat
    /// texts follow Java's record `toString` (`Name[field=value]`) and the `Digest` proto's
    /// `toString` (text format: `hash: "<hex>"`, `size_bytes: <n>`, each line ending in a
    /// newline); the artifact, the `key=value` entry and the last known value are printed by
    /// their own ported `toString`s, tested where they are ported.
    // The log call at :412.
    // Java: com/google/devtools/build/lib/skyframe/FilesystemValueChecker.java:313 FilesystemValueChecker.batchStatJob
    #[test]
    fn error_for_message_prints_each_stat_record() {
        use blaze_exec::exec::module_output_service::OutputServiceFileStatus;
        let t = Fixture::new();
        let out = t.create_derived_artifact("foo");
        write(&out.get_path(), "foo");
        let key = t.action_key(0);
        let value = action_value(&[&out]);
        let action_value = value.downcast_ref::<ActionExecutionValue>().unwrap();
        let last_known = action_value.get_all_file_values()[&out].clone();
        let tail = format!(
            " {key:?}={} {})",
            crate::debug_print::action_execution_value_to_string(action_value),
            blaze_exec::actions::cache::metadata_digest_utils::file_artifact_value_to_string(
                &last_known
            )
        );
        let cases = [
            (
                Some(OutputServiceFileStatus::File {
                    digest: vec![0xab, 0xcd],
                    size: 6,
                }),
                "BazelOutputServiceFile[digest=hash: \"abcd\"\nsize_bytes: 6\n]",
            ),
            (
                Some(OutputServiceFileStatus::Symlink {
                    target: "../t".to_owned(),
                }),
                "BazelOutputServiceSymlink[target=../t]",
            ),
            (
                Some(OutputServiceFileStatus::Directory),
                "BazelOutputServiceDirectory[]",
            ),
            (None, "null"),
        ];
        for (stat, stat_text) in cases {
            assert_eq!(
                error_for_message(&out, stat.as_ref(), &key, action_value, &last_known),
                format!("Error for {out} ({stat_text}{tail}")
            );
        }
    }

    /// Records the artifacts reported as modified (Java's `modifiedOutputsCaptor`).
    #[derive(Default)]
    struct Receiver(std::sync::Mutex<Vec<Artifact>>);

    impl ModifiedOutputsReceiver for Receiver {
        fn report_modified_output_file(&self, _: i64, artifact: &Artifact) {
            self.0.lock().unwrap().push(artifact.clone());
        }
    }

    impl Receiver {
        /// The reported exec paths, sorted (Truth's `containsExactly` ignores order).
        fn reported(&self) -> Vec<String> {
            let mut v: Vec<String> = self
                .0
                .lock()
                .unwrap()
                .iter()
                .map(|a| a.get_exec_path().get_path_string().to_string())
                .collect();
            v.sort();
            v
        }
    }

    fn paths(artifacts: &[&Artifact]) -> Vec<String> {
        let mut v: Vec<String> = artifacts
            .iter()
            .map(|a| a.get_exec_path().get_path_string().to_string())
            .collect();
        v.sort();
        v
    }

    /// Java's `ModifiedSetReporting`.
    #[derive(Clone, Copy, Debug)]
    enum ModifiedSetReporting {
        EverythingModified,
        EverythingDeleted,
        SinglePath,
    }

    const MODIFIED_SET_REPORTINGS: [ModifiedSetReporting; 3] = [
        ModifiedSetReporting::EverythingModified,
        ModifiedSetReporting::EverythingDeleted,
        ModifiedSetReporting::SinglePath,
    ];

    impl ModifiedSetReporting {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:899 FilesystemValueCheckerTest.ModifiedSetReporting.getModifiedFileSet
        fn get_modified_file_set(self, path: &PathFragment) -> ModifiedFileSet {
            match self {
                ModifiedSetReporting::EverythingModified => ModifiedFileSet::EVERYTHING_MODIFIED,
                ModifiedSetReporting::EverythingDeleted => ModifiedFileSet::EVERYTHING_DELETED,
                ModifiedSetReporting::SinglePath => {
                    ModifiedFileSet::builder().modify(path.clone()).build()
                }
            }
        }
    }

    impl Fixture {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:161 FilesystemValueCheckerTest.createTreeArtifact
        fn create_tree_artifact(&self, rel_path: &str) -> Artifact {
            let _ = self.root.get_child("bin").create_directory();
            let root = ArtifactRoot::as_derived_root(&self.root, RootType::OUTPUT, &["bin"]);
            let exec_path = root.get_exec_path().get_relative_str(rel_path);
            // ActionsTestUtil.createTreeArtifactWithGeneratingAction
            let tree = Artifact::create_special_artifact(
                root,
                exec_path,
                self.action_lookup_key.clone(),
                blaze_actions::actions::artifact::SpecialArtifactType::TREE,
            );
            tree.set_generating_action_key(ActionLookupData::create(
                self.action_lookup_key.clone(),
                0,
            ));
            tree
        }
    }

    /// `TreeFileArtifact.createTreeOutput(tree, path)` with the line `contents` written by
    /// `FileSystemUtils.writeIsoLatin1` (through `writeFile`, FilesystemValueCheckerTest.java:211).
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:496 FilesystemValueCheckerTest.createTreeFileArtifactWithContent
    fn tree_file(tree: &Artifact, rel: &str, contents: &str) -> Artifact {
        let file = Artifact::create_tree_output_str(tree, rel);
        blaze_vfs::file_system_utils::write_iso_latin1(&file.get_path(), &[contents]).unwrap();
        file
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:199 FilesystemValueCheckerTest.createMetadataFromFileSystem
    fn metadata_from_file_system(artifact: &Artifact) -> FileArtifactValue {
        let no_digest = crate::skyframe_action_executor::file_artifact_value_for_output_check(
            artifact, None, None,
        )
        .unwrap();
        FileArtifactValue::create_for_normal_file(
            Some(artifact.get_path().get_digest().unwrap()),
            no_digest.get_contents_proxy(),
            no_digest.get_size(),
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:178 FilesystemValueCheckerTest.actionValueWithTreeArtifacts
    fn action_value_with_tree_artifacts(contents: &[&Artifact]) -> SkyValue {
        // TreeArtifactValue.newMultiBuilder(): one value per parent tree.
        let mut trees: IndexMap<Artifact, Vec<(ActionInputRef, FileArtifactValue)>> =
            IndexMap::new();
        for output in contents {
            let parent = output.get_parent().expect("a tree file artifact").clone();
            trees.entry(parent).or_default().push((
                blaze_exec::actions::action_adapters::artifact_input(output),
                metadata_from_file_system(output),
            ));
        }
        let tree_artifact_data = trees
            .into_iter()
            .map(|(tree, children)| {
                (
                    tree,
                    Arc::new(TreeArtifactValue::build(children, None, None)),
                )
            })
            .collect();
        Arc::new(ActionExecutionValue::create(
            IndexMap::new(),
            tree_artifact_data,
            None,
        ))
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:178 FilesystemValueCheckerTest.actionValueWithTreeArtifacts
    fn action_value_with_archived_tree_artifacts(
        contents: &[&Artifact],
        archived: &[(&Artifact, &Artifact)],
    ) -> SkyValue {
        // TreeArtifactValue.newMultiBuilder(): one value per parent tree.
        type Children = Vec<(ActionInputRef, FileArtifactValue)>;
        let mut trees: IndexMap<Artifact, (Children, Option<(ActionInputRef, FileArtifactValue)>)> =
            IndexMap::new();
        for output in contents {
            let parent = output.get_parent().expect("a tree file artifact").clone();
            trees.entry(parent).or_default().0.push((
                blaze_exec::actions::action_adapters::artifact_input(output),
                metadata_from_file_system(output),
            ));
        }
        for (tree, archived_tree_artifact) in archived {
            trees.entry((*tree).clone()).or_default().1 = Some((
                blaze_exec::actions::action_adapters::artifact_input(archived_tree_artifact),
                metadata_from_file_system(archived_tree_artifact),
            ));
        }
        let tree_artifact_data = trees
            .into_iter()
            .map(|(tree, (children, archived))| {
                (
                    tree,
                    Arc::new(TreeArtifactValue::build(children, archived, None)),
                )
            })
            .collect();
        Arc::new(ActionExecutionValue::create(
            IndexMap::new(),
            tree_artifact_data,
            None,
        ))
    }

    /// `ArchivedTreeArtifact.createForTree(tree)` with `contents` written.
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:504 FilesystemValueCheckerTest.createArchivedTreeArtifactWithContent
    fn archived_with_content(tree: &Artifact, contents: &str) -> Artifact {
        let archived = Artifact::create_archived_tree_artifact_for_tree(tree);
        let path = archived.get_path();
        path.get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        write(&path, contents);
        archived
    }

    /// `getDirtyActionValues(ImmutableMap.of(ACTION_LOOKUP_DATA, value))` with everything
    /// modified, the batch stat disabled (`BatchStatMode.DISABLED`).
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:476 FilesystemValueCheckerTest.getDirtyActionValues
    fn dirty_of(values: &[(SkyKey, SkyValue)]) -> Vec<SkyKey> {
        let values: HashMap<SkyKey, SkyValue> = values.iter().cloned().collect();
        dirty_with(
            &values,
            &ModifiedFileSet::EVERYTHING_MODIFIED,
            &Receiver::default(),
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:343 FilesystemValueCheckerTest.getDirtyActionValues_unchangedEmptyTreeArtifactWithArchivedFile_noDirtyKeys
    #[test]
    fn get_dirty_action_values_unchanged_empty_tree_artifact_with_archived_file_no_dirty_keys() {
        let t = Fixture::new();
        let tree = t.create_tree_artifact("dir");
        tree.get_path().create_directory_and_parents().unwrap();
        let archived = archived_with_content(&tree, "");
        let value = action_value_with_archived_tree_artifacts(&[], &[(&tree, &archived)]);
        assert!(dirty_of(&[(t.action_key(0), value)]).is_empty());
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:356 FilesystemValueCheckerTest.getDirtyActionValues_unchangedTreeArtifactWithArchivedFile_noDirtyKeys
    #[test]
    fn get_dirty_action_values_unchanged_tree_artifact_with_archived_file_no_dirty_keys() {
        let t = Fixture::new();
        let tree = t.create_tree_artifact("dir");
        let file1 = tree_file(&tree, "file1", "content");
        let file2 = tree_file(&tree, "file2", "content2");
        let archived = archived_with_content(&tree, "");
        let value =
            action_value_with_archived_tree_artifacts(&[&file1, &file2], &[(&tree, &archived)]);
        assert!(dirty_of(&[(t.action_key(0), value)]).is_empty());
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:370 FilesystemValueCheckerTest.getDirtyActionValues_editedArchivedFileForEmptyTreeArtifact_reportsChange
    #[test]
    fn get_dirty_action_values_edited_archived_file_for_empty_tree_artifact_reports_change() {
        let t = Fixture::new();
        let tree = t.create_tree_artifact("dir");
        tree.get_path().create_directory_and_parents().unwrap();
        let archived = archived_with_content(&tree, "old content");
        let value = action_value_with_archived_tree_artifacts(&[], &[(&tree, &archived)]);
        write(&archived.get_path(), "new content");
        let key = t.action_key(0);
        assert_eq!(dirty_of(&[(key.clone(), value)]), vec![key]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:384 FilesystemValueCheckerTest.getDirtyActionValues_editedArchivedFileForTreeArtifact_reportsChange
    #[test]
    fn get_dirty_action_values_edited_archived_file_for_tree_artifact_reports_change() {
        let t = Fixture::new();
        let tree = t.create_tree_artifact("dir");
        let archived = archived_with_content(&tree, "old content");
        let file1 = tree_file(&tree, "file1", "content");
        let file2 = tree_file(&tree, "file2", "content2");
        let value =
            action_value_with_archived_tree_artifacts(&[&file1, &file2], &[(&tree, &archived)]);
        write(&archived.get_path(), "new content");
        let key = t.action_key(0);
        assert_eq!(dirty_of(&[(key.clone(), value)]), vec![key]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:403 FilesystemValueCheckerTest.getDirtyActionValues_deletedArchivedFileForTreeArtifact_reportsChange
    #[test]
    fn get_dirty_action_values_deleted_archived_file_for_tree_artifact_reports_change() {
        let t = Fixture::new();
        let tree = t.create_tree_artifact("dir");
        let archived = archived_with_content(&tree, "");
        let file1 = tree_file(&tree, "file1", "content");
        let file2 = tree_file(&tree, "file2", "content2");
        let value =
            action_value_with_archived_tree_artifacts(&[&file1, &file2], &[(&tree, &archived)]);
        archived.get_path().delete().unwrap();
        let key = t.action_key(0);
        assert_eq!(dirty_of(&[(key.clone(), value)]), vec![key]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:421 FilesystemValueCheckerTest.getDirtyActionValues_deletedArchivedFileForEmptyTreeArtifact_reportsChange
    #[test]
    fn get_dirty_action_values_deleted_archived_file_for_empty_tree_artifact_reports_change() {
        let t = Fixture::new();
        let tree = t.create_tree_artifact("dir");
        let archived = archived_with_content(&tree, "");
        let value = action_value_with_archived_tree_artifacts(&[], &[(&tree, &archived)]);
        archived.get_path().delete().unwrap();
        let key = t.action_key(0);
        assert_eq!(dirty_of(&[(key.clone(), value)]), vec![key]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:433 FilesystemValueCheckerTest.getDirtyActionValues_editedFileForTreeArtifactWithArchivedFile_reportsChange
    #[test]
    fn get_dirty_action_values_edited_file_for_tree_artifact_with_archived_file_reports_change() {
        let t = Fixture::new();
        let tree = t.create_tree_artifact("dir");
        let child1 = tree_file(&tree, "file1", "old content");
        let file2 = tree_file(&tree, "file2", "content2");
        let archived = archived_with_content(&tree, "");
        let value =
            action_value_with_archived_tree_artifacts(&[&child1, &file2], &[(&tree, &archived)]);
        write(&child1.get_path(), "new content");
        let key = t.action_key(0);
        assert_eq!(dirty_of(&[(key.clone(), value)]), vec![key]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:452 FilesystemValueCheckerTest.getDirtyActionValues_treeArtifactWithArchivedArtifact_reportsOnlyChangedKey
    #[test]
    fn get_dirty_action_values_tree_artifact_with_archived_artifact_reports_only_changed_key() {
        let t = Fixture::new();
        let unchanged_tree = t.create_tree_artifact("dir1");
        let unchanged_child = tree_file(&unchanged_tree, "child", "");
        let unchanged_archived = archived_with_content(&unchanged_tree, "");
        let unchanged_value = action_value_with_archived_tree_artifacts(
            &[&unchanged_child],
            &[(&unchanged_tree, &unchanged_archived)],
        );
        let changed_tree = t.create_tree_artifact("dir2");
        let changed_archived = archived_with_content(&changed_tree, "old content");
        let changed_file = tree_file(&changed_tree, "file", "content");
        let changed_value = action_value_with_archived_tree_artifacts(
            &[&changed_file],
            &[(&changed_tree, &changed_archived)],
        );
        write(&changed_archived.get_path(), "new content");
        assert_eq!(
            dirty_of(&[
                (t.action_key(0), unchanged_value),
                (t.action_key(1), changed_value)
            ]),
            vec![t.action_key(1)]
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1368 FilesystemValueCheckerTest.actionValueWithTreeArtifact
    fn action_value_with_empty_tree(tree: &Artifact) -> SkyValue {
        let mut tree_artifact_data = IndexMap::new();
        // TreeArtifactValue.empty()
        tree_artifact_data.insert(
            tree.clone(),
            Arc::new(TreeArtifactValue::build(Vec::new(), None, None)),
        );
        Arc::new(ActionExecutionValue::create(
            IndexMap::new(),
            tree_artifact_data,
            None,
        ))
    }

    fn dirty_with(
        values: &HashMap<SkyKey, SkyValue>,
        modified: &ModifiedFileSet,
        receiver: &Receiver,
    ) -> Vec<SkyKey> {
        get_dirty_action_values(
            &with_values(values),
            // SyscallCache.NO_CACHE
            blaze_vfs::syscall_cache::no_cache(),
            modified,
            &TrustLocalOnly,
            receiver,
            None,
            FSVC_THREADS_FOR_TEST,
        )
    }

    fn sorted_keys(keys: Vec<SkyKey>) -> Vec<String> {
        let mut v: Vec<String> = keys.iter().map(|k| format!("{k:?}")).collect();
        v.sort();
        v
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:903 FilesystemValueCheckerTest.getDirtyActionValues_touchedTreeDirectory_returnsEmptyDiff
    #[test]
    fn get_dirty_action_values_touched_tree_directory_returns_empty_diff() {
        for touched_tree_path in ["", "subdir"] {
            for modified_set in MODIFIED_SET_REPORTINGS {
                let t = Fixture::new();
                let tree = t.create_tree_artifact("tree");
                let tree_file = tree_file(&tree, "subdir/file", "text");
                let action_key = t.action_key(0);
                let mut values: HashMap<SkyKey, SkyValue> = HashMap::new();
                values.insert(action_key, action_value_with_tree_artifacts(&[&tree_file]));
                // FileSystemUtils.touchFile
                let touched = if touched_tree_path.is_empty() {
                    tree.get_path()
                } else {
                    tree.get_path().get_relative_str(touched_tree_path)
                };
                touched.set_last_modified_time(-1).unwrap();
                let receiver = Receiver::default();
                let dirty = dirty_with(
                    &values,
                    &modified_set.get_modified_file_set(tree.get_exec_path()),
                    &receiver,
                );
                assert!(dirty.is_empty(), "{touched_tree_path:?} {modified_set:?}");
                assert!(receiver.reported().is_empty());
            }
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:934 FilesystemValueCheckerTest.getDirtyActionValues_deleteEmptyTreeDirectory_returnsTreeKey
    #[test]
    fn get_dirty_action_values_delete_empty_tree_directory_returns_tree_key() {
        for modified_set in MODIFIED_SET_REPORTINGS {
            let t = Fixture::new();
            let tree = t.create_tree_artifact("tree");
            tree.get_path().create_directory_and_parents().unwrap();
            let action_key = t.action_key(0);
            let mut values: HashMap<SkyKey, SkyValue> = HashMap::new();
            values.insert(action_key.clone(), action_value_with_empty_tree(&tree));
            assert!(tree.get_path().delete().unwrap());
            let receiver = Receiver::default();
            let dirty = dirty_with(
                &values,
                &modified_set.get_modified_file_set(tree.get_exec_path()),
                &receiver,
            );
            assert_eq!(dirty, vec![action_key], "{modified_set:?}");
            assert_eq!(receiver.reported(), paths(&[&tree]));
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:962 FilesystemValueCheckerTest.getDirtyActionValues_treeDirectoryReplacedWithSymlink_returnsTreeKey
    #[test]
    fn get_dirty_action_values_tree_directory_replaced_with_symlink_returns_tree_key() {
        let t = Fixture::new();
        let tree = t.create_tree_artifact("tree");
        tree.get_path().create_directory_and_parents().unwrap();
        let action_key = t.action_key(0);
        let mut values: HashMap<SkyKey, SkyValue> = HashMap::new();
        values.insert(action_key.clone(), action_value_with_empty_tree(&tree));
        let dummy_empty_dir = t.root.get_child("bin").get_child("dir");
        dummy_empty_dir.create_directory_and_parents().unwrap();
        assert!(tree.get_path().delete().unwrap());
        tree.get_path()
            .create_symbolic_link(&dummy_empty_dir)
            .unwrap();
        let receiver = Receiver::default();
        let dirty = dirty_with(&values, &ModifiedFileSet::EVERYTHING_MODIFIED, &receiver);
        assert_eq!(dirty, vec![action_key]);
        assert_eq!(receiver.reported(), paths(&[&tree]));
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:993 FilesystemValueCheckerTest.getDirtyActionValues_modifiedTreeFile_returnsTreeKey
    #[test]
    fn get_dirty_action_values_modified_tree_file_returns_tree_key() {
        for modified_set in MODIFIED_SET_REPORTINGS {
            let t = Fixture::new();
            let tree = t.create_tree_artifact("tree");
            let tree_file = tree_file(&tree, "file", "text");
            let action_key = t.action_key(0);
            let mut values: HashMap<SkyKey, SkyValue> = HashMap::new();
            values.insert(
                action_key.clone(),
                action_value_with_tree_artifacts(&[&tree_file]),
            );
            write(&tree_file.get_path(), "other text");
            let receiver = Receiver::default();
            let dirty = dirty_with(
                &values,
                &modified_set.get_modified_file_set(tree_file.get_exec_path()),
                &receiver,
            );
            assert_eq!(dirty, vec![action_key], "{modified_set:?}");
            assert_eq!(receiver.reported(), paths(&[&tree_file]));
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1022 FilesystemValueCheckerTest.getDirtyActionValues_addedTreeFile_returnsTreeKey
    #[test]
    fn get_dirty_action_values_added_tree_file_returns_tree_key() {
        for modified_set in MODIFIED_SET_REPORTINGS {
            let t = Fixture::new();
            let tree = t.create_tree_artifact("tree");
            let tree_file = tree_file(&tree, "file1", "");
            let action_key = t.action_key(0);
            let mut values: HashMap<SkyKey, SkyValue> = HashMap::new();
            values.insert(
                action_key.clone(),
                action_value_with_tree_artifacts(&[&tree_file]),
            );
            let new_file = self::tree_file(&tree, "file2", "");
            let receiver = Receiver::default();
            let dirty = dirty_with(
                &values,
                &modified_set.get_modified_file_set(new_file.get_exec_path()),
                &receiver,
            );
            assert_eq!(dirty, vec![action_key], "{modified_set:?}");
            assert_eq!(receiver.reported(), paths(&[&tree]));
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1052 FilesystemValueCheckerTest.getDirtyActionValues_addedTreeFileToEmptyTree_returnsTreeKey
    #[test]
    fn get_dirty_action_values_added_tree_file_to_empty_tree_returns_tree_key() {
        for modified_set in MODIFIED_SET_REPORTINGS {
            let t = Fixture::new();
            let tree = t.create_tree_artifact("tree");
            tree.get_path().create_directory_and_parents().unwrap();
            let action_key = t.action_key(0);
            let mut values: HashMap<SkyKey, SkyValue> = HashMap::new();
            values.insert(action_key.clone(), action_value_with_empty_tree(&tree));
            let new_file = tree_file(&tree, "file", "");
            let receiver = Receiver::default();
            let dirty = dirty_with(
                &values,
                &modified_set.get_modified_file_set(new_file.get_exec_path()),
                &receiver,
            );
            assert_eq!(dirty, vec![action_key], "{modified_set:?}");
            assert_eq!(receiver.reported(), paths(&[&tree]));
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1081 FilesystemValueCheckerTest.getDirtyActionValues_deletedTreeFile_returnsTreeKey
    #[test]
    fn get_dirty_action_values_deleted_tree_file_returns_tree_key() {
        for modified_set in MODIFIED_SET_REPORTINGS {
            let t = Fixture::new();
            let tree = t.create_tree_artifact("tree");
            let tree_file = tree_file(&tree, "file", "");
            let action_key = t.action_key(0);
            let mut values: HashMap<SkyKey, SkyValue> = HashMap::new();
            values.insert(
                action_key.clone(),
                action_value_with_tree_artifacts(&[&tree_file]),
            );
            assert!(tree_file.get_path().delete().unwrap());
            let receiver = Receiver::default();
            let dirty = dirty_with(
                &values,
                &modified_set.get_modified_file_set(tree_file.get_exec_path()),
                &receiver,
            );
            assert_eq!(dirty, vec![action_key], "{modified_set:?}");
            assert_eq!(receiver.reported(), paths(&[&tree_file, &tree]));
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1110 FilesystemValueCheckerTest.getDirtyActionValues_everythingModified_returnsAllKeys
    #[test]
    fn get_dirty_action_values_everything_modified_returns_all_keys() {
        let t = Fixture::new();
        let tree1 = t.create_tree_artifact("tree1");
        let tree1_file = tree_file(&tree1, "file", "text");
        let tree2 = t.create_tree_artifact("tree2");
        let tree2_file = tree_file(&tree2, "file", "");
        let (action_key1, action_key2) = (t.action_key(0), t.action_key(1));
        let mut values: HashMap<SkyKey, SkyValue> = HashMap::new();
        values.insert(
            action_key1.clone(),
            action_value_with_tree_artifacts(&[&tree1_file]),
        );
        values.insert(
            action_key2.clone(),
            action_value_with_tree_artifacts(&[&tree2_file]),
        );
        write(&tree1_file.get_path(), "new text");
        assert!(tree2_file.get_path().delete().unwrap());
        let receiver = Receiver::default();
        let dirty = dirty_with(&values, &ModifiedFileSet::EVERYTHING_MODIFIED, &receiver);
        assert_eq!(
            sorted_keys(dirty),
            sorted_keys(vec![action_key1, action_key2])
        );
        assert_eq!(
            receiver.reported(),
            paths(&[&tree1_file, &tree2, &tree2_file])
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1147 FilesystemValueCheckerTest.getDirtyActionValues_changedFileNotInModifiedSet_returnsKeysFromSetOnly
    #[test]
    fn get_dirty_action_values_changed_file_not_in_modified_set_returns_keys_from_set_only() {
        for report_first in [false, true] {
            let t = Fixture::new();
            let tree1 = t.create_tree_artifact("tree1");
            let tree1_file = tree_file(&tree1, "file", "text");
            let tree2 = t.create_tree_artifact("tree2");
            let tree2_file = tree_file(&tree2, "file", "");
            let (action_key1, action_key2) = (t.action_key(0), t.action_key(1));
            let mut values: HashMap<SkyKey, SkyValue> = HashMap::new();
            values.insert(
                action_key1.clone(),
                action_value_with_tree_artifacts(&[&tree1_file]),
            );
            values.insert(
                action_key2.clone(),
                action_value_with_tree_artifacts(&[&tree2_file]),
            );
            write(&tree1_file.get_path(), "new text");
            assert!(tree2_file.get_path().delete().unwrap());
            let reported_file = if report_first {
                &tree1_file
            } else {
                &tree2_file
            };
            let receiver = Receiver::default();
            let dirty = dirty_with(
                &values,
                &ModifiedFileSet::builder()
                    .modify(reported_file.get_exec_path().clone())
                    .build(),
                &receiver,
            );
            assert_eq!(
                dirty,
                vec![if report_first {
                    action_key1
                } else {
                    action_key2
                }]
            );
            if report_first {
                assert_eq!(receiver.reported(), paths(&[&tree1_file]));
            } else {
                assert_eq!(receiver.reported(), paths(&[&tree2_file, &tree2]));
            }
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1189 FilesystemValueCheckerTest.getDirtyActionValues_middleFileSkippedInModifiedFileSet_returnsKeysFromSetOnly
    #[test]
    fn get_dirty_action_values_middle_file_skipped_in_modified_file_set_returns_keys_from_set_only()
    {
        let t = Fixture::new();
        let tree_a = t.create_tree_artifact("a_tree");
        let tree_a_file = tree_file(&tree_a, "file", "");
        let tree_b = t.create_tree_artifact("b_tree");
        let tree_b_file = tree_file(&tree_b, "file", "");
        let tree_c = t.create_tree_artifact("c_tree");
        let tree_c_file = tree_file(&tree_c, "file", "");
        let (k1, k2, k3) = (t.action_key(0), t.action_key(1), t.action_key(2));
        let mut values: HashMap<SkyKey, SkyValue> = HashMap::new();
        values.insert(
            k1.clone(),
            action_value_with_tree_artifacts(&[&tree_a_file]),
        );
        values.insert(
            k2.clone(),
            action_value_with_tree_artifacts(&[&tree_b_file]),
        );
        values.insert(
            k3.clone(),
            action_value_with_tree_artifacts(&[&tree_c_file]),
        );
        assert!(tree_a_file.get_path().delete().unwrap());
        assert!(tree_b_file.get_path().delete().unwrap());
        assert!(tree_c_file.get_path().delete().unwrap());
        let receiver = Receiver::default();
        let dirty = dirty_with(
            &values,
            &ModifiedFileSet::builder()
                .modify(tree_a_file.get_exec_path().clone())
                .modify(tree_c_file.get_exec_path().clone())
                .build(),
            &receiver,
        );
        assert_eq!(sorted_keys(dirty), sorted_keys(vec![k1, k3]));
        assert_eq!(
            receiver.reported(),
            paths(&[&tree_a_file, &tree_a, &tree_c_file, &tree_c])
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1238 FilesystemValueCheckerTest.getDirtyActionValues_nothingModified_returnsEmptyDiff
    #[test]
    fn get_dirty_action_values_nothing_modified_returns_empty_diff() {
        let t = Fixture::new();
        let tree = t.create_tree_artifact("tree");
        let tree_file = tree_file(&tree, "file", "");
        let mut values: HashMap<SkyKey, SkyValue> = HashMap::new();
        values.insert(
            t.action_key(0),
            action_value_with_tree_artifacts(&[&tree_file]),
        );
        assert!(tree_file.get_path().delete().unwrap());
        let receiver = Receiver::default();
        let dirty = dirty_with(&values, &ModifiedFileSet::nothing_modified(), &receiver);
        assert!(dirty.is_empty());
        assert!(receiver.reported().is_empty());
    }

    fn sha2_digest(data: &[u8]) -> Vec<u8> {
        use sha2::Digest;
        sha2::Sha256::digest(data).to_vec()
    }

    /// `(level, class, message, cause)` of the `getBestEffortModifiedTime` records.
    type ModifiedTimeRecord = (
        blaze_util::server_logger::Level,
        String,
        String,
        Option<String>,
    );

    /// The `getBestEffortModifiedTime` records of the server logger (one sink per process; the
    /// only sink of this crate's unit tests).
    static MODIFIED_TIME_RECORDS: std::sync::Mutex<Vec<ModifiedTimeRecord>> =
        std::sync::Mutex::new(Vec::new());

    fn capture_modified_time_records(
        level: blaze_util::server_logger::Level,
        class: &str,
        method: &str,
        message: &str,
        cause: Option<&str>,
    ) {
        if method == "getBestEffortModifiedTime" {
            MODIFIED_TIME_RECORDS.lock().unwrap().push((
                level,
                class.to_string(),
                message.to_string(),
                cause.map(str::to_string),
            ));
        }
    }

    // PORT: FilesystemValueCheckerTest has no case for getBestEffortModifiedTime's IOException.
    // Java (FilesystemValueChecker.java:622-630): an output that exists but whose modification
    // time cannot be read gives -1 and a warning with the exception as its cause, at most once a
    // minute. Here the file system says the output exists (a stat hook) while the stat of its
    // modification time finds no file (ENOENT: the native layer's FileNotFoundException).
    #[test]
    fn blaze_only_best_effort_modified_time_logs_a_failure_at_most_every_minute() {
        blaze_util::server_logger::set_sink(capture_modified_time_records);
        let dir = tempfile::tempdir().unwrap();
        let fs = blaze_vfs::testing::FaultInjectingFileSystem::new(
            UnixFileSystem::create(DigestHashFunction::Sha256),
            blaze_vfs::testing::Hooks {
                stat: Some(Box::new(|path: &str, _follow_symlinks: bool| {
                    path.ends_with("/bin/ghost")
                        .then(|| Ok(blaze_vfs::FileStatus::new(0o100644, 0, 0, 0, 1)))
                })),
                ..Default::default()
            },
        ) as blaze_vfs::FileSystemRef;
        let root = fs.get_path(dir.path().to_str().unwrap());
        let artifact_root = ArtifactRoot::as_derived_root(&root, RootType::OUTPUT, &["bin"]);
        let exec_path = artifact_root.get_exec_path().get_relative_str("ghost");
        let ghost = Artifact::create_derived_artifact(
            artifact_root,
            exec_path,
            ActionLookupKeyRef(Arc::new(Key("//foo:foo".to_string()))),
        );
        let path = ghost.get_path().get_path_string().to_string();

        assert_eq!(get_best_effort_modified_time(&ghost), -1);
        assert_eq!(
            *MODIFIED_TIME_RECORDS.lock().unwrap(),
            vec![(
                blaze_util::server_logger::Level::Warning,
                "com.google.devtools.build.lib.skyframe.FilesystemValueChecker".to_string(),
                format!(
                    "Failed to get modified time for output at: {path} [CONTEXT \
                     ratelimit_period=\"1 MINUTES\" ]"
                ),
                // The native layer's message: POST_EXCEPTION_FROM_ERRNO prefixes the file and
                // line of the failed stat (unix_jni.cc:151-154, the stat at unix_jni.cc:382).
                Some(format!(
                    "java.io.FileNotFoundException: [unix_jni.cc:382] {path} (No such file or \
                     directory)"
                )),
            )]
        );

        // A second failure within the minute is skipped.
        assert_eq!(get_best_effort_modified_time(&ghost), -1);
        assert_eq!(MODIFIED_TIME_RECORDS.lock().unwrap().len(), 1);
    }
}
