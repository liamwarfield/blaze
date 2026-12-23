//! Port of `lib/skyframe/NodeDroppingInconsistencyReceiver.java`.

use blaze_sky_loading::sky_functions::{
    DIRECTORY_LISTING, DIRECTORY_LISTING_STATE, FILE, FILE_STATE, GENQUERY_SCOPE, GLOB,
};
use blaze_skyframe::graph_inconsistency_receiver::{GraphInconsistencyReceiver, Inconsistency};
use blaze_skyframe::{SkyFunctionName, SkyKey};

/// The receiver for evaluations on graphs from which nodes are dropped: with
/// `--heuristically_drop_nodes`, or with some other node dropping under Skymeld. It tolerates
/// the inconsistencies the dropping is expected to cause and throws on every other one.
///
/// [`crate::rewinding::rewindable_graph_inconsistency_receiver::RewindableGraphInconsistencyReceiver`]
/// tolerates the same dropped state nodes.
// Java: com/google/devtools/build/lib/skyframe/NodeDroppingInconsistencyReceiver.java:38 NodeDroppingInconsistencyReceiver
pub struct NodeDroppingInconsistencyReceiver {
    heuristically_drop_nodes: bool,
    skymeld_inconsistencies_expected: bool,
}

/// `EXPECTED_MISSING_CHILDREN`: the parent function and the type of its children that the
/// heuristic dropping removes.
// Java: com/google/devtools/build/lib/skyframe/NodeDroppingInconsistencyReceiver.java:42 NodeDroppingInconsistencyReceiver.EXPECTED_MISSING_CHILDREN
fn expected_missing_children(parent: SkyFunctionName) -> Option<SkyFunctionName> {
    if parent == FILE {
        Some(FILE_STATE)
    } else if parent == DIRECTORY_LISTING {
        Some(DIRECTORY_LISTING_STATE)
    } else if parent.get_name() == blaze_actions::actions::action_lookup::CONFIGURED_TARGET {
        Some(GENQUERY_SCOPE)
    } else {
        None
    }
}

/// `SKYMELD_EXPECTED_MISSING_CHILDREN`: only expected under Skymeld with some node dropping.
// Java: com/google/devtools/build/lib/skyframe/NodeDroppingInconsistencyReceiver.java:52 NodeDroppingInconsistencyReceiver.SKYMELD_EXPECTED_MISSING_CHILDREN
fn skymeld_expected_missing_children(parent: SkyFunctionName) -> Option<SkyFunctionName> {
    if parent.get_name() == blaze_actions::actions::action_lookup::ACTION_EXECUTION {
        Some(GLOB)
    } else {
        None
    }
}

impl NodeDroppingInconsistencyReceiver {
    // Java: com/google/devtools/build/lib/skyframe/NodeDroppingInconsistencyReceiver.java:55 NodeDroppingInconsistencyReceiver.<init>
    pub fn new(
        heuristically_drop_nodes: bool,
        skymeld_inconsistencies_expected: bool,
    ) -> NodeDroppingInconsistencyReceiver {
        NodeDroppingInconsistencyReceiver {
            heuristically_drop_nodes,
            skymeld_inconsistencies_expected,
        }
    }
}

impl GraphInconsistencyReceiver for NodeDroppingInconsistencyReceiver {
    // Java: com/google/devtools/build/lib/skyframe/NodeDroppingInconsistencyReceiver.java:62 NodeDroppingInconsistencyReceiver.noteInconsistencyAndMaybeThrow
    fn note_inconsistency_and_maybe_throw(
        &self,
        key: &SkyKey,
        other_keys: Option<&[SkyKey]>,
        inconsistency: Inconsistency,
    ) {
        if self.heuristically_drop_nodes
            && is_expected_inconsistency(key, other_keys, inconsistency)
        {
            return;
        }
        if self.skymeld_inconsistencies_expected
            && is_expected_inconsistency_skymeld(key, other_keys, inconsistency)
        {
            return;
        }
        // `String.format("Unexpected inconsistency: %s, %s, %s", key, otherKeys, inconsistency)`.
        let other = match other_keys {
            None => "null".to_owned(),
            Some(keys) => format!("{keys:?}"),
        };
        panic!(
            "IllegalStateException: Unexpected inconsistency: {key:?}, {other}, {inconsistency}"
        );
    }
}

/// Whether the inconsistency is one that heuristically dropping state nodes is expected to
/// cause.
// Java: com/google/devtools/build/lib/skyframe/NodeDroppingInconsistencyReceiver.java:80 NodeDroppingInconsistencyReceiver.isExpectedInconsistency
pub fn is_expected_inconsistency(
    key: &SkyKey,
    other_keys: Option<&[SkyKey]>,
    inconsistency: Inconsistency,
) -> bool {
    is_expected_internal(key, other_keys, inconsistency, expected_missing_children)
}

/// Whether the inconsistency is one that Skymeld with some node dropping is expected to cause.
// Java: com/google/devtools/build/lib/skyframe/NodeDroppingInconsistencyReceiver.java:89 NodeDroppingInconsistencyReceiver.isExpectedInconsistencySkymeld
pub fn is_expected_inconsistency_skymeld(
    key: &SkyKey,
    other_keys: Option<&[SkyKey]>,
    inconsistency: Inconsistency,
) -> bool {
    is_expected_internal(
        key,
        other_keys,
        inconsistency,
        skymeld_expected_missing_children,
    )
}

// Java: com/google/devtools/build/lib/skyframe/NodeDroppingInconsistencyReceiver.java:94 NodeDroppingInconsistencyReceiver.isExpectedInternal
fn is_expected_internal(
    key: &SkyKey,
    other_keys: Option<&[SkyKey]>,
    inconsistency: Inconsistency,
    expected_missing_child_types: fn(SkyFunctionName) -> Option<SkyFunctionName>,
) -> bool {
    let Some(expected_missing_child_type) = expected_missing_child_types(key.function_name())
    else {
        return false;
    };
    if inconsistency == Inconsistency::ResetRequested {
        return other_keys.is_none();
    }
    if inconsistency == Inconsistency::AlreadyDeclaredChildMissing
        || inconsistency == Inconsistency::BuildingParentFoundUndoneChild
    {
        // For already declared child missing inconsistency, key is the parent while
        // `otherKeys` are the children (dependency nodes).
        return other_keys
            .expect("NullPointerException: otherKeys")
            .iter()
            .all(|k| k.function_name() == expected_missing_child_type);
    }
    false
}

/// Blaze-only tests of the two tables and `isExpectedInternal` (no JUnit class for
/// `NodeDroppingInconsistencyReceiver` at the pin).
#[cfg(test)]
mod tests {
    use super::*;
    use blaze_skyframe::{FunctionHermeticity, Key};

    macro_rules! test_key {
        ($name:ident, $function:expr) => {
            #[derive(Debug, Clone, PartialEq, Eq, Hash)]
            struct $name(&'static str);
            impl Key for $name {
                type Value = ();
                const FUNCTION: SkyFunctionName = $function;
                const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Nonhermetic;
            }
        };
    }

    test_key!(FileKey, FILE);
    test_key!(FileStateKey, FILE_STATE);
    test_key!(DirectoryListingKey, DIRECTORY_LISTING);
    test_key!(DirectoryListingStateKey, DIRECTORY_LISTING_STATE);
    test_key!(
        ConfiguredTargetKey,
        SkyFunctionName(blaze_actions::actions::action_lookup::CONFIGURED_TARGET)
    );
    test_key!(GenQueryScopeKey, GENQUERY_SCOPE);
    test_key!(
        ActionExecutionKey,
        SkyFunctionName(blaze_actions::actions::action_lookup::ACTION_EXECUTION)
    );
    test_key!(GlobKey, GLOB);

    #[test]
    fn blaze_only_reset_requested_is_expected_only_without_other_keys() {
        let file = SkyKey::new(FileKey("f"));
        assert!(is_expected_inconsistency(
            &file,
            None,
            Inconsistency::ResetRequested
        ));
        let child = [SkyKey::new(FileStateKey("f"))];
        assert!(!is_expected_inconsistency(
            &file,
            Some(&child),
            Inconsistency::ResetRequested
        ));
    }

    #[test]
    fn blaze_only_missing_children_of_the_expected_type_are_expected() {
        let cases = [
            (SkyKey::new(FileKey("f")), SkyKey::new(FileStateKey("f"))),
            (
                SkyKey::new(DirectoryListingKey("d")),
                SkyKey::new(DirectoryListingStateKey("d")),
            ),
            (
                SkyKey::new(ConfiguredTargetKey("//a:q")),
                SkyKey::new(GenQueryScopeKey("//a:b")),
            ),
        ];
        for (parent, child) in cases {
            for inconsistency in [
                Inconsistency::AlreadyDeclaredChildMissing,
                Inconsistency::BuildingParentFoundUndoneChild,
            ] {
                assert!(
                    is_expected_inconsistency(
                        &parent,
                        Some(std::slice::from_ref(&child)),
                        inconsistency
                    ),
                    "{parent:?} {child:?} {inconsistency}"
                );
                assert!(!is_expected_inconsistency_skymeld(
                    &parent,
                    Some(std::slice::from_ref(&child)),
                    inconsistency
                ));
            }
        }
    }

    #[test]
    fn blaze_only_one_child_of_another_type_makes_it_unexpected() {
        let file = SkyKey::new(FileKey("f"));
        let children = [
            SkyKey::new(FileStateKey("f")),
            SkyKey::new(DirectoryListingStateKey("d")),
        ];
        assert!(!is_expected_inconsistency(
            &file,
            Some(&children),
            Inconsistency::AlreadyDeclaredChildMissing
        ));
    }

    #[test]
    fn blaze_only_other_inconsistencies_and_parents_are_unexpected() {
        let file = SkyKey::new(FileKey("f"));
        let child = [SkyKey::new(FileStateKey("f"))];
        assert!(!is_expected_inconsistency(
            &file,
            Some(&child),
            Inconsistency::ParentForceRebuildOfChild
        ));
        let glob = SkyKey::new(GlobKey("g"));
        assert!(!is_expected_inconsistency(
            &glob,
            None,
            Inconsistency::ResetRequested
        ));
    }

    #[test]
    fn blaze_only_skymeld_table_covers_action_execution_and_glob() {
        let action = SkyKey::new(ActionExecutionKey("a"));
        let glob = [SkyKey::new(GlobKey("g"))];
        assert!(is_expected_inconsistency_skymeld(
            &action,
            Some(&glob),
            Inconsistency::AlreadyDeclaredChildMissing
        ));
        assert!(!is_expected_inconsistency(
            &action,
            Some(&glob),
            Inconsistency::AlreadyDeclaredChildMissing
        ));
    }

    #[test]
    fn blaze_only_receiver_tolerates_by_flag() {
        let file = SkyKey::new(FileKey("f"));
        let state = [SkyKey::new(FileStateKey("f"))];
        NodeDroppingInconsistencyReceiver::new(true, false).note_inconsistency_and_maybe_throw(
            &file,
            Some(&state),
            Inconsistency::AlreadyDeclaredChildMissing,
        );
        let action = SkyKey::new(ActionExecutionKey("a"));
        let glob = [SkyKey::new(GlobKey("g"))];
        NodeDroppingInconsistencyReceiver::new(false, true).note_inconsistency_and_maybe_throw(
            &action,
            Some(&glob),
            Inconsistency::AlreadyDeclaredChildMissing,
        );
    }

    #[test]
    #[should_panic(expected = "Unexpected inconsistency")]
    fn blaze_only_receiver_throws_without_the_flag() {
        let file = SkyKey::new(FileKey("f"));
        let state = [SkyKey::new(FileStateKey("f"))];
        NodeDroppingInconsistencyReceiver::new(false, true).note_inconsistency_and_maybe_throw(
            &file,
            Some(&state),
            Inconsistency::AlreadyDeclaredChildMissing,
        );
    }
}
