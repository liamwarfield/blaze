//! Ports of `skyframe/ArtifactConflictFinder.java`, `actions/MapBasedActionGraph.java` and the
//! conflict half of `actions/Actions.java` (`findArtifactPrefixConflicts`,
//! `isRunfilesArtifactPair`, `canBeSharedLogForPotentialFalsePositives`).
//!
//! PORT: `MapBasedActionGraph` and `Actions` belong to `lib/actions` (`blaze_actions`); they are
//! kept here, with their only caller, until that crate takes them.

use std::collections::HashMap;

use blaze_actions::actions::artifact::OwnerlessArtifactWrapper;
use blaze_actions::{ActionKeyContext, ActionRef, Artifact};
use blaze_skyframe::Interrupted;
use blaze_vfs::PathFragment;

use crate::action_conflict_exception::{ActionConflictException, ActionConflicts};

/// What `MutableActionGraph.registerAction` throws.
#[derive(Debug)]
pub enum RegisterActionError {
    /// `ActionConflictException`.
    ActionConflict(ActionConflictException),
    /// `InterruptedException`.
    Interrupted,
}

/// An action graph that resolves generating actions by looking them up in a map.
// Java: com/google/devtools/build/lib/actions/MapBasedActionGraph.java:25 MapBasedActionGraph
// Java: com/google/devtools/build/lib/actions/MutableActionGraph.java:22 MutableActionGraph
pub struct MapBasedActionGraph<'a> {
    action_key_context: &'a ActionKeyContext,
    generating_action_map: HashMap<OwnerlessArtifactWrapper, ActionRef>,
}

impl<'a> MapBasedActionGraph<'a> {
    // Java: com/google/devtools/build/lib/actions/MapBasedActionGraph.java:30 MapBasedActionGraph.<init>
    pub fn new(action_key_context: &'a ActionKeyContext) -> Self {
        Self::with_size_hint(action_key_context, /* size_hint= */ 16)
    }

    // Java: com/google/devtools/build/lib/actions/MapBasedActionGraph.java:33 MapBasedActionGraph.<init>
    pub fn with_size_hint(action_key_context: &'a ActionKeyContext, size_hint: usize) -> Self {
        MapBasedActionGraph {
            action_key_context,
            generating_action_map: HashMap::with_capacity(size_hint),
        }
    }

    // Java: com/google/devtools/build/lib/actions/MapBasedActionGraph.java:41 MapBasedActionGraph.getGeneratingAction
    pub fn get_generating_action(&self, artifact: &Artifact) -> Option<&ActionRef> {
        self.generating_action_map
            .get(&OwnerlessArtifactWrapper(artifact.clone()))
    }

    /// Attempts to register the action. If any of the action's outputs already has a generating
    /// action, and the two actions are not compatible, then an `ActionConflictException` is
    /// thrown. The internal data structure may be partially modified when that happens; it is
    /// not guaranteed that all potential conflicts are detected, but at least one of them is.
    // Java: com/google/devtools/build/lib/actions/MapBasedActionGraph.java:46 MapBasedActionGraph.registerAction
    pub fn register_action(&mut self, action: &ActionRef) -> Result<(), RegisterActionError> {
        register_action_in(
            &mut self.generating_action_map,
            self.action_key_context,
            action,
        )
    }

    // Java: com/google/devtools/build/lib/actions/MapBasedActionGraph.java:66 MapBasedActionGraph.getSize
    pub fn get_size(&self) -> i32 {
        self.generating_action_map.len() as i32
    }
}

/// `MapBasedActionGraph.registerAction` over a generating-action map and an action key context
/// (the map of a [`MapBasedActionGraph`], or the incremental conflict finder's shared map).
// Java: com/google/devtools/build/lib/actions/MapBasedActionGraph.java:46 MapBasedActionGraph.registerAction
pub(crate) fn register_action_in(
    generating_action_map: &mut HashMap<OwnerlessArtifactWrapper, ActionRef>,
    action_key_context: &ActionKeyContext,
    action: &ActionRef,
) -> Result<(), RegisterActionError> {
    for artifact in action.get_outputs() {
        // putIfAbsent
        let previous_action =
            match generating_action_map.entry(OwnerlessArtifactWrapper(artifact.clone())) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(action.clone());
                    None
                }
                std::collections::hash_map::Entry::Occupied(e) => Some(e.get().clone()),
            };
        if let Some(previous_action) = previous_action
            && !std::sync::Arc::ptr_eq(&previous_action, action)
        {
            if can_be_shared_log_for_potential_false_positives(
                action_key_context,
                action,
                &previous_action,
            )? {
                // All outputs can be shared. No need to register the remaining outputs.
                return Ok(());
            }
            // TODO(blaze-configurability-team): May be possible to do some inspection here
            // and provide advice on possible known-common reasons for conflicts.
            // e.g. If only config diffs where one is missing TestOptions:
            //   --trim_test_configuration or, if the --platforms differ but have same
            //   shortname
            return Err(RegisterActionError::ActionConflict(
                ActionConflictException::create(
                    action_key_context,
                    &artifact,
                    &previous_action,
                    action,
                ),
            ));
        }
    }
    Ok(())
}

impl From<blaze_collect::command_line_item::InterruptedException> for RegisterActionError {
    fn from(_: blaze_collect::command_line_item::InterruptedException) -> Self {
        RegisterActionError::Interrupted
    }
}

/// `Actions.canBeSharedLogForPotentialFalsePositives` (blaze_analysis `actions_util`).
// Java: com/google/devtools/build/lib/actions/Actions.java:125 Actions.canBeSharedLogForPotentialFalsePositives
fn can_be_shared_log_for_potential_false_positives(
    action_key_context: &ActionKeyContext,
    action_a: &ActionRef,
    action_b: &ActionRef,
) -> Result<bool, blaze_collect::command_line_item::InterruptedException> {
    blaze_analysis::rule::actions_util::can_be_shared_log_for_potential_false_positives(
        action_key_context,
        action_a,
        action_b,
    )
}

/// The conflicts `findAndStoreArtifactConflicts` found and the size of the action graph.
// Java: com/google/devtools/build/lib/skyframe/ArtifactConflictFinder.java:147 ArtifactConflictFinder.ActionConflictsAndStats
// PORT: skipped (rust-idiom), the compact constructor only rejects a null map, which Rust cannot hold: ArtifactConflictFinder.ActionConflictsAndStats.<init>
pub struct ActionConflictsAndStats {
    conflicts: ActionConflicts,
    output_artifact_count: i32,
}

impl ActionConflictsAndStats {
    // Java: com/google/devtools/build/lib/skyframe/ArtifactConflictFinder.java:154 ArtifactConflictFinder.ActionConflictsAndStats.create
    pub(crate) fn create(conflicts: ActionConflicts, output_artifact_count: i32) -> Self {
        ActionConflictsAndStats {
            conflicts,
            output_artifact_count,
        }
    }

    pub fn conflicts(&self) -> &ActionConflicts {
        &self.conflicts
    }

    pub fn output_artifact_count(&self) -> i32 {
        self.output_artifact_count
    }
}

/// Find conflicts between generated artifacts. There are two ways to have conflicts. First, if
/// two (unshareable) actions generate the same output artifact, this will result in an
/// `ActionConflictException`. Second, if one action generates an artifact whose path is a prefix
/// of another artifact's path, those two artifacts cannot exist simultaneously in the output
/// tree. This causes an `ActionConflictException`.
///
/// This method must be called if a new action was added to the graph this build, so whenever a
/// new configured target was analyzed this build. It is somewhat expensive (~1s range for a
/// medium build as of 2014), so it should only be called when necessary.
///
/// `action_lookup_values` is `Sharder<ActionLookupValue>`: the actions of each
/// `ActionLookupValue` of the build.
///
/// PORT: Java registers the shards on a thread pool (`ArtifactConflictFinder.java:103`,
/// `NUM_JOBS` threads), so which of two conflicting actions is the "previous" and which the
/// "attempted" one (and with it the label in the keep_going warning) depends on thread timing.
/// The port registers the values one after the other in the order they are given when the build
/// has at most 4096 outputs, and in parallel over the values (rayon, 128 sharded maps) above
/// that; either is one of the orders Java's pool can produce.
// Java: com/google/devtools/build/lib/skyframe/ArtifactConflictFinder.java:61 ArtifactConflictFinder.findAndStoreArtifactConflicts
// PORT: skipped (rust-idiom), the class is never instantiated; its methods are free functions: ArtifactConflictFinder.<init>
pub fn find_and_store_artifact_conflicts(
    action_lookup_values: &[Vec<ActionRef>],
    _action_count: i32,
    action_key_context: &ActionKeyContext,
) -> Result<ActionConflictsAndStats, Interrupted> {
    let mut temporary_bad_action_map = ActionConflicts::new();

    // Pre-count exact total outputs so the map allocates once at its final capacity (avoiding a
    // mid-loop rehash that holds both old and new tables simultaneously at global peak RSS), and
    // store `(alv_idx, action_idx)` indices (8 bytes) instead of cloned `ActionRef`s (16 bytes).
    let total_outputs: usize = {
        use rayon::prelude::*;
        action_lookup_values
            .par_iter()
            .with_min_len(256)
            .map(|v| v.iter().map(|a| a.get_outputs().len()).sum::<usize>())
            .sum()
    };

    // `generating_action_maps`: `MapBasedActionGraph.generatingActionMap`, as one map or as the
    // shards of the parallel registration (shard `fast_hash_one(wrapper) & (len - 1)`); it is kept
    // for `getGeneratingAction` in the prefix check below.
    type GeneratingActionMap = blaze_util::FastHashMap<OwnerlessArtifactWrapper, (u32, u32)>;
    let (output_artifact_count, artifacts, generating_action_maps): (
        i32,
        Vec<Artifact>,
        Vec<GeneratingActionMap>,
    ) = if total_outputs <= 4096 {
        let mut generating_action_map: blaze_util::FastHashMap<
            OwnerlessArtifactWrapper,
            (u32, u32),
        > = blaze_util::FastHashMap::with_capacity_and_hasher(
            total_outputs,
            blaze_util::FastBuildHasher::default(),
        );

        // The registration of the values, one after the other (see the PORT note above).
        // Java: com/google/devtools/build/lib/skyframe/ArtifactConflictFinder.java:96 ArtifactConflictFinder.constructActionGraphAndArtifactList
        // Java: com/google/devtools/build/lib/skyframe/ArtifactConflictFinder.java:114 ArtifactConflictFinder.actionRegistration
        for (alv_idx, value) in action_lookup_values.iter().enumerate() {
            'actions: for (act_idx, action) in value.iter().enumerate() {
                for artifact in action.get_outputs() {
                    let prev_indices = match generating_action_map
                        .entry(OwnerlessArtifactWrapper(artifact.clone()))
                    {
                        std::collections::hash_map::Entry::Vacant(e) => {
                            e.insert((alv_idx as u32, act_idx as u32));
                            None
                        }
                        std::collections::hash_map::Entry::Occupied(e) => Some(*e.get()),
                    };
                    if let Some((prev_alv, prev_act)) = prev_indices {
                        let previous_action =
                            &action_lookup_values[prev_alv as usize][prev_act as usize];
                        if !std::sync::Arc::ptr_eq(previous_action, action) {
                            match can_be_shared_log_for_potential_false_positives(
                                action_key_context,
                                action,
                                previous_action,
                            ) {
                                Ok(true) => {
                                    // All outputs can be shared. No need to register remaining outputs.
                                    break;
                                }
                                Ok(false) => {
                                    let e = ActionConflictException::create(
                                        action_key_context,
                                        &artifact,
                                        previous_action,
                                        action,
                                    );
                                    temporary_bad_action_map.put(action, e);
                                    continue 'actions;
                                }
                                Err(_) => return Err(Interrupted),
                            }
                        }
                    }
                }
            }
        }

        let output_artifact_count = generating_action_map.len() as i32;
        let artifacts = if temporary_bad_action_map.is_empty() {
            generating_action_map.keys().map(|w| w.0.clone()).collect()
        } else {
            let mut out = Vec::with_capacity(output_artifact_count.max(0) as usize);
            for value in action_lookup_values {
                for action in value {
                    if temporary_bad_action_map.get(action).is_none() {
                        out.extend(action.get_outputs());
                    }
                }
            }
            out
        };
        (
            output_artifact_count,
            artifacts,
            vec![generating_action_map],
        )
    } else {
        use parking_lot::Mutex;
        use rayon::prelude::*;
        use std::sync::atomic::{AtomicBool, Ordering};

        // PORT: no Java counterpart (performance, c44eaf05): the sharded parallel registration
        // described above.
        const SHARDS: usize = 128;
        let per_shard = (total_outputs / SHARDS).saturating_add(16);
        let shards: Vec<Mutex<blaze_util::FastHashMap<OwnerlessArtifactWrapper, (u32, u32)>>> = (0
            ..SHARDS)
            .map(|_| {
                Mutex::new(blaze_util::FastHashMap::with_capacity_and_hasher(
                    per_shard,
                    blaze_util::FastBuildHasher::default(),
                ))
            })
            .collect();
        let bad_actions: Mutex<ActionConflicts> = Mutex::new(ActionConflicts::new());
        let interrupted = AtomicBool::new(false);

        // The registration of the values on the thread pool.
        // Java: com/google/devtools/build/lib/skyframe/ArtifactConflictFinder.java:96 ArtifactConflictFinder.constructActionGraphAndArtifactList
        // Java: com/google/devtools/build/lib/skyframe/ArtifactConflictFinder.java:114 ArtifactConflictFinder.actionRegistration
        action_lookup_values
            .par_iter()
            .enumerate()
            .for_each(|(alv_idx, value)| {
                if interrupted.load(Ordering::Relaxed) {
                    return;
                }
                'actions: for (act_idx, action) in value.iter().enumerate() {
                    for artifact in action.get_outputs() {
                        let wrapper = OwnerlessArtifactWrapper(artifact.clone());
                        let shard_idx =
                            (blaze_util::fast_hash_one(&wrapper) as usize) & (SHARDS - 1);
                        let prev_indices = {
                            let mut guard = shards[shard_idx].lock();
                            match guard.entry(wrapper) {
                                std::collections::hash_map::Entry::Vacant(e) => {
                                    e.insert((alv_idx as u32, act_idx as u32));
                                    None
                                }
                                std::collections::hash_map::Entry::Occupied(e) => Some(*e.get()),
                            }
                        };
                        if let Some((prev_alv, prev_act)) = prev_indices {
                            let previous_action =
                                &action_lookup_values[prev_alv as usize][prev_act as usize];
                            if !std::sync::Arc::ptr_eq(previous_action, action) {
                                match can_be_shared_log_for_potential_false_positives(
                                    action_key_context,
                                    action,
                                    previous_action,
                                ) {
                                    Ok(true) => break,
                                    Ok(false) => {
                                        let e = ActionConflictException::create(
                                            action_key_context,
                                            &artifact,
                                            previous_action,
                                            action,
                                        );
                                        bad_actions.lock().put(action, e);
                                        continue 'actions;
                                    }
                                    Err(_) => {
                                        interrupted.store(true, Ordering::Relaxed);
                                        return;
                                    }
                                }
                            }
                        }
                    }
                }
            });

        if interrupted.load(Ordering::Relaxed) {
            return Err(Interrupted);
        }
        temporary_bad_action_map = bad_actions.into_inner();
        let output_artifact_count: i32 = shards.iter().map(|s| s.lock().len() as i32).sum();
        let shards: Vec<GeneratingActionMap> = shards.into_iter().map(Mutex::into_inner).collect();
        let artifacts = if temporary_bad_action_map.is_empty() {
            prefix_related_artifacts(
                &shards
                    .par_iter()
                    .flat_map_iter(|shard| shard.keys().map(|w| &w.0))
                    .collect::<Vec<&Artifact>>(),
            )
        } else {
            let mut out = Vec::with_capacity(output_artifact_count.max(0) as usize);
            for value in action_lookup_values {
                for action in value {
                    if temporary_bad_action_map.get(action).is_none() {
                        out.extend(action.get_outputs());
                    }
                }
            }
            out
        };
        (output_artifact_count, artifacts, shards)
    };

    // `actionGraph.getGeneratingAction(artifact)`: the action that registered the output, which
    // is not always the first action that lists it (an action stops registering at its first
    // conflicting output, `MapBasedActionGraph.registerAction`).
    // Java: com/google/devtools/build/lib/actions/MapBasedActionGraph.java:41 MapBasedActionGraph.getGeneratingAction
    let actions_with_artifact_prefix_conflict =
        find_artifact_prefix_conflicts_with_lookup(artifacts, |artifact| {
            let wrapper = OwnerlessArtifactWrapper(artifact.clone());
            let shard =
                (blaze_util::fast_hash_one(&wrapper) as usize) & (generating_action_maps.len() - 1);
            generating_action_maps[shard]
                .get(&wrapper)
                .map(|&(alv, act)| action_lookup_values[alv as usize][act as usize].clone())
        });
    for (action, exception) in actions_with_artifact_prefix_conflict.entries() {
        temporary_bad_action_map.put(action, exception.clone());
    }
    if generating_action_maps.len() > 1 {
        use rayon::prelude::*;
        generating_action_maps.into_par_iter().for_each(drop);
    }
    Ok(ActionConflictsAndStats {
        conflicts: temporary_bad_action_map,
        output_artifact_count,
    })
}

// Java: com/google/devtools/build/lib/actions/Actions.java:288 Actions.EXEC_PATH_PREFIX_COMPARATOR
fn exec_path_prefix_comparator(a: &Artifact, b: &Artifact) -> std::cmp::Ordering {
    PathFragment::hierarchical_compare(a.get_exec_path(), b.get_exec_path())
}

/// Check whether two artifacts are a runfiles tree - runfiles output manifest pair.
///
/// This is necessary because these are exempt from the "path of one artifact cannot be a prefix
/// of another" rule. This is like this for historical reasons.
// Java: com/google/devtools/build/lib/actions/Actions.java:297 Actions.isRunfilesArtifactPair
pub fn is_runfiles_artifact_pair(runfiles_tree: &Artifact, runfiles_manifest: &Artifact) -> bool {
    if !runfiles_tree.is_runfiles_tree() {
        // The outside artifact is not a runfiles tree. No go.
        return false;
    }

    // Now check whether the path of the inner artifact matches the expected path of a runfiles
    // output manifest.
    runfiles_manifest.get_exec_path_string()
        == runfiles_tree
            .get_exec_path()
            .get_relative_str("MANIFEST")
            .get_path_string()
}

/// Finds Artifact prefix conflicts between generated artifacts. An artifact prefix conflict
/// happens if one action generates an artifact whose path is a strict prefix of another
/// artifact's path. Those two artifacts cannot exist simultaneously in the output tree.
///
/// - `action_graph`: the `ActionGraph` to query for artifact conflicts
/// - `artifacts`: all generated artifacts in the build
///
/// Returns a map between actions that generated the conflicting artifacts and their associated
/// `ActionConflictException`.
// Java: com/google/devtools/build/lib/actions/Actions.java:321 Actions.findArtifactPrefixConflicts
pub fn find_artifact_prefix_conflicts(
    action_graph: &MapBasedActionGraph<'_>,
    artifacts: &[Artifact],
) -> ActionConflicts {
    if artifacts.is_empty() {
        return ActionConflicts::new();
    }
    find_artifact_prefix_conflicts_owned(action_graph, artifacts.to_vec())
}

fn find_artifact_prefix_conflicts_owned(
    action_graph: &MapBasedActionGraph<'_>,
    artifact_array: Vec<Artifact>,
) -> ActionConflicts {
    find_artifact_prefix_conflicts_with_lookup(artifact_array, |a| {
        action_graph.get_generating_action(a).cloned()
    })
}

/// The artifacts of `artifacts` that can matter to the prefix check: those whose exec path is a
/// strict ancestor of another's, those that have such an ancestor, and a few others.
///
/// PORT: no Java counterpart (performance). In the order of [`exec_path_prefix_comparator`] the
/// paths under a path directly follow it, so an artifact that is related to no other one only
/// ends a run of the check; without it the check finds the same conflicts in the same order.
/// Almost no artifact of a build is related to another one, so the sort of all the outputs is
/// avoided. A Bloom filter of the exec paths finds the ancestors: it can name an artifact that is
/// not related (harmless), and never misses one that is.
fn prefix_related_artifacts(artifacts: &[&Artifact]) -> Vec<Artifact> {
    use rayon::prelude::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    let words = (artifacts.len() / 2).next_power_of_two().max(16);
    let filter: Vec<AtomicU64> = (0..words).map(|_| AtomicU64::new(0)).collect();
    // Two bits of one word per path.
    let slot = |path: &[u8]| -> (usize, u64) {
        let hash = blaze_util::fast_hash_one(path);
        let bits = (1u64 << (hash >> 58)) | (1u64 << ((hash >> 52) & 63));
        (hash as usize & (words - 1), bits)
    };
    let in_filter = |path: &[u8]| {
        let (word, bits) = slot(path);
        filter[word].load(Ordering::Relaxed) & bits == bits
    };
    artifacts
        .par_iter()
        .with_min_len(1024)
        .for_each(|artifact| {
            let (word, bits) = slot(artifact.get_exec_path().get_path_string().as_bytes());
            filter[word].fetch_or(bits, Ordering::Relaxed);
        });

    // The strict ancestors of a path (`PathFragment.startsWith`): the part before each
    // separator, and the root (or the empty path).
    fn ancestors<'a>(artifact: &'a Artifact) -> impl Iterator<Item = &'a [u8]> {
        let path = artifact.get_exec_path().get_path_string().as_bytes();
        let root = &path[..usize::from(path.first() == Some(&b'/'))];
        path.iter()
            .enumerate()
            .filter(|&(i, &b)| i > 0 && b == b'/')
            .map(|(i, _)| &path[..i])
            .chain((root.len() < path.len()).then_some(root))
    }
    let found: blaze_util::FastHashSet<&[u8]> = artifacts
        .par_iter()
        .with_min_len(1024)
        .flat_map_iter(|artifact| ancestors(artifact).filter(|path| in_filter(path)))
        .collect::<Vec<&[u8]>>()
        .into_iter()
        .collect();
    if found.is_empty() {
        return Vec::new();
    }
    // The ones that are really an output's path.
    let outputs: blaze_util::FastHashSet<&[u8]> = artifacts
        .par_iter()
        .with_min_len(1024)
        .map(|artifact| artifact.get_exec_path().get_path_string().as_bytes())
        .filter(|path| found.contains(path))
        .collect::<Vec<&[u8]>>()
        .into_iter()
        .collect();
    if outputs.is_empty() {
        return Vec::new();
    }
    artifacts
        .par_iter()
        .with_min_len(1024)
        .filter(|artifact| {
            outputs.contains(artifact.get_exec_path().get_path_string().as_bytes())
                || ancestors(artifact).any(|path| outputs.contains(path))
        })
        .map(|artifact| (*artifact).clone())
        .collect()
}

// PORT: no Java counterpart (performance, baab60e9): the body of `find_artifact_prefix_conflicts`
// with the generating-action lookup as a parameter.
fn find_artifact_prefix_conflicts_with_lookup(
    mut artifact_array: Vec<Artifact>,
    get_generating_action: impl Fn(&Artifact) -> Option<ActionRef>,
) -> ActionConflicts {
    // No actions in graph -- currently happens only in tests. Special-cased because .next() call
    // below is unconditional.
    if artifact_array.is_empty() {
        return ActionConflicts::new();
    }

    // Arrays.parallelSort: a stable sort.
    if artifact_array.len() > 4096 {
        use rayon::slice::ParallelSliceMut;
        artifact_array.par_sort_by(exec_path_prefix_comparator);
    } else {
        artifact_array.sort_by(exec_path_prefix_comparator);
    }

    // Keep deterministic ordering of bad actions.
    let mut bad_actions = ActionConflicts::new();
    let mut iter = artifact_array.iter().peekable();

    // Report an error for every derived artifact which is a strict prefix of another.
    // If x << y << z (where x << y means "y starts with x"), then we only report (x,y), (x,z),
    // but not (y,z).
    let mut artifact_j = iter.next().expect("non-empty");
    while iter.peek().is_some() {
        // For each comparison, we have a prefix candidate (pathI) and a suffix candidate (pathJ).
        // At the beginning of the loop, we set pathI to the last suffix candidate, since it has
        // not yet been tested as a prefix candidate, and then set pathJ to the paths coming after
        // pathI, until we come to one that does not contain pathI as a prefix. pathI is then
        // verified not to be the prefix of any path, so we start the next run of the loop.
        let artifact_i = artifact_j;
        let path_i = artifact_i.get_exec_path();
        // Compare pathI to the paths coming after it.
        // Java: while (iter.hasNext()) { artifactJ = iter.next(); ... }
        for next in iter.by_ref() {
            artifact_j = next;
            let path_j = artifact_j.get_exec_path();
            // Check length first so that we only detect strict prefix conflicts. Equal exec paths
            // are possible from shared actions.
            if path_j.get_path_string().len() > path_i.get_path_string().len()
                && path_j.starts_with(path_i)
                && !is_runfiles_artifact_pair(artifact_i, artifact_j)
            {
                let action_i = get_generating_action(artifact_i)
                    .unwrap_or_else(|| panic!("NullPointerException: {}", artifact_i));
                let action_j = get_generating_action(artifact_j)
                    .unwrap_or_else(|| panic!("NullPointerException: {}", artifact_j));
                let exception = ActionConflictException::create_prefix(
                    artifact_i, artifact_j, &action_i, &action_j,
                );
                bad_actions.put(&action_i, exception.clone());
                bad_actions.put(&action_j, exception);
            } else {
                // pathJ didn't have prefix pathI, so no conflict possible for pathI.
                break;
            }
        }
    }
    bad_actions
}

#[cfg(test)]
mod tests {
    //! Port of `src/test/java/com/google/devtools/build/lib/actions/MapBasedActionGraphTest.java`,
    //! with the parts of its helpers it uses (`TestAction`, `ActionsTestUtil.createArtifact`,
    //! `NULL_ARTIFACT_OWNER`, `NULL_ACTION_OWNER`).

    use std::sync::{Arc, LazyLock};

    use blaze_util::java_random::Random;

    use blaze_actions::actions::action::{
        AbstractAction, Action, ComputeKeyError, InputMetadataProvider,
    };
    use blaze_actions::actions::action_lookup::ActionLookupKey;
    use blaze_actions::actions::action_owner::{ActionOwner, BuildConfigurationEvent};
    use blaze_actions::{
        ActionKeyContext, ActionLookupKeyRef, ActionRef, Artifact, ArtifactRoot, RootType,
    };
    use blaze_collect::{NestedSet, NestedSetBuilder, Order};
    use blaze_vfs::{DigestHashFunction, Path, PathFragment, UnixFileSystem};

    use super::{MapBasedActionGraph, RegisterActionError};

    /// `ActionsTestUtil.NULL_ARTIFACT_OWNER`.
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:357 ActionsTestUtil.NULL_ARTIFACT_OWNER
    #[derive(Debug)]
    struct NullArtifactOwner;

    impl std::fmt::Display for NullArtifactOwner {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("NULL_ARTIFACT_OWNER")
        }
    }

    impl ActionLookupKey for NullArtifactOwner {
        fn get_label(&self) -> Option<blaze_cmdline::Label> {
            Some(blaze_cmdline::Label::parse_canonical("//null/action:owner").unwrap())
        }
        fn get_configuration_checksum(&self) -> Option<String> {
            None
        }
        fn function_name(&self) -> &'static str {
            "NULL_ARTIFACT_OWNER"
        }
        fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
            other.as_any().is::<NullArtifactOwner>()
        }
        fn key_hash(&self) -> u64 {
            1
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    /// `ActionsTestUtil.NULL_ACTION_OWNER`.
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:421 ActionsTestUtil.NULL_ACTION_OWNER
    fn null_action_owner() -> ActionOwner {
        ActionOwner::create_dummy(
            Some(blaze_cmdline::Label::parse_canonical("//null/action:owner").unwrap()),
            blaze_events::location::Location::new("dummy-file", 0, 0),
            /* target_kind= */ "dummy-kind",
            /* build_configuration_mnemonic= */ "dummy-configuration-mnemonic",
            /* configuration_checksum= */ "dummy-configuration",
            // new BuildConfigurationEvent(BuildEventId.getDefaultInstance(),
            // BuildEvent.getDefaultInstance())
            Some(BuildConfigurationEvent {
                event_id: String::new(),
                configuration: Default::default(),
            }),
            /* is_tool_configuration= */ false,
            Some(blaze_actions::actions::platform_info::empty_platform_info()),
            /* aspect_descriptors= */ Vec::new(),
            /* exec_properties= */ indexmap::IndexMap::new(),
        )
    }

    /// `new TestAction(TestAction.NO_EFFECT, inputs, outputs)` (all inputs mandatory), with
    /// `isShareable()` overridden where a test's anonymous subclass does.
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/TestAction.java:79 TestAction.<init>
    #[derive(Debug)]
    struct TestAction {
        base: AbstractAction,
        shareable: Option<bool>,
        /// `getClass().getName()`: `TestAction`, or the test's anonymous subclass.
        java_class: &'static str,
    }

    impl TestAction {
        fn new(inputs: NestedSet<Artifact>, outputs: Vec<Artifact>) -> ActionRef {
            Self::with_shareable(
                inputs,
                outputs,
                None,
                "com.google.devtools.build.lib.actions.util.TestAction",
            )
        }

        fn with_shareable(
            inputs: NestedSet<Artifact>,
            outputs: Vec<Artifact>,
            shareable: Option<bool>,
            java_class: &'static str,
        ) -> ActionRef {
            Arc::new(TestAction {
                base: AbstractAction::new(null_action_owner(), inputs, outputs),
                shareable,
                java_class,
            })
        }
    }

    impl Action for TestAction {
        fn abstract_action(&self) -> &AbstractAction {
            &self.base
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        // Java: src/test/java/com/google/devtools/build/lib/actions/util/TestAction.java:176 TestAction.getMnemonic
        fn get_mnemonic(&self) -> String {
            "Test".to_owned()
        }
        fn java_class_name(&self) -> &'static str {
            self.java_class
        }
        fn is_shareable(&self) -> bool {
            self.shareable.unwrap_or(true)
        }
        // Java: src/test/java/com/google/devtools/build/lib/actions/util/TestAction.java:167 TestAction.computeKey
        fn compute_key(
            &self,
            _action_key_context: &ActionKeyContext,
            _input_metadata_provider: Option<&dyn InputMetadataProvider>,
            fp: &mut blaze_util::Fingerprint,
        ) -> Result<(), ComputeKeyError> {
            // fp.addPaths(Artifact.asSortedPathFragments(...)): addInt(size), then each path.
            let mut add_paths = |artifacts: &[Artifact]| {
                let mut paths: Vec<PathFragment> = artifacts
                    .iter()
                    .map(|a| a.get_exec_path().clone())
                    .collect();
                paths.sort();
                fp.add_int(paths.len() as i32);
                for path in &paths {
                    fp.add_string(path.get_path_string());
                }
            };
            add_paths(&self.get_outputs());
            add_paths(&self.get_inputs().to_list());
            Ok(())
        }
    }

    /// `ActionsTestUtil.createArtifact(ArtifactRoot.asDerivedRoot(execRoot, OUTPUT, segment),
    /// path)`: a derived artifact owned by `NULL_ARTIFACT_OWNER`.
    fn create_artifact(exec_root: &Path, out_segment: &str, path: &Path) -> Artifact {
        let root = ArtifactRoot::as_derived_root(exec_root, RootType::OUTPUT, &[out_segment]);
        let exec_path = root
            .get_exec_path()
            .get_relative(&root.get_root().relativize(path));
        Artifact::create_derived_artifact(
            root,
            exec_path,
            ActionLookupKeyRef::new(NullArtifactOwner),
        )
    }

    fn file_system_root() -> Path {
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        Path::create(PathFragment::create("/"), &fs)
    }

    fn empty_set() -> NestedSet<Artifact> {
        NestedSetBuilder::empty_set(Order::STABLE_ORDER)
    }

    fn register(graph: &mut MapBasedActionGraph<'_>, action: &ActionRef) {
        match graph.register_action(action) {
            Ok(()) => {}
            Err(RegisterActionError::ActionConflict(e)) => panic!("ActionConflictException: {e}"),
            Err(RegisterActionError::Interrupted) => panic!("InterruptedException"),
        }
    }

    /// Blaze-only test (review of the performance commits, F-2,
    /// docs/reviews/2026-12-12-performance-commits.md): the generating action of a
    /// prefix-conflicting artifact is the one that registered it
    /// (`MapBasedActionGraph.getGeneratingAction`), not the first action that lists it. Z owns
    /// `o1`; A (outputs `o1`, `o2`) conflicts with Z on `o1` and, stopping there
    /// (`MapBasedActionGraph.registerAction`), never registers `o2`; B registers `o2`; C declares
    /// `o2/x`. Java reports the prefix conflict for B and C and keeps A's output conflict. Z and
    /// A share one value so that Z registers first on every path; with `fillers` the build has
    /// more than 4096 outputs and takes the parallel registration.
    fn check_prefix_conflict_names_registered_generating_action(fillers: usize) {
        let action_key_context = ActionKeyContext::new();
        let exec_root = file_system_root();
        let root = exec_root.get_child("root");
        let artifact = |p: &str| create_artifact(&exec_root, "root", &root.get_relative_str(p));
        let z = TestAction::new(empty_set(), vec![artifact("o1")]);
        let a = TestAction::new(empty_set(), vec![artifact("o1"), artifact("o2")]);
        let b = TestAction::new(empty_set(), vec![artifact("o2")]);
        let c = TestAction::new(empty_set(), vec![artifact("o2/x")]);
        let mut values = vec![vec![z.clone(), a.clone()], vec![b.clone()], vec![c.clone()]];
        values.extend((0..fillers).map(|i| {
            vec![TestAction::new(
                empty_set(),
                vec![artifact(&format!("f/{i}"))],
            )]
        }));

        let result =
            super::find_and_store_artifact_conflicts(&values, 0, &action_key_context).unwrap();
        let conflicts = result.conflicts();

        let a_conflict = conflicts.get(&a).expect("A's output conflict");
        assert_eq!(a_conflict.get_artifact().get_exec_path_string(), "root/o1");
        assert!(std::sync::Arc::ptr_eq(
            a_conflict.get_attempted_action(),
            &a
        ));
        for action in [&b, &c] {
            let prefix = conflicts
                .get(action)
                .expect("B and C in the prefix conflict");
            assert!(
                prefix.get_message().contains("is a prefix of the other"),
                "{}",
                prefix.get_message()
            );
            // createPrefix(o2, o2/x, generating action of o2, generating action of o2/x).
            assert_eq!(prefix.get_artifact().get_exec_path_string(), "root/o2");
            assert!(std::sync::Arc::ptr_eq(prefix.get_attempted_action(), &b));
        }
        assert!(!conflicts.contains_key(&z));
        assert_eq!(conflicts.len(), 3);
    }

    #[test]
    fn prefix_conflict_names_registered_generating_action() {
        check_prefix_conflict_names_registered_generating_action(0);
    }

    #[test]
    fn prefix_conflict_names_registered_generating_action_parallel() {
        check_prefix_conflict_names_registered_generating_action(5000);
    }

    /// `prefix_related_artifacts` leaves out only artifacts that the prefix check does not need:
    /// the pairs of a path and a path under it are the same with and without it.
    #[test]
    fn prefix_related_artifacts_keeps_every_related_pair() {
        let root = file_system_root();
        let exec_root = root.get_child("exec");
        let random = Random::new(17);
        let paths: std::collections::BTreeSet<String> = (0..3000)
            .map(|_| {
                (0..1 + random.next_int_bound(5))
                    .map(|_| ["a", "b", "a-b", "a.b", "ab"][random.next_int_bound(5) as usize])
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .collect();
        let artifacts: Vec<Artifact> = paths
            .iter()
            .map(|p| {
                create_artifact(
                    &exec_root,
                    "out",
                    &exec_root
                        .get_child("out")
                        .get_relative(&PathFragment::create(p)),
                )
            })
            .collect();
        fn pairs(artifacts: &[Artifact]) -> Vec<(&str, &str)> {
            let mut pairs = Vec::new();
            for a in artifacts {
                for b in artifacts {
                    if a.get_exec_path() != b.get_exec_path()
                        && b.get_exec_path().starts_with(a.get_exec_path())
                    {
                        pairs.push((a.get_exec_path_string(), b.get_exec_path_string()));
                    }
                }
            }
            pairs.sort();
            pairs
        }
        let related = super::prefix_related_artifacts(&artifacts.iter().collect::<Vec<_>>());
        assert!(!pairs(&artifacts).is_empty());
        assert_eq!(pairs(&related), pairs(&artifacts));

        let unrelated: Vec<Artifact> = (0..100)
            .map(|i| {
                let path = exec_root
                    .get_child("out")
                    .get_relative(&PathFragment::create(&format!("d{i}/f")));
                create_artifact(&exec_root, "out", &path)
            })
            .collect();
        let related = super::prefix_related_artifacts(&unrelated.iter().collect::<Vec<_>>());
        assert!(related.is_empty());
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/MapBasedActionGraphTest.java:49 MapBasedActionGraphTest.testSmoke
    #[test]
    fn test_smoke() {
        let action_key_context = ActionKeyContext::new();
        let mut action_graph = MapBasedActionGraph::new(&action_key_context);
        let exec_root = file_system_root();
        let out_segment = "root";
        let root = exec_root.get_child(out_segment);
        let path = root.get_relative(&PathFragment::create("foo"));
        let output = create_artifact(&exec_root, out_segment, &path);
        let action = TestAction::new(empty_set(), vec![output]);
        register(&mut action_graph, &action);
        let path = root.get_relative(&PathFragment::create("bar"));
        let output = create_artifact(&exec_root, out_segment, &path);
        let action2 = TestAction::new(empty_set(), vec![output]);
        register(&mut action_graph, &action);
        register(&mut action_graph, &action2);
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/MapBasedActionGraphTest.java:78 MapBasedActionGraphTest.testNoActionConflictWhenUnregisteringSharedAction
    #[test]
    fn test_no_action_conflict_when_unregistering_shared_action() {
        let action_key_context = ActionKeyContext::new();
        let mut action_graph = MapBasedActionGraph::new(&action_key_context);
        let exec_root = file_system_root();
        let root = exec_root.get_child("root");
        let path = root.get_relative(&PathFragment::create("foo"));
        let output = create_artifact(&exec_root, "root", &path);
        let action = TestAction::new(empty_set(), vec![output.clone()]);
        register(&mut action_graph, &action);
        let other_action = TestAction::new(empty_set(), vec![output]);
        register(&mut action_graph, &other_action);
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/MapBasedActionGraphTest.java:170 MapBasedActionGraphTest.testSharedActionStressTest
    // PORT: Java's `ActionRegisterer` registers from 200 threads of an `AbstractQueueVisitor`
    // into a concurrent graph; Blaze's `MapBasedActionGraph` is single-threaded (`&mut self`, its
    // callers own it), so the same 10,000 registrations (half of them an action already
    // registered, half a new shareable action with the same output) run on one thread.
    #[test]
    fn test_shared_action_stress_test() {
        let action_key_context = ActionKeyContext::new();
        let mut graph = MapBasedActionGraph::new(&action_key_context);
        let exec_root = file_system_root();
        let root = exec_root.get_child("root");
        let path = root.get_child("foo");
        let output = create_artifact(&exec_root, "root", &path);
        let mut all_actions: Vec<ActionRef> =
            vec![TestAction::new(empty_set(), vec![output.clone()])];
        // `Math.random()`: the JVM's one unseeded `java.util.Random`, drawn with `nextDouble`.
        static MATH_RANDOM: LazyLock<Random> = LazyLock::new(Random::new_unseeded);
        let mut action_count = 0;
        // doRandom(), then each registration's doRandom(), until 10,000 registrations.
        loop {
            action_count += 1;
            if action_count > 10000 {
                break;
            }
            let action = if MATH_RANDOM.next_double() < 0.5 {
                all_actions[0].clone()
            } else {
                let action = TestAction::new(empty_set(), vec![output.clone()]);
                all_actions.push(action.clone());
                action
            };
            register(&mut graph, &action);
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/MapBasedActionGraphTest.java:177 MapBasedActionGraphTest.testActionConflictShowsIsShareable
    #[test]
    fn test_action_conflict_shows_is_shareable() {
        let action_key_context = ActionKeyContext::new();
        let mut action_graph = MapBasedActionGraph::new(&action_key_context);
        let exec_root = file_system_root();
        let out_segment = "root";
        let root = exec_root.get_child(out_segment);
        let path = root.get_relative(&PathFragment::create("foo"));
        let output = create_artifact(&exec_root, out_segment, &path);
        // The test's anonymous subclasses of TestAction (isShareable overridden).
        let action1 = TestAction::with_shareable(
            empty_set(),
            vec![output.clone()],
            Some(true),
            "com.google.devtools.build.lib.actions.MapBasedActionGraphTest$1",
        );
        register(&mut action_graph, &action1);
        let action2 = TestAction::with_shareable(
            empty_set(),
            vec![output],
            Some(false),
            "com.google.devtools.build.lib.actions.MapBasedActionGraphTest$2",
        );
        let thrown = match action_graph.register_action(&action2) {
            Err(RegisterActionError::ActionConflict(e)) => e,
            other => panic!("expected ActionConflictException, got {other:?}"),
        };
        // containsMatch("IsShareable: false, true")
        let message = thrown.get_message();
        assert!(message.contains("IsShareable: false, true"), "{message}");
    }
}
