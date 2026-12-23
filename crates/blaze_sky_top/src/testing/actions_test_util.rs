//! The parts of `ActionsTestUtil` (src/test/java/com/google/devtools/build/lib/actions/util)
//! that tests of the crates above need: `NULL_LABEL`, `NULL_ARTIFACT_OWNER`, `DUMMY_ARTIFACT`,
//! `NULL_ACTION_OWNER` and `NullAction`.

use std::any::Any;
use std::sync::{Arc, LazyLock, Once};

use blaze_actions::actions::action::{
    AbstractAction, Action, ComputeKeyError, InputMetadataProvider,
};
use blaze_actions::actions::action_lookup::{ActionLookupKey, ArtifactOwner};
use blaze_actions::actions::action_owner::{ActionOwner, BuildConfigurationEvent};
use blaze_actions::{ActionKeyContext, ActionLookupKeyRef, Artifact, ArtifactRoot};
use blaze_cmdline::Label;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use blaze_exec::actions::{ActionExecutionException, ActionResult, ExecutableAction};
use blaze_exec::exec::action_execution_context::ActionExecutionContext;
use blaze_util::Fingerprint;
use blaze_vfs::{DigestHashFunction, FileSystemRef, InMemoryFileSystem, PathFragment, Root};

/// `ActionsTestUtil.NULL_LABEL`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:127 ActionsTestUtil.NULL_LABEL
pub fn null_label() -> Label {
    Label::parse_canonical("//null/action:owner").unwrap()
}

/// `ActionsTestUtil.NULL_ARTIFACT_OWNER`: an `ActionLookupKey` with label [`null_label`] and
/// no configuration key.
///
/// PORT: Java's `functionName()` returns null; the port's `function_name` is a `&'static str`,
/// so it names the constant. Java's `hashCode` is the anonymous class's identity hash; the port
/// keys equal by class and hashes to one fixed value (the key is a singleton).
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:357 ActionsTestUtil.NULL_ARTIFACT_OWNER
#[derive(Debug)]
pub struct NullArtifactOwner;

impl std::fmt::Display for NullArtifactOwner {
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:377 ActionsTestUtil.NULL_ARTIFACT_OWNER.toString
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NULL_ARTIFACT_OWNER")
    }
}

impl ActionLookupKey for NullArtifactOwner {
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:366 ActionsTestUtil.NULL_ARTIFACT_OWNER.getLabel
    fn get_label(&self) -> Option<Label> {
        Some(null_label())
    }
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:372 ActionsTestUtil.NULL_ARTIFACT_OWNER.getConfigurationKey
    fn get_configuration_checksum(&self) -> Option<String> {
        None
    }
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:361 ActionsTestUtil.NULL_ARTIFACT_OWNER.functionName
    fn function_name(&self) -> &'static str {
        "NULL_ARTIFACT_OWNER"
    }
    fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
        other.as_any().is::<NullArtifactOwner>()
    }
    fn key_hash(&self) -> u64 {
        1
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// `ActionsTestUtil.NULL_ARTIFACT_OWNER` as an artifact owner.
pub fn null_artifact_owner() -> ArtifactOwner {
    ArtifactOwner::ActionLookupKey(ActionLookupKeyRef::new(NullArtifactOwner))
}

/// `ActionsTestUtil.DUMMY_ARTIFACT_FILE_SYSTEM`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:412 ActionsTestUtil.DUMMY_ARTIFACT_FILE_SYSTEM
fn dummy_artifact_file_system() -> FileSystemRef {
    static FS: LazyLock<FileSystemRef> =
        LazyLock::new(|| Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256)));
    FS.clone()
}

/// `ActionsTestUtil.DUMMY_ARTIFACT`: the source artifact `/dummy` under the absolute root of
/// [`dummy_artifact_file_system`], owned by `NULL_ARTIFACT_OWNER`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:415 ActionsTestUtil.DUMMY_ARTIFACT
pub fn dummy_artifact() -> Artifact {
    static DUMMY: LazyLock<Artifact> = LazyLock::new(|| {
        Artifact::new_source_artifact(
            ArtifactRoot::as_source_root(Root::absolute_root(&dummy_artifact_file_system())),
            PathFragment::create("/dummy"),
            null_artifact_owner(),
        )
    });
    DUMMY.clone()
}

/// `ActionsTestUtil.NULL_ACTION_OWNER`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:421 ActionsTestUtil.NULL_ACTION_OWNER
pub fn null_action_owner() -> ActionOwner {
    ActionOwner::create_dummy(
        Some(null_label()),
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

/// A dummy Action class for use in tests.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:452 ActionsTestUtil.NullAction
#[derive(Debug)]
pub struct NullAction {
    base: AbstractAction,
}

impl NullAction {
    fn create(
        owner: ActionOwner,
        inputs: NestedSet<Artifact>,
        outputs: impl IntoIterator<Item = Artifact>,
    ) -> NullAction {
        // Java's `execute` is a method of the class; the port's executor finds it through the
        // registry of `blaze_exec` (action_execution.rs `register_executable_action`).
        static REGISTER: Once = Once::new();
        REGISTER.call_once(blaze_exec::actions::register_executable_action::<NullAction>);
        NullAction {
            base: AbstractAction::new(owner, inputs, outputs),
        }
    }

    /// `new NullAction()`.
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:454 NullAction.<init>
    pub fn new() -> NullAction {
        NullAction::create(
            null_action_owner(),
            Order::STABLE_ORDER.empty_set(),
            [dummy_artifact()],
        )
    }

    /// `new NullAction(owner, outputs...)`.
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:461 NullAction.<init>
    pub fn with_owner_and_outputs(owner: ActionOwner, outputs: Vec<Artifact>) -> NullAction {
        NullAction::create(owner, Order::STABLE_ORDER.empty_set(), outputs)
    }

    /// `new NullAction(owner, inputs)`.
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:465 NullAction.<init>
    pub fn with_owner_and_inputs(owner: ActionOwner, inputs: NestedSet<Artifact>) -> NullAction {
        NullAction::create(owner, inputs, [dummy_artifact()])
    }

    /// `new NullAction(outputs...)`.
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:469 NullAction.<init>
    pub fn with_outputs(outputs: Vec<Artifact>) -> NullAction {
        NullAction::create(
            null_action_owner(),
            Order::STABLE_ORDER.empty_set(),
            outputs,
        )
    }

    /// `new NullAction(inputs, outputs...)`.
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:476 NullAction.<init>
    pub fn with_inputs_and_outputs(inputs: Vec<Artifact>, outputs: Vec<Artifact>) -> NullAction {
        NullAction::create(
            null_action_owner(),
            NestedSetBuilder::wrap(Order::STABLE_ORDER, inputs),
            outputs,
        )
    }
}

impl Default for NullAction {
    fn default() -> Self {
        NullAction::new()
    }
}

impl Action for NullAction {
    fn abstract_action(&self) -> &AbstractAction {
        &self.base
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    // Java: java/lang/Object.java Object.getClass
    fn java_class_name(&self) -> &'static str {
        "com.google.devtools.build.lib.actions.util.ActionsTestUtil$NullAction"
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:497 NullAction.getMnemonic
    fn get_mnemonic(&self) -> String {
        "Null".to_owned()
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:489 NullAction.computeKey
    fn compute_key(
        &self,
        _action_key_context: &ActionKeyContext,
        _input_metadata_provider: Option<&dyn InputMetadataProvider>,
        fp: &mut Fingerprint,
    ) -> Result<(), ComputeKeyError> {
        fp.add_string("action");
        Ok(())
    }
}

impl ExecutableAction for NullAction {
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:484 NullAction.execute
    fn execute(
        &self,
        _action_execution_context: &dyn ActionExecutionContext,
    ) -> Result<ActionResult, ActionExecutionException> {
        Ok(ActionResult::empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_action_has_java_mnemonic_output_and_key_input() {
        let action = NullAction::new();
        assert_eq!(action.get_mnemonic(), "Null");
        assert_eq!(action.get_outputs(), vec![dummy_artifact()]);
        assert!(action.get_inputs().is_empty());
        assert!(blaze_exec::actions::as_executable(&action).is_some());
    }
}

/// `new FakeActionInputFileCache()`: an input metadata cache with no entries, so no tree artifact
/// has metadata.
// Java: src/test/java/com/google/devtools/build/lib/exec/util/FakeActionInputFileCache.java:45 FakeActionInputFileCache.<init>
pub struct FakeActionInputFileCache;

impl InputMetadataProvider for FakeActionInputFileCache {
    // Java: src/test/java/com/google/devtools/build/lib/exec/util/FakeActionInputFileCache.java:98 FakeActionInputFileCache.getTreeMetadata
    fn get_tree_children(&self, _tree: &Artifact) -> Option<Vec<Artifact>> {
        None
    }
}

/// The context `createContextForFileWriteAction` makes, as a file write action's writer reads it.
///
/// PORT: it holds what `FileWriteExecutionContext` exposes: the input metadata provider (Java's
/// `FakeActionInputFileCache`), the event handler, and `getInputPath` through
/// `ArtifactPathResolver.IDENTITY` (Java's null action file system). Java's `DummyExecutor`, new
/// `ActionKeyContext` and empty client environment are not read by a writer.
pub struct FileWriteActionTestContext {
    input_metadata_provider: FakeActionInputFileCache,
    event_handler: Arc<dyn blaze_events::ExtendedEventHandler>,
}

/// `ActionsTestUtil.createContextForFileWriteAction(eventHandler)`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:182 ActionsTestUtil.createContextForFileWriteAction
pub fn create_context_for_file_write_action(
    event_handler: Arc<dyn blaze_events::ExtendedEventHandler>,
) -> FileWriteActionTestContext {
    FileWriteActionTestContext {
        input_metadata_provider: FakeActionInputFileCache,
        event_handler,
    }
}

impl blaze_actions::analysis::actions::abstract_file_write_action::FileWriteExecutionContext
    for FileWriteActionTestContext
{
    fn get_input_metadata_provider(&self) -> &dyn InputMetadataProvider {
        &self.input_metadata_provider
    }

    fn get_event_handler(&self) -> &dyn blaze_events::ExtendedEventHandler {
        &*self.event_handler
    }

    fn get_input_path(&self, input: &Artifact) -> blaze_vfs::Path {
        input.get_path()
    }
}
