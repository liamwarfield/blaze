//! Java's interning of action environments: `ActionEnvironment.create` and
//! `withAdditionalFixedVariables` through `actionEnvironmentInterner`
//! (`actions/ActionEnvironment.java:52-72`, `:143-153`) and `SpawnAction.Builder.setEnvironment`
//! through `envInterner` (`analysis/actions/SpawnAction.java:891-900`). Equality is
//! `ImmutableMap.equals` (order ignored); an equal environment created while the first is still in
//! the table gets the first one's order. An entry no one holds leaves the table only at a
//! collection point (`blaze_util::system_gc::system_gc`, the ports of Java's `System.gc()`). Oracle evidence (2026-12-12, `~/.cache/blaze/work/debugger-fix/
//! env-probe`): two `run_shell` actions of one target with the same `env` in opposite order, on
//! the `use_default_shell_env = False` and `True` paths; swapping the creation order changes the
//! action keys of all four actions, so the second action of each pair takes the first one's order.
//! Each test uses variable names of its own because the interners are process-wide.

use std::sync::Arc;

use blaze_actions::ActionEnvironment;
use blaze_actions::actions::path_mapper::OutputPathsMode;
use blaze_actions::analysis::actions::spawn_action::{SpawnAction, SpawnActionConfiguration};
use indexmap::{IndexMap, IndexSet};

fn map(kv: &[(&str, &str)]) -> IndexMap<String, String> {
    kv.iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn keys(m: &IndexMap<String, String>) -> Vec<&str> {
    m.keys().map(String::as_str).collect()
}

struct Config {
    action_env: Arc<ActionEnvironment>,
}

impl SpawnActionConfiguration for Config {
    fn get_action_environment(&self) -> Arc<ActionEnvironment> {
        Arc::clone(&self.action_env)
    }
    fn modified_execution_info(
        &self,
        execution_info: &IndexMap<String, String>,
        _mnemonic: &str,
    ) -> IndexMap<String, String> {
        execution_info.clone()
    }
    fn get_output_paths_mode(&self) -> OutputPathsMode {
        OutputPathsMode::OFF
    }
}

fn config() -> Config {
    Config {
        action_env: Arc::new(ActionEnvironment::create(
            map(&[("PATH", "/bin:/usr/bin:/usr/local/bin")]),
            IndexSet::new(),
        )),
    }
}

#[test]
fn create_gives_a_later_equal_environment_the_first_order() {
    let first = ActionEnvironment::create(
        map(&[("C1_ZED", "1"), ("C1_ALPHA", "2"), ("C1_MID", "3")]),
        IndexSet::new(),
    );
    let second = ActionEnvironment::create(
        map(&[("C1_ALPHA", "2"), ("C1_MID", "3"), ("C1_ZED", "1")]),
        IndexSet::new(),
    );
    assert_eq!(
        keys(&second.get_fixed_env()),
        vec!["C1_ZED", "C1_ALPHA", "C1_MID"]
    );
    assert_eq!(first, second);
}

/// Once nothing holds the first instance, Java's weak interner still returns it until its
/// collector clears the entry. Root's ruling (2026-12-12, review N-1 of the rest re-check): the
/// entry is collected only where Java's collector is certain to have run, at Java's explicit
/// `System.gc()` calls (`system_gc`). Without a collection point the first order is kept; after
/// `system_gc()` a new equal environment keeps its own order. Only this test of the binary
/// collects; the others' entries are their own names.
#[test]
fn create_after_release_keeps_the_first_order_until_system_gc() {
    let first =
        ActionEnvironment::create(map(&[("C2_ZED", "1"), ("C2_ALPHA", "2")]), IndexSet::new());
    drop(first);
    let second =
        ActionEnvironment::create(map(&[("C2_ALPHA", "2"), ("C2_ZED", "1")]), IndexSet::new());
    assert_eq!(keys(&second.get_fixed_env()), vec!["C2_ZED", "C2_ALPHA"]);
    drop(second);
    blaze_util::system_gc::system_gc();
    let third =
        ActionEnvironment::create(map(&[("C2_ALPHA", "2"), ("C2_ZED", "1")]), IndexSet::new());
    assert_eq!(keys(&third.get_fixed_env()), vec!["C2_ALPHA", "C2_ZED"]);
}

#[test]
fn create_does_not_share_between_different_entries() {
    let _first =
        ActionEnvironment::create(map(&[("C3_ZED", "1"), ("C3_ALPHA", "2")]), IndexSet::new());
    let second = ActionEnvironment::create(
        map(&[("C3_ALPHA", "2"), ("C3_ZED", "other")]),
        IndexSet::new(),
    );
    assert_eq!(keys(&second.get_fixed_env()), vec!["C3_ALPHA", "C3_ZED"]);
}

#[test]
fn with_additional_fixed_variables_gives_a_later_equal_environment_the_first_order() {
    let base = Arc::new(ActionEnvironment::create(
        map(&[("C4_PATH", "/bin")]),
        IndexSet::new(),
    ));
    let first = base.with_additional_fixed_variables(map(&[("C4_ZED", "1"), ("C4_ALPHA", "2")]));
    let second = base.with_additional_fixed_variables(map(&[("C4_ALPHA", "2"), ("C4_ZED", "1")]));
    assert_eq!(
        keys(&second.get_fixed_env()),
        vec!["C4_PATH", "C4_ZED", "C4_ALPHA"]
    );
    assert_eq!(first, second);
}

// The oracle probe's `use_default_shell_env = False` pair.
#[test]
fn create_action_environment_fixed_path_shares_the_first_order() {
    let config = config();
    let _first = SpawnAction::create_action_environment(
        &config,
        false,
        &map(&[("C5_ZED", "1"), ("C5_ALPHA", "2"), ("C5_MID", "3")]),
    );
    let second = SpawnAction::create_action_environment(
        &config,
        false,
        &map(&[("C5_ALPHA", "2"), ("C5_MID", "3"), ("C5_ZED", "1")]),
    );
    assert_eq!(
        keys(&second.get_fixed_env()),
        vec!["C5_ZED", "C5_ALPHA", "C5_MID"]
    );
}

// The oracle probe's `use_default_shell_env = True` pair.
#[test]
fn create_action_environment_default_shell_env_path_shares_the_first_order() {
    let config = config();
    let _first = SpawnAction::create_action_environment(
        &config,
        true,
        &map(&[("C6_ZED", "1"), ("C6_ALPHA", "2"), ("C6_MID", "3")]),
    );
    let second = SpawnAction::create_action_environment(
        &config,
        true,
        &map(&[("C6_ALPHA", "2"), ("C6_MID", "3"), ("C6_ZED", "1")]),
    );
    assert_eq!(
        keys(&second.get_fixed_env()),
        vec!["PATH", "C6_ZED", "C6_ALPHA", "C6_MID"]
    );
}
