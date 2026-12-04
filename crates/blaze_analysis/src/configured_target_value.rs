//! Ports of `skyframe/ConfiguredTargetValue.java` (an interface in Java),
//! `RuleConfiguredTargetValue.java` and `NonRuleConfiguredTargetValue.java`.

use blaze_actions::ActionRef;
use blaze_collect::NestedSet;
use blaze_packages::target::Target;

use crate::configured_target::ConfiguredTarget;

/// The value of `CONFIGURED_TARGET`.
///
/// PORT: Java's two classes become one struct; `actions` is empty for non-rule targets.
/// `target_data` (Java `NonRuleConfiguredTargetValue.targetData`, used by cquery for remote
/// values) is replaced by the loaded `Target` itself, which cquery and aquery read.
// Java: com/google/devtools/build/lib/skyframe/RuleConfiguredTargetValue.java:32 RuleConfiguredTargetValue
// Java: com/google/devtools/build/lib/skyframe/NonRuleConfiguredTargetValue.java:31 NonRuleConfiguredTargetValue
pub struct ConfiguredTargetValue {
    /// `None` only after [`ConfiguredTargetValue::clear`] with `clear_everything`
    /// (`--discard_analysis_cache`).
    configured_target: parking_lot::RwLock<Option<ConfiguredTarget>>,
    /// Java `RuleConfiguredTargetValue.actions` (`configuredTarget.getActions()`): kept by
    /// `clear`, execution needs them.
    actions: Vec<ActionRef>,
    /// Java `transitivePackages` (`--track_transitive_package_loading`); `None` when not
    /// tracked, and after `clear`.
    transitive_packages: parking_lot::RwLock<
        Option<
            NestedSet<
                blaze_actions::analysis::repo_mapping_manifest_action::RepoMappingPackageMetadata,
            >,
        >,
    >,
    /// The target this value configures (`None` only for targets created without one).
    target: Option<Target>,
    /// Whether Java's value is a `RuleConfiguredTargetValue` (the configured target is a
    /// `RuleConfiguredTarget`) rather than a `NonRuleConfiguredTargetValue`; kept for `toString`
    /// after `clear(true)`.
    is_rule_configured_target_value: bool,
}

impl Clone for ConfiguredTargetValue {
    fn clone(&self) -> Self {
        ConfiguredTargetValue {
            configured_target: parking_lot::RwLock::new(self.configured_target.read().clone()),
            actions: self.actions.clone(),
            transitive_packages: parking_lot::RwLock::new(self.transitive_packages.read().clone()),
            target: self.target.clone(),
            is_rule_configured_target_value: self.is_rule_configured_target_value,
        }
    }
}

impl std::fmt::Debug for ConfiguredTargetValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfiguredTargetValue")
            .field("configured_target", &*self.configured_target.read())
            .field("actions", &self.actions)
            .field("target", &self.target)
            .finish()
    }
}

impl ConfiguredTargetValue {
    pub fn new(
        configured_target: ConfiguredTarget,
        actions: Vec<ActionRef>,
        transitive_packages: Option<
            NestedSet<
                blaze_actions::analysis::repo_mapping_manifest_action::RepoMappingPackageMetadata,
            >,
        >,
        target: Option<Target>,
    ) -> Self {
        // Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetFunction.java:513 ConfiguredTargetFunction.createConfiguredTarget
        let is_rule_configured_target_value =
            matches!(configured_target, ConfiguredTarget::Rule(_));
        ConfiguredTargetValue {
            configured_target: parking_lot::RwLock::new(Some(configured_target)),
            actions,
            transitive_packages: parking_lot::RwLock::new(transitive_packages),
            target,
            is_rule_configured_target_value,
        }
    }

    /// The configured target. PORT: Java returns null after `clear(true)`; a reader that runs
    /// after the value was cleared fails loudly here (Java's would fail on the null). Readers
    /// that Java lets see null use [`Self::get_configured_target_or_null`].
    // Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetValue.java:28 ConfiguredTargetValue.getConfiguredTarget
    // getConfiguredObject() is getConfiguredTarget().
    // Java: com/google/devtools/build/lib/analysis/ConfiguredTargetValue.java:45 ConfiguredTargetValue.getConfiguredObject
    // PORT: skipped, remote analysis caching (out of scope): ConfiguredTargetValue.getTargetData
    pub fn get_configured_target(&self) -> ConfiguredTarget {
        self.get_configured_target_or_null().unwrap_or_else(|| {
            panic!(
                "IllegalStateException: the configured target of a cleared value \
                 (--discard_analysis_cache) was read"
            )
        })
    }

    /// Java `getConfiguredTarget()`, null after `clear(true)`.
    // Java: com/google/devtools/build/lib/skyframe/AbstractConfiguredTargetValue.java:43 AbstractConfiguredTargetValue.getConfiguredTarget
    pub fn get_configured_target_or_null(&self) -> Option<ConfiguredTarget> {
        self.configured_target.read().clone()
    }

    // Java: com/google/devtools/build/lib/skyframe/AbstractConfiguredTargetValue.java:54 AbstractConfiguredTargetValue.isCleared
    pub fn is_cleared(&self) -> bool {
        self.configured_target.read().is_none()
    }

    /// Clears data from this value (`--discard_analysis_cache`): the configured target if
    /// `clear_everything`, the transitive packages always. The actions stay.
    // Java: com/google/devtools/build/lib/skyframe/AbstractConfiguredTargetValue.java:59 AbstractConfiguredTargetValue.clear
    pub fn clear(&self, clear_everything: bool) {
        if clear_everything {
            *self.configured_target.write() = None;
        }
        *self.transitive_packages.write() = None;
    }

    // Java: com/google/devtools/build/lib/skyframe/RuleConfiguredTargetValue.java:46 RuleConfiguredTargetValue.getActions
    pub fn get_actions(&self) -> &[ActionRef] {
        &self.actions
    }

    // Java: com/google/devtools/build/lib/skyframe/ConfiguredTargetValue.java:34 ConfiguredTargetValue.getTransitivePackages
    pub fn get_transitive_packages(
        &self,
    ) -> Option<
        NestedSet<
            blaze_actions::analysis::repo_mapping_manifest_action::RepoMappingPackageMetadata,
        >,
    > {
        self.transitive_packages.read().clone()
    }

    pub fn get_target(&self) -> Option<&Target> {
        self.target.as_ref()
    }
}

/// Registers the value's `debugPrint` for `blaze dump --skyframe=value` (Java's `toString`).
pub fn register_debug_print() {
    blaze_skyframe::dump::register_to_string::<ConfiguredTargetValue>(
        configured_target_value_to_string,
    );
}

/// Java builds a `RuleConfiguredTargetValue` for a `RuleConfiguredTarget` and a
/// `NonRuleConfiguredTargetValue` for every other configured target
/// (`ConfiguredTargetFunction.java:513-540`, `IncompatibleTargetChecker.java:359`); each prints
/// with `MoreObjects.toStringHelper`.
// Java: com/google/devtools/build/lib/skyframe/RuleConfiguredTargetValue.java:51 RuleConfiguredTargetValue.toString
// Java: com/google/devtools/build/lib/skyframe/NonRuleConfiguredTargetValue.java:68 NonRuleConfiguredTargetValue.toString
fn configured_target_value_to_string(value: &ConfiguredTargetValue) -> String {
    let configured_target = value.get_configured_target_or_null();
    // `getConfiguredTarget()` is null after `clear(true)`; `toStringHelper` prints "null".
    let configured_target_string = match &configured_target {
        Some(ct) => crate::configuredtargets::configured_target_to_string(ct),
        None => "null".to_string(),
    };
    if value.is_rule_configured_target_value {
        format!(
            "RuleConfiguredTargetValue{{actions=[{}], configuredTarget={}}}",
            value
                .actions
                .iter()
                .map(|a| a.to_string_java())
                .collect::<Vec<_>>()
                .join(", "),
            configured_target_string
        )
    } else {
        format!("NonRuleConfiguredTargetValue{{configuredTarget={configured_target_string}}}")
    }
}
