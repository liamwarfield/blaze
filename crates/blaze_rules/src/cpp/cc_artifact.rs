//! Adapters between `blaze_actions` (the real `Artifact`, `PathMapper`, `InputMetadataProvider`,
//! `ParamFileInfo`) and the stand-in traits of `blaze_cc_features::actions`, which the C++
//! feature engine was ported against before `lib/actions` existed.
//!
//! PORT: Java has one `Artifact` class; the two Rust views are bridged here without changing
//! behaviour: every method delegates to the real artifact.

use blaze_actions::Artifact;
use blaze_actions::actions::param_file_info::ParamFileInfo;
use blaze_actions::actions::parameter_file::ParameterFileType;
use blaze_actions::actions::path_mapper::PathMapper;
use blaze_cc_features::actions as cc;
use blaze_vfs::PathFragment;

/// Wraps a real artifact as a `blaze_cc_features` artifact reference.
pub fn to_cc_artifact(artifact: &Artifact) -> cc::ArtifactRef {
    cc::ArtifactRef::of(artifact.clone())
}

/// A `blaze_actions::PathMapper` seen as the `blaze_cc_features` path mapper.
pub struct CcPathMapper<'a>(pub &'a dyn PathMapper);

impl cc::PathMapper for CcPathMapper<'_> {
    fn map(&self, exec_path: &PathFragment) -> PathFragment {
        self.0.map(exec_path)
    }

    fn map_heuristically(&self, arg: &str) -> String {
        self.0.map_heuristically(arg)
    }

    fn is_noop(&self) -> bool {
        self.0.is_noop()
    }
}

/// A `blaze_actions::InputMetadataProvider` seen as the `blaze_cc_features` one.
pub struct CcInputMetadataProvider<'a>(pub &'a dyn blaze_actions::InputMetadataProvider);

impl cc::InputMetadataProvider for CcInputMetadataProvider<'_> {
    // Java: com/google/devtools/build/lib/actions/InputMetadataProvider.java:56 InputMetadataProvider.getTreeMetadata
    fn get_tree_metadata(&self, artifact: &cc::ArtifactRef) -> Option<Vec<cc::ArtifactRef>> {
        // Java has no cast here: the argument is an `ActionInput` (InputMetadataProvider.java:60)
        // and its one caller passes an `Artifact` (CcToolchainVariables.java:873-876). Every
        // production `cc::ArtifactRef` holds a real one (`to_cc_artifact`, this file), and
        // `cc::ArtifactRef::new` has no production caller. The only other implementation of
        // `cc::Artifact` is in blaze_cc_features' tests.
        let artifact = artifact
            .real()
            .unwrap_or_else(|| unreachable!("not a real artifact: {artifact:?}"));
        // TreeArtifactValue.getChildren()
        let children = self.0.get_tree_children(artifact)?;
        Some(children.iter().map(to_cc_artifact).collect())
    }
}

/// `ParameterFileType` of `blaze_cc_features` as the `blaze_actions` enum (same Java enum).
pub fn to_actions_parameter_file_type(t: cc::ParameterFileType) -> ParameterFileType {
    match t {
        cc::ParameterFileType::UNQUOTED => ParameterFileType::UNQUOTED,
        cc::ParameterFileType::SHELL_QUOTED => ParameterFileType::SHELL_QUOTED,
        cc::ParameterFileType::GCC_QUOTED => ParameterFileType::GCC_QUOTED,
        cc::ParameterFileType::WINDOWS => ParameterFileType::WINDOWS,
    }
}

/// The `blaze_cc_features` `ParamFileInfo` (what `LinkCommandLine.getParamFileInfo` sets) as the
/// `blaze_actions` value: `ParamFileInfo.builder(type).setFlagFormatString(f).setUseAlways(a)`.
// Java: com/google/devtools/build/lib/rules/cpp/LinkCommandLine.java:128 LinkCommandLine.getParamFileInfo
pub fn to_actions_param_file_info(info: &cc::ParamFileInfo) -> ParamFileInfo {
    ParamFileInfo::builder(to_actions_parameter_file_type(info.file_type))
        .set_flag_format_string(info.flag_format_string.clone())
        .set_use_always(info.use_always)
        .build()
}
