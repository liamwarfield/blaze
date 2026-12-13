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
// environments. It holds its entries like the action layer's interners do: an entry no one else
// holds is released at `blaze_util::system_gc` (Java's collection points), so the cache never
// keeps an interned environment alive past a collection (review N-3, 2026-12-12).
pub fn to_actions_env_arc(env: &ConfigActionEnvironment) -> Arc<ActionEnvironment> {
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

/// The cache of [`to_actions_env_arc`]; its sweep is registered on first use.
// PORT: no Java counterpart (performance, baab60e9).
type InternedEnvironments = RwLock<Vec<(ConfigActionEnvironment, Arc<ActionEnvironment>)>>;
static INTERNED: LazyLock<InternedEnvironments> = LazyLock::new(|| {
    blaze_util::system_gc::register(sweep_interned);
    RwLock::new(Vec::new())
});

/// The collector's part for [`INTERNED`]: drops every entry that only the cache holds and returns
/// whether it dropped any; the dropped values are released after the lock (their drop frees
/// entries of the action layer's interners, which `system_gc` sweeps in its next pass).
// PORT: no Java counterpart (performance, baab60e9).
fn sweep_interned() -> bool {
    let mut released = Vec::new();
    {
        let mut guard = INTERNED.write();
        let mut i = 0;
        while i < guard.len() {
            if Arc::strong_count(&guard[i].1) == 1 {
                released.push(guard.swap_remove(i));
            } else {
                i += 1;
            }
        }
    }
    let any = !released.is_empty();
    drop(released);
    any
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// Review N-3: the cache does not keep an environment that no one else holds past
    /// `system_gc()` (Java has no cache; its configuration's environment is collected with the
    /// configuration).
    #[test]
    fn to_actions_env_arc_does_not_keep_an_environment_past_a_collection() {
        let mut vars = BTreeMap::new();
        vars.insert("N3_ONLY_HERE".to_owned(), Some("1".to_owned()));
        let env = ConfigActionEnvironment::split(&vars);
        let first = to_actions_env_arc(&env);
        assert!(Arc::ptr_eq(&first, &to_actions_env_arc(&env)));
        let weak = Arc::downgrade(&first);
        drop(first);
        blaze_util::system_gc::system_gc();
        assert!(weak.upgrade().is_none());
    }
}
