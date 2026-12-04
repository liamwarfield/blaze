//! The operations of the in-memory graph that `SkyframeFocuser` (lib/skyframe, blaze_sky_top)
//! uses: Java's focuser works on `InMemoryGraph` and `InMemoryNodeEntry` directly; here the
//! evaluator offers them by key.

use crate::SkyKey;
use crate::SkyValue;
use crate::evaluator::Evaluator;
use crate::in_memory_node_entry::InMemoryNodeEntry;
use crate::node_entry::{LifecycleState, NodeEntry};

/// What the focuser reads of a node.
#[derive(Clone, Debug)]
pub struct SkyfocusNode {
    /// `isDone()`.
    pub done: bool,
    /// `getLifecycleState() == CHECK_DEPENDENCIES` (asked only of a node that is not done).
    pub check_dependencies: bool,
    /// `getValue()` of a done node.
    pub value: Option<SkyValue>,
}

impl Evaluator {
    /// `graph.getIfPresent(key)`, as what the focuser reads of it.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:299 InMemoryGraphImpl.getIfPresent
    pub fn skyfocus_get_if_present(&self, key: &SkyKey) -> Option<SkyfocusNode> {
        let node = self.graph.get_if_present(key)?;
        let state = node.lock();
        let done = state.entry.is_done();
        Some(SkyfocusNode {
            done,
            check_dependencies: !done
                && state.entry.get_lifecycle_state() == LifecycleState::CheckDependencies,
            value: if done { state.entry.get_value() } else { None },
        })
    }

    /// `nodeEntry.getReverseDepsForDoneEntry()`.
    // Java: com/google/devtools/build/skyframe/InMemoryNodeEntry.java:65 InMemoryNodeEntry.getReverseDepsForDoneEntry
    pub fn skyfocus_reverse_deps_for_done_entry(&self, key: &SkyKey) -> Vec<SkyKey> {
        let node = self.graph.get_if_present(key).expect("node in the graph");
        node.lock().entry.get_reverse_deps_for_done_entry()
    }

    /// `nodeEntry.getDirectDeps()`.
    // Java: com/google/devtools/build/skyframe/NodeEntry.java:242 NodeEntry.getDirectDeps
    pub fn skyfocus_direct_deps(&self, key: &SkyKey) -> Vec<SkyKey> {
        let node = self.graph.get_if_present(key).expect("node in the graph");
        node.lock().entry.get_direct_deps()
    }

    /// The keys of `graph.parallelForEach`, with whether each node is done.
    ///
    /// PORT: Java visits the nodes on a fork-join pool; the focuser's sweep decides each node
    /// on its own, so the order does not matter.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:266 InMemoryGraphImpl.parallelForEach
    pub fn skyfocus_all_keys(&self) -> Vec<(SkyKey, bool)> {
        self.graph
            .get_all_node_entries()
            .into_iter()
            .map(|(k, n)| {
                let done = n.lock().entry.is_done();
                (k, done)
            })
            .collect()
    }

    /// `((IncrementalInMemoryNodeEntry) entry).clearDirectDepsForSkyfocus()`.
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:422 IncrementalInMemoryNodeEntry.clearDirectDepsForSkyfocus
    pub fn skyfocus_clear_direct_deps(&self, key: &SkyKey) {
        let node = self.graph.get_if_present(key).expect("node in the graph");
        match &mut node.lock().entry {
            InMemoryNodeEntry::Incremental(e) => e.clear_direct_deps_for_skyfocus(),
            InMemoryNodeEntry::NonIncremental(_) => {
                panic!("ClassCastException: not an IncrementalInMemoryNodeEntry: {key:?}")
            }
        }
    }

    /// `entry.removeReverseDep(rdep)`.
    // Java: com/google/devtools/build/skyframe/NodeEntry.java:256 NodeEntry.removeReverseDep
    pub fn skyfocus_remove_reverse_dep(&self, key: &SkyKey, rdep: &SkyKey) {
        let node = self.graph.get_if_present(key).expect("node in the graph");
        node.lock().entry.remove_reverse_dep(rdep.clone());
    }

    /// `((IncrementalInMemoryNodeEntry) entry).consolidateReverseDeps()`.
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:429 IncrementalInMemoryNodeEntry.consolidateReverseDeps
    pub fn skyfocus_consolidate_reverse_deps(&self, key: &SkyKey) {
        let node = self.graph.get_if_present(key).expect("node in the graph");
        match &mut node.lock().entry {
            InMemoryNodeEntry::Incremental(e) => e.consolidate_reverse_deps(),
            InMemoryNodeEntry::NonIncremental(_) => {
                panic!("ClassCastException: not an IncrementalInMemoryNodeEntry: {key:?}")
            }
        }
    }

    /// `graph.remove(key)`.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:103 InMemoryGraphImpl.remove
    pub fn skyfocus_remove(&self, key: &SkyKey) {
        self.graph.remove(key);
    }
}

// PORT: skipped, memory only (rehashes the node map to its new size): InMemoryGraphImpl.shrinkNodeMap

impl Evaluator {
    /// `SkyframeFocuserTest.createEdgesAndMarkDone(graph, k, deps, rdeps, value)`: creates the
    /// node (`graph.createIfAbsentBatch`), adds its reverse deps, its direct deps, and marks it
    /// done with `value` at `Version.constant()`. For tests of the focuser (blaze_sky_top).
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/SkyframeFocuserTest.java:285 SkyframeFocuserTest.createEdgesAndMarkDone
    pub fn create_edges_and_mark_done_for_testing(
        &self,
        k: &SkyKey,
        deps: &[SkyKey],
        rdeps: &[SkyKey],
        value: SkyValue,
    ) {
        let node = self.graph.create_if_absent(k);
        let mut state = node.lock();
        let entry = &mut state.entry;
        if rdeps.is_empty() {
            entry.add_reverse_dep_and_check_if_done(None);
        } else {
            for rdep in rdeps {
                entry.add_reverse_dep_and_check_if_done(Some(rdep.clone()));
            }
        }
        entry.mark_rebuilding();
        for dep in deps {
            entry.add_singleton_temporary_direct_dep(dep.clone());
            entry.signal_dep(crate::version::Version::constant(), Some(dep));
        }
        entry.set_value(
            crate::value_with_metadata::ValueWithMetadata::normal(
                Some(value),
                None,
                crate::value_with_metadata::no_events(),
            ),
            crate::version::Version::constant(),
            None,
        );
        state.refresh_snapshot();
    }
}
