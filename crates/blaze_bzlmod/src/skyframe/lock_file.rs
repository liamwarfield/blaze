//! `BazelLockFileFunction` (BAZEL_LOCK_FILE) and `BazelLockFileModule.afterCommand`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use blaze_bzlmod_model::{
    BazelDepGraphValue, BazelLockFileFunction, BazelLockFileModule, BazelLockFileValue,
    BazelModuleResolutionValue, Facts, LOCK_FILE_VERSION, LockFileModuleExtensionWithFactors,
    LockfileMode, ModuleExtensionId,
};
use blaze_cmdline::label_constants::MODULE_LOCKFILE_NAME;
use blaze_skyframe::{ComputeError, Environment, Evaluator, Key, SkyKey, Transience};
use blaze_util::concurrent::count_down_latch::CountDownLatch;
use blaze_util::profiler::{Profiler, ProfilerTask};
use indexmap::IndexMap;

use super::keys::{
    BazelDepGraphKey, BazelLockFileKey, BazelModuleResolutionKey, SingleExtensionValue,
};
use super::precomputed::LOCKFILE_MODE;
use super::{platform_path, throw};

/// Reads the contents of the lockfiles into [`BazelLockFileValue`]s.
// Java: com/google/devtools/build/lib/bazel/bzlmod/BazelLockFileFunction.java:69 BazelLockFileFunction.compute
pub fn compute(
    root_directory: &Path,
    output_base: &Path,
    file_value_lookup: &dyn super::config::FileValueLookup,
    sky_key: &BazelLockFileKey,
    env: &mut Environment<'_>,
) -> Result<Option<BazelLockFileValue>, ComputeError> {
    let lockfile_mode = *LOCKFILE_MODE.get_required(env)?;
    if lockfile_mode == LockfileMode::Off {
        return Ok(Some(BazelLockFileValue::empty_lockfile()));
    }

    let for_hidden_lockfile = sky_key.is_hidden();
    let lockfile_root = if for_hidden_lockfile {
        output_base
    } else {
        root_directory
    };
    let lockfile_path: PathBuf =
        lockfile_root.join(platform_path(MODULE_LOCKFILE_NAME.get_path_string()));

    // Add dependency on the lockfile to recognize changes to it
    if file_value_lookup
        .file_value(lockfile_root, &MODULE_LOCKFILE_NAME, env)?
        .is_none()
    {
        return Ok(None);
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/BazelLockFileFunction.java:86 BazelLockFileFunction.compute
    let _c = Profiler::instance().profile(
        ProfilerTask::BZLMOD,
        if for_hidden_lockfile {
            "parse hidden lockfile"
        } else {
            "parse lockfile"
        },
    );
    let contents = read_lockfile_content(&lockfile_path);
    BazelLockFileFunction::compute(contents, for_hidden_lockfile, lockfile_mode)
        .map(Some)
        .map_err(|e| throw(e, Transience::Persistent))
}

/// `FileSystemUtils.readContent(lockfilePath, UTF_8)` with getLockfileValue's
/// `catch (FileNotFoundException e)`: `None` when the open of the stream fails with a
/// `FileNotFoundException` (every failure of the open, a directory included, except
/// "(Permission denied)"); a read error stays an `IOException`. The lockfile is Unicode text
/// (malformed input is replaced); the Gson adapters convert its strings to internal strings.
// Java: com/google/devtools/build/lib/bazel/bzlmod/BazelLockFileFunction.java:123 BazelLockFileFunction.getLockfileValue
// Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:64 DiskBackedFileSystem.getInputStream
fn read_lockfile_content(lockfile_path: &Path) -> std::io::Result<Option<String>> {
    use std::io::Read;
    let mut stream = match vfs_path(lockfile_path).get_input_stream() {
        Ok(stream) => stream,
        // Java: com/google/devtools/build/lib/bazel/bzlmod/BazelLockFileFunction.java:155 BazelLockFileFunction.getLockfileValue
        Err(e) if blaze_vfs::java_exception_class::is_file_not_found_exception(&e) => {
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes)?;
    Ok(Some(blaze_util::string_encoding::java_new_string_utf8(
        &bytes,
    )))
}

/// The Bazel `Path` of a platform path, on the local file system.
fn vfs_path(path: &Path) -> blaze_vfs::Path {
    use blaze_vfs::unix_file_system::UnixFileSystem;
    use blaze_vfs::{DigestHashFunction, PathFragment};
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    blaze_vfs::Path::create(PathFragment::create(&super::path_string(path)), &fs)
}

/// The lockfile modes in which the lockfiles are written.
// Java: com/google/devtools/build/lib/bazel/bzlmod/BazelLockFileModule.java:53 BazelLockFileModule.ENABLED_IN_MODES
pub const ENABLED_IN_MODES: &[LockfileMode] = &[LockfileMode::Update, LockfileMode::Refresh];

fn existing<K: Key>(evaluator: &Evaluator, key: K) -> Option<Arc<K::Value>> {
    evaluator
        .get_existing_value(&SkyKey::new(key))
        .map(|v| match v.downcast::<K::Value>() {
            Ok(v) => v,
            Err(_) => panic!("ClassCastException: value of {:?}", K::FUNCTION),
        })
}

/// Collects the Bazel module and module extension resolution results of the command and
/// updates the workspace lockfile and the hidden lockfile (under the output base).
///
/// The caller must only call this after a command that evaluated the lockfile values (Java:
/// `env.hasSyncedPackageLoading()`); other commands (e.g. `shutdown`) must skip it, since the
/// values may be stale.
///
/// PORT: Java's two virtual threads are OS threads here, detached as Java's are. Each counts down
/// a latch when it ends: the latch stands for the virtual thread's termination, which `join`
/// waits on.
// Java: com/google/devtools/build/lib/bazel/bzlmod/BazelLockFileModule.java:63 BazelLockFileModule.afterCommand
pub fn after_command(
    evaluator: &Evaluator,
    workspace_root: &Path,
    output_base: &Path,
    lockfile_mode: LockfileMode,
) {
    if !ENABLED_IN_MODES.contains(&lockfile_mode) {
        return;
    }
    let module_resolution_value: Option<Arc<BazelModuleResolutionValue>> =
        existing(evaluator, BazelModuleResolutionKey);
    let dep_graph_value: Option<Arc<BazelDepGraphValue>> = existing(evaluator, BazelDepGraphKey);
    let old_lockfile: Option<Arc<BazelLockFileValue>> = existing(evaluator, BazelLockFileKey::KEY);
    let old_hidden_lockfile: Option<Arc<BazelLockFileValue>> =
        existing(evaluator, BazelLockFileKey::HIDDEN_KEY);
    let (Some(module_resolution_value), Some(dep_graph_value), Some(old_lockfile)) =
        (module_resolution_value, dep_graph_value, old_lockfile)
    else {
        // Since these values are required to compute the main repo mapping, which happens in
        // every build, an error must have occurred that prevented the evaluation of these values
        // and that has already been reported at this point.
        return;
    };
    let old_hidden_lockfile: Arc<BazelLockFileValue> =
        old_hidden_lockfile.unwrap_or_else(|| Arc::new(BazelLockFileValue::empty_lockfile()));

    // All nodes corresponding to module extensions that have been evaluated in the current build
    // are done at this point. Look up entries by eval keys to record results even if validation
    // later fails due to invalid imports.
    // Note: This also picks up up-to-date results from previous builds that are not in the
    // transitive closure of the current build. Since extensions are potentially costly to
    // evaluate, this is seen as an advantage. Full reproducibility can be ensured by running
    // 'bazel shutdown' first if needed.
    let extension_usages_table = &dep_graph_value.extension_usages_table;
    let mut new_extension_infos: IndexMap<ModuleExtensionId, LockFileModuleExtensionWithFactors> =
        IndexMap::new();
    let mut combined_facts: IndexMap<ModuleExtensionId, Facts> = old_lockfile.facts.clone();
    let mut combined_facts_versions: IndexMap<ModuleExtensionId, i32> =
        old_lockfile.facts_versions.clone();
    // The hidden lockfile's facts serve as the record of the facts produced by the most recent
    // actual evaluation of each extension, which SingleExtensionEvalFunction compares against the
    // workspace lockfile's facts to detect manual edits. They must thus only be combined with
    // results of the current build, never with the workspace lockfile's (possibly edited) facts.
    let mut combined_hidden_facts: IndexMap<ModuleExtensionId, Facts> =
        old_hidden_lockfile.facts.clone();
    let mut combined_hidden_facts_versions: IndexMap<ModuleExtensionId, i32> =
        old_hidden_lockfile.facts_versions.clone();
    for extension_id in extension_usages_table.row_key_set() {
        if extension_id.is_innate() {
            // The innate extensions are implemented in Java and don't benefit from a lockfile
            // entry.
            continue;
        }
        let value: Option<Arc<SingleExtensionValue>> = existing(
            evaluator,
            SingleExtensionValue::eval_key(extension_id.clone()),
        );
        if let Some(value) = value {
            new_extension_infos.insert(
                extension_id.clone(),
                value
                    .lock_file_info
                    .clone()
                    .expect("NoSuchElementException: No value present"),
            );
            combined_facts.insert(extension_id.clone(), value.facts.clone());
            combined_facts_versions.insert(extension_id.clone(), value.facts_version);
            combined_hidden_facts.insert(extension_id.clone(), value.facts.clone());
            combined_hidden_facts_versions.insert(extension_id.clone(), value.facts_version);
        }
    }
    let has_usages = |id: &ModuleExtensionId| extension_usages_table.contains_row(id);
    let relevant_facts = BazelLockFileModule::filter_relevant_facts(&combined_facts, has_usages);
    let relevant_facts_versions = BazelLockFileModule::filter_relevant_facts_versions(
        &combined_facts_versions,
        &relevant_facts,
    );
    let relevant_hidden_facts =
        BazelLockFileModule::filter_relevant_facts(&combined_hidden_facts, has_usages);
    let relevant_hidden_facts_versions = BazelLockFileModule::filter_relevant_facts_versions(
        &combined_hidden_facts_versions,
        &relevant_hidden_facts,
    );

    let new_extension_infos = Arc::new(new_extension_infos);
    let update_lockfile_done = Arc::new(CountDownLatch::new(1));
    let update_hidden_lockfile_done = Arc::new(CountDownLatch::new(1));

    // updateLockfile thread.
    {
        let done = CountDownOnDrop(update_lockfile_done.clone());
        let old_lockfile = old_lockfile.clone();
        let module_resolution_value = module_resolution_value.clone();
        let dep_graph_value = dep_graph_value.clone();
        let new_extension_infos = new_extension_infos.clone();
        let workspace_root = workspace_root.to_path_buf();
        std::thread::spawn(move || {
            let _done = done;
            blaze_util::uncaught_exception::run_catching(|| {
                let has_usages = |id: &ModuleExtensionId| {
                    dep_graph_value.extension_usages_table.contains_row(id)
                };
                let not_reproducible_extension_infos =
                    BazelLockFileModule::combine_module_extensions(
                        &old_lockfile.module_extensions,
                        &new_extension_infos,
                        has_usages,
                        /* reproducible= */ false,
                    );

                // Bazel may track the hashes of files fetched from local registries for internal
                // purposes, but those should never show up in the lockfile for two reasons:
                // - they are not needed for reproducibility, as local registries are assumed to be
                //   under the user's control, just like CLI flags;
                // - they would contribute absolute paths and thus aren't portable.
                let remote_registry_file_hashes = BazelLockFileModule::remote_registry_file_hashes(
                    &module_resolution_value.registry_file_hashes,
                );

                // Create an updated version of the lockfile, keeping only the extension results
                // from the old lockfile that are still up-to-date and adding the newly resolved
                // extension results, as long as any of them are not known to be reproducible.
                let new_lockfile = BazelLockFileValue {
                    lock_file_version: LOCK_FILE_VERSION,
                    registry_file_hashes: remote_registry_file_hashes,
                    selected_yanked_versions: module_resolution_value
                        .selected_yanked_versions
                        .clone(),
                    module_extensions: not_reproducible_extension_infos,
                    facts: relevant_facts,
                    facts_versions: relevant_facts_versions,
                };

                // Write the new values to the files, but only if needed. This is not just a
                // performance optimization: whenever the lockfile is updated, most Skyframe nodes
                // will be marked as dirty on the next build, which breaks commands such as `bazel
                // config` that rely on
                // com.google.devtools.build.skyframe.MemoizingEvaluator#getDoneValues.
                if new_lockfile != *old_lockfile {
                    update_lockfile(&workspace_root, &new_lockfile);
                }
            });
        });
    }

    // updateHiddenLockfile thread.
    {
        let done = CountDownOnDrop(update_hidden_lockfile_done.clone());
        let output_base = output_base.to_path_buf();
        std::thread::spawn(move || {
            let _done = done;
            blaze_util::uncaught_exception::run_catching(|| {
                let has_usages = |id: &ModuleExtensionId| {
                    dep_graph_value.extension_usages_table.contains_row(id)
                };
                // Results of reproducible extensions do not need to be stored for reproducibility,
                // but avoiding reevaluations on server startups helps cold build performance.
                let reproducible_extension_infos = BazelLockFileModule::combine_module_extensions(
                    &old_hidden_lockfile.module_extensions,
                    &new_extension_infos,
                    has_usages,
                    /* reproducible= */ true,
                );
                let new_hidden_lockfile = BazelLockFileValue {
                    lock_file_version: LOCK_FILE_VERSION,
                    registry_file_hashes: IndexMap::new(),
                    selected_yanked_versions: IndexMap::new(),
                    module_extensions: reproducible_extension_infos,
                    facts: relevant_hidden_facts,
                    facts_versions: relevant_hidden_facts_versions,
                };
                if new_hidden_lockfile != *old_hidden_lockfile {
                    update_lockfile(&output_base, &new_hidden_lockfile);
                }
            });
        });
    }

    join_lockfile_updates(&[&update_lockfile_done, &update_hidden_lockfile_done]);
}

/// Counts its latch down when dropped: when the thread that owns it ends, also by a panic (the
/// termination latch of a virtual thread is counted down however its task ended).
struct CountDownOnDrop(Arc<CountDownLatch>);

impl Drop for CountDownOnDrop {
    fn drop(&mut self) {
        self.0.count_down();
    }
}

/// `afterCommand`'s `updateLockfile.join(); updateHiddenLockfile.join();` and its catch
/// (BazelLockFileModule.java:216-223), given each thread's termination latch.
///
/// For a virtual thread, `join()` waits on the thread's termination latch only while the thread
/// is alive (JDK 25.0.2 Thread.java:1863 `join(long)`, VirtualThread.java:991 `joinNanos`), so
/// joining a thread that has ended returns even with an interrupt pending, and the interrupt stays
/// pending (record below, lines 24-26). Otherwise the latch's `await()` (CountDownLatch.java:229,
/// AbstractQueuedSynchronizer.java:1135 `acquireSharedInterruptibly`) throws for an interrupt
/// that is pending or arrives while it waits, and consumes it. The exception has no message:
/// `getMessage()` is `null` and `toString()` the class name alone (record lines 7-11 and 16-20),
/// which gives the log text and its cause below. The catch sets the interrupt again and logs; the
/// second join is not reached.
///
/// Record: `~/.cache/blaze/work/server-5/thread-join-v1/summary.txt` (sha256 a642e8cb…), the
/// oracle's embedded JDK 25.0.2, made by `scripts/server/thread-join-record`.
fn join_lockfile_updates(updates: &[&CountDownLatch]) {
    for done in updates {
        if done.get_count() == 0 {
            continue;
        }
        if done.await_().is_err() {
            blaze_util::thread_interrupt::interrupt_current();
            blaze_util::server_logger::severe(
                "com.google.devtools.build.lib.bazel.bzlmod.BazelLockFileModule",
                "afterCommand",
                "Interrupted while updating MODULE.bazel.lock file: null",
                Some("java.lang.InterruptedException"),
            );
            return;
        }
    }
}

/// Updates the data stored in the lockfile (MODULE.bazel.lock) under `lockfile_root`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/BazelLockFileModule.java:336 BazelLockFileModule.updateLockfile
fn update_lockfile(lockfile_root: &Path, updated_lockfile: &BazelLockFileValue) {
    use std::io::Write;
    let lockfile_path = lockfile_root.join(platform_path(MODULE_LOCKFILE_NAME.get_path_string()));
    // try (var outputStream = lockfilePath.asPath().getOutputStream(); ...) { toJson; '\n' }
    // (`to_lockfile_contents` ends with the '\n').
    let written = vfs_path(&lockfile_path)
        .get_output_stream()
        .and_then(|mut out| {
            out.write_all(updated_lockfile.to_lockfile_contents().as_bytes())?;
            out.flush()
        });
    if let Err(e) = written {
        // logger.atSevere().withCause(e).log("Error while updating MODULE.bazel.lock file: %s",
        //     e.getMessage())
        blaze_util::server_logger::severe(
            "com.google.devtools.build.lib.bazel.bzlmod.BazelLockFileModule",
            "updateLockfile",
            &format!("Error while updating MODULE.bazel.lock file: {e}"),
            Some(&blaze_vfs::java_exception_class::vfs_exception_to_string(
                &e,
            )),
        );
    }
}

#[cfg(test)]
mod tests {
    //! Blaze-only tests of `afterCommand`'s joins (Java has none). What `join()` does with an
    //! interrupt, the exception's text and the interrupt status afterwards come from the record
    //! `~/.cache/blaze/work/server-5/thread-join-v1/summary.txt` (sha256 a642e8cb…, the oracle's
    //! embedded JDK 25.0.2, `scripts/server/thread-join-record`): case a, lines 3-11 (an interrupt
    //! pending when a running thread is joined); case b, lines 12-20 (an interrupt arriving while
    //! `join()` waits); case c, lines 21-26 (an ended thread joined with an interrupt pending).
    //! The log format is Bazel's (BazelLockFileModule.java:221-222).

    use std::sync::Mutex;
    use std::thread::ThreadId;
    use std::time::Duration;

    use blaze_util::server_logger::{self, Level};
    use blaze_util::thread_interrupt::{self, ThreadInterrupt};

    use super::*;

    type Record = (Level, String, String, String, Option<String>);

    static RECORDS: Mutex<Vec<(ThreadId, Record)>> = Mutex::new(Vec::new());

    fn capture(level: Level, class: &str, method: &str, message: &str, cause: Option<&str>) {
        RECORDS.lock().unwrap().push((
            std::thread::current().id(),
            (
                level,
                class.to_owned(),
                method.to_owned(),
                message.to_owned(),
                cause.map(str::to_owned),
            ),
        ));
    }

    /// The records logged on the calling thread (the tests run in parallel).
    fn records_of_this_thread() -> Vec<Record> {
        let me = std::thread::current().id();
        RECORDS
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, _)| *id == me)
            .map(|(_, r)| r.clone())
            .collect()
    }

    /// The SEVERE record of an interrupted join: record lines 7-10 (and 16-19), the message with
    /// `getMessage()` `null` and the cause `java.lang.InterruptedException`.
    fn interrupted_join_record() -> Record {
        (
            Level::Severe,
            "com.google.devtools.build.lib.bazel.bzlmod.BazelLockFileModule".to_owned(),
            "afterCommand".to_owned(),
            "Interrupted while updating MODULE.bazel.lock file: null".to_owned(),
            Some("java.lang.InterruptedException".to_owned()),
        )
    }

    /// Record case a: the join throws and consumes the interrupt (line 11), the catch sets it
    /// again and logs; the second join is not reached (its latch stays at 1 and the call returns).
    #[test]
    fn blaze_only_join_of_a_running_update_takes_the_interrupt() {
        server_logger::set_sink(capture);
        let running = CountDownLatch::new(1);
        let second = CountDownLatch::new(1);
        thread_interrupt::interrupt_current();
        join_lockfile_updates(&[&running, &second]);
        assert!(
            thread_interrupt::interrupted(),
            "the catch sets the interrupt again"
        );
        assert_eq!(records_of_this_thread(), vec![interrupted_join_record()]);
        assert_eq!(second.get_count(), 1);
    }

    /// Record case b: an interrupt that arrives while the join waits ends it as in case a.
    #[test]
    fn blaze_only_interrupt_while_joining_an_update_is_taken() {
        server_logger::set_sink(capture);
        let running = CountDownLatch::new(1);
        let joining_thread = ThreadInterrupt::current();
        let interrupter = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            joining_thread.interrupt();
        });
        join_lockfile_updates(&[&running]);
        interrupter.join().unwrap();
        assert!(
            thread_interrupt::interrupted(),
            "the catch sets the interrupt again"
        );
        assert_eq!(records_of_this_thread(), vec![interrupted_join_record()]);
    }

    /// Record case c: joining threads that have ended does not look at the interrupt, which stays
    /// pending (line 26), and nothing is logged.
    #[test]
    fn blaze_only_join_of_finished_updates_leaves_the_interrupt_pending() {
        server_logger::set_sink(capture);
        let first = CountDownLatch::new(1);
        let second = CountDownLatch::new(1);
        first.count_down();
        second.count_down();
        thread_interrupt::interrupt_current();
        join_lockfile_updates(&[&first, &second]);
        assert!(
            thread_interrupt::interrupted(),
            "the interrupt is still pending"
        );
        assert_eq!(records_of_this_thread(), vec![]);
    }

    /// Without an interrupt the joins wait for both threads.
    #[test]
    fn blaze_only_join_without_an_interrupt_waits_for_both() {
        server_logger::set_sink(capture);
        let first = Arc::new(CountDownLatch::new(1));
        let second = Arc::new(CountDownLatch::new(1));
        let (f, g) = (first.clone(), second.clone());
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            g.count_down();
            std::thread::sleep(Duration::from_millis(50));
            f.count_down();
        });
        join_lockfile_updates(&[&first, &second]);
        assert_eq!((first.get_count(), second.get_count()), (0, 0));
        assert!(!thread_interrupt::interrupted());
        assert_eq!(records_of_this_thread(), vec![]);
        writer.join().unwrap();
    }
}
