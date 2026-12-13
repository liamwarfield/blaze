//! Port of `analysis/OptionsDiffPredicate.java`.

use std::sync::{Arc, LazyLock};

use blaze_options::Value;
use blaze_options::definition::OptionDefinitionRef;

use crate::build_options::BuildOptions;
use crate::fragment_options_class::FragmentOptionsClass;

/// Predicate for determining whether the analysis cache should be cleared, given the new and old
/// value of an option which has changed and the values of the other new options.
///
/// PORT: Java's `OptionDefinition` knows its declaring options class
/// (`option.getField().getDeclaringClass()`); here that class is passed alongside the option.
/// The predicate is shared (`Arc`) so that a provider can hold it and compare it with
/// [`ALWAYS_INVALIDATE`] by identity, as Java's builder does.
// Java: com/google/devtools/build/lib/analysis/OptionsDiffPredicate.java:24 OptionsDiffPredicate
pub type OptionsDiffPredicate = Arc<
    dyn Fn(
            &BuildOptions,
            FragmentOptionsClass,
            OptionDefinitionRef,
            &Option<Value>,
            &Option<Value>,
        ) -> bool
        + Send
        + Sync,
>;

// Java: com/google/devtools/build/lib/analysis/OptionsDiffPredicate.java:25 OptionsDiffPredicate.ALWAYS_INVALIDATE
pub static ALWAYS_INVALIDATE: LazyLock<OptionsDiffPredicate> =
    LazyLock::new(|| Arc::new(|_options, _class, _option, _old_value, _new_value| true));

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fragment_options_class::{CORE_OPTIONS, TEST_OPTIONS};

    #[test]
    fn always_invalidate_is_true_and_the_test_configuration_predicate_is_registered() {
        let options =
            BuildOptions::get_default_build_options_for_fragments(&[&CORE_OPTIONS, &TEST_OPTIONS]);
        let cpu = CORE_OPTIONS
            .options_class()
            .definitions()
            .find(|d| d.get_option_name() == "cpu")
            .unwrap();
        assert!((ALWAYS_INVALIDATE)(
            &options,
            &CORE_OPTIONS,
            cpu,
            &None,
            &None
        ));
        // Options outside of TestOptions always prompt invalidation.
        let registered = &*crate::fragments::test_configuration::SHOULD_INVALIDATE_FOR_OPTION_DIFF;
        assert!(registered(&options, &CORE_OPTIONS, cpu, &None, &None));
        assert!(!Arc::ptr_eq(registered, &ALWAYS_INVALIDATE));
    }
}
