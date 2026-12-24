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

/// Makes `key`'s node done with the string `value`, as a commit does.
fn make_done_with(graph: &crate::in_memory_graph::InMemoryGraphImpl, key: &SkyKey, value: &str) {
    use crate::value_with_metadata::{ValueWithMetadata, no_events};
    let node = graph.create_if_absent(key);
    let mut state = node.lock();
    state.entry.add_reverse_dep_and_check_if_done(None);
    state.entry.mark_rebuilding();
    let value: SkyValue = Arc::new(value.to_owned());
    state.entry.set_value(
        ValueWithMetadata::normal(Some(value), None, no_events()),
        Version::minimal(),
        None,
    );
}

/// The string a test value holds.
fn text(value: Option<SkyValue>) -> Option<String> {
    value.map(|v| {
        v.downcast_ref::<String>()
            .expect("a test value is a string")
            .clone()
    })
}

/// The handle's two reads of a key the graph has no node for give `None`
/// (FileSystemValueCheckerInferringAncestors.java:320-321, :402-404: `getIfPresent` gives null).
/// Not oracle-checked.
#[test]
fn blaze_only_handle_reads_of_an_absent_key_are_none() {
    let graph = crate::in_memory_graph::InMemoryGraphImpl::new(true);
    let handle = graph.handle();
    assert!(handle.get_value_for_diff(&k("absent")).is_none());
    assert!(handle.get_done_value(&k("absent")).is_none());
}

/// A done node: both reads give its value (`toValue()` and `isDone() ? getValue()`,
/// AbstractInMemoryNodeEntry.java:124-127, :137-156), as the evaluator's
/// `get_node_value_for_diff` and `get_existing_value` read the same graph. The value is the one
/// injected. Not oracle-checked.
#[test]
fn blaze_only_handle_reads_of_a_done_node_give_its_value_as_the_evaluator_reads_do() {
    let ev = crate::EvaluatorBuilder::new()
        .inject(T("a"), "x".to_owned())
        .build();
    let handle = ev.in_memory_graph_handle();
    let a = k("a");
    assert_eq!(text(handle.get_value_for_diff(&a)).as_deref(), Some("x"));
    assert_eq!(text(handle.get_done_value(&a)).as_deref(), Some("x"));
    assert_eq!(text(ev.get_node_value_for_diff(&a)).as_deref(), Some("x"));
    assert_eq!(text(ev.get_existing_value(&a)).as_deref(), Some("x"));
}

/// A node done with an error and no value: both reads give `None` (`justValue` of a value entry
/// without a value, AbstractInMemoryNodeEntry.java:126, :155). Not oracle-checked.
#[test]
fn blaze_only_handle_reads_of_a_node_done_with_an_error_and_no_value_are_none() {
    use crate::value_with_metadata::{ValueWithMetadata, no_events};
    let graph = crate::in_memory_graph::InMemoryGraphImpl::new(true);
    let handle = graph.handle();
    let failed = k("failed");
    {
        let node = graph.create_if_absent(&failed);
        let mut state = node.lock();
        state.entry.add_reverse_dep_and_check_if_done(None);
        state.entry.mark_rebuilding();
        state.entry.set_value(
            ValueWithMetadata::error(
                super::in_memory_node_entry_test::error_info("bad", Transience::Persistent, false),
                no_events(),
            ),
            Version::minimal(),
            None,
        );
        assert!(state.entry.is_done());
    }
    assert!(handle.get_value_for_diff(&failed).is_none());
    assert!(handle.get_done_value(&failed).is_none());
}

/// A node dirtied after it was built: the diff's read gives the value of its last build
/// (`toValue()` reads the dirty building state's last build value,
/// AbstractInMemoryNodeEntry.java:137-156), the done read gives `None` (`isDone()` is false).
/// Not oracle-checked.
#[test]
fn blaze_only_handle_reads_of_a_dirtied_node_give_its_last_build_value_for_the_diff_only() {
    use crate::node_entry::DirtyType;
    let graph = crate::in_memory_graph::InMemoryGraphImpl::new(true);
    let handle = graph.handle();
    let file = k("file");
    make_done_with(&graph, &file, "old");
    assert!(
        graph
            .get_if_present(&file)
            .expect("present")
            .lock()
            .entry
            .mark_dirty(DirtyType::Change)
            .is_some()
    );
    assert_eq!(
        text(handle.get_value_for_diff(&file)).as_deref(),
        Some("old")
    );
    assert!(handle.get_done_value(&file).is_none());
}

/// A handle whose graph was dropped reads `None` for a key the graph had done, as its other
/// methods do nothing ([`crate::InMemoryGraphHandle`]). No Java counterpart: Java's graph lives
/// as long as the evaluator. Not oracle-checked.
#[test]
fn blaze_only_handle_reads_after_the_graph_was_dropped_are_none() {
    let graph = crate::in_memory_graph::InMemoryGraphImpl::new(true);
    let handle = graph.handle();
    let done = k("done");
    make_done_with(&graph, &done, "v");
    assert_eq!(text(handle.get_done_value(&done)).as_deref(), Some("v"));
    drop(graph);
    assert!(handle.get_value_for_diff(&done).is_none());
    assert!(handle.get_done_value(&done).is_none());
}

/// Clones of one handle read from the tasks of a fixed pool, as
/// FileSystemValueCheckerInferringAncestors.java:191-206 runs its leaves (`invokeAll` on
/// `newFixedThreadPool`): 32 tasks on 8 threads, four tasks to a key, read the four done nodes
/// at once. Nothing writes the graph while they run, so every task gets the injected value
/// whatever the order the threads take. Not oracle-checked.
#[test]
fn blaze_only_handle_reads_from_pool_tasks_give_the_injected_values() {
    use blaze_util::concurrent::executor::ExecutorService as _;
    use blaze_util::concurrent::fork_join_pool::Callable;
    use blaze_util::concurrent::thread_pool_executor::new_fixed_thread_pool;
    const NAMES: [&str; 4] = ["k0", "k1", "k2", "k3"];
    const VALUES: [&str; 4] = ["v0", "v1", "v2", "v3"];
    let graph = crate::in_memory_graph::InMemoryGraphImpl::new(true);
    for (name, value) in NAMES.iter().zip(VALUES) {
        make_done_with(&graph, &k(name), value);
    }
    let handle = graph.handle();
    let tasks: Vec<Callable<(usize, Option<String>, Option<String>)>> = (0..32)
        .map(|i| {
            let handle = handle.clone();
            let task: Callable<(usize, Option<String>, Option<String>)> = Box::new(move || {
                let key = k(NAMES[i % 4]);
                (
                    i % 4,
                    text(handle.get_value_for_diff(&key)),
                    text(handle.get_done_value(&key)),
                )
            });
            task
        })
        .collect();
    let pool = new_fixed_thread_pool(8);
    let futures = pool.invoke_all(tasks).expect("not interrupted");
    pool.shutdown();
    assert_eq!(futures.len(), 32);
    for future in futures {
        let (i, for_diff, done) = future.get().expect("the read ran");
        assert_eq!(for_diff.as_deref(), Some(VALUES[i]));
        assert_eq!(done.as_deref(), Some(VALUES[i]));
    }
}
