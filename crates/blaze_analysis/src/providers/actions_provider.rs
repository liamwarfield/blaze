//! `ActionsProvider.create`: the `Actions` provider instance of a rule with `_skylark_testable`
//! (a view over the actions created during the analysis of the rule).

use blaze_actions::analysis::starlark::starlark_file::StarlarkFile;
use blaze_actions::{ActionRef, Artifact};
use blaze_starlark::structs::StarlarkInfo;
use starlark::environment::Module;
use starlark::values::dict::AllocDict;
use starlark::values::{Heap, OwnedFrozenValue, Value};

use crate::starlark::starlark_action::{action_template_value, action_value};

/// `ActionsProvider.create(actions)`: a struct of the `Actions` provider whose `by_file` field
/// maps every output of `actions` to the action that generates it (the first one, when two
/// actions generate the same artifact).
///
/// `by_file` iterates in Java's `HashMap` order (see [`create_from`]).
// Java: com/google/devtools/build/lib/analysis/ActionsProvider.java:43 ActionsProvider.create
pub fn create<'v>(actions: &[ActionRef], heap: Heap<'v>) -> Value<'v> {
    let entries: Vec<CreatedAction> = actions
        .iter()
        .map(|a| CreatedAction::Action(a.clone()))
        .collect();
    create_from(&entries, heap)
}

/// An entry of the action list of [`create_from`]: an action, or a `map_directory` action
/// template not built yet (`ctx.created_actions()`), known by its outputs.
pub enum CreatedAction {
    Action(ActionRef),
    PendingMapDirectoryTemplate { outputs: Vec<Artifact> },
}

/// [`create`] over [`CreatedAction`] entries. An action template is a value too (Java's
/// `ActionTemplate` is a `StarlarkValue`; see `starlark_action::action_value`).
///
/// PORT: java-hash-order. Java fills a `HashMap<Artifact, ActionAnalysisMetadata>` (first action
/// wins, `putIfAbsent`) and `Dict.immutableCopyOf` keeps its iteration order: the map is
/// blaze_util's `HashMap` port keyed by the artifacts' Java hash codes
/// (`java_hash_codes::artifact_hash_code`).
// Java: com/google/devtools/build/lib/analysis/ActionsProvider.java:43 ActionsProvider.create
pub fn create_from<'v>(actions: &[CreatedAction], heap: Heap<'v>) -> Value<'v> {
    use blaze_util::java_hash_map::JavaHashTable;
    // Map<Artifact, ActionAnalysisMetadata> map = new HashMap<>(): the value is the entry's index.
    let mut map: JavaHashTable<JavaArtifact, usize> = JavaHashTable::new();
    for (index, entry) in actions.iter().enumerate() {
        let outputs = match entry {
            CreatedAction::Action(action) => action.get_outputs(),
            CreatedAction::PendingMapDirectoryTemplate { outputs } => outputs.clone(),
        };
        for artifact in outputs {
            // In the case that two actions generated the same artifact, the first wins. They
            // ought to be equal anyway.
            let key = JavaArtifact(artifact);
            if !map.contains_key(&key) {
                map.put(key, index);
            }
        }
    }
    // The action objects (one value for all the outputs of an action).
    let mut values: Vec<Option<Value<'v>>> = vec![None; actions.len()];
    let mut by_file: Vec<(Value<'v>, Value<'v>)> = Vec::with_capacity(map.len());
    for (artifact, &index) in map.iter() {
        let action = *values[index].get_or_insert_with(|| match &actions[index] {
            CreatedAction::Action(action) => action_value(action, heap),
            CreatedAction::PendingMapDirectoryTemplate { outputs } => action_template_value(
                Some("com.google.devtools.build.lib.analysis.actions.StarlarkMapActionTemplate"),
                crate::actions::starlark_map_action_template::pretty_print(outputs.iter()),
                heap,
            ),
        });
        by_file.push((heap.alloc(StarlarkFile::new(artifact.0.clone())), action));
    }
    let by_file = heap.alloc(AllocDict(by_file));
    // StarlarkInfo.create(INSTANCE, fields, Location.BUILTIN)
    heap.alloc(StarlarkInfo::new(
        heap.alloc(blaze_packages::starlark_defs::builtin_providers::actions_provider()),
        vec![("by_file".to_owned(), by_file)],
    ))
}

/// [`create`] as a frozen value (for the rule's declared providers).
pub fn create_frozen(actions: &[ActionRef]) -> OwnedFrozenValue {
    Module::with_temp_heap(|module| {
        let info = create(actions, module.heap());
        module.set("actions", info);
        module
            .freeze()
            .expect("freezing the Actions provider")
            .get("actions")
            .expect("the Actions provider")
    })
}

/// An `Artifact` as a key of a Java `HashMap`.
#[derive(PartialEq, Eq)]
struct JavaArtifact(Artifact);

impl blaze_util::java_hash_map::JavaHashKey for JavaArtifact {
    // Java: com/google/devtools/build/lib/actions/Artifact.java:701 Artifact.hashCode
    fn java_hash_code(&self) -> i32 {
        crate::java_hash_codes::artifact_hash_code(&self.0)
    }

    /// `comparableClassFor(artifact)` is null: `Artifact` implements `Comparable<Artifact>`,
    /// but the artifact's class (`DerivedArtifact`, `SpecialArtifact`) does not declare
    /// `Comparable` of itself, which is what `HashMap.comparableClassFor` asks.
    // Java: java/util/HashMap.java HashMap.comparableClassFor
    fn compare_comparable(&self, _other: &Self) -> Option<std::cmp::Ordering> {
        None
    }

    fn java_class_name(&self) -> &str {
        if self.0.is_special_artifact_instance() {
            "com.google.devtools.build.lib.actions.Artifact$SpecialArtifact"
        } else {
            "com.google.devtools.build.lib.actions.Artifact$DerivedArtifact"
        }
    }
}
