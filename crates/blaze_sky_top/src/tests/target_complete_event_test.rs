//! Port of `analysis/TargetCompleteEventTest`: tests for `TargetCompleteEvent`.

use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_bep::buildeventstream::build_event::{BuildEvent, LocalFile, LocalFileType};
use blaze_bep::events::completion_context::{CompletionContext, ImportantInputMap};
use blaze_bep::events::target_complete_event::{
    ArtifactsInOutputGroup, CompletedTargetData, TargetCompleteEvent, new_file,
};
use blaze_exec::actions::action_input::ActionInputRef;
use blaze_exec::actions::file_artifact_value::FileArtifactValue;
use blaze_exec::actions::input_metadata_provider::TreeArtifactValue;
use blaze_sky_exec::events::ArtifactsToBuild;
use blaze_vfs::PathFragment;
use indexmap::IndexMap;

use crate::execution_seam::SkyframeConfiguredTargetView;
use crate::testing::{AnalysisTestCase, BuildViewTestCase};

/// `getCtAndData(target)`: the target's `ConfiguredTargetAndData` as the event reads it
/// (`CompletedTargetData`), and the configured target.
// Java: src/test/java/com/google/devtools/build/lib/analysis/TargetCompleteEventTest.java:209 TargetCompleteEventTest.getCtAndData
fn get_ct_and_data(
    t: &mut AnalysisTestCase,
    target: &str,
) -> (CompletedTargetData, ConfiguredTarget) {
    let result = t
        .update(&[target])
        .unwrap_or_else(|e| panic!("update: {e}"));
    let [ct] = result.get_targets_to_build() else {
        panic!("not one target to build");
    };
    let ct = ct.clone();
    let [tac] = result.get_top_level_targets_with_configs() else {
        panic!("not one top-level target");
    };
    let rule_tags = tac.get_target().get_rule_tags().into_iter().collect();
    // skyframeExecutor.getEvaluator().getExistingValue(ct.getConfigurationKey())
    let configured_target_configuration = t.get_configuration(&ct);
    let data = CompletedTargetData {
        label: ct.get_label(),
        original_label: ct.get_original_label(),
        configuration_checksum: configured_target_configuration
            .as_ref()
            .map(|c| c.checksum().to_owned()),
        configuration_event: configured_target_configuration.as_ref().map(|c| {
            Arc::new(c.to_build_event().clone())
                as Arc<dyn blaze_bep::buildeventstream::build_event::BuildEvent>
        }),
        rule_tags,
        // Not a test (ConfiguredTargetAndData has no TestProvider for a filegroup).
        test_runs: 0,
        test_shards: 0,
        test_timeout_seconds: None,
    };
    (data, ct)
}

/// `getArtifactsToBuild(ctAndData)`: with `TopLevelArtifactContext(false, false,
/// OutputGroupInfo.DEFAULT_GROUPS, false)`, of which only the output groups are read.
// Java: src/test/java/com/google/devtools/build/lib/analysis/TargetCompleteEventTest.java:219 TargetCompleteEventTest.getArtifactsToBuild
fn get_artifacts_to_build(ct: &ConfiguredTarget) -> ArtifactsToBuild {
    let default_groups = blaze_analysis::providers::output_group_info::default_groups();
    blaze_sky_exec::events::get_all_artifacts_to_build_for_target(
        &SkyframeConfiguredTargetView::new(ct.clone()),
        &default_groups,
    )
}

/// `artifactsToBuild.getAllArtifactsByOutputGroup()` as the event takes it.
fn all_artifacts_by_output_group(
    artifacts_to_build: &ArtifactsToBuild,
) -> IndexMap<String, ArtifactsInOutputGroup> {
    artifacts_to_build
        .get_all_artifacts_by_output_group()
        .iter()
        .map(|(name, group)| {
            (
                name.clone(),
                ArtifactsInOutputGroup::new(
                    group.artifacts.clone(),
                    group.important,
                    group.incomplete,
                ),
            )
        })
        .collect()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TargetCompleteEventTest.java:229 TargetCompleteEventTest.getCompletionContext
fn get_completion_context(
    metadata: Vec<(Artifact, FileArtifactValue)>,
    tree_metadata: Vec<(Artifact, TreeArtifactValue)>,
) -> Arc<CompletionContext> {
    let mut input_map = ImportantInputMap::new();
    for (artifact, value) in metadata {
        input_map.put(artifact, value);
    }
    for (tree, value) in tree_metadata {
        let children = value
            .child_values
            .iter()
            .map(|(child, child_metadata)| {
                (
                    child
                        .0
                        .as_any()
                        .downcast_ref::<Artifact>()
                        .expect("tree file artifact")
                        .clone(),
                    child_metadata.clone(),
                )
            })
            .collect();
        // ActionInputMap.putTreeArtifact stores tree.getMetadata(), the aggregate value.
        let tree_value = value.metadata.clone().expect("tree metadata");
        input_map.put_tree_artifact(tree, tree_value, children);
    }
    Arc::new(CompletionContext::new(
        input_map, /* expand_filesets= */ false,
    ))
}

fn only_artifact(artifacts_to_build: &ArtifactsToBuild) -> Artifact {
    let all = artifacts_to_build.get_all_artifacts().to_list();
    let [artifact] = all.as_slice() else {
        panic!("not one artifact: {all:?}");
    };
    artifact.clone()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TargetCompleteEventTest.java:50 TargetCompleteEventTest.testReferencedSourceFile
#[test]
fn test_referenced_source_file() {
    let mut t = BuildViewTestCase::analysis_test_case();
    t.scratch
        .file("BUILD", &["filegroup(name = 'files', srcs = ['file'])"]);
    t.scratch.file("file", &["content does not matter"]);
    let (ct_and_data, ct) = get_ct_and_data(&mut t, "//:files");
    let artifacts_to_build = get_artifacts_to_build(&ct);
    let artifact = only_artifact(&artifacts_to_build);
    let metadata = FileArtifactValue::create_for_normal_file(Some(vec![1, 2, 3]), None, 10);
    let completion_context =
        get_completion_context(vec![(artifact.clone(), metadata.clone())], Vec::new());

    let event = TargetCompleteEvent::successful_build(
        ct_and_data,
        completion_context,
        all_artifacts_by_output_group(&artifacts_to_build),
        /* announce_target_summary= */ false,
    );

    assert_eq!(
        event.referenced_local_files(),
        vec![LocalFile::new(
            artifact.get_path(),
            LocalFileType::OutputFile,
            Some(metadata)
        )]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TargetCompleteEventTest.java:73 TargetCompleteEventTest.testReferencedSourceDirectory
#[test]
fn test_referenced_source_directory() {
    let mut t = BuildViewTestCase::analysis_test_case();
    t.scratch
        .file("BUILD", &["filegroup(name = 'files', srcs = ['dir'])"]);
    t.scratch.file("dir/file", &["content does not matter"]);
    let (ct_and_data, ct) = get_ct_and_data(&mut t, "//:files");
    let artifacts_to_build = get_artifacts_to_build(&ct);
    let artifact = only_artifact(&artifacts_to_build);
    let metadata = FileArtifactValue::create_for_directory_with_mtime(0);
    let completion_context =
        get_completion_context(vec![(artifact.clone(), metadata.clone())], Vec::new());

    let event = TargetCompleteEvent::successful_build(
        ct_and_data,
        completion_context,
        all_artifacts_by_output_group(&artifacts_to_build),
        /* announce_target_summary= */ false,
    );

    assert_eq!(
        event.referenced_local_files(),
        vec![LocalFile::new(
            artifact.get_path(),
            LocalFileType::OutputDirectory,
            Some(metadata)
        )]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TargetCompleteEventTest.java:96 TargetCompleteEventTest.testReferencedTreeArtifact
#[test]
fn test_referenced_tree_artifact() {
    let mut t = BuildViewTestCase::analysis_test_case();
    t.scratch.file(
        "defs.bzl",
        &[
            "def _impl(ctx):",
            "    d = ctx.actions.declare_directory(ctx.label.name)",
            "    ctx.actions.run_shell(outputs = [d], command = \"does not matter\")",
            "    return DefaultInfo(files = depset([d]))",
            "",
            "dir = rule(_impl)",
        ],
    );
    t.scratch.file(
        "BUILD",
        &[
            "load(':defs.bzl', 'dir')",
            "dir(name = 'dir')",
            "filegroup(name = 'files', srcs = ['dir'])",
        ],
    );
    let (ct_and_data, ct) = get_ct_and_data(&mut t, "//:files");
    let artifacts_to_build = get_artifacts_to_build(&ct);
    let tree = only_artifact(&artifacts_to_build);
    assert!(tree.is_tree_artifact(), "{tree} is not a tree artifact");
    let file_child = Artifact::create_tree_output(&tree, PathFragment::create("dir/file.txt"));
    let file_metadata = FileArtifactValue::create_for_normal_file(Some(vec![1, 2, 3]), None, 10);
    // A TreeFileArtifact can be a directory, when materialized by a symlink.
    // See https://github.com/bazelbuild/bazel/issues/20418.
    let dir_child = Artifact::create_tree_output(&tree, PathFragment::create("sym"));
    let dir_metadata = FileArtifactValue::create_for_directory_with_mtime(123456789);
    let metadata = TreeArtifactValue::new_builder(&ActionInputRef::new(tree.clone()))
        .put_child(
            ActionInputRef::new(file_child.clone()),
            file_metadata.clone(),
        )
        .put_child(ActionInputRef::new(dir_child.clone()), dir_metadata.clone())
        .build();
    let completion_context = get_completion_context(Vec::new(), vec![(tree.clone(), metadata)]);

    let event = TargetCompleteEvent::successful_build(
        ct_and_data,
        completion_context,
        all_artifacts_by_output_group(&artifacts_to_build),
        /* announce_target_summary= */ false,
    );

    // containsExactly: the same elements, in any order.
    let mut actual = event.referenced_local_files();
    let mut expected = vec![
        LocalFile::new(
            file_child.get_path(),
            LocalFileType::OutputFile,
            Some(file_metadata),
        ),
        LocalFile::new(
            dir_child.get_path(),
            LocalFileType::OutputDirectory,
            Some(dir_metadata),
        ),
    ];
    let by_path = |f: &LocalFile| f.path.get_path_string().to_owned();
    actual.sort_by_key(by_path);
    expected.sort_by_key(by_path);
    assert_eq!(actual, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/TargetCompleteEventTest.java:146 TargetCompleteEventTest.testReferencedUnresolvedSymlink
#[test]
fn test_referenced_unresolved_symlink() {
    let mut t = BuildViewTestCase::analysis_test_case();
    t.scratch.file(
        "defs.bzl",
        &[
            "def _impl(ctx):",
            "    s = ctx.actions.declare_symlink(ctx.label.name)",
            "    ctx.actions.symlink(output = s, target_path = \"does not matter\")",
            "    return DefaultInfo(files = depset([s]))",
            "",
            "sym = rule(_impl)",
        ],
    );
    t.scratch.file(
        "BUILD",
        &[
            "load(':defs.bzl', 'sym')",
            "sym(name = 'sym')",
            "filegroup(name = 'files', srcs = ['sym'])",
        ],
    );
    let (ct_and_data, ct) = get_ct_and_data(&mut t, "//:files");
    let artifacts_to_build = get_artifacts_to_build(&ct);
    let artifact = only_artifact(&artifacts_to_build);
    let path = artifact.get_path();
    path.get_parent_directory()
        .expect("parent directory")
        .create_directory_and_parents()
        .expect("createDirectoryAndParents");
    path.create_symbolic_link(&blaze_vfs::Path::create_from_str(
        "/some/path",
        t.file_system(),
    ))
    .expect("createSymbolicLink");
    let metadata = FileArtifactValue::create_for_unresolved_symlink(&path)
        .expect("createForUnresolvedSymlink");
    let completion_context =
        get_completion_context(vec![(artifact.clone(), metadata.clone())], Vec::new());

    let event = TargetCompleteEvent::successful_build(
        ct_and_data,
        completion_context,
        all_artifacts_by_output_group(&artifacts_to_build),
        /* announce_target_summary= */ false,
    );

    assert_eq!(
        event.referenced_local_files(),
        vec![LocalFile::new(
            artifact.get_path(),
            LocalFileType::OutputSymlink,
            Some(metadata)
        )]
    );
}

/// Regression test for b/165671166.
// Java: src/test/java/com/google/devtools/build/lib/analysis/TargetCompleteEventTest.java:184 TargetCompleteEventTest.testFileProtoFromArtifactReencodesAsUtf8
#[test]
fn test_file_proto_from_artifact_reencodes_as_utf8() {
    // (Java returns early on Windows; Blaze runs on Linux only.)
    let mut t = BuildViewTestCase::analysis_test_case();
    t.scratch.file(
        "sh/BUILD",
        &["filegroup(name = 'globby', srcs = glob(['dir/*']))"],
    );
    // Bytes are UTF-8 encoding of: sh/dir/圖片
    let filename_bytes: [u8; 13] = [
        0x73, 0x68, 0x2f, 0x64, 0x69, 0x72, 0x2f, 0xe5, 0x9c, 0x96, 0xe7, 0x89, 0x87,
    ];
    // new String(filenameBytes, ISO_8859_1): each byte one char.
    let utf8_in_latin1_file_name: String = filename_bytes.iter().map(|&b| b as char).collect();
    t.scratch
        .file(&utf8_in_latin1_file_name, &["content does not matter"]);
    let (_ct_and_data, ct) = get_ct_and_data(&mut t, "//sh:globby");
    let artifacts_to_build = get_artifacts_to_build(&ct);
    let artifact = only_artifact(&artifacts_to_build);
    let metadata = FileArtifactValue::create_for_normal_file(Some(vec![1, 2, 3]), None, 10);

    let file_proto = new_file(&artifact, &metadata, None);

    // Bytes are the same but the encoding is actually UTF-8 as required of a protobuf string.
    assert_eq!(
        file_proto.name,
        String::from_utf8(filename_bytes.to_vec()).unwrap()
    );
}
