//! Port of `src/test/java/com/google/devtools/build/lib/analysis/config/FragmentRegistryTest.java`.
//!
//! The Java test declares test-only `FragmentOptions` classes (`OptionsA`, `OptionsB`,
//! `MoreOptions`, `EvenMoreOptions`) and fragments requiring them; both are declared below.

use std::sync::Arc;

use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::fragment::{
    Fragment, FragmentClassInfo, FragmentRegistry, InvalidConfigurationException,
};
use blaze_build_config::fragment_options_class::FragmentOptionsClass;

/// The test's empty `FragmentOptions` classes (`private static final class OptionsA extends
/// FragmentOptions {}`, ...), each with its `Class` handle.
macro_rules! empty_fragment_options {
    ($($name:ident, $handle:ident, $java_name:literal;)*) => {
        $(
            blaze_options::options! {
                pub struct $name {}
            }

            impl blaze_optdefs::fragment::FragmentOptions for $name {}

            static $handle: blaze_build_config::fragment_options_class::FragmentOptionsClassInfo =
                blaze_build_config::fragment_options_class::FragmentOptionsClassInfo::of::<$name>(
                    $java_name,
                );
        )*
    };
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/FragmentRegistryTest.java:31 (test) FragmentRegistryTest.OptionsA
empty_fragment_options! {
    OptionsA, OPTIONS_A, "com.google.devtools.build.lib.analysis.config.FragmentRegistryTest$OptionsA";
    OptionsB, OPTIONS_B, "com.google.devtools.build.lib.analysis.config.FragmentRegistryTest$OptionsB";
    MoreOptions, MORE_OPTIONS, "com.google.devtools.build.lib.analysis.config.FragmentRegistryTest$MoreOptions";
    EvenMoreOptions, EVEN_MORE_OPTIONS, "com.google.devtools.build.lib.analysis.config.FragmentRegistryTest$EvenMoreOptions";
}

/// `@RequiresOptions(options = OptionsA.class)`.
fn options_a() -> Vec<FragmentOptionsClass> {
    vec![&OPTIONS_A]
}

/// `@RequiresOptions(options = OptionsB.class)`.
fn options_b() -> Vec<FragmentOptionsClass> {
    vec![&OPTIONS_B]
}

fn never_constructed(
    _options: &BuildOptions,
) -> Result<Arc<dyn Fragment>, InvalidConfigurationException> {
    panic!("FragmentRegistryTest fragments are never constructed")
}

static FRAGMENT_A: FragmentClassInfo = FragmentClassInfo {
    java_name: "com.google.devtools.build.lib.analysis.config.FragmentRegistryTest$FragmentA",
    starlark_name: None,
    required_options: options_a,
    requires_starlark_options: false,
    constructor: never_constructed,
};

static FRAGMENT_B: FragmentClassInfo = FragmentClassInfo {
    java_name: "com.google.devtools.build.lib.analysis.config.FragmentRegistryTest$FragmentB",
    starlark_name: None,
    required_options: options_b,
    requires_starlark_options: false,
    constructor: never_constructed,
};

/// The message of the panic `f` raises.
fn panic_message(f: impl FnOnce() + std::panic::UnwindSafe) -> String {
    let payload = std::panic::catch_unwind(f).expect_err("expected IllegalArgumentException");
    if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else if let Some(s) = payload.downcast_ref::<&str>() {
        s.to_string()
    } else {
        String::new()
    }
}

/// The names of a registry's fragment classes, in order.
fn fragment_names(set: &blaze_build_config::fragment::FragmentClassSet) -> Vec<&'static str> {
    set.iter().map(|c| c.get_name()).collect()
}

fn option_names(classes: &[FragmentOptionsClass]) -> Vec<&'static str> {
    classes.iter().map(|c| c.get_name()).collect()
}

// Java: FragmentRegistryTest.createsRegistry
#[test]
fn creates_registry() {
    let registry = FragmentRegistry::create(
        /* all_fragments= */ vec![&FRAGMENT_A, &FRAGMENT_B],
        /* universal_fragments= */ vec![&FRAGMENT_B],
        /* additional_options= */ vec![&MORE_OPTIONS, &EVEN_MORE_OPTIONS],
    );

    // containsExactly (any order)
    let sorted = |mut v: Vec<&'static str>| {
        v.sort();
        v
    };
    assert_eq!(
        sorted(fragment_names(registry.get_all_fragments())),
        sorted(vec![FRAGMENT_A.java_name, FRAGMENT_B.java_name])
    );
    assert_eq!(
        fragment_names(registry.get_universal_fragments()),
        vec![FRAGMENT_B.java_name]
    );
    assert_eq!(
        sorted(option_names(registry.get_options_classes())),
        sorted(vec![
            OPTIONS_A.get_name(),
            OPTIONS_B.get_name(),
            MORE_OPTIONS.get_name(),
            EVEN_MORE_OPTIONS.get_name()
        ])
    );
}

// Java: FragmentRegistryTest.canonicalizesOrder
#[test]
fn canonicalizes_order() {
    let registry1 = FragmentRegistry::create(
        /* all_fragments= */ vec![&FRAGMENT_A, &FRAGMENT_B],
        /* universal_fragments= */ vec![&FRAGMENT_A, &FRAGMENT_B],
        /* additional_options= */ vec![&MORE_OPTIONS, &EVEN_MORE_OPTIONS],
    );
    let registry2 = FragmentRegistry::create(
        /* all_fragments= */ vec![&FRAGMENT_B, &FRAGMENT_A],
        /* universal_fragments= */ vec![&FRAGMENT_B, &FRAGMENT_A],
        /* additional_options= */ vec![&EVEN_MORE_OPTIONS, &MORE_OPTIONS],
    );
    // containsAtLeastElementsIn(...).inOrder() of two lists with the same elements: equal lists.
    assert_eq!(
        fragment_names(registry1.get_all_fragments()),
        fragment_names(registry2.get_all_fragments())
    );
    assert_eq!(
        fragment_names(registry1.get_universal_fragments()),
        fragment_names(registry2.get_universal_fragments())
    );
    assert_eq!(
        option_names(registry1.get_options_classes()),
        option_names(registry2.get_options_classes())
    );
}

#[test]
fn all_fragments_must_contain_universal_fragments() {
    let message = panic_message(|| {
        FragmentRegistry::create(
            /* all_fragments= */ vec![&FRAGMENT_A],
            /* universal_fragments= */ vec![&FRAGMENT_B],
            /* additional_options= */ vec![],
        );
    });

    assert!(
        message.starts_with("IllegalArgumentException"),
        "{}",
        message
    );
    assert!(
        message.contains("Missing universally required fragments"),
        "{}",
        message
    );
    assert!(message.contains("FragmentB"), "{}", message);
}
