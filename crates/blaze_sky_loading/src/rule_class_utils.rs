//! `RuleClassUtils` (lib/packages/RuleClassUtils.java): rule class utilities.
//!
//! PORT: Java's class is in `lib.packages`, but it reads `lib.skyframe.StarlarkBuiltinsValue`;
//! Blaze ports that value in this crate ([`crate::starlark_builtins`]), which depends on
//! `blaze_packages`, so the class sits here and not in `blaze_packages`.

use std::sync::Arc;

use blaze_packages::native_rules::RuleClassProvider;
use blaze_packages::rule_class::RuleClass;
use starlark::values::{FrozenValue, Value, ValueLike};

use crate::starlark_builtins::StarlarkBuiltinsValue;

/// The rule class of a `RuleFunction` value (native rule functions and the value `rule()`
/// returns), or `None` for any other value (Java `instanceof RuleFunction`).
fn rule_function_rule_class(value: Value) -> Option<Arc<RuleClass>> {
    if let Some(state) =
        blaze_packages::starlark_defs::rule_class_functions::rule_function_state(value)
    {
        // RuleFunction.getRuleClass (StarlarkRuleFunction.getRuleClass).
        return Some(
            state
                .rule_class()
                .cloned()
                .expect("IllegalStateException: rule class not exported"),
        );
    }
    value
        .downcast_ref::<blaze_packages::native_rules::builtin_rule_function::BuiltinRuleFunctionValue>()
        .map(|f| f.get_rule_class())
}

/// `entry.getValue() instanceof StarlarkFunction || entry.getValue() instanceof
/// MacroFunctionApi`.
fn is_starlark_function_or_macro(value: Value) -> bool {
    // A `def` function is starlark-rust's "function" type.
    value.get_type() == "function"
        || value
            .downcast_ref::<blaze_packages::starlark_defs::macro_function::MacroFunctionGen<FrozenValue>>()
            .is_some()
}

/// Returns the sorted list of all builtin rule classes.
///
/// Unlike `RuleClassProvider.getRuleClassMap`, this method returns real Starlark builtins
/// instead of stub overridden native rules.
///
/// `include_macro_wrapped_rules`: if true, include rule classes for rules wrapped in macros.
// PORT: skipped, the private constructor of a static-only class: RuleClassUtils.<init>
// Java: com/google/devtools/build/lib/packages/RuleClassUtils.java:38 RuleClassUtils.getBuiltinRuleClasses
pub fn get_builtin_rule_classes(
    builtins: &StarlarkBuiltinsValue,
    rule_class_provider: &RuleClassProvider,
    include_macro_wrapped_rules: bool,
) -> Vec<Arc<RuleClass>> {
    let native_rule_classes = rule_class_provider.get_rule_class_map();
    // The conditional for selecting whether or not to load symbols from @_builtins is the same
    // as in PackageFunction.compileBuildFile
    let mut rule_classes: Vec<Arc<RuleClass>>;
    if builtins
        .starlark_semantics
        .experimental_builtins_bzl_path
        .is_empty()
    {
        rule_classes = native_rule_classes.values().cloned().collect();
    } else {
        rule_classes = Vec::with_capacity(builtins.predeclared_for_build.len());
        for (key, entry) in &builtins.predeclared_for_build {
            let value = entry.value.value();
            if let Some(rule_class) = rule_function_rule_class(value) {
                rule_classes.push(rule_class);
            } else if is_starlark_function_or_macro(value) && include_macro_wrapped_rules {
                // entry.getValue() is a macro in @_builtins which overrides a native rule and
                // wraps a instantiation of a rule target. We cannot get at that main target's
                // rule class directly, so we attempt heuristics.
                // Note that we do not rely on the StarlarkFunction or MacroFunction object's name
                // because the name under which the macro was defined may not match the name
                // under which @_builtins re-exported it.
                if let Some(exported) = builtins
                    .exported_to_java
                    .get(&format!("{key}_rule_function"))
                {
                    // (RuleFunction) builtins.exportedToJava.get(...)
                    let rule_class = rule_function_rule_class(exported.value.value())
                        .expect("ClassCastException: not a RuleFunction");
                    rule_classes.push(rule_class);
                } else if let Some(native) = native_rule_classes.get(key) {
                    rule_classes.push(native.clone());
                }
            }
        }
    }
    // ImmutableList.sortedCopyOf(Comparator.comparing(RuleClass::getName), ...): a stable sort.
    rule_classes.sort_by(|a, b| a.get_name().cmp(b.get_name()));
    rule_classes
}
