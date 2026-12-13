//! The remote module's reads of a spawn owner without a primary output (Java's
//! `GrepIncludesAction` returns null, SpawnIncludeScanner.java:258, despite
//! ActionAnalysisMetadata.java:214).

use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_exec::actions::FakeOwner;
use blaze_remote::remote_rewound_action_synchronizer::{
    RemoteRewoundActionSynchronizer, RewoundActionOutputsHandler,
};

struct NoRewoundActionOutputsHandler;

impl RewoundActionOutputsHandler for NoRewoundActionOutputsHandler {
    fn handle_rewound_action_outputs(&self, _outputs: &[Artifact]) {}
}

/// RemoteRewoundActionSynchronizer.java:426 `actionKeyFor` casts the null primary output and
/// dereferences it: a NullPointerException.
#[test]
#[should_panic(expected = "NullPointerException: RemoteRewoundActionSynchronizer.actionKeyFor")]
fn action_key_for_an_owner_without_a_primary_output_is_a_null_pointer_exception() {
    let synchronizer = Arc::new(RemoteRewoundActionSynchronizer::new(Arc::new(
        NoRewoundActionOutputsHandler,
    )));
    let mut owner = FakeOwner::new("Mnemonic", None, None);
    owner.primary_output = None;
    synchronizer.has_registered_output_upload_tasks(&owner);
}
