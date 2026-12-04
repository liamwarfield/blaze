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
/// PORT: java-hash-order. Java fills a `HashMap<Artifact, ...>` and copies it into the `Dict`,
/// so `by_file` iterates in the artifacts' hash order (their hash includes the owner key's);
/// here it is the order of the actions and their outputs.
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
// Java: com/google/devtools/build/lib/analysis/ActionsProvider.java:43 ActionsProvider.create
pub fn create_from<'v>(actions: &[CreatedAction], heap: Heap<'v>) -> Value<'v> {
    let mut by_file: Vec<(Value<'v>, Value<'v>)> = Vec::new();
    let mut seen: std::collections::HashSet<Artifact> = std::collections::HashSet::new();
    for entry in actions {
        let outputs = match entry {
            CreatedAction::Action(action) => action.get_outputs(),
            CreatedAction::PendingMapDirectoryTemplate { outputs } => outputs.clone(),
        };
        // The action object (one value for all its outputs).
        let mut value: Option<Value<'v>> = None;
        for artifact in outputs {
            // In the case that two actions generated the same artifact, the first wins. They
            // ought to be equal anyway.
            if !seen.insert(artifact.clone()) {
                continue;
            }
            let action = *value.get_or_insert_with(|| match entry {
                CreatedAction::Action(action) => action_value(action, heap),
                CreatedAction::PendingMapDirectoryTemplate { outputs } => action_template_value(
                    Some(
                        "com.google.devtools.build.lib.analysis.actions.StarlarkMapActionTemplate",
                    ),
                    crate::actions::starlark_map_action_template::pretty_print(outputs.iter()),
                    heap,
                ),
            });
            by_file.push((heap.alloc(StarlarkFile::new(artifact)), action));
        }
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
