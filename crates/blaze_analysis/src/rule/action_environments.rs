//! Conversion between the two ports of `actions/ActionEnvironment.java`: the configuration's
//! (`blaze_build_config::action_environment::ActionEnvironment`, fixed map + inherited set,
//! both sorted) and the action layer's (`blaze_actions::ActionEnvironment`).
//!
//! Java has one class; `BuildConfigurationValue.getActionEnvironment()` returns the object that
//! actions fingerprint. The configuration's environment is built by `ActionEnvironment.split`
//! (sorted keys), so the converted value iterates in the same order.

use std::sync::{Arc, LazyLock};

use blaze_actions::ActionEnvironment;
use blaze_build_config::action_environment::ActionEnvironment as ConfigActionEnvironment;
use indexmap::{IndexMap, IndexSet};
use parking_lot::RwLock;

/// `configuration.getActionEnvironment()` / `getTestActionEnvironment()` as the action layer's
/// type.
// Java: com/google/devtools/build/lib/actions/ActionEnvironment.java:56 ActionEnvironment.create
pub fn to_actions_env(env: &ConfigActionEnvironment) -> ActionEnvironment {
    let fixed: IndexMap<String, String> = env
        .get_fixed_env()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let inherited: IndexSet<String> = env.get_inherited_env().iter().cloned().collect();
    ActionEnvironment::create(fixed, inherited)
}

/// Shared interned `Arc<ActionEnvironment>` for a configuration's environment.
///
/// There are typically only a handful of distinct configuration environments per build, whereas
/// hundreds of thousands of `SpawnAction` and `CppCompileAction` instances request them.
// PORT: no Java counterpart (performance, baab60e9): an interner of the configurations' action
// environments.
pub fn to_actions_env_arc(env: &ConfigActionEnvironment) -> Arc<ActionEnvironment> {
    static INTERNED: LazyLock<RwLock<Vec<(ConfigActionEnvironment, Arc<ActionEnvironment>)>>> =
        LazyLock::new(|| RwLock::new(Vec::new()));
    const MAX_INTERNED: usize = 64;
    {
        let guard = INTERNED.read();
        for (k, v) in guard.iter() {
            if k == env {
                return Arc::clone(v);
            }
        }
    }
    let converted = Arc::new(to_actions_env(env));
    let mut guard = INTERNED.write();
    for (k, v) in guard.iter() {
        if k == env {
            return Arc::clone(v);
        }
    }
    if guard.len() < MAX_INTERNED {
        guard.push((env.clone(), Arc::clone(&converted)));
    }
    converted
}
