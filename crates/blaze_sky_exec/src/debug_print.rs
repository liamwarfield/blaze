//! `SkyValue.debugPrint` (the Java `toString` that `blaze dump --skyframe=value` prints) of the
//! execution values. See `blaze_skyframe::dump::dump_values`.

use std::sync::Once;

use blaze_exec::actions::cache::metadata_digest_utils::file_artifact_value_to_string;
use blaze_exec::actions::input_metadata_provider::TreeArtifactValue;
use blaze_skyframe::dump::register_to_string;

use crate::action_execution_value::ActionExecutionValue;
use crate::artifact_function::ArtifactValue;
use crate::build_driver_function::BuildDriverValue;
use crate::completion_function::{AspectCompletionValue, TargetCompletionValue};
use crate::test_completion_function::TestCompletionValue;

/// Registers the execution values' `debugPrint` (once per process).
pub fn register_debug_prints() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        register_to_string::<ActionExecutionValue>(action_execution_value_to_string);
        register_to_string::<ArtifactValue>(artifact_value_to_string);
        // Java: `enum ArtifactNestedSetValue` (Enum.toString is the constant's name).
        // Java: com/google/devtools/build/lib/skyframe/ArtifactNestedSetValue.java:29 ArtifactNestedSetValue.ALL_PRESENT
        register_to_string::<crate::keys::ArtifactNestedSetValue>(|v| match v {
            crate::keys::ArtifactNestedSetValue::ALL_PRESENT => "ALL_PRESENT".to_owned(),
            crate::keys::ArtifactNestedSetValue::SOME_MISSING => "SOME_MISSING".to_owned(),
        });
        register_to_string::<TargetCompletionValue>(|v| {
            identity_to_string(
                "com.google.devtools.build.lib.skyframe.TargetCompletionValue",
                v,
            )
        });
        register_to_string::<AspectCompletionValue>(|v| {
            identity_to_string(
                "com.google.devtools.build.lib.skyframe.AspectCompletionValue",
                v,
            )
        });
        register_to_string::<TestCompletionValue>(|v| {
            identity_to_string(
                "com.google.devtools.build.lib.skyframe.TestCompletionValue",
                v,
            )
        });
        register_to_string::<BuildDriverValue>(|v| {
            // Java: ExclusiveTestBuildDriverValue extends BuildDriverValue; neither overrides
            // toString.
            let class = if v.exclusive_test {
                "com.google.devtools.build.lib.skyframe.ExclusiveTestBuildDriverValue"
            } else {
                "com.google.devtools.build.lib.skyframe.BuildDriverValue"
            };
            identity_to_string(class, v)
        });
        // No toString of its own. Its hashCode is Objects.hashCode(resolvedRoot,
        // resolvedPaths), and NestedSet does not override hashCode, so the number already
        // changes from run to run as an identity hash does.
        // PORT: java-identity-hash: the value's identity hash stands in for the whole sum (two
        // values sharing one NestedSet print one number in Java, two here).
        // Java: com/google/devtools/build/lib/skyframe/RecursiveFilesystemTraversalValue.java:632 RecursiveFilesystemTraversalValue.hashCode
        register_to_string::<
            crate::recursive_filesystem_traversal_function::RecursiveFilesystemTraversalValue,
        >(|v| {
            identity_to_string(
                "com.google.devtools.build.lib.skyframe.RecursiveFilesystemTraversalValue",
                v,
            )
        });
        // Neither it nor BasicActionLookupValue overrides toString or hashCode (the toString and
        // hashCode at :119-:136 are the Key's): Object.toString.
        // Java: com/google/devtools/build/lib/skyframe/ActionTemplateExpansionValue.java:33 ActionTemplateExpansionValue
        register_to_string::<crate::action_template_expansion_value::ActionTemplateExpansionValue>(
            |v| {
                identity_to_string(
                    "com.google.devtools.build.lib.skyframe.ActionTemplateExpansionValue",
                    v,
                )
            },
        );
    });
}

/// `ActionExecutionValue.toString`: `MoreObjects.toStringHelper` of the subclass
/// `ActionExecutionValue.create` makes (`ClassName.getSimpleNameWithOuter`), with
/// `getAllFileValues()` and `getAllTreeArtifactValues()` as `ImmutableMap.toString`.
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:224 ActionExecutionValue.toString
pub fn action_execution_value_to_string(v: &ActionExecutionValue) -> String {
    let files = v.get_all_file_values();
    let trees = v.get_all_tree_artifact_values();
    format!(
        "ActionExecutionValue${}{{files={{{}}}, trees={{{}}}}}",
        action_execution_value_class(v),
        files
            .iter()
            .map(|(artifact, value)| format!("{artifact}={}", file_artifact_value_to_string(value)))
            .collect::<Vec<_>>()
            .join(", "),
        trees
            .iter()
            .map(|(artifact, value)| format!("{artifact}={}", tree_artifact_value_to_string(value)))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// The subclass `ActionExecutionValue.create` chooses for `v`'s data.
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:64 ActionExecutionValue.create
fn action_execution_value_class(v: &ActionExecutionValue) -> &'static str {
    if v.get_rich_artifact_data().is_some() {
        return "WithRichData";
    }
    if !v.get_discovered_modules().is_empty() {
        return "ModuleDiscovering";
    }
    let files = v.get_all_file_values();
    let trees = v.get_all_tree_artifact_values();
    if !trees.is_empty() {
        return if trees.len() == 1 && files.is_empty() {
            "SingleTree"
        } else {
            "MultiTree"
        };
    }
    if files.len() == 1 {
        "SingleOutputFile"
    } else {
        "MultiOutputFile"
    }
}

/// The value of an `ARTIFACT` node: a `FileArtifactValue` (`FileArtifactValue.toString`), a
/// `MissingArtifactValue`, or a `TreeArtifactValue`.
fn artifact_value_to_string(v: &ArtifactValue) -> String {
    match v {
        ArtifactValue::File(value) => file_artifact_value_to_string(value),
        // Java: com/google/devtools/build/lib/skyframe/ArtifactFunction.java:97 MissingArtifactValue.toString
        // (`detailedExitCode = DetailedExitCode.of(failureDetail)`, MissingArtifactValue.java:84).
        ArtifactValue::Missing(missing) => format!(
            "MissingArtifactValue{{detailedExitCode={}}}",
            blaze_util::DetailedExitCode::of(missing.get_failure_detail().clone())
        ),
        ArtifactValue::Tree(tree) => tree_artifact_value_to_string(tree),
    }
}

/// `TreeArtifactValue.toString`: `MoreObjects.toStringHelper(this)` of `digest` (a `byte[]`,
/// printed by `Object.toString` as `[B@<identity hash>`), `childData`, `archivedRepresentation`
/// (a record, or `null`) and `resolvedPath` (or `null`).
// Java: com/google/devtools/build/lib/skyframe/TreeArtifactValue.java:415 TreeArtifactValue.toString
fn tree_artifact_value_to_string(v: &TreeArtifactValue) -> String {
    let digest = match v.metadata.as_ref().and_then(|m| m.get_digest()) {
        Some(digest) => format!("[B@{:x}", identity_hash_code(digest.as_ptr() as *const ())),
        None => "null".to_owned(),
    };
    let child_data = v
        .child_values
        .iter()
        .map(|(child, value)| {
            format!(
                "{}={}",
                action_input_to_string(child),
                file_artifact_value_to_string(value)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    // Java: com/google/devtools/build/lib/skyframe/TreeArtifactValue.java:179 TreeArtifactValue.ArchivedRepresentation
    let archived = match &v.archived_representation {
        Some((artifact, value)) => format!(
            "ArchivedRepresentation[archivedTreeFileArtifact={}, archivedFileValue={}]",
            action_input_to_string(artifact),
            file_artifact_value_to_string(value)
        ),
        None => "null".to_owned(),
    };
    let resolved_path = match &v.resolved_path {
        Some(p) => p.get_path_string().to_string(),
        None => "null".to_owned(),
    };
    format!(
        "TreeArtifactValue{{digest={digest}, childData={{{child_data}}}, \
         archivedRepresentation={archived}, resolvedPath={resolved_path}}}"
    )
}

/// `toString()` of a tree's child or archived artifact (`Artifact.toString`).
// Java: com/google/devtools/build/lib/actions/Artifact.java:706 Artifact.toString
fn action_input_to_string(input: &blaze_exec::actions::action_input::ActionInputRef) -> String {
    match blaze_exec::actions::action_adapters::as_blaze_artifact(input) {
        Some(artifact) => artifact.to_string(),
        // Java prints keys typed `TreeFileArtifact` and an `ArchivedTreeArtifact`
        // (TreeArtifactValue.java:205, :179-180), so it has no cast here. Every Blaze tree value
        // with children comes from `TreeArtifactValue::build`, whose production callers pass
        // `artifact_input` of a blaze_actions artifact (action_adapters.rs, artifact_function.rs,
        // action_execution_value.rs `transform_shared_tree`, skyframe_action_executor.rs
        // `construct_tree_artifact_value_from_filesystem`). The archived artifacts are
        // `artifact_input` too: `create_archived_tree_artifact` (action_adapters.rs), that
        // executor function, and `transform_shared_tree`. `set_archived_representation`,
        // `new_builder` and `put_child` have no production caller.
        None => unreachable!(
            "a tree child or archived artifact is not an Artifact: {}",
            input.0.get_exec_path_string()
        ),
    }
}

/// `System.identityHashCode`: the accepted stand-in (the same as blaze_sky_loading's
/// `debug_print`): derived from the object's address, fixed for the object's life and different
/// between objects (Java's differs between runs of the same build too).
// Java (JDK): java/lang/Object.java Object.hashCode
pub(crate) fn identity_hash_code(address: *const ()) -> u32 {
    let address = address as usize as u64;
    ((address >> 4) ^ (address >> 36)) as u32 & 0x7fff_ffff
}

/// `Object.toString()`: the class name and [`identity_hash_code`].
// Java (JDK): java/lang/Object.java Object.toString
fn identity_to_string<T>(class: &str, value: &T) -> String {
    format!(
        "{class}@{:x}",
        identity_hash_code(value as *const T as *const ())
    )
}
