//! Port of `InMemoryGraphTest`'s own tests (the `GraphTest` cases it inherits are in
//! `graph_test.rs`). The two about the identity of interned keys
//! (`createIfAbsentBatch_skyKeyWithSkyKeyInterner`, `cleanupPool_weakInternerReintern`:
//! `SkyKeyInterner`, `usePooledInterning`, a JVM memory optimization) are ruled not applicable and
//! have no stub (docs/not-ported.md, tests ruled not applicable). The two about removing package
//! nodes check what remains observable without the label interning: the removal.

use super::*;
use crate::node_entry::NodeEntry as _;

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryGraphTest.java:138 InMemoryGraphTest.removePackageNode_notPresentInGraph
///
/// PORT: Java's graph re-interns the labels of a removed package's targets
/// (`weakInternPackageTargetsLabels`), a JVM memory optimization; what the test checks remains:
/// removing a key that is not in the graph leaves it absent and does not crash. The key is a
/// test key standing for the `PackageIdentifier`.
#[test]
fn remove_package_node_not_present_in_graph() {
    let graph = crate::in_memory_graph::InMemoryGraphImpl::new(true);
    let package = k("repo/hello");
    graph.remove(&package);
    assert!(graph.get_if_present(&package).is_none());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryGraphTest.java:146 InMemoryGraphTest.removePackageNode_noValueWeakInternLabelsNoCrash
///
/// PORT: as above; a node without a value is removed without crashing.
#[test]
fn remove_package_node_no_value_weak_intern_labels_no_crash() {
    let graph = crate::in_memory_graph::InMemoryGraphImpl::new(true);
    let package = k("repo/hello");
    let node = graph.create_if_absent(&package);
    assert!(node.lock().entry.to_value().is_none());
    graph.remove(&package);
    assert!(graph.get_if_present(&package).is_none());
}

/// Review S4 of 2026-12-13 (57d): a node committed while an unstarted claim owns it (the cycle
/// detector commits the in-flight nodes it finds, `NodeState::claimed_not_started` among them)
/// is published as done with no claim left: the flag is cleared, the in-flight state is freed,
/// and a later claim of the node counts as a new one.
///
/// PORT: blocking engine; Java has no claims.
#[test]
fn publication_of_a_commit_ends_an_unstarted_claim() {
    use crate::node_entry::DependencyState;
    use crate::value_with_metadata::{ValueWithMetadata, no_events};
    let graph = crate::in_memory_graph::InMemoryGraphImpl::new(true);
    let key = k("n");
    let node = graph.create_if_absent(&key);
    let generation = {
        let mut state = node.lock();
        assert_eq!(
            state.entry.add_reverse_dep_and_check_if_done(None),
            DependencyState::NeedsScheduling
        );
        // `register_done_deps`: claimed, unstarted.
        state.claim();
        state.set_claimed_not_started(true);
        // The cycle detector's commit.
        state.entry.mark_rebuilding();
        let value: SkyValue = Arc::new(String::from("v"));
        state.entry.set_value(
            ValueWithMetadata::normal(Some(value), None, no_events()),
            Version::minimal(),
            None,
        );
        state.claim_generation()
    };
    let snapshot = node.snapshot().expect("done");
    node.publish_outcome(snapshot);
    let mut state = node.lock();
    assert!(!state.claimed_not_started());
    assert!(state.inflight.is_none());
    assert!(state.has_outcome());
    state.claim();
    assert_eq!(state.claim_generation(), generation.wrapping_add(1));
}

/// Makes `key`'s node done with a value, as a commit does.
fn make_done(graph: &crate::in_memory_graph::InMemoryGraphImpl, key: &SkyKey) {
    use crate::value_with_metadata::{ValueWithMetadata, no_events};
    let node = graph.create_if_absent(key);
    let mut state = node.lock();
    state.entry.add_reverse_dep_and_check_if_done(None);
    state.entry.mark_rebuilding();
    let value: SkyValue = Arc::new(String::from("v"));
    state.entry.set_value(
        ValueWithMetadata::normal(Some(value), None, no_events()),
        Version::minimal(),
        None,
    );
}

/// The handle's `removeIfDone` removes a done node and keeps one that is not done (Java's
/// `computeIfPresent` returns the entry itself for it); an absent key is no error.
///
/// PORT: no Java test of `removeIfDone` at the pin; the cases follow
/// InMemoryGraphImpl.java:114-127.
#[test]
fn handle_remove_if_done_removes_only_done_nodes() {
    let graph = crate::in_memory_graph::InMemoryGraphImpl::new(true);
    let handle = graph.handle();
    let done = k("done");
    let building = k("building");
    make_done(&graph, &done);
    let building_node = graph.create_if_absent(&building);
    building_node
        .lock()
        .entry
        .add_reverse_dep_and_check_if_done(None);
    assert!(building_node.lock().entry.is_dirty());
    handle.remove_if_done(&done);
    handle.remove_if_done(&building);
    handle.remove_if_done(&k("absent"));
    assert!(graph.get_if_present(&done).is_none());
    assert!(graph.get_if_present(&building).is_some());
    assert!(graph.get_if_present(&k("absent")).is_none());
}

/// The handle's `remove` removes a node whatever its state, and a handle whose graph was dropped
/// does nothing.
///
/// PORT: no Java counterpart for the dropped graph (the handle's own contract,
/// [`crate::InMemoryGraphHandle`]); the removal follows InMemoryGraphImpl.java:103-111.
#[test]
fn handle_remove_removes_any_node_and_a_dropped_graph_is_a_no_op() {
    let graph = crate::in_memory_graph::InMemoryGraphImpl::new(true);
    let handle = graph.handle();
    let building = k("building");
    graph
        .create_if_absent(&building)
        .lock()
        .entry
        .add_reverse_dep_and_check_if_done(None);
    handle.remove(&building);
    assert!(graph.get_if_present(&building).is_none());
    let done = k("done");
    make_done(&graph, &done);
    drop(graph);
    handle.remove(&done);
    handle.remove_if_done(&done);
}
