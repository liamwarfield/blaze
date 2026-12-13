//! `SkyframeActionExecutor.wasRewound` of an owner without a primary output (Java's
//! `GrepIncludesAction` returns null, SpawnIncludeScanner.java:258).

use std::sync::Arc;

use blaze_events::StoredEventHandler;
use blaze_exec::actions::FakeOwner;
use blaze_sky_exec::skyframe_action_executor::{
    ActionContexts, OutputPermissions, SkyframeActionExecutor, SkyframeActionExecutorConfig,
};
use blaze_vfs::{DigestHashFunction, FileSystemExt, UnixFileSystem};
use indexmap::IndexMap;

/// SkyframeActionExecutor.java:514-518: "Only GrepIncludesAction (from include scanning) has a
/// null primary output": such an action was not rewound.
#[test]
fn an_owner_without_a_primary_output_was_not_rewound() {
    let dir = tempfile::tempdir().unwrap();
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let root = fs.get_path(dir.path().to_str().unwrap());
    let exec_root = root.get_child("execroot");
    exec_root.create_directory_and_parents().unwrap();
    let executor = SkyframeActionExecutor::new(SkyframeActionExecutorConfig {
        exec_root,
        action_out_dir: root.get_child("action_outs"),
        external_directory: root.get_child("external"),
        reporter: Arc::new(StoredEventHandler::new()),
        contexts: ActionContexts::default(),
        client_env: IndexMap::new(),
        keep_going: false,
        verbose_failures: false,
        output_permissions: OutputPermissions::READONLY,
    });
    let mut owner = FakeOwner::new("Mnemonic", None, None);
    owner.primary_output = None;
    assert!(!executor.was_rewound_resource_owner(&owner));
}
