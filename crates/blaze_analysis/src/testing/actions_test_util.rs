//! The parts of `ActionsTestUtil` (src/test/java/com/google/devtools/build/lib/actions/util) that
//! need `SpawnActionTemplate`, which lives in this crate.

use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_actions::actions::action::ActionRef;
use blaze_actions::actions::action_owner::{ActionOwner, BuildConfigurationEvent};
use blaze_vfs::PathFragment;

use crate::actions::spawn_action_template::SpawnActionTemplateBuilder;

/// `ActionsTestUtil.NULL_LABEL`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java ActionsTestUtil.NULL_LABEL
fn null_label() -> blaze_cmdline::Label {
    blaze_cmdline::Label::parse_canonical("//null/action:owner").unwrap()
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

/// `ActionsTestUtil.createDummySpawnActionTemplate(inputTreeArtifact, outputTreeArtifact)`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:869 ActionsTestUtil.createDummySpawnActionTemplate
pub fn create_dummy_spawn_action_template(
    input_tree_artifact: &Artifact,
    output_tree_artifact: &Artifact,
) -> ActionRef {
    Arc::new(
        SpawnActionTemplateBuilder::new(input_tree_artifact.clone(), output_tree_artifact.clone())
            .set_command_line_template(
                blaze_actions::analysis::actions::custom_command_line::CustomCommandLine::builder()
                    .build(),
            )
            .set_executable_path(PathFragment::create("bin/executable"))
            // TreeFileArtifact::getParentRelativePath
            .set_output_path_mapper(Arc::new(|tree_file_artifact: &Artifact| {
                tree_file_artifact
                    .get_parent_relative_path()
                    .expect("a TreeFileArtifact")
            }))
            .build(null_action_owner()),
    )
}
