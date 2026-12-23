//! Skyfocus: after a successful build, drops the parts of the kept Skyframe graph that are not
//! needed to rebuild the active directories, and fails a later build whose changes fall outside
//! them.
//!
//! Ports `SkyfocusState`, `SkyfocusExecutor`, `SkyframeFocuser` (lib/skyframe) and the Skyfocus
//! methods of `SkyframeExecutor` (`prepareForSkyfocus`, `runSkyfocus`,
//! `handleSkyfocusVerificationSet`, `dumpSkyfocusKeys`, `reportMetricChange`).
//!
//! PORT: Java keeps the state in the server's `SkyframeExecutor`; Blaze keeps it in the server's
//! [`crate::incremental::SkyframeIncrementalState`] ([`SkyfocusServerState`]), with the graph.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_cmdline::Label;
use blaze_cmdline::label_constants::MODULE_LOCKFILE_NAME;
use blaze_cmdline::{PackageIdentifier, repository_name::MAIN};
use blaze_events::{Event, ExtendedEventHandler};
use blaze_optdefs::command::skyfocus_options::{
    FrontierViolationCheck, SkyfocusDumpOption, SkyfocusOptions,
};
use blaze_sky_loading::directory_listing::DirectoryListingStateKey;
use blaze_sky_loading::file_state::FileStateKey;
use blaze_sky_loading::path_fragment_prefix_trie::PathFragmentPrefixTrie;
use blaze_sky_loading::pkgcache::PathPackageLocator;
use blaze_skyframe::{Evaluator, SkyKey};
use blaze_vfs::{PathFragment, Root, RootedPath};
use indexmap::IndexSet;

/// `SkyfocusState.ActiveDirectoriesType`.
// Java: com/google/devtools/build/lib/skyframe/SkyfocusState.java:99 SkyfocusState.ActiveDirectoriesType
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveDirectoriesType {
    Derived,
    UserDefined,
}

/// `SkyfocusState`: the Skyfocus state of the server. The sets keep Java's `ImmutableSet`
/// order (insertion order).
// Java: com/google/devtools/build/lib/skyframe/SkyfocusState.java:47 SkyfocusState
#[derive(Clone)]
pub struct SkyfocusState {
    pub enabled: bool,
    pub forced_rerun: bool,
    pub focused_target_labels: IndexSet<Label>,
    pub active_directories_type: ActiveDirectoriesType,
    pub active_directories: IndexSet<FileStateKey>,
    pub frontier_set: IndexSet<SkyKey>,
    pub verification_set: IndexSet<SkyKey>,
    pub options: Option<SkyfocusOptions>,
    pub build_configuration: Option<Arc<BuildConfigurationValue>>,
}

impl SkyfocusState {
    /// `SkyfocusState.DISABLED`.
    // Java: com/google/devtools/build/lib/skyframe/SkyfocusState.java:108 SkyfocusState.DISABLED
    pub fn disabled() -> SkyfocusState {
        SkyfocusState {
            enabled: false,
            forced_rerun: false,
            focused_target_labels: IndexSet::new(),
            active_directories_type: ActiveDirectoriesType::Derived,
            active_directories: IndexSet::new(),
            frontier_set: IndexSet::new(),
            verification_set: IndexSet::new(),
            options: None,
            build_configuration: None,
        }
    }

    fn options(&self) -> &SkyfocusOptions {
        self.options
            .as_ref()
            .expect("options of an enabled SkyfocusState")
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyfocusState.java:58 SkyfocusState.dumpActiveDirectories
    pub fn dump_active_directories(&self, out: &mut dyn std::io::Write) -> std::io::Result<()> {
        for key in &self.active_directories {
            writeln!(out, "{}", canonical_name(&SkyKey::new(key.clone())))?;
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyfocusState.java:62 SkyfocusState.dumpFrontierSet
    pub fn dump_frontier_set(&self, out: &mut dyn std::io::Write) -> std::io::Result<()> {
        for key in &self.frontier_set {
            writeln!(out, "{}", canonical_name(key))?;
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyfocusState.java:120 SkyfocusState.activeDirectoriesStrings
    pub fn active_directories_strings(&self) -> IndexSet<String> {
        self.active_directories
            .iter()
            .map(|k| k.argument().get_root_relative_path().to_string())
            .collect()
    }
}

// PORT: skipped, the record's builder is Rust struct update syntax: SkyfocusState.toBuilder, SkyfocusState.Builder, SkyfocusState.Builder.enabled, SkyfocusState.Builder.forcedRerun, SkyfocusState.Builder.focusedTargetLabels, SkyfocusState.Builder.activeDirectoriesType, SkyfocusState.Builder.activeDirectories, SkyfocusState.Builder.frontierSet, SkyfocusState.Builder.verificationSet, SkyfocusState.Builder.options, SkyfocusState.Builder.buildConfiguration, SkyfocusState.Builder.build

/// `SkyKey.getCanonicalName()`.
fn canonical_name(key: &SkyKey) -> String {
    blaze_skyframe::dump::canonical_name(key)
}

/// What the server keeps for Skyfocus between commands.
pub struct SkyfocusServerState {
    /// `SkyframeExecutor.skyfocusState`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:522 SkyframeExecutor.skyfocusState
    pub state: SkyfocusState,
    /// `memoizingEvaluator.rememberTopLevelEvaluations(true)` was called: the evaluators made
    /// for later commands keep doing so (Java has one evaluator per server).
    pub remember_top_level_evaluations: bool,
    /// The `AbruptExitException` message of `handleSkyfocusVerificationSet`, thrown out of this
    /// command's sync (see [`handle_skyfocus_verification_set`]).
    pub violation: Option<String>,
}

impl Default for SkyfocusServerState {
    fn default() -> Self {
        SkyfocusServerState {
            state: SkyfocusState::disabled(),
            remember_top_level_evaluations: false,
            violation: None,
        }
    }
}

/// `SkyframeExecutor.prepareForSkyfocus(skyfocusOptions, reporter, productName)`, run by
/// `CommandEnvironment.beforeCommand` for the commands that execute.
///
/// `evaluator` is the server's evaluator if it has one now (the kept graph, or the one an
/// executor of this command holds); `package_root` is `pkgLocator.get().getPathEntries().get(0)`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4628 SkyframeExecutor.prepareForSkyfocus
pub fn prepare_for_skyfocus(
    incremental: &crate::incremental::SkyframeIncrementalState,
    evaluator: Option<&Evaluator>,
    skyfocus_options: &SkyfocusOptions,
    reporter: &dyn ExtendedEventHandler,
    product_name: &str,
    package_root: &Root,
) {
    // memoizingEvaluator.skyfocusSupported() is true for the in-memory evaluator.
    // Always reset top level evaluations for each invocation for an evaluator that supports
    // Skyfocus.
    if let Some(evaluator) = evaluator {
        evaluator.cleanup_latest_top_level_evaluations();
    }
    let mut server = incremental.skyfocus();
    if !skyfocus_options.skyfocus_enabled {
        server.state = SkyfocusState::disabled();
        return;
    }
    reporter.handle(&Event::info(format!(
        "--experimental_enable_skyfocus is enabled. {} will reclaim memory not needed to build \
         the active directories. Run '{} dump --skyframe=active_directories' to show the active \
         directories, after this command.",
        capitalize(product_name),
        product_name
    )));
    if skyfocus_options.frontier_violation_check == FrontierViolationCheck::STRICT {
        reporter.handle(&Event::warn(
            "Changes outside of the active directories will cause a build error.",
        ));
    }
    let active_active_directories = server.state.active_directories.clone();
    if !active_active_directories.is_empty() {
        for s in &skyfocus_options.active_directories {
            let key = FileStateKey::key(to_file_state_key(package_root, s));
            if !active_active_directories.contains(&key) {
                // New active directories contains new files. Unfortunately, this is a suboptimal
                // path, and we have to re-run full analysis.
                reporter.handle(&Event::warn(
                    "active directories changed to include new files, discarding analysis cache. \
                     This can be expensive, so choose your active directories carefully.",
                ));
                drop(server);
                // resetEvaluator(): also resets skyfocusState to DISABLED.
                incremental.reset_evaluator();
                server = incremental.skyfocus();
                server.state = SkyfocusState::disabled();
                break;
            }
        }
    }
    server.remember_top_level_evaluations = true;
    if let Some(evaluator) = evaluator {
        evaluator.remember_top_level_evaluations(true);
    }
    server.state = SkyfocusState {
        enabled: true,
        options: Some(skyfocus_options.clone()),
        ..server.state.clone()
    };
}

/// `StringUtilities.capitalize`.
fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// `SkyfocusExecutor.toFileStateKey(pkgLocator, rootRelativePathFragment)`: the first package
/// path entry is the root.
// Java: com/google/devtools/build/lib/skyframe/SkyfocusExecutor.java:276 SkyfocusExecutor.toFileStateKey
pub fn to_file_state_key(package_root: &Root, root_relative_path_fragment: &str) -> RootedPath {
    // For simplicity's sake, use the first --package_path as the root. This may be an issue
    // with packages from a different package_path root.
    RootedPath::to_rooted_path(
        package_root.clone(),
        &PathFragment::create(root_relative_path_fragment),
    )
}

/// `SkyframeExecutor.handleSkyfocusVerificationSet(diff)`: the message of the
/// `AbruptExitException` (`Skyfocus.Code.NON_ACTIVE_DIRECTORIES_CHANGE`) when a changed key is
/// in the verification set, `None` otherwise.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4170 SkyframeExecutor.handleSkyfocusVerificationSet
pub fn handle_skyfocus_verification_set<'a>(
    skyfocus_state: &SkyfocusState,
    changed_keys: impl IntoIterator<Item = &'a SkyKey>,
) -> Option<String> {
    if !skyfocus_state.enabled {
        return None;
    }
    let verification_set = &skyfocus_state.verification_set;
    let changed: Vec<&SkyKey> = changed_keys.into_iter().collect();
    if changed.is_empty() || verification_set.is_empty() {
        return None;
    }
    // A TreeSet<String>.
    let mut intersection: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for k in changed {
        if !verification_set.contains(k) {
            continue;
        }
        let rp: &RootedPath = if let Some(r) = k.downcast::<FileStateKey>() {
            r.argument()
        } else if let Some(d) = k.downcast::<DirectoryListingStateKey>() {
            &d.0
        } else {
            panic!(
                "IllegalStateException: Unhandled key type in verification set: {}",
                canonical_name(k)
            )
        };
        // RootedPath#toString() prints square brackets around the components, but we don't
        // want that.
        intersection.insert(format!(
            "{}{}{}",
            rp.get_root(),
            std::path::MAIN_SEPARATOR,
            rp.get_root_relative_path()
        ));
    }
    if intersection.is_empty() {
        return None;
    }
    let mut message = String::from(
        "Skyfocus detected changes outside of the active directories. These files/directories \
         must be added to the active directories.",
    );
    message.push('\n');
    for path in intersection {
        message.push_str(&path);
        message.push('\n');
    }
    Some(message)
}

/// `SkyframeFocuser.FocusResult`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeFocuser.java:96 SkyframeFocuser.FocusResult
#[derive(Debug)]
pub struct FocusResult {
    pub roots: IndexSet<SkyKey>,
    pub leafs: IndexSet<SkyKey>,
    pub rdeps: IndexSet<SkyKey>,
    pub deps: IndexSet<SkyKey>,
    pub verification_set: IndexSet<SkyKey>,
    pub rdep_edges_before: i64,
    pub rdep_edges_after: i64,
}

/// `SkyframeFocuser.isVerificationSetKeyType(k)`: `RootedPath` (FILE_STATE keys) or
/// `DirectoryListingStateValue.Key`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeFocuser.java:56 SkyframeFocuser.isVerificationSetKeyType
fn is_verification_set_key_type(k: &SkyKey) -> bool {
    k.downcast::<FileStateKey>().is_some() || k.downcast::<DirectoryListingStateKey>().is_some()
}

/// A task of the focuser's queue (Java's `AbstractQueueVisitor` runnables).
enum Task {
    /// `SkyfocusNodeVisitor(key)`.
    Visit(SkyKey),
    /// `SkyfocusNodeVisitor.CollectVerificationSet(key)`.
    CollectVerificationSet(SkyKey),
}

/// The marking phase's sets (Java's concurrent sets, here one thread's).
struct Marking {
    kept_rdeps: IndexSet<SkyKey>,
    kept_deps: IndexSet<SkyKey>,
    verification_set: IndexSet<SkyKey>,
    verification_set_seen: HashSet<SkyKey>,
    queue: VecDeque<Task>,
}

/// `SkyframeFocuser.focus(graph, actionCache, roots, leafs)`.
///
/// PORT: Java visits on a pool of `availableProcessors()` threads whose work queue is a stack
/// (`AbstractQueueVisitor`'s constructor gives its `ThreadPoolExecutor` a `BlockingStack`): an
/// idle thread takes the task queued last, so the traversal goes deep first. The verification
/// set depends on that order: `maybeCollectVerificationSet` collects a key that is not yet a
/// kept rdep, and only the kept deps are removed afterwards, so a file reached downwards before
/// the upward traversal marks it stays in the set (review 2026-12-04 rechecks-55, R3-1: the
/// files of generated repositories). Blaze runs the tasks on one thread taking them from the top
/// of the same stack, which is Java's order with one pool thread. Java's set therefore depends on
/// thread timing (SkyframeFocuser.java:254-262 reads `keptRdeps` while other threads add to it):
/// on one case of the Skyfocus probe of 2026-12-13 the oracle's set had 82, 78, 80, 78 and 83
/// keys in five runs (work/config-cluster/skyfocus-probe: oracle-flag-verbose.out,
/// oracle-flag-deps.out, oracle-flag-rep{1,2,3}.out), and its 83 equals Blaze's
/// (blaze-flag-verbose.out); the keys that vary are files of an external repository. The sets
/// keep the order in which keys were first added (Java's concurrent sets have no order; only
/// `--experimental_skyfocus_dump_keys=verbose` prints them).
// Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:212 AbstractQueueVisitor.<init>
// Java: com/google/devtools/build/lib/skyframe/SkyframeFocuser.java:85 SkyframeFocuser.focus
pub fn focus(
    evaluator: &Evaluator,
    action_cache: Option<&dyn blaze_exec::actions::cache::action_cache::ActionCache>,
    roots: &IndexSet<SkyKey>,
    leafs: &IndexSet<SkyKey>,
) -> FocusResult {
    let mut m = Marking {
        kept_rdeps: IndexSet::new(),
        kept_deps: IndexSet::new(),
        verification_set: IndexSet::new(),
        verification_set_seen: HashSet::new(),
        queue: VecDeque::new(),
    };
    // All leafs are automatically considered as rdeps.
    m.kept_rdeps.extend(leafs.iter().cloned());
    // All roots are automatically considered as deps (see the Java comment: some roots are
    // re-evaluated on every build and influence how the active directories are evaluated).
    m.kept_deps.extend(roots.iter().cloned());
    // Start traversal from leafs.
    for leaf in leafs {
        m.queue.push_back(Task::Visit(leaf.clone()));
    }
    // BlockingStack: the task queued last runs first.
    while let Some(task) = m.queue.pop_back() {
        match task {
            Task::Visit(key) => visit(evaluator, &mut m, &key),
            Task::CollectVerificationSet(key) => {
                // Java: CollectVerificationSet.run
                if evaluator.skyfocus_get_if_present(&key).is_none() {
                    panic!("NullPointerException: {}", canonical_name(&key));
                }
                for dep in evaluator.skyfocus_direct_deps(&key) {
                    maybe_collect_verification_set(&mut m, dep);
                }
            }
        }
    }
    // Keep the rdeps transitive closure from leafs distinct from the deps.
    let kept_rdeps = m.kept_rdeps;
    let kept_deps: IndexSet<SkyKey> = m
        .kept_deps
        .into_iter()
        .filter(|k| !kept_rdeps.contains(k))
        .collect();
    // Ensure that the verification set doesn't contain any direct deps to build the active
    // directories.
    let verification_set: IndexSet<SkyKey> = m
        .verification_set
        .into_iter()
        .filter(|k| !kept_deps.contains(k))
        .collect();

    let mut rdep_edges_before: i64 = 0;
    let mut rdep_edges_after: i64 = 0;
    // focus.sweep: graph.parallelForEach(...)
    for (key, done) in evaluator.skyfocus_all_keys() {
        if kept_rdeps.contains(&key) {
            continue;
        }
        if kept_deps.contains(&key) {
            // No need to keep the direct deps edges of existing deps (no changes are expected to
            // them), nor the rdep edges that do not point to an rdep reachable (hence,
            // dirty-able) by the active directories.
            evaluator.skyfocus_clear_direct_deps(&key);
            let existing_rdeps = evaluator.skyfocus_reverse_deps_for_done_entry(&key);
            rdep_edges_before += existing_rdeps.len() as i64;
            let mut rdep_edges_kept = 0;
            for rdep in existing_rdeps {
                if kept_rdeps.contains(&rdep) {
                    rdep_edges_kept += 1;
                } else {
                    evaluator.skyfocus_remove_reverse_dep(&key, &rdep);
                }
            }
            rdep_edges_after += rdep_edges_kept;
            // This calls ReverseDepsUtility.consolidateData().
            evaluator.skyfocus_consolidate_reverse_deps(&key);
            continue;
        }
        if verification_set.contains(&key) {
            // Keep the nodes of the verification set (FilesystemValueChecker.getDirtyKeys needs
            // them in the graph), without their rdep edges.
            let rdeps = evaluator.skyfocus_reverse_deps_for_done_entry(&key);
            rdep_edges_before += rdeps.len() as i64;
            for rdep in rdeps {
                evaluator.skyfocus_remove_reverse_dep(&key, &rdep);
            }
            continue;
        }
        if !done {
            // Don't remove undone nodes -- these are nodes that were already in the graph, but
            // invalidated and not evaluated in this current invocation.
            continue;
        }
        if let Some(action_cache) = action_cache
            && let Some(value) = evaluator
                .skyfocus_get_if_present(&key)
                .and_then(|n| n.value)
        {
            for output_exec_path in action_lookup_value_output_exec_paths(&key, &value) {
                action_cache.remove(&output_exec_path);
            }
        }
        evaluator.skyfocus_remove(&key);
    }
    FocusResult {
        roots: roots.clone(),
        leafs: leafs.clone(),
        rdeps: kept_rdeps,
        deps: kept_deps,
        verification_set,
        rdep_edges_before,
        rdep_edges_after,
    }
}

/// `SkyfocusNodeVisitor.run()`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeFocuser.java:151 SkyframeFocuser.SkyfocusNodeVisitor.run
fn visit(evaluator: &Evaluator, m: &mut Marking, key: &SkyKey) {
    let Some(node) = evaluator.skyfocus_get_if_present(key) else {
        // TODO: b/312819241 - handle this gracefully without throwing.
        panic!(
            "IllegalStateException: nodeEntry not found for: {}",
            canonical_name(key)
        );
    };
    if !node.done {
        if node.check_dependencies {
            // When building a new top level target, the updated BUILD_ID precomputed value will
            // invalidate all of its reverse dependencies, and some of them may remain in the
            // CHECK_DEPENDENCIES state: keep them in the graph for a subsequent build.
            m.kept_rdeps.shift_remove(key);
            return;
        }
        panic!(
            "IllegalStateException: nodeEntry not done: {}",
            canonical_name(key)
        );
    }
    let mut rdep_count = 0;
    for rdep in evaluator.skyfocus_reverse_deps_for_done_entry(key) {
        rdep_count += 1;
        if !m.kept_rdeps.insert(rdep.clone()) {
            // Memoization. Already processed.
            continue;
        }
        // Queue a traversal up the graph.
        m.queue.push_back(Task::Visit(rdep));
    }
    // Java: com/google/devtools/build/lib/skyframe/SkyframeFocuser.java:215 SkyframeFocuser.SkyfocusNodeVisitor.run
    if rdep_count > RDEP_WARNING_THRESHOLD {
        blaze_util::server_logger::warning(
            "com.google.devtools.build.lib.skyframe.SkyframeFocuser$SkyfocusNodeVisitor",
            "run",
            &format!(
                "{} has {rdep_count} rdeps, which is more than the threshold at \
                 {RDEP_WARNING_THRESHOLD}.",
                canonical_name(key)
            ),
            None,
        );
    }

    let mut dep_count = 0;
    for dep in evaluator.skyfocus_direct_deps(key) {
        dep_count += 1;
        if !m.kept_deps.insert(dep.clone()) {
            // Memoization. Already processed.
            continue;
        }
        maybe_collect_verification_set(m, dep.clone());
        // This is necessary to keep the action inputs encapsulated by a NestedSet. Otherwise,
        // those inputs will be missing (ActionExecutionFunction#lookupInput gets a transitive
        // dep without adding a SkyframeDependency on it).
        if let Some(nested_set_key) = dep.downcast::<blaze_sky_exec::keys::ArtifactNestedSetKey>() {
            for a in nested_set_key.0.to_list().iter() {
                let a_key = blaze_sky_exec::keys::artifact_key(a);
                if m.kept_deps.insert(a_key.clone()) {
                    maybe_collect_verification_set(m, a_key);
                }
            }
        }
    }
    // Java: com/google/devtools/build/lib/skyframe/SkyframeFocuser.java:243 SkyframeFocuser.SkyfocusNodeVisitor.run
    if dep_count > DEP_WARNING_THRESHOLD {
        blaze_util::server_logger::warning(
            "com.google.devtools.build.lib.skyframe.SkyframeFocuser$SkyfocusNodeVisitor",
            "run",
            &format!(
                "{} has {dep_count} deps, which is more than the threshold at \
                 {DEP_WARNING_THRESHOLD}.",
                canonical_name(key)
            ),
            None,
        );
    }
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeFocuser.java:53 SkyframeFocuser.RDEP_WARNING_THRESHOLD
const RDEP_WARNING_THRESHOLD: usize = 10_000;
// Java: com/google/devtools/build/lib/skyframe/SkyframeFocuser.java:54 SkyframeFocuser.DEP_WARNING_THRESHOLD
const DEP_WARNING_THRESHOLD: usize = 10_000;

/// `SkyfocusNodeVisitor.maybeCollectVerificationSet(k)`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeFocuser.java:218 SkyframeFocuser.SkyfocusNodeVisitor.maybeCollectVerificationSet
fn maybe_collect_verification_set(m: &mut Marking, k: SkyKey) {
    if m.kept_rdeps.contains(&k) {
        // In the active directories reverse TC, already visited.
        return;
    }
    if is_verification_set_key_type(&k) {
        m.verification_set.insert(k);
        return;
    }
    if !m.verification_set_seen.insert(k.clone()) {
        // Already visited.
        return;
    }
    m.queue.push_back(Task::CollectVerificationSet(k));
}

/// The exec paths of the outputs of the actions of `value` when it is an `ActionLookupValue`
/// (Java: `inMemoryNodeEntry.getValue() instanceof ActionLookupValue alv`).
fn action_lookup_value_output_exec_paths(
    key: &SkyKey,
    value: &blaze_skyframe::SkyValue,
) -> Vec<String> {
    let actions = crate::execution_seam::action_lookup_value_actions(key, value);
    let mut paths = Vec::new();
    for a in actions {
        for output in a.get_outputs() {
            paths.push(output.get_exec_path_string().to_string());
        }
    }
    paths
}

/// A `FileStateKey` (Java: the `RootedPath` itself) with its Java `hashCode()`:
/// `31 * root.hashCode() + rootRelativePath.hashCode()`, a path root hashing as its path's
/// fragment (`Path.hashCode`, `PathFragment.hashCode`: the normalized path string).
// Java: com/google/devtools/build/lib/vfs/RootedPath.java:64 RootedPath.<init>
#[derive(PartialEq, Eq)]
struct JavaRootedPath(FileStateKey);

impl blaze_query_engine::java_concurrent_hash_map::JavaHashCode for JavaRootedPath {
    fn java_hash_code(&self) -> i32 {
        use blaze_query_engine::java_concurrent_hash_map::java_internal_string_hash_code;
        let rooted_path = self.0.argument();
        let root_hash_code = match rooted_path.get_root().as_path() {
            // Java: com/google/devtools/build/lib/vfs/Root.java:167 Root.PathRoot.hashCode
            Some(path) => java_internal_string_hash_code(path.get_path_string()),
            // `FileSystem` does not override `hashCode`: its identity hash code, with the
            // accepted stand-in.
            // Java: com/google/devtools/build/lib/vfs/Root.java:256 Root.AbsoluteRoot.hashCode
            None => 31i32.wrapping_add(blaze_analysis::java_hash_codes::identity_hash_code(
                &**rooted_path.get_root().get_file_system(),
            ) as i32),
        };
        31i32
            .wrapping_mul(root_hash_code)
            .wrapping_add(java_internal_string_hash_code(
                rooted_path.get_root_relative_path().get_path_string(),
            ))
    }

    fn java_class_name(&self) -> &str {
        "com.google.devtools.build.lib.vfs.RootedPath"
    }
}

/// The iteration order of `Sets.newConcurrentHashSet()` (a `new ConcurrentHashMap<>()`) after
/// adding `keys`, which `ImmutableSet.copyOf` / `ImmutableSet.Builder.addAll` keep.
///
/// PORT: java-hash-order. Java adds the keys from `InMemoryGraph.parallelForEach` threads; the
/// order of the map depends only on the hash codes, except within one bin, where the model keeps
/// the graph's order.
fn concurrent_hash_set_order(keys: IndexSet<FileStateKey>) -> IndexSet<FileStateKey> {
    let mut set: blaze_query_engine::java_concurrent_hash_map::JavaConcurrentHashMap<
        JavaRootedPath,
        (),
    > = blaze_query_engine::java_concurrent_hash_map::JavaConcurrentHashMap::new();
    for key in keys {
        set.put_if_absent(JavaRootedPath(key), ());
    }
    set.keys().map(|k| k.0.clone()).collect()
}

/// `SkyfocusExecutor.prepareActiveDirectories(...)`: the new state when the active directories
/// were updated, `None` otherwise.
// Java: com/google/devtools/build/lib/skyframe/SkyfocusExecutor.java:63 SkyfocusExecutor.prepareActiveDirectories
pub fn prepare_active_directories(
    top_level_target_labels: &IndexSet<Label>,
    active_directories_matcher: Option<&PathFragmentPrefixTrie>,
    evaluator: &Evaluator,
    skyfocus_state: &SkyfocusState,
    package_manager: &dyn blaze_sky_loading::package_manager::CachingPackageLocator,
    pkg_locator: &PathPackageLocator,
    event_handler: &dyn ExtendedEventHandler,
) -> Option<SkyfocusState> {
    blaze_util::check_state!(
        !top_level_target_labels.is_empty(),
        "Cannot prepare active directories without top level targets to focus on."
    );
    let mut focused_target_labels = skyfocus_state.focused_target_labels.clone();
    // Persist previous focused labels.
    focused_target_labels.extend(top_level_target_labels.iter().cloned());
    let options = skyfocus_state.options();
    let mut new_active_directories: IndexSet<FileStateKey> = IndexSet::new();
    let (active_directories_type, active_directories) = if options.active_directories.is_empty()
        && skyfocus_state.active_directories_type == ActiveDirectoriesType::Derived
    {
        // Automatically derive the active directories from the targets being built.
        event_handler.handle(&Event::info(
            "Skyfocus: automatically deriving active directories.",
        ));
        let top_level_target_packages: HashSet<PathFragment> = top_level_target_labels
            .iter()
            .map(|l| l.get_package_fragment().clone())
            .collect();
        // For each FSK, add to the active directories if the FSK's parent dir shares the same
        // package as one of the top level targets.
        for (key, done) in evaluator.skyfocus_all_keys() {
            let Some(file_state_key) = key.downcast::<FileStateKey>() else {
                continue;
            };
            blaze_util::check_state!(
                done,
                "FileState node is not done. This is an internal inconsistency."
            );
            let value = evaluator
                .skyfocus_get_if_present(&key)
                .and_then(|n| n.value)
                .expect("a done FileState node has a value");
            let file_state_value = value
                .downcast_ref::<blaze_sky_loading::actions::FileStateValue>()
                .expect("FILE_STATE value");
            if *file_state_value
                == blaze_sky_loading::actions::FileStateValue::NONEXISTENT_FILE_STATE_NODE
            {
                continue;
            }

            if let Some(active_directories_matcher) = active_directories_matcher {
                // Check if the file belongs to the given active directories prefixes.
                // Java: com/google/devtools/build/lib/skyframe/SkyfocusExecutor.java:116 SkyfocusExecutor.prepareActiveDirectories
                if active_directories_matcher
                    .includes(file_state_key.argument().get_root_relative_path())
                {
                    new_active_directories.insert(file_state_key.clone());
                }
                continue;
            }

            // If project directories are not defined, check if the file belongs to the
            // package of a top level target being built.
            let mut curr_path = Some(file_state_key.argument().get_root_relative_path().clone());
            while let Some(path) = curr_path {
                let package_id = PackageIdentifier::create(MAIN.clone(), path.clone());
                // packageManager.isPackage(eventHandler, id) is
                // `getBuildFileForPackage(packageName) != null` (deleted packages, then the
                // package path with the syscall cache; no ignored-prefix check in either).
                // Java: com/google/devtools/build/lib/skyframe/SkyframePackageManager.java:90 SkyframePackageManager.isPackage
                if package_manager
                    .get_build_file_for_package(&package_id)
                    .is_some()
                {
                    if top_level_target_packages.contains(&path) {
                        new_active_directories.insert(file_state_key.clone());
                    }
                    break;
                }
                // traverse up the path until we find a valid package
                curr_path = path.get_parent_directory();
            }
        }
        if !skyfocus_state.forced_rerun
            && new_active_directories
                .iter()
                .all(|k| skyfocus_state.active_directories.contains(k))
            && top_level_target_labels
                .iter()
                .all(|l| skyfocus_state.focused_target_labels.contains(l))
        {
            // Already focused on a superset of the active directories, no need to do anything.
            return None;
        }
        let new_active_directories = concurrent_hash_set_order(new_active_directories);
        // Only persist previously derived active directories. If they were user defined,
        // overwrite them.
        let mut active: IndexSet<FileStateKey> =
            if skyfocus_state.active_directories_type == ActiveDirectoriesType::Derived {
                skyfocus_state.active_directories.clone()
            } else {
                IndexSet::new()
            };
        active.extend(new_active_directories);
        (ActiveDirectoriesType::Derived, active)
    } else {
        if options.active_directories.is_empty() && !skyfocus_state.forced_rerun {
            // No command line request to update the active directories; return early.
            return None;
        }
        // User is setting a new explicit active directories from the command line option. This
        // will override any previously defined active directories.
        let package_root = pkg_locator.get_path_entries()[0].clone();
        let mut active_directories_rooted_paths: IndexSet<RootedPath> = IndexSet::new();
        for k in options
            .active_directories
            .iter()
            .map(String::as_str)
            // The Bzlmod lockfile can be created after a build without having existed before and
            // must always be kept in the active directories if it is used.
            .chain(std::iter::once(MODULE_LOCKFILE_NAME.get_path_string()))
        {
            active_directories_rooted_paths.insert(to_file_state_key(&package_root, k));
        }
        if let Some(output_base) = pkg_locator.get_output_base() {
            active_directories_rooted_paths.insert(RootedPath::to_rooted_path(
                Root::from_path(output_base.clone()),
                &MODULE_LOCKFILE_NAME,
            ));
        }
        for (key, _) in evaluator.skyfocus_all_keys() {
            if let Some(file_state_key) = key.downcast::<FileStateKey>()
                && active_directories_rooted_paths.contains(file_state_key.argument())
            {
                new_active_directories.insert(file_state_key.clone());
            }
        }
        let missing: Vec<String> = active_directories_rooted_paths
            .iter()
            .filter(|r| !new_active_directories.contains(&FileStateKey::key((*r).clone())))
            .map(|r| r.get_root_relative_path().to_string())
            .collect();
        if !missing.is_empty() {
            event_handler.handle(&Event::warn(format!(
                "{} files were not found in the transitive closure, and so they are not included \
                 in the active directories. They are: {}",
                missing.len(),
                missing.join(", ")
            )));
        }
        if (options.active_directories.is_empty()
            || skyfocus_state.active_directories == new_active_directories)
            && top_level_target_labels
                .iter()
                .all(|l| skyfocus_state.focused_target_labels.contains(l))
        {
            if skyfocus_state.forced_rerun {
                new_active_directories.extend(skyfocus_state.active_directories.iter().cloned());
            } else {
                return None;
            }
        }
        // ImmutableSet.copyOf(newActiveDirectories): the concurrent set's order.
        (
            ActiveDirectoriesType::UserDefined,
            concurrent_hash_set_order(new_active_directories),
        )
    };
    event_handler.handle(&Event::info("Updated active directories successfully."));
    Some(SkyfocusState {
        focused_target_labels,
        active_directories_type,
        active_directories,
        ..skyfocus_state.clone()
    })
}

/// `SkyfocusExecutor.execute(activeDirectories, evaluator, eventHandler, actionCache)`.
// Java: com/google/devtools/build/lib/skyframe/SkyfocusExecutor.java:230 SkyfocusExecutor.execute
pub fn execute(
    active_directories: &IndexSet<FileStateKey>,
    evaluator: &Evaluator,
    event_handler: &dyn ExtendedEventHandler,
    action_cache: Option<&dyn blaze_exec::actions::cache::action_cache::ActionCache>,
) -> FocusResult {
    let roots = evaluator.get_latest_top_level_evaluations();
    blaze_util::check_state!(
        !roots.is_empty(),
        "Skyfocus needs roots, so it can't be null or empty."
    );
    let mut leafs: IndexSet<SkyKey> = IndexSet::new();
    // TODO: b/312819241 - BUILD_ID is necessary for build correctness of volatile actions, like
    // stamping, but retains a lot of memory.
    leafs.insert(SkyKey::new(
        blaze_sky_loading::precomputed::BUILD_ID.get_key(),
    ));
    leafs.extend(active_directories.iter().cloned().map(SkyKey::new));
    event_handler.handle(&Event::info(format!(
        "Focusing on {} roots, {} leafs... (use --experimental_skyfocus_dump_keys to show them)",
        roots.len(),
        leafs.len()
    )));
    focus(evaluator, action_cache, &roots, &leafs)
}

/// `SkyframeExecutor.runSkyfocus(topLevelTargets, activeDirectoriesMatcher, reporter,
/// actionCache, options)`, at the end of a successful build.
///
/// PORT: not applicable, 2026-12-04 (docs/not-ported.md): `--experimental_skyfocus_dump_post_gc_stats`
/// reports the JVM heap before and after focusing (`System.gc()`, `getHeapSize`); Blaze accepts
/// the flag, leaves the `Heap` line out and warns once. `System.gc()` is
/// `blaze_util::system_gc::system_gc`; `PooledInterner.shrinkAll()` (memory only) has no port.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4687 SkyframeExecutor.runSkyfocus
pub fn run_skyfocus(
    executor: &crate::skyframe_executor::SkyframeExecutor,
    incremental: &crate::incremental::SkyframeIncrementalState,
    top_level_targets: &IndexSet<Label>,
    active_directories_matcher: Option<&PathFragmentPrefixTrie>,
    reporter: &dyn ExtendedEventHandler,
    out: &mut dyn std::io::Write,
    action_cache: Option<&dyn blaze_exec::actions::cache::action_cache::ActionCache>,
) {
    let skyfocus_state = incremental.skyfocus().state.clone();
    if !skyfocus_state.enabled || top_level_targets.is_empty() {
        return;
    }
    let evaluator = executor.get_evaluator();
    let before_node_count = evaluator.get_values().len() as i64;
    if skyfocus_state.options().dump_post_gc_stats {
        // we have to gc once here to get an accurate reading on the exact work Skyfocus is
        // doing.
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4703 SkyframeExecutor.runSkyfocus
        blaze_util::system_gc::system_gc();
        // PORT: not applicable, 2026-12-04, see docs/not-ported.md ("What Blaze does at such a
        // site"): the before and after `Heap` readings (getHeapSize after System.gc()) are left
        // out; the node and action-cache metric lines stay.
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4700 SkyframeExecutor.runSkyfocus
        reporter.handle(&Event::warn(
            "--experimental_skyfocus_dump_post_gc_stats has no effect in Blaze: it reports the JVM \
             heap after a garbage collection",
        ));
    }
    let before_action_cache_entries = action_cache.map_or(0, |c| c.size() as i64);
    let dump_keys_option = skyfocus_state.options().dump_keys;
    let sky_function_count_before = if dump_keys_option != SkyfocusDumpOption::NONE {
        get_sky_function_name_count(evaluator)
    } else {
        Vec::new()
    };
    let Some(new_skyfocus_state) = prepare_active_directories(
        top_level_targets,
        active_directories_matcher,
        evaluator,
        &skyfocus_state,
        executor.get_package_manager().as_ref(),
        executor.get_package_locator(),
        reporter,
    ) else {
        return;
    };
    // Run Skyfocus!
    let focus_result = execute(
        &new_skyfocus_state.active_directories,
        evaluator,
        reporter,
        action_cache,
    );
    let new_state = SkyfocusState {
        frontier_set: focus_result.deps.clone(),
        verification_set: focus_result.verification_set.clone(),
        ..new_skyfocus_state
    };
    incremental.skyfocus().state = new_state.clone();
    // Shouldn't result in an empty graph.
    blaze_util::check_state!(
        !focus_result.deps.is_empty(),
        "FocusResult deps should not be empty"
    );
    blaze_util::check_state!(
        !focus_result.rdeps.is_empty(),
        "FocusResults rdeps should not be empty"
    );
    // Now that the graph has dropped nodes, run a GC to reclaim some memory.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4755 SkyframeExecutor.runSkyfocus
    blaze_util::system_gc::system_gc();
    // PooledInterner.shrinkAll(): memory only, no port.
    dump_skyfocus_keys(
        dump_keys_option,
        reporter,
        out,
        &focus_result,
        evaluator,
        &sky_function_count_before,
    );
    if new_state.options().dump_keys != SkyfocusDumpOption::NONE {
        report_metric_change(
            reporter,
            "Rdep edges",
            focus_result.rdep_edges_before,
            focus_result.rdep_edges_after,
        );
        report_metric_change(
            reporter,
            "Node count",
            before_node_count,
            evaluator.get_values().len() as i64,
        );
        if let Some(action_cache) = action_cache {
            report_metric_change(
                reporter,
                "Action cache count",
                before_action_cache_entries,
                action_cache.size() as i64,
            );
        }
    }
    // if (dumpPostGcStats) reportMetricChange(reporter, "Heap", ...): left out.
    // PORT: not applicable, 2026-12-04, see docs/not-ported.md (the warning above).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4787 SkyframeExecutor.runSkyfocus
}

/// `reportMetricChange(eventHandler, prefix, before, after, Long::toString)`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4825 SkyframeExecutor.reportMetricChange
fn report_metric_change(
    event_handler: &dyn ExtendedEventHandler,
    prefix: &str,
    before: i64,
    after: i64,
) {
    blaze_util::check_state!(!prefix.is_empty(), "A prefix must be specified.");
    let mut message = format!("{prefix}: {before} -> {after}");
    if before > 0 {
        let change = (before - after) as f64 / before as f64 * 100.0;
        // String.format("%+.2f%%", -change)
        message.push_str(&format!(" ({:+.2}%)", -change));
    }
    event_handler.handle(&Event::info(message));
}

/// `getSkyFunctionNameCount(graph)`: the number of nodes of each function, highest count first
/// (`Multisets.copyHighestCountFirst`, a stable sort of the multiset's entries).
///
/// PORT: java-hash-order. The entries of Java's `ConcurrentHashMultiset` (a `ConcurrentHashMap`
/// keyed by `SkyFunctionName`, whose `hashCode()` is the name's) come in that map's order, which
/// decides the order of equal counts; the model puts the names in the order the graph's nodes are
/// visited (Java's `parallelForEach` order, itself not fixed, only matters within one bin).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4898 SkyframeExecutor.getSkyFunctionNameCount
fn get_sky_function_name_count(evaluator: &Evaluator) -> Vec<(String, i64)> {
    let mut counts: blaze_query_engine::java_concurrent_hash_map::JavaConcurrentHashMap<
        String,
        i64,
    > = blaze_query_engine::java_concurrent_hash_map::JavaConcurrentHashMap::new();
    for (key, _) in evaluator.skyfocus_all_keys() {
        let name = key.function_name().0.to_string();
        match counts.get_mut(&name) {
            Some(c) => *c += 1,
            None => {
                counts.put_if_absent(name, 1);
            }
        }
    }
    let mut entries: Vec<(String, i64)> = counts.entries().map(|(k, v)| (k.clone(), *v)).collect();
    entries.sort_by(|a, b| b.1.cmp(&a.1));
    entries
}

/// `dumpSkyfocusKeys(dumpKeysOption, reporter, focusResult, graph, skyFunctionNameCountsBefore)`.
///
/// `out` is `reporter.getOutErr().getOutputStream()`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4851 SkyframeExecutor.dumpSkyfocusKeys
fn dump_skyfocus_keys(
    dump_keys_option: SkyfocusDumpOption,
    reporter: &dyn ExtendedEventHandler,
    out: &mut dyn std::io::Write,
    focus_result: &FocusResult,
    evaluator: &Evaluator,
    sky_function_name_counts_before: &[(String, i64)],
) {
    if dump_keys_option == SkyfocusDumpOption::VERBOSE {
        let mut lines: Vec<String> = Vec::new();
        lines.push(format!("Roots kept: {}", focus_result.roots.len()));
        lines.extend(focus_result.roots.iter().map(canonical_name));
        lines.push(format!(
            "Leafs (including active directories) kept: {}",
            focus_result.leafs.len()
        ));
        lines.extend(
            focus_result
                .leafs
                .iter()
                .map(|k| format!("leaf: {}", canonical_name(k))),
        );
        lines.push(format!("Rdeps kept: {}", focus_result.rdeps.len()));
        lines.extend(focus_result.rdeps.iter().map(canonical_name));
        lines.push(format!("Deps kept: {}", focus_result.deps.len()));
        lines.extend(focus_result.deps.iter().map(canonical_name));
        lines.push(format!(
            "Verification set: {}",
            focus_result.verification_set.len()
        ));
        lines.extend(focus_result.verification_set.iter().map(canonical_name));
        for line in lines {
            let _ = writeln!(out, "{line}");
        }
        let _ = out.flush();
    } else if dump_keys_option == SkyfocusDumpOption::COUNT {
        reporter.handle(&Event::info(format!(
            "Roots kept: {}",
            focus_result.roots.len()
        )));
        reporter.handle(&Event::info(format!(
            "Leafs kept: {}",
            focus_result.leafs.len()
        )));
        reporter.handle(&Event::info(format!(
            "Rdeps kept: {}",
            focus_result.rdeps.len()
        )));
        reporter.handle(&Event::info(format!(
            "Deps kept: {}",
            focus_result.deps.len()
        )));
        reporter.handle(&Event::info(format!(
            "Verification set: {}",
            focus_result.verification_set.len()
        )));
        let after = get_sky_function_name_count(evaluator);
        for (name, before_count) in sky_function_name_counts_before {
            let after_count = after.iter().find(|(n, _)| n == name).map_or(0, |(_, c)| *c);
            report_metric_change(reporter, name, *before_count, after_count);
        }
    }
}

#[cfg(test)]
mod skyframe_focuser_test {
    //! Port of `SkyframeFocuserTest`.
    //!
    //! Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFocuserTest.java

    use super::*;
    use blaze_skyframe::{EvaluatorBuilder, Key, SkyFunctionName};
    use std::collections::BTreeSet;

    /// `SkyKeyWithSkyKeyInterner`: a `SkyFunctionName.FOR_TESTING` key over a string.
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct TestKey(&'static str);
    impl Key for TestKey {
        type Value = String;
        const FUNCTION: SkyFunctionName = SkyFunctionName("FOR_TESTING");
        const HERMETICITY: blaze_skyframe::FunctionHermeticity =
            blaze_skyframe::FunctionHermeticity::Hermetic;
    }

    fn key(name: &'static str) -> SkyKey {
        SkyKey::new(TestKey(name))
    }

    /// `skyframeExecutor.getEvaluator()`: an evaluator that keeps edges.
    fn graph() -> Evaluator {
        EvaluatorBuilder::new().keep_edges(true).build()
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFocuserTest.java:285 SkyframeFocuserTest.createEdgesAndMarkDone
    fn create_edges_and_mark_done(
        graph: &Evaluator,
        k: &SkyKey,
        deps: &[SkyKey],
        rdeps: &[SkyKey],
    ) {
        graph.create_edges_and_mark_done_for_testing(k, deps, rdeps, Arc::new("unused".to_owned()));
    }

    fn set(keys: &[&SkyKey]) -> IndexSet<SkyKey> {
        keys.iter().map(|k| (*k).clone()).collect()
    }

    fn names(keys: impl IntoIterator<Item = SkyKey>) -> BTreeSet<String> {
        keys.into_iter().map(|k| format!("{k:?}")).collect()
    }

    fn values_keys(graph: &Evaluator) -> BTreeSet<String> {
        names(graph.get_values().into_keys())
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFocuserTest.java:57 SkyframeFocuserTest.testFocus_emptyInputsReturnsEmptyResult
    #[test]
    fn test_focus_empty_inputs_returns_empty_result() {
        let graph = graph();
        let focus_result = focus(&graph, None, &IndexSet::new(), &IndexSet::new());
        assert!(focus_result.deps.is_empty());
        assert!(focus_result.rdeps.is_empty());
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFocuserTest.java:67 SkyframeFocuserTest.testFocus_keepsLeafs
    #[test]
    fn test_focus_keeps_leafs() {
        let graph = graph();
        let (cat, dog) = (key("cat"), key("dog"));
        create_edges_and_mark_done(&graph, &cat, &[], &[]);
        create_edges_and_mark_done(&graph, &dog, &[], &[]);
        let focus_result = focus(&graph, None, &IndexSet::new(), &set(&[&cat, &dog]));
        assert!(focus_result.deps.is_empty());
        assert_eq!(names(focus_result.rdeps), names([cat.clone(), dog.clone()]));
        assert_eq!(values_keys(&graph), names([cat, dog]));
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFocuserTest.java:89 SkyframeFocuserTest.testFocus_dropsUnreachableNodesFromLeafs
    #[test]
    fn test_focus_drops_unreachable_nodes_from_leafs() {
        let graph = graph();
        let (cat, dog) = (key("cat"), key("dog"));
        create_edges_and_mark_done(&graph, &cat, &[], &[]);
        create_edges_and_mark_done(&graph, &dog, &[], &[]);
        // dog is unreachable
        let focus_result = focus(&graph, None, &IndexSet::new(), &set(&[&cat]));
        assert!(focus_result.deps.is_empty());
        assert_eq!(names(focus_result.rdeps), names([cat.clone()]));
        assert_eq!(values_keys(&graph), names([cat]));
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFocuserTest.java:111 SkyframeFocuserTest.testFocus_keepsReverseDepOfLeafs
    #[test]
    fn test_focus_keeps_reverse_dep_of_leafs() {
        let graph = graph();
        let (cat, dog) = (key("cat"), key("dog"));
        create_edges_and_mark_done(&graph, &cat, &[], std::slice::from_ref(&dog));
        create_edges_and_mark_done(&graph, &dog, &[], &[]);
        // dog is cat's rdep
        let focus_result = focus(&graph, None, &IndexSet::new(), &set(&[&cat]));
        assert!(focus_result.deps.is_empty());
        assert_eq!(names(focus_result.rdeps), names([cat.clone(), dog.clone()]));
        assert_eq!(values_keys(&graph), names([cat, dog]));
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFocuserTest.java:132 SkyframeFocuserTest.testFocus_keepsRoots
    #[test]
    fn test_focus_keeps_roots() {
        let graph = graph();
        let (cat, dog) = (key("cat"), key("dog"));
        create_edges_and_mark_done(&graph, &cat, &[], &[]);
        create_edges_and_mark_done(&graph, &dog, &[], &[]);
        let focus_result = focus(&graph, None, &set(&[&cat, &dog]), &IndexSet::new());
        assert_eq!(names(focus_result.deps), names([cat.clone(), dog.clone()]));
        assert!(focus_result.rdeps.is_empty());
        assert_eq!(values_keys(&graph), names([cat, dog]));
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFocuserTest.java:153 SkyframeFocuserTest.testFocus_dropsUnreachableFromRoots
    #[test]
    fn test_focus_drops_unreachable_from_roots() {
        let graph = graph();
        let (cat, dog) = (key("cat"), key("dog"));
        create_edges_and_mark_done(&graph, &cat, &[], &[]);
        create_edges_and_mark_done(&graph, &dog, &[], &[]);
        let focus_result = focus(&graph, None, &set(&[&cat]), &IndexSet::new());
        assert_eq!(names(focus_result.deps), names([cat.clone()]));
        assert!(focus_result.rdeps.is_empty());
        assert_eq!(values_keys(&graph), names([cat]));
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFocuserTest.java:174 SkyframeFocuserTest.testFocus_keepDirectDepsOfRdepTransitiveClosure
    #[test]
    fn test_focus_keep_direct_deps_of_rdep_transitive_closure() {
        let graph = graph();
        let cat = key("cat");
        let dog = key("dog");
        let civet = key("civet");
        let hamster = key("hamster");
        let fish = key("fish");
        let bird = key("bird");
        let monkey = key("monkey");
        // Graph:
        //
        // monkey (isolated)
        //
        //    /-> fish -> bird
        // cat -> dog -> civet*
        //          \-> hamster
        //
        // *Only civet in the active directories.
        create_edges_and_mark_done(&graph, &civet, &[], std::slice::from_ref(&dog));
        create_edges_and_mark_done(&graph, &hamster, &[], std::slice::from_ref(&dog));
        create_edges_and_mark_done(
            &graph,
            &dog,
            &[civet.clone(), hamster.clone()],
            std::slice::from_ref(&cat),
        );
        create_edges_and_mark_done(&graph, &bird, &[], std::slice::from_ref(&fish));
        create_edges_and_mark_done(
            &graph,
            &fish,
            std::slice::from_ref(&bird),
            std::slice::from_ref(&cat),
        );
        create_edges_and_mark_done(&graph, &cat, &[dog.clone(), fish.clone()], &[]);
        create_edges_and_mark_done(&graph, &monkey, &[], &[]);

        let focus_result = focus(&graph, None, &set(&[&cat]), &set(&[&civet]));
        assert_eq!(
            names(focus_result.deps),
            names([hamster.clone(), fish.clone()])
        );
        assert_eq!(
            names(focus_result.rdeps),
            names([civet.clone(), dog.clone(), cat.clone()])
        );
        // no monkey (isolated) and bird (indirect dep)
        assert_eq!(values_keys(&graph), names([hamster, fish, civet, dog, cat]));
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFocuserTest.java:216 SkyframeFocuserTest.testFocus_removeActionCacheEntries
    #[test]
    #[ignore = "needs ActionsTestUtil.NullAction (a test action with one output) and BasicActionLookupValue graph values; neither has a Rust counterpart (the focuser finds action lookup values by their function: crate::execution_seam::action_lookup_value_actions)"]
    fn test_focus_remove_action_cache_entries() {}
}
