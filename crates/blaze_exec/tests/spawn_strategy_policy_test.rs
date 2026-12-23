//! Tests for `SpawnStrategyPolicy`.
// Java: src/test/java/com/google/devtools/build/lib/exec/SpawnStrategyPolicyTest.java:27 SpawnStrategyPolicyTest

use blaze_exec::exec::spawn_strategy_policy::SpawnStrategyPolicy;
use blaze_protos::blaze::strategy_policy::{MnemonicPolicy, StrategiesForMnemonic};

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|s| s.to_string()).collect()
}

// Java: src/test/java/com/google/devtools/build/lib/exec/SpawnStrategyPolicyTest.java:30 SpawnStrategyPolicyTest.applyEmptyPolicyListAllowsEverything
#[test]
fn apply_empty_policy_list_allows_everything() {
    let under_test = SpawnStrategyPolicy::create(&MnemonicPolicy::default());

    let strategies = strings(&["foo", "bar"]);
    assert_eq!(
        under_test.apply_for_mnemonic("mnemonic1", &strategies),
        strategies
    );
}

// Java: src/test/java/com/google/devtools/build/lib/exec/SpawnStrategyPolicyTest.java:40 SpawnStrategyPolicyTest.applyNonOverriddenMnemonicUsesDefaultAllowList
#[test]
fn apply_non_overridden_mnemonic_uses_default_allow_list() {
    let under_test = SpawnStrategyPolicy::create(&mnemonic_policy(
        vec![strategies_for_mnemonic("mnemonic1", &["baz"])],
        &["foo", "bar"],
    ));

    assert_eq!(
        under_test.apply_for_mnemonic("not-mnemonic1", &strings(&["foo", "bar", "baz"])),
        strings(&["foo", "bar"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/exec/SpawnStrategyPolicyTest.java:53 SpawnStrategyPolicyTest.applyPerStrategyAllowListUsedToFilterStrategies
#[test]
fn apply_per_strategy_allow_list_used_to_filter_strategies() {
    let under_test = SpawnStrategyPolicy::create(&mnemonic_policy(
        vec![strategies_for_mnemonic("mnemonic1", &["baz"])],
        &["foo", "bar"],
    ));

    assert_eq!(
        under_test.apply_for_mnemonic("mnemonic1", &strings(&["foo", "bar", "baz"])),
        strings(&["baz"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/exec/SpawnStrategyPolicyTest.java:65 SpawnStrategyPolicyTest.applyPerStrategyAllowListLastListPerMnemonicWins
#[test]
fn apply_per_strategy_allow_list_last_list_per_mnemonic_wins() {
    let under_test = SpawnStrategyPolicy::create(&mnemonic_policy(
        vec![
            strategies_for_mnemonic("mnemonic1", &["bar"]),
            strategies_for_mnemonic("mnemonic1", &["foo", "bar"]),
        ],
        &["boom"],
    ));

    assert_eq!(
        under_test.apply_for_mnemonic("mnemonic1", &strings(&["foo", "bar", "baz"])),
        strings(&["foo", "bar"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/exec/SpawnStrategyPolicyTest.java:80 SpawnStrategyPolicyTest.applyDefaultAllowList
#[test]
fn apply_default_allow_list() {
    let under_test = SpawnStrategyPolicy::create(&mnemonic_policy(vec![], &["foo", "baz"]));

    assert_eq!(
        under_test.apply(&strings(&["foo", "bar", "baz"])),
        strings(&["foo", "baz"])
    );
}

/// `mnemonicPolicy(strategyAllowList, defaultAllowlist)`.
fn mnemonic_policy(
    strategy_allow_list: Vec<StrategiesForMnemonic>,
    default_allowlist: &[&str],
) -> MnemonicPolicy {
    MnemonicPolicy {
        strategy_allowlist: strategy_allow_list,
        default_allowlist: strings(default_allowlist),
        ..Default::default()
    }
}

/// `strategiesForMnemonic(mnemonic, strategies...)`.
fn strategies_for_mnemonic(mnemonic: &str, strategies: &[&str]) -> StrategiesForMnemonic {
    StrategiesForMnemonic {
        mnemonic: Some(mnemonic.to_string()),
        strategy: strings(strategies),
        ..Default::default()
    }
}
