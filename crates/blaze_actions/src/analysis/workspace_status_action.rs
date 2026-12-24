//! Port of `lib/analysis/WorkspaceStatusAction.java` (analysis-time parts) and the
//! `WorkspaceStatusValue.BuildInfoKey` that owns the workspace status artifacts.

use std::any::Any;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::io::{self, Read};
use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_collect::NestedSet;
use blaze_events::location::Location;
use blaze_vfs::Path;
use indexmap::IndexMap;

use crate::actions::action::{AbstractAction, Action};
use crate::actions::action_lookup::ActionLookupKey;
use crate::actions::action_owner::ActionOwner;
use crate::actions::artifact::Artifact;
use crate::actions::platform_info::{empty_platform_info, internal_platform};

/// `SkyFunctions.BUILD_INFO`, the function name of [`BuildInfoKey`].
// Java: com/google/devtools/build/lib/skyframe/SkyFunctions.java:128 SkyFunctions.BUILD_INFO
pub const BUILD_INFO_FUNCTION_NAME: &str = "BUILD_INFO";

/// `SkyKey` for `WorkspaceStatusValue`; the owner of the workspace status artifacts
/// (`WorkspaceStatusValue.BUILD_INFO_KEY` is its only instance).
///
/// PORT: Java's class lives in `lib/skyframe/WorkspaceStatusValue.java`; it is ported here, next
/// to the action that it owns, until the Skyframe side ports `WorkspaceStatusValue`. Code that
/// tests for it (`instanceof BuildInfoKey`) compares the function name with
/// [`BUILD_INFO_FUNCTION_NAME`], which only this key uses.
// Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusValue.java:55 WorkspaceStatusValue.BuildInfoKey
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BuildInfoKey;

/// `WorkspaceStatusValue.BUILD_INFO_KEY`.
// Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusValue.java:38 WorkspaceStatusValue.BUILD_INFO_KEY
pub const BUILD_INFO_KEY: BuildInfoKey = BuildInfoKey;

/// The object whose address stands for the identity of the one `BuildInfoKey` (Java's singleton
/// `BUILD_INFO_KEY`): a static, so one value per process. Every printer of that object
/// (`blaze_analysis`'s `WorkspaceStatusKey` too) prints through this `Display`.
static BUILD_INFO_KEY_IDENTITY: u8 = 0;

impl fmt::Display for BuildInfoKey {
    // Java: `BuildInfoKey` (WorkspaceStatusValue.java:55) overrides neither `toString` nor
    // `hashCode`, so it prints `Object.toString`: the class name, '@' and its identity hash. The
    // identity hash is the shared address-derived stand-in (decisions.md 2026-12-03 17:32,
    // ruling (2): it differs between two oracle runs too), `blaze_util::java_class`'s one copy.
    // Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusValue.java:55 WorkspaceStatusValue.BuildInfoKey
    // Java (JDK): java/lang/Object.java Object.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&blaze_util::java_class::object_to_string(
            "com.google.devtools.build.lib.skyframe.WorkspaceStatusValue$BuildInfoKey",
            blaze_util::java_class::identity_hash_code(&BUILD_INFO_KEY_IDENTITY),
        ))
    }
}

impl ActionLookupKey for BuildInfoKey {
    // Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusValue.java:65 BuildInfoKey.getLabel
    fn get_label(&self) -> Option<Label> {
        None
    }

    // Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusValue.java:71 BuildInfoKey.getConfigurationKey
    fn get_configuration_checksum(&self) -> Option<String> {
        None
    }

    // Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusValue.java:59 BuildInfoKey.functionName
    fn function_name(&self) -> &'static str {
        BUILD_INFO_FUNCTION_NAME
    }

    fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
        other.as_any().is::<BuildInfoKey>()
    }

    fn key_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        BUILD_INFO_FUNCTION_NAME.hash(&mut h);
        h.finish()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// `ActionOwner.SYSTEM_ACTION_OWNER`, the owner of system actions such as the workspace status
/// action.
// Java: com/google/devtools/build/lib/actions/ActionOwner.java:43 ActionOwner.SYSTEM_ACTION_OWNER
// PORT: defined here because the core `ActionOwner` port does not define the constant yet.
pub fn system_action_owner() -> ActionOwner {
    ActionOwner::create_dummy(
        /* label= */ Some(internal_platform()),
        Location::builtin().clone(),
        /* target_kind= */ "empty target kind",
        /* build_configuration_mnemonic= */ "system",
        /* configuration_checksum= */ "system",
        /* build_configuration_event= */ None,
        /* is_tool_configuration= */ false,
        /* execution_platform= */ Some(empty_platform_info()),
        /* aspect_descriptors= */ Vec::new(),
        /* exec_properties= */ IndexMap::new(),
    )
}

// PORT: `WorkspaceStatusAction.Options` (`--embed_label`, `--workspace_status_command`) and its
// `OneLineStringConverter` are transcribed in blaze_optdefs
// (`command::workspace_status_action::WorkspaceStatusActionOptions`); the actions take the option
// values as plain parameters. `WorkspaceStatusAction.Context` (the action context) belongs to
// execution (wave W6).

/// Parses the output of the workspace status action.
///
/// The output is a text file with each line representing a workspace status info key. The key is
/// the part of the line before the first space and should consist of the characters `[A-Z_]`
/// (although this is not checked). Everything after the first space is the value.
// Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:120 WorkspaceStatusAction.parseValues
// PORT: java-hash-order. Java returns `ImmutableMap.copyOf(HashMap)`, whose iteration order is
// the Java HashMap order; its only consumer (`BuildInfoFileWriteAction.execute`, wave W6) copies it
// into another HashMap before handing it to Starlark, and must replicate that order there.
pub fn parse_values(file: &Path) -> io::Result<HashMap<String, String>> {
    let mut bytes = Vec::new();
    file.get_input_stream()?.read_to_end(&mut bytes)?;
    Ok(parse_values_content(&bytes))
}

/// The parsing part of [`parse_values`], on the file's bytes.
// Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:120 WorkspaceStatusAction.parseValues
pub fn parse_values_content(bytes: &[u8]) -> HashMap<String, String> {
    parse_values_in_insertion_order(bytes).into_iter().collect()
}

/// The entries `parseValues` puts into its `HashMap`, in the order their keys were first put
/// (a repeated key keeps its first position and takes the last value, as `HashMap.put`).
/// Callers that need the Java iteration order derive it from this order.
// Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:120 WorkspaceStatusAction.parseValues
pub fn parse_values_in_insertion_order(bytes: &[u8]) -> Vec<(String, String)> {
    let mut result: Vec<(String, String)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    // Java: `new String(FileSystemUtils.readContentAsLatin1(file))`.
    let content = blaze_util::string_encoding::latin1_decode(bytes);
    // Splitter.on('\n') and Splitter.on(' ').limit(2).
    for line in content.split('\n') {
        let items: Vec<&str> = line.splitn(2, ' ').collect();
        if items.len() != 2 {
            continue;
        }
        match index.get(items[0]) {
            Some(&i) => result[i].1 = items[1].to_string(),
            None => {
                index.insert(items[0].to_string(), result.len());
                result.push((items[0].to_string(), items[1].to_string()));
            }
        }
    }
    result
}

/// Environment for the [`WorkspaceStatusActionFactory`] to create the workspace status action.
// Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:137 WorkspaceStatusAction.Environment
pub trait WorkspaceStatusActionEnvironment {
    // Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:138 Environment.createStableArtifact
    fn create_stable_artifact(&self, name: &str) -> Artifact;

    // Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:140 Environment.createVolatileArtifact
    fn create_volatile_artifact(&self, name: &str) -> Artifact;
}

/// Factory for [`WorkspaceStatusAction`].
// Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:144 WorkspaceStatusAction.Factory
pub trait WorkspaceStatusActionFactory: Send + Sync {
    /// Creates the workspace status action.
    ///
    /// The action is never re-created, but the same action object is executed on every build.
    // Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:151 Factory.createWorkspaceStatusAction
    fn create_workspace_status_action(
        &self,
        env: &dyn WorkspaceStatusActionEnvironment,
    ) -> Arc<dyn WorkspaceStatusAction>;

    /// Returns a map containing any available workspace status information.
    ///
    /// Used to construct a `BuildInfoEvent` at the end of builds in which no such event was
    /// posted.
    // Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:159 Factory.createDummyWorkspaceStatus
    // PORT: skipped, unused at the pin: the `@Nullable WorkspaceInfoFromDiff` parameter; its one
    // caller (CommandEnvironment.java:1120) passes it and the only implementation
    // (BazelWorkspaceStatusModule.java:271-274) returns an empty map without reading it.
    fn create_dummy_workspace_status(&self) -> BTreeMap<String, String>;
}

/// An action writing the workspace status files.
///
/// These files represent information about the environment the build was run in. They are used
/// by language-specific build info factories to make the data in them available for individual
/// languages (e.g. by turning them into .h files for C++)
///
/// The format of these files a list of key-value pairs, one for each line. The key and the value
/// are separated by a space.
///
/// There are two of these files: volatile and stable. Changes in the volatile file do not cause
/// rebuilds if no other file is changed. This is useful for frequently-changing information that
/// does not significantly affect the build, e.g. the current time.
///
/// Implementors embed the `AbstractAction` from [`new_workspace_status_action`] and, in their
/// [`Action`] impl, override `execute_unconditionally` and `is_volatile` to return `true` and
/// leave `compute_key` empty (Java's are final).
// Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:67 WorkspaceStatusAction
pub trait WorkspaceStatusAction: Action {
    /// The volatile status artifact containing items that may change even if nothing changed
    /// between the two builds, e.g. current time.
    // Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:178 WorkspaceStatusAction.getVolatileStatus
    fn get_volatile_status(&self) -> Artifact;

    /// The stable status artifact containing items that change only if information relevant to
    /// the build changes, e.g. the name of the user running the build or the hostname.
    // Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:184 WorkspaceStatusAction.getStableStatus
    fn get_stable_status(&self) -> Artifact;

    /// The `workspaceStatusDescription` given to the constructor (used in error messages).
    fn get_workspace_status_description(&self) -> &str;
}

/// `WorkspaceStatusAction(owner, inputs, outputs, workspaceStatusDescription)`: the
/// `AbstractAction` part (the description is kept by the implementor).
// Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:165 WorkspaceStatusAction.<init>
pub fn new_workspace_status_action(
    owner: ActionOwner,
    inputs: NestedSet<Artifact>,
    outputs: Vec<Artifact>,
) -> AbstractAction {
    AbstractAction::new(owner, inputs, outputs)
}

/// The message of `createExecutionException`: `"Failed to determine " + description + ": " +
/// e.getMessage()`.
// Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:205 WorkspaceStatusAction.createExecutionException
pub fn execution_exception_message(workspace_status_description: &str, message: &str) -> String {
    format!(
        "Failed to determine {}: {}",
        workspace_status_description, message
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_values_splits_on_first_space() {
        let m = parse_values_content(b"BUILD_USER alice smith\nNOVALUE\nEMPTY \n\n");
        assert_eq!(m.get("BUILD_USER").map(String::as_str), Some("alice smith"));
        assert_eq!(m.get("EMPTY").map(String::as_str), Some(""));
        assert!(!m.contains_key("NOVALUE"));
        assert_eq!(m.len(), 2);
    }

    /// `Object.toString` of the singleton: the class name, '@' and a hex identity hash, the same
    /// for every print in one process.
    #[test]
    fn build_info_key_prints_as_object_to_string() {
        let printed = BUILD_INFO_KEY.to_string();
        let hash = printed
            .strip_prefix(
                "com.google.devtools.build.lib.skyframe.WorkspaceStatusValue$BuildInfoKey@",
            )
            .expect(&printed);
        assert!(
            !hash.is_empty() && hash.chars().all(|c| c.is_ascii_hexdigit()),
            "{printed}"
        );
        assert!(u32::from_str_radix(hash, 16).unwrap() <= 0x7fff_ffff);
        assert_eq!(BuildInfoKey.to_string(), printed);
    }

    /// The hash is the shared identity hash of the singleton's stand-in object.
    // Java (JDK): java/lang/System.java System.identityHashCode
    #[test]
    fn build_info_key_uses_the_shared_identity_hash() {
        assert_eq!(
            BUILD_INFO_KEY.to_string(),
            blaze_util::java_class::object_to_string(
                "com.google.devtools.build.lib.skyframe.WorkspaceStatusValue$BuildInfoKey",
                blaze_util::java_class::identity_hash_code(&BUILD_INFO_KEY_IDENTITY),
            )
        );
    }
}
