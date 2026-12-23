//! Port of the parts of `analysis/AnalysisUtils.java` analysis uses.

use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_cmdline::Label;
use blaze_packages::attribute::AttributeMap;
use blaze_packages::types::{TriState, Type};
use blaze_vfs::PathFragment;

use crate::rule::rule_context::RuleContext;

/// Returns whether link stamping is enabled for a TriState stamp attribute: false in a tool
/// configuration, otherwise the attribute's value, or the stamp option when it is AUTO.
// Java: com/google/devtools/build/lib/analysis/AnalysisUtils.java:46 AnalysisUtils.isStampingEnabled
pub fn is_stamping_enabled_tri_state(stamp: TriState, config: &BuildConfigurationValue) -> bool {
    if config.is_tool_configuration() {
        return false;
    }
    stamp == TriState::Yes || (stamp == TriState::Auto && config.stamp_binaries())
}

/// Returns whether link stamping is enabled for a rule: the rule's `stamp` attribute (a tristate
/// or an integer) as [`is_stamping_enabled_tri_state`] reads it; false when the rule has no such
/// attribute.
// Java: com/google/devtools/build/lib/analysis/AnalysisUtils.java:60 AnalysisUtils.isStampingEnabled
pub fn is_stamping_enabled_with_config(
    rule_context: &RuleContext,
    config: &BuildConfigurationValue,
) -> bool {
    if rule_context.attributes().has_typed("stamp", Type::Tristate) {
        let stamp = rule_context
            .attributes()
            .get("stamp", Type::Tristate)
            .and_then(|v| v.as_tri_state())
            .unwrap_or_else(|| panic!("NullPointerException: stamp"));
        return is_stamping_enabled_tri_state(stamp, config);
    }
    if rule_context.attributes().has_typed("stamp", Type::Integer) {
        let stamp = rule_context
            .attributes()
            .get("stamp", Type::Integer)
            .and_then(|v| v.as_int())
            .unwrap_or_else(|| panic!("NullPointerException: stamp"));
        return is_stamping_enabled_tri_state(TriState::from_int(stamp), config);
    }
    false
}

// Java: com/google/devtools/build/lib/analysis/AnalysisUtils.java:72 AnalysisUtils.isStampingEnabled
pub fn is_stamping_enabled(rule_context: &RuleContext) -> bool {
    is_stamping_enabled_with_config(rule_context, rule_context.get_configuration())
}

/// Returns a path fragment qualified by the rule name and unique fragment to disambiguate
/// artifacts produced from the source file appearing in multiple rules.
///
/// For example "//pkg:target" -> "pkg/&lt;fragment&gt;/target.
// Java: com/google/devtools/build/lib/analysis/AnalysisUtils.java:147 AnalysisUtils.getUniqueDirectory
pub fn get_unique_directory(
    label: &Label,
    fragment: &PathFragment,
    sibling_repository_layout: bool,
) -> PathFragment {
    label
        .get_package_identifier()
        .get_package_path(sibling_repository_layout)
        .get_relative(fragment)
        .get_relative(&PathFragment::create(label.get_name()))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: com/google/devtools/build/lib/analysis/AnalysisUtilsTest (getUniqueDirectory).
    #[test]
    fn unique_directory() {
        let label = Label::parse_canonical_unchecked("//pkg:target");
        assert_eq!(
            get_unique_directory(&label, &PathFragment::create("_objs"), false).get_path_string(),
            "pkg/_objs/target"
        );
        let root = Label::parse_canonical_unchecked("//:charclass_test");
        assert_eq!(
            get_unique_directory(&root, &PathFragment::create("_objs"), false).get_path_string(),
            "_objs/charclass_test"
        );
    }
}
