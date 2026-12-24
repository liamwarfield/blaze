//! Port of `NonIncrementalInMemoryNodeEntryTest`
//! (src/test/java/com/google/devtools/build/skyframe/NonIncrementalInMemoryNodeEntryTest.java):
//! the shared `InMemoryNodeEntryTest` cases run on a `NonIncrementalInMemoryNodeEntry` at
//! `Version.constant()`. The class adds no test of its own.

use super::in_memory_node_entry_test::{self as shared, Kind};

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:83 InMemoryNodeEntryTest.entryAtStartOfEvaluation
#[test]
fn entry_at_start_of_evaluation_non_incremental() {
    shared::entry_at_start_of_evaluation(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:83 InMemoryNodeEntryTest.entryAtStartOfEvaluation
#[test]
fn entry_at_start_of_evaluation_non_incremental_partial_reevaluation() {
    shared::entry_at_start_of_evaluation(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:101 InMemoryNodeEntryTest.signalEntry
#[test]
fn signal_entry_non_incremental() {
    shared::signal_entry(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:101 InMemoryNodeEntryTest.signalEntry
#[test]
fn signal_entry_non_incremental_partial_reevaluation() {
    shared::signal_entry(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:136 InMemoryNodeEntryTest.signalExternalDep
#[test]
fn signal_external_dep_non_incremental() {
    shared::signal_external_dep(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:136 InMemoryNodeEntryTest.signalExternalDep
#[test]
fn signal_external_dep_non_incremental_partial_reevaluation() {
    shared::signal_external_dep(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:156 InMemoryNodeEntryTest.reverseDeps
#[test]
fn reverse_deps_non_incremental() {
    shared::reverse_deps(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:156 InMemoryNodeEntryTest.reverseDeps
#[test]
fn reverse_deps_non_incremental_partial_reevaluation() {
    shared::reverse_deps(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:179 InMemoryNodeEntryTest.errorValue
#[test]
fn error_value_non_incremental() {
    shared::error_value(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:179 InMemoryNodeEntryTest.errorValue
#[test]
fn error_value_non_incremental_partial_reevaluation() {
    shared::error_value(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:196 InMemoryNodeEntryTest.errorAndValue
#[test]
fn error_and_value_non_incremental() {
    shared::error_and_value(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:196 InMemoryNodeEntryTest.errorAndValue
#[test]
fn error_and_value_non_incremental_partial_reevaluation() {
    shared::error_and_value(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:211 InMemoryNodeEntryTest.crashOnNullErrorAndValue
#[test]
fn crash_on_null_error_and_value_non_incremental() {
    shared::crash_on_null_error_and_value(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:211 InMemoryNodeEntryTest.crashOnNullErrorAndValue
#[test]
fn crash_on_null_error_and_value_non_incremental_partial_reevaluation() {
    shared::crash_on_null_error_and_value(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:221 InMemoryNodeEntryTest.crashOnTooManySignals
#[test]
fn crash_on_too_many_signals_non_incremental() {
    shared::crash_on_too_many_signals(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:221 InMemoryNodeEntryTest.crashOnTooManySignals
#[test]
fn crash_on_too_many_signals_non_incremental_partial_reevaluation() {
    shared::crash_on_too_many_signals(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:229 InMemoryNodeEntryTest.crashOnSetValueWhenDone
#[test]
fn crash_on_set_value_when_done_non_incremental() {
    shared::crash_on_set_value_when_done(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:229 InMemoryNodeEntryTest.crashOnSetValueWhenDone
#[test]
fn crash_on_set_value_when_done_non_incremental_partial_reevaluation() {
    shared::crash_on_set_value_when_done(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:241 InMemoryNodeEntryTest.crashOnAddReverseDepTwice
#[test]
fn crash_on_add_reverse_dep_twice_non_incremental() {
    shared::crash_on_add_reverse_dep_twice(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:241 InMemoryNodeEntryTest.crashOnAddReverseDepTwice
#[test]
fn crash_on_add_reverse_dep_twice_non_incremental_partial_reevaluation() {
    shared::crash_on_add_reverse_dep_twice(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:280 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups
#[test]
fn add_temporary_direct_deps_in_groups_non_incremental() {
    shared::add_temporary_direct_deps_in_groups(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:280 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups
#[test]
fn add_temporary_direct_deps_in_groups_non_incremental_partial_reevaluation() {
    shared::add_temporary_direct_deps_in_groups(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:298 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups_toleratesEmpty
#[test]
fn add_temporary_direct_deps_in_groups_tolerates_empty_non_incremental() {
    shared::add_temporary_direct_deps_in_groups_tolerates_empty(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:298 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups_toleratesEmpty
#[test]
fn add_temporary_direct_deps_in_groups_tolerates_empty_non_incremental_partial_reevaluation() {
    shared::add_temporary_direct_deps_in_groups_tolerates_empty(
        &Kind::non_incremental().partial_reevaluation(),
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:306 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups_toleratesGroupSizeOfZero
#[test]
fn add_temporary_direct_deps_in_groups_tolerates_group_size_of_zero_non_incremental() {
    shared::add_temporary_direct_deps_in_groups_tolerates_group_size_of_zero(
        &Kind::non_incremental(),
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:306 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups_toleratesGroupSizeOfZero
#[test]
fn add_temporary_direct_deps_in_groups_tolerates_group_size_of_zero_non_incremental_partial_reevaluation()
 {
    shared::add_temporary_direct_deps_in_groups_tolerates_group_size_of_zero(
        &Kind::non_incremental().partial_reevaluation(),
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:314 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups_notEnoughGroups_throws
#[test]
fn add_temporary_direct_deps_in_groups_not_enough_groups_throws_non_incremental() {
    shared::add_temporary_direct_deps_in_groups_not_enough_groups_throws(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:314 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups_notEnoughGroups_throws
#[test]
fn add_temporary_direct_deps_in_groups_not_enough_groups_throws_non_incremental_partial_reevaluation()
 {
    shared::add_temporary_direct_deps_in_groups_not_enough_groups_throws(
        &Kind::non_incremental().partial_reevaluation(),
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:324 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups_tooManyGroups_throws
#[test]
fn add_temporary_direct_deps_in_groups_too_many_groups_throws_non_incremental() {
    shared::add_temporary_direct_deps_in_groups_too_many_groups_throws(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:324 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups_tooManyGroups_throws
#[test]
fn add_temporary_direct_deps_in_groups_too_many_groups_throws_non_incremental_partial_reevaluation()
{
    shared::add_temporary_direct_deps_in_groups_too_many_groups_throws(
        &Kind::non_incremental().partial_reevaluation(),
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:332 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups_depsLeftOver_throws
#[test]
fn add_temporary_direct_deps_in_groups_deps_left_over_throws_non_incremental() {
    shared::add_temporary_direct_deps_in_groups_deps_left_over_throws(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:332 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups_depsLeftOver_throws
#[test]
fn add_temporary_direct_deps_in_groups_deps_left_over_throws_non_incremental_partial_reevaluation()
{
    shared::add_temporary_direct_deps_in_groups_deps_left_over_throws(
        &Kind::non_incremental().partial_reevaluation(),
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:343 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups_depsExhausted_throws
#[test]
fn add_temporary_direct_deps_in_groups_deps_exhausted_throws_non_incremental() {
    shared::add_temporary_direct_deps_in_groups_deps_exhausted_throws(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:343 InMemoryNodeEntryTest.addTemporaryDirectDepsInGroups_depsExhausted_throws
#[test]
fn add_temporary_direct_deps_in_groups_deps_exhausted_throws_non_incremental_partial_reevaluation()
{
    shared::add_temporary_direct_deps_in_groups_deps_exhausted_throws(
        &Kind::non_incremental().partial_reevaluation(),
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:354 InMemoryNodeEntryTest.resetLifecycle
#[test]
fn reset_lifecycle_non_incremental() {
    shared::reset_lifecycle(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:354 InMemoryNodeEntryTest.resetLifecycle
#[test]
fn reset_lifecycle_non_incremental_partial_reevaluation() {
    shared::reset_lifecycle(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:399 InMemoryNodeEntryTest.resetTwice_moreDepsRequestedBeforeFirstReset
#[test]
fn reset_twice_more_deps_requested_before_first_reset_non_incremental() {
    shared::reset_twice_more_deps_requested_before_first_reset(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:399 InMemoryNodeEntryTest.resetTwice_moreDepsRequestedBeforeFirstReset
#[test]
fn reset_twice_more_deps_requested_before_first_reset_non_incremental_partial_reevaluation() {
    shared::reset_twice_more_deps_requested_before_first_reset(
        &Kind::non_incremental().partial_reevaluation(),
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:443 InMemoryNodeEntryTest.rewindingLifecycle
#[test]
fn rewinding_lifecycle_non_incremental() {
    shared::rewinding_lifecycle(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:443 InMemoryNodeEntryTest.rewindingLifecycle
#[test]
fn rewinding_lifecycle_non_incremental_partial_reevaluation() {
    shared::rewinding_lifecycle(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:491 InMemoryNodeEntryTest.resetAfterRewind
#[test]
fn reset_after_rewind_non_incremental() {
    shared::reset_after_rewind(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:491 InMemoryNodeEntryTest.resetAfterRewind
#[test]
fn reset_after_rewind_non_incremental_partial_reevaluation() {
    shared::reset_after_rewind(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:555 InMemoryNodeEntryTest.concurrentRewindingAllowed
#[test]
fn concurrent_rewinding_allowed_non_incremental() {
    shared::concurrent_rewinding_allowed(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:555 InMemoryNodeEntryTest.concurrentRewindingAllowed
#[test]
fn concurrent_rewinding_allowed_non_incremental_partial_reevaluation() {
    shared::concurrent_rewinding_allowed(&Kind::non_incremental().partial_reevaluation());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:571 InMemoryNodeEntryTest.rewindErrorfulNode_toleratedButNoOp
#[test]
fn rewind_errorful_node_tolerated_but_no_op_non_incremental() {
    shared::rewind_errorful_node_tolerated_but_no_op(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:571 InMemoryNodeEntryTest.rewindErrorfulNode_toleratedButNoOp
#[test]
fn rewind_errorful_node_tolerated_but_no_op_non_incremental_partial_reevaluation() {
    shared::rewind_errorful_node_tolerated_but_no_op(
        &Kind::non_incremental().partial_reevaluation(),
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:592 InMemoryNodeEntryTest.skipsBatchPrefetch_testTemporaryDepsContainsHashSet
#[test]
fn skips_batch_prefetch_test_temporary_deps_contains_hash_set_non_incremental() {
    shared::skips_batch_prefetch_test_temporary_deps_contains_hash_set(&Kind::non_incremental());
}

// Java: src/test/java/com/google/devtools/build/skyframe/InMemoryNodeEntryTest.java:592 InMemoryNodeEntryTest.skipsBatchPrefetch_testTemporaryDepsContainsHashSet
#[test]
fn skips_batch_prefetch_test_temporary_deps_contains_hash_set_non_incremental_partial_reevaluation()
{
    shared::skips_batch_prefetch_test_temporary_deps_contains_hash_set(
        &Kind::non_incremental().partial_reevaluation(),
    );
}

// NonIncrementalInMemoryNodeEntry.java:229-231: a method that needs edges fails with Java's
// UnsupportedOperationException, the entry's toString (AbstractInMemoryNodeEntry.java:258) in its
// message.
#[test]
#[should_panic(
    expected = "java.lang.UnsupportedOperationException: Not keeping edges: \
                NonIncrementalInMemoryNodeEntry{"
)]
fn blaze_only_a_method_that_needs_edges_fails_with_unsupported_operation() {
    let mut entry =
        crate::non_incremental_in_memory_node_entry::NonIncrementalInMemoryNodeEntry::new(
            shared::key("a"),
        );
    entry.force_rebuild();
}
