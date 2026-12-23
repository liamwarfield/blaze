//! Ports of `lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java` and
//! `RewindingInconsistencyUtils.java`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use blaze_skyframe::SkyKey;
use blaze_skyframe::graph_inconsistency_receiver::{GraphInconsistencyReceiver, Inconsistency};
use blaze_util::check_state;
use parking_lot::Mutex;

use crate::keys::{
    ActionExecutionKey, ArtifactKey, ArtifactNestedSetKey, AspectCompletionKey,
    TargetCompletionKey, TestCompletionKey,
};

// Java: com/google/devtools/build/lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:50 RewindableGraphInconsistencyReceiver.LOGGED_CHILDREN_LIMIT
const LOGGED_CHILDREN_LIMIT: usize = 50;

/// A [`GraphInconsistencyReceiver`] that tolerates inconsistencies resulting from action
/// rewinding, and fails on all others.
// Java: com/google/devtools/build/lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:46 RewindableGraphInconsistencyReceiver
pub struct RewindableGraphInconsistencyReceiver {
    self_counts: Mutex<HashMap<Inconsistency, i64>>,
    child_counts: Mutex<HashMap<Inconsistency, i64>>,
    rewinding_initiated: AtomicBool,
    // Java: com/google/devtools/build/lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:55 RewindableGraphInconsistencyReceiver.heuristicallyDropNodes
    heuristically_drop_nodes: bool,
    // Java: com/google/devtools/build/lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:56 RewindableGraphInconsistencyReceiver.skymeldInconsistenciesExpected
    skymeld_inconsistencies_expected: bool,
}

impl RewindableGraphInconsistencyReceiver {
    // Java: com/google/devtools/build/lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:58 RewindableGraphInconsistencyReceiver.<init>
    pub fn new(
        heuristically_drop_nodes: bool,
        skymeld_inconsistencies_expected: bool,
    ) -> RewindableGraphInconsistencyReceiver {
        RewindableGraphInconsistencyReceiver {
            self_counts: Mutex::default(),
            child_counts: Mutex::default(),
            rewinding_initiated: AtomicBool::new(false),
            heuristically_drop_nodes,
            skymeld_inconsistencies_expected,
        }
    }

    /// Returns whether this is the first time the inconsistency was noted for a parent.
    // Java: com/google/devtools/build/lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:86 RewindableGraphInconsistencyReceiver.noteSelfInconsistency
    fn note_self_inconsistency(&self, inconsistency: Inconsistency) -> bool {
        let mut counts = self.self_counts.lock();
        let count = counts.entry(inconsistency).or_insert(0);
        *count += 1;
        *count == 1
    }

    /// `getInconsistencyStats()`: the self and child counts.
    // Java: com/google/devtools/build/lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:200 RewindableGraphInconsistencyReceiver.getInconsistencyStats
    pub fn get_inconsistency_stats(
        &self,
    ) -> (HashMap<Inconsistency, i64>, HashMap<Inconsistency, i64>) {
        (
            self.self_counts.lock().clone(),
            self.child_counts.lock().clone(),
        )
    }

    fn add_child_count(&self, inconsistency: Inconsistency, count: usize) {
        *self.child_counts.lock().entry(inconsistency).or_insert(0) += count as i64;
    }
}

/// `listChildren(otherKeys)`: the keys as a collection prints them when there are at most
/// [`LOGGED_CHILDREN_LIMIT`], else the first [`LOGGED_CHILDREN_LIMIT`] and the number left out.
// Java: com/google/devtools/build/lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:175 RewindableGraphInconsistencyReceiver.listChildren
fn list_children(children: &[SkyKey]) -> String {
    let items: Vec<String> = children.iter().map(|k| format!("{k:?}")).collect();
    if children.len() <= LOGGED_CHILDREN_LIMIT {
        return format!("[{}]", items.join(", "));
    }
    let mut out = String::new();
    list_items_with_limit(&mut out, LOGGED_CHILDREN_LIMIT, &items);
    out
}

/// `StringUtil.listItemsWithLimit(appendTo, limit, items)`: appends the first `limit` items
/// joined by `", "`, then ` ...(omitting N more item(s))` when there are more; returns
/// `append_to`. A `limit` of 0 is an `IllegalStateException`.
///
/// PORT: Java's `StringUtil` lives in lib/util; its one caller at the pin is
/// `RewindableGraphInconsistencyReceiver.listChildren` (:185), so it is ported beside it. The
/// items are already their `toString()`.
// Java: com/google/devtools/build/lib/util/StringUtil.java:93 StringUtil.listItemsWithLimit
fn list_items_with_limit<'a>(
    append_to: &'a mut String,
    limit: usize,
    items: &[String],
) -> &'a mut String {
    blaze_util::check_state!(limit > 0);
    append_to.push_str(&items[..items.len().min(limit)].join(", "));
    if items.len() > limit {
        append_to.push_str(&format!(
            " ...(omitting {} more item(s))",
            items.len() - limit
        ));
    }
    append_to
}

// Java: com/google/devtools/build/lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:156 RewindableGraphInconsistencyReceiver.unexpectedInconsistency
fn unexpected_inconsistency(
    key: &SkyKey,
    other_keys: Option<&[SkyKey]>,
    inconsistency: Inconsistency,
) -> ! {
    let children = match other_keys {
        None => "null".to_owned(),
        Some(keys) => list_children(keys),
    };
    panic!(
        "IllegalStateException: Unexpected inconsistency {inconsistency}, key = {key:?}, \
         otherKeys = {children}"
    );
}

/// The class of the receiver's `GoogleLogger` and the method of its records.
const CLASS: &str =
    "com.google.devtools.build.lib.skyframe.rewinding.RewindableGraphInconsistencyReceiver";
const METHOD: &str = "noteInconsistencyAndMaybeThrow";

impl GraphInconsistencyReceiver for RewindableGraphInconsistencyReceiver {
    // Java: com/google/devtools/build/lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:65 RewindableGraphInconsistencyReceiver.noteInconsistencyAndMaybeThrow
    fn note_inconsistency_and_maybe_throw(
        &self,
        key: &SkyKey,
        other_keys: Option<&[SkyKey]>,
        inconsistency: Inconsistency,
    ) {
        if self.heuristically_drop_nodes
            && crate::node_dropping_inconsistency_receiver::is_expected_inconsistency(
                key,
                other_keys,
                inconsistency,
            )
        {
            // If `--heuristically_drop_nodes` is enabled, check whether the inconsistency is
            // caused by dropped state node. If so, tolerate the inconsistency and return.
            return;
        }

        // The following block categorizes inconsistencies that could happen because of
        // rewinding or skymeld, or a combination of both. RESET_REQUESTED and
        // PARENT_FORCE_REBUILD_OF_CHILD may be the first inconsistencies seen with rewinding.
        // BUILDING_PARENT_FOUND_UNDONE_CHILD may also be seen, but it will not be the first.
        // ALREADY_DECLARED_CHILD_MISSING is exclusively skymeld.
        match inconsistency {
            Inconsistency::ResetRequested => {
                check_state!(
                    is_type_that_depends_on_rewindable_nodes(key),
                    "Unexpected reset requested for: {:?}",
                    key
                );
                let is_first = self.note_self_inconsistency(inconsistency);
                if is_first {
                    blaze_util::server_logger::info(
                        CLASS,
                        METHOD,
                        &format!("Reset requested for: {key:?}"),
                    );
                }
                self.rewinding_initiated.store(true, Ordering::SeqCst);
            }
            Inconsistency::ParentForceRebuildOfChild => {
                let other_keys = other_keys.expect("NullPointerException: otherKeys");
                let parent_may_force_rebuild_children = may_force_rebuild_children(key);
                let unrewindable_rebuild_children: Vec<SkyKey> = other_keys
                    .iter()
                    .filter(|k| !is_rewindable(k))
                    .cloned()
                    .collect();
                check_state!(
                    parent_may_force_rebuild_children && unrewindable_rebuild_children.is_empty(),
                    "Unexpected force rebuild, parent = {:?}, children = {}",
                    key,
                    list_children(if parent_may_force_rebuild_children {
                        &unrewindable_rebuild_children
                    } else {
                        other_keys
                    })
                );
                let is_first = self.note_self_inconsistency(inconsistency);
                self.add_child_count(inconsistency, other_keys.len());
                if is_first {
                    blaze_util::server_logger::info(
                        CLASS,
                        METHOD,
                        &format!(
                            "Parent force rebuild of children: parent = {key:?}, children = {}",
                            list_children(other_keys)
                        ),
                    );
                }
                self.rewinding_initiated.store(true, Ordering::SeqCst);
            }
            Inconsistency::BuildingParentFoundUndoneChild => {
                let other_keys = other_keys.expect("NullPointerException: otherKeys");
                let parent_depends_on_rewindable_nodes =
                    is_type_that_depends_on_rewindable_nodes(key);
                let unrewindable_undone_children: Vec<SkyKey> = other_keys
                    .iter()
                    .filter(|k| !is_rewindable(k))
                    .cloned()
                    .collect();
                // The children are not rewindable? Maybe it's a skymeld inconsistency.
                // If it's not, it's an illegal state.
                if !unrewindable_undone_children.is_empty()
                    && self.skymeld_inconsistencies_expected
                    && crate::node_dropping_inconsistency_receiver::is_expected_inconsistency_skymeld(
                        key,
                        Some(other_keys),
                        inconsistency,
                    )
                {
                    return;
                }
                let rewinding_initiated = self.rewinding_initiated.load(Ordering::SeqCst);
                check_state!(
                    rewinding_initiated
                        && parent_depends_on_rewindable_nodes
                        && unrewindable_undone_children.is_empty(),
                    "Unexpected undone children: parent = {:?}, children = {}",
                    key,
                    list_children(
                        if rewinding_initiated && parent_depends_on_rewindable_nodes {
                            &unrewindable_undone_children
                        } else {
                            other_keys
                        }
                    )
                );
                let is_first = self.note_self_inconsistency(inconsistency);
                self.add_child_count(inconsistency, other_keys.len());
                if is_first {
                    blaze_util::server_logger::info(
                        CLASS,
                        METHOD,
                        &format!(
                            "Building parent found undone children: parent = {key:?}, \
                             children = {}",
                            list_children(other_keys)
                        ),
                    );
                }
            }
            Inconsistency::AlreadyDeclaredChildMissing => {
                // Only expected because of skymeld. This has nothing to do with rewinding.
                if self.skymeld_inconsistencies_expected
                    && crate::node_dropping_inconsistency_receiver::is_expected_inconsistency_skymeld(
                        key,
                        other_keys,
                        inconsistency,
                    )
                {
                    return;
                }
                unexpected_inconsistency(key, other_keys, inconsistency)
            }
            _ => unexpected_inconsistency(key, other_keys, inconsistency),
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:216 RewindableGraphInconsistencyReceiver.reset
    fn reset(&self) {
        self.self_counts.lock().clear();
        self.child_counts.lock().clear();
        self.rewinding_initiated.store(false, Ordering::SeqCst);
    }
}

// Java: com/google/devtools/build/lib/skyframe/rewinding/RewindingInconsistencyUtils.java:31 RewindingInconsistencyUtils.mayForceRebuildChildren
fn may_force_rebuild_children(key: &SkyKey) -> bool {
    key.downcast::<ActionExecutionKey>().is_some()
        || key.downcast::<ArtifactNestedSetKey>().is_some()
        || is_top_level_action_lookup_key_wrapper(key)
}

/// Returns whether the key specifies a node which may be rewound by a failed action.
// Java: com/google/devtools/build/lib/skyframe/rewinding/RewindingInconsistencyUtils.java:38 RewindingInconsistencyUtils.isRewindable
pub fn is_rewindable(key: &SkyKey) -> bool {
    key.downcast::<ActionExecutionKey>().is_some()
        || key.downcast::<ArtifactNestedSetKey>().is_some()
        || key.downcast::<ArtifactKey>().is_some()
}

/// Returns whether the key specifies a node which depends on nodes which may be rewound.
///
/// Such a node may discover, while in-flight, that a dependency of theirs transitioned from done
/// to undone.
// Java: com/google/devtools/build/lib/skyframe/rewinding/RewindingInconsistencyUtils.java:50 RewindingInconsistencyUtils.isTypeThatDependsOnRewindableNodes
fn is_type_that_depends_on_rewindable_nodes(key: &SkyKey) -> bool {
    key.downcast::<ActionExecutionKey>().is_some()
        || key.downcast::<ArtifactNestedSetKey>().is_some()
        || key
            .downcast::<crate::action_template_expansion_value::ActionTemplateExpansionKey>()
            .is_some()
        || key.downcast::<ArtifactKey>().is_some()
        || key.downcast::<TargetCompletionKey>().is_some()
        || key.downcast::<TestCompletionKey>().is_some()
        || key.downcast::<AspectCompletionKey>().is_some()
}

/// `key instanceof TopLevelActionLookupKeyWrapper`: the target and aspect completion keys
/// (`TopLevelActionLookupConflictFindingFunction.Key` has no port).
fn is_top_level_action_lookup_key_wrapper(key: &SkyKey) -> bool {
    key.downcast::<TargetCompletionKey>().is_some()
        || key.downcast::<AspectCompletionKey>().is_some()
}

#[cfg(test)]
mod tests {
    // Java: src/test/java/com/google/devtools/build/lib/util/StringUtilTest.java:57 StringUtilTest.listItemsWithLimit
    #[test]
    fn list_items_with_limit() {
        let items = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>();

        let mut s = String::from("begin/");
        super::list_items_with_limit(&mut s, 3, &items(&["a", "b", "c"])).push_str("/end");
        assert_eq!(s, "begin/a, b, c/end");

        let mut s = String::from("begin/");
        super::list_items_with_limit(&mut s, 3, &items(&["a", "b", "c", "d", "e"]))
            .push_str("/end");
        assert_eq!(s, "begin/a, b, c ...(omitting 2 more item(s))/end");
    }
}
