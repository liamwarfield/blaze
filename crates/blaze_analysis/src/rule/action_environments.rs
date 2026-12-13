//! Conversion between the two ports of `actions/ActionEnvironment.java`: the configuration's
//! (`blaze_build_config::action_environment::ActionEnvironment`, fixed map + inherited set,
//! both sorted) and the action layer's (`blaze_actions::ActionEnvironment`).
//!
//! Java has one class; `BuildConfigurationValue.getActionEnvironment()` returns the object that
//! actions fingerprint. The configuration's environment holds the action layer's instance that
//! `ActionEnvironment.split` interned when it was made, and the conversion returns that
//! instance: its order is the order of the first equal environment interned, not the sorted
//! order of the configuration's own maps (review N-7, 2026-12-13).

use std::sync::Arc;

use blaze_actions::ActionEnvironment;
use blaze_build_config::action_environment::ActionEnvironment as ConfigActionEnvironment;

/// `configuration.getActionEnvironment()` / `getTestActionEnvironment()` as the action layer's
/// type: the instance the configuration's environment interned when it was made
/// (`ActionEnvironment.split`, ActionEnvironment.java:90 -> :67-72, when the configuration value
/// is created, BuildConfigurationValue.java:228, :289).
// Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationValue.java:530 BuildConfigurationValue.getActionEnvironment
pub fn to_actions_env(env: &ConfigActionEnvironment) -> ActionEnvironment {
    (**env.actions_environment()).clone()
}

/// [`to_actions_env`] as the shared `Arc` the configuration's environment holds (the same
/// instance for every action of the configuration, as Java's one object).
// Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationValue.java:530 BuildConfigurationValue.getActionEnvironment
pub fn to_actions_env_arc(env: &ConfigActionEnvironment) -> Arc<ActionEnvironment> {
    Arc::clone(env.actions_environment())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use indexmap::{IndexMap, IndexSet};

    use super::*;

    fn config_env(vars: &[(&str, &str)]) -> ConfigActionEnvironment {
        let map: BTreeMap<String, Option<String>> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), Some(v.to_string())))
            .collect();
        ConfigActionEnvironment::split(&map)
    }

    /// The order of a rule's environment `{PATH, A}` (review N-5's probe), equal to the
    /// configuration's `{A, PATH}`.
    fn rule_env(path_key: &str, a_key: &str) -> ActionEnvironment {
        let fixed: IndexMap<String, String> = [(path_key, "/bin"), (a_key, "1")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        ActionEnvironment::create(fixed, IndexSet::new())
    }

    fn keys(env: &ActionEnvironment) -> Vec<String> {
        env.get_fixed_env().keys().cloned().collect()
    }

    /// Review N-5: the configuration's environment is interned when it is made, so an equal
    /// environment made later gets its (sorted) order, before and after a collection while the
    /// configuration's environment lives (Java: the configuration value holds it). Before the
    /// repair the configuration's environment was interned only when an action asked for it
    /// (`to_actions_env_arc`'s cache), so an equal environment made first kept its own order
    /// (series D of action_environment_order_across_commands_test failed with the rule's key).
    #[test]
    fn the_configuration_environment_wins_over_an_equal_environment_made_later() {
        let env = config_env(&[("N5_PATH", "/bin"), ("N5_A", "1")]);
        let held = to_actions_env_arc(&env);
        assert!(Arc::ptr_eq(&held, &to_actions_env_arc(&env)));
        drop(held);
        assert_eq!(keys(&rule_env("N5_PATH", "N5_A")), ["N5_A", "N5_PATH"]);
        blaze_util::system_gc::system_gc();
        assert_eq!(keys(&rule_env("N5_PATH", "N5_A")), ["N5_A", "N5_PATH"]);
        assert_eq!(rule_env("N5_PATH", "N5_A"), to_actions_env(&env));
    }

    /// Nothing keeps the configuration's instance once its environment is gone (review N-3: no
    /// cache beside the configuration): after a collection an equal environment has its own order.
    #[test]
    fn nothing_keeps_the_environment_after_the_configuration_environment_is_gone() {
        let env = config_env(&[("N5_GONE_PATH", "/bin"), ("N5_GONE_A", "1")]);
        let weak = Arc::downgrade(&to_actions_env_arc(&env));
        drop(env);
        blaze_util::system_gc::system_gc();
        assert!(weak.upgrade().is_none());
        assert_eq!(
            keys(&rule_env("N5_GONE_PATH", "N5_GONE_A")),
            ["N5_GONE_PATH", "N5_GONE_A"]
        );
    }
}
