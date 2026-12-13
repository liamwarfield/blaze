//! Port of `InMemoryGraphTest`'s own tests (the `GraphTest` cases it inherits are in
//! `graph_test.rs`). Two are about the identity of interned keys (`SkyKeyInterner`,
//! `usePooledInterning`), a JVM memory optimization ruled not applicable (category `jvm`,
//! docs/not-ported.md:82): not ported, named below. The two about removing package nodes check
//! what remains observable without the label interning: the removal.

use super::*;
use crate::node_entry::NodeEntry as _;

// Not applicable, not ported: InMemoryGraphTest.createIfAbsentBatch_skyKeyWithSkyKeyInterner
// (InMemoryGraphTest.java:99); category `jvm`, docs/not-ported.md:82 (no row of its own; audit row
// docs/reviews/2026-12-04-audit-ignored-tests.md:1971).

// Not applicable, not ported: InMemoryGraphTest.cleanupPool_weakInternerReintern
// (InMemoryGraphTest.java:122); category `jvm`, docs/not-ported.md:82 (no row of its own; audit row
// docs/reviews/2026-12-04-audit-ignored-tests.md:1972).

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
