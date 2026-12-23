//! Ports of
//! `src/test/java/com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactoryTest.java`.

use std::collections::BTreeSet;
use std::sync::Arc;

use blaze_analysis::config::build_option_details::BuildOptionDetails;
use blaze_analysis::config::transitions::{
    AttributeTransitionData, ConfigurationTransition, NativeTestTransitionFactory,
    NativeTransition, create_attribute_transition, restrict,
};
use blaze_analysis::providers::required_config_fragments_provider::RequiredConfigFragmentsProvider;
use blaze_analysis::required_fragments_util::add_required_fragments;
use blaze_build_config::build_options::{BuildOptions, BuildOptionsView, StarlarkOptionValue};
use blaze_build_config::fragment_options_class::{CPP_OPTIONS, FragmentOptionsClass, JAVA_OPTIONS};
use blaze_cmdline::Label;
use blaze_events::{EventHandler, StoredEventHandler};
use blaze_packages::attribute::TransitionFactory;
use indexmap::IndexMap;

// Use starlark flags for the test since they are easy to set and check.
fn flag_1() -> Label {
    Label::parse_canonical_unchecked("//flag1")
}

fn flag_2() -> Label {
    Label::parse_canonical_unchecked("//flag2")
}

fn str_value(value: &str) -> StarlarkOptionValue {
    StarlarkOptionValue::Str(value.to_owned())
}

// PORT: Java's factories take a `StubData` and have transition type ANY; transition types are not
// modelled here, so each stub factory is an attribute factory and is created with empty
// attribute transition data.
fn create(factory: &TransitionFactory) -> ConfigurationTransition {
    create_attribute_transition(factory, &AttributeTransitionData::default())
        .unwrap_or_else(|e| panic!("TransitionCreationException: {}", e.0))
}

fn apply(transition: &ConfigurationTransition) -> IndexMap<String, BuildOptions> {
    let event_handler = StoredEventHandler::new();
    let options = BuildOptions::builder().build();
    transition
        .apply(&restrict(transition, &options), &event_handler)
        .unwrap_or_else(|_| panic!("InterruptedException"))
}

// Helper methods and classes for the tests.
// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactoryTest.java:183 ComposingTransitionFactoryTest.updateOptions
fn update_options(source: &BuildOptions, flag: &Label, value: &str) -> BuildOptions {
    source
        .clone()
        .to_builder()
        .add_starlark_option(flag.clone(), str_value(value))
        .build()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactoryTest.java:187 ComposingTransitionFactoryTest.StubPatchFactory
#[derive(Debug)]
struct StubPatch {
    flag_label: Label,
    flag_value: String,
}

impl NativeTransition for StubPatch {
    // An anonymous class (a lambda) has the empty simple name.
    fn get_name(&self) -> String {
        String::new()
    }

    fn is_split(&self) -> bool {
        false
    }

    fn patch(&self, options: &BuildOptionsView, _event_handler: &dyn EventHandler) -> BuildOptions {
        update_options(options.underlying(), &self.flag_label, &self.flag_value)
    }
}

fn stub_patch_factory(flag_label: Label, flag_value: &str) -> TransitionFactory {
    let flag_value = flag_value.to_owned();
    NativeTestTransitionFactory::attribute("StubPatchFactory", false, move |_data| {
        ConfigurationTransition::Native(Arc::new(StubPatch {
            flag_label: flag_label.clone(),
            flag_value: flag_value.clone(),
        }))
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactoryTest.java:208 ComposingTransitionFactoryTest.StubSplitFactory
#[derive(Debug)]
struct StubSplit {
    flag_label: Label,
    flag_values: Vec<String>,
}

impl NativeTransition for StubSplit {
    fn get_name(&self) -> String {
        String::new()
    }

    fn is_split(&self) -> bool {
        true
    }

    fn split(
        &self,
        options: &BuildOptionsView,
        _event_handler: &dyn EventHandler,
    ) -> IndexMap<String, BuildOptions> {
        self.flag_values
            .iter()
            .enumerate()
            .map(|(i, value)| {
                (
                    format!("stub_split{i}"),
                    update_options(options.underlying(), &self.flag_label, value),
                )
            })
            .collect()
    }
}

fn stub_split_factory(flag_label: Label, flag_values: &[&str]) -> TransitionFactory {
    let flag_values: Vec<String> = flag_values.iter().map(|v| (*v).to_owned()).collect();
    NativeTestTransitionFactory::attribute("StubSplitFactory", true, move |_data| {
        ConfigurationTransition::Native(Arc::new(StubSplit {
            flag_label: flag_label.clone(),
            flag_values: flag_values.clone(),
        }))
    })
}

/// Custom fragment for use in tests.
// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactoryTest.java:241 ComposingTransitionFactoryTest.TransitionFactoryWithCustomFragments
#[derive(Debug)]
struct WithCustomFragments {
    fragments: Vec<FragmentOptionsClass>,
}

impl NativeTransition for WithCustomFragments {
    fn get_name(&self) -> String {
        String::new()
    }

    fn requires_option_fragments(&self) -> Vec<FragmentOptionsClass> {
        self.fragments.clone()
    }

    fn is_split(&self) -> bool {
        false
    }

    fn patch(&self, options: &BuildOptionsView, _event_handler: &dyn EventHandler) -> BuildOptions {
        options.underlying().clone()
    }
}

fn transition_factory_with_custom_fragments(
    fragments: Vec<FragmentOptionsClass>,
) -> TransitionFactory {
    NativeTestTransitionFactory::attribute(
        "TransitionFactoryWithCustomFragments",
        false,
        move |_data| {
            ConfigurationTransition::Native(Arc::new(WithCustomFragments {
                fragments: fragments.clone(),
            }))
        },
    )
}

fn compose(first: TransitionFactory, second: TransitionFactory) -> TransitionFactory {
    TransitionFactory::compose(first, second)
        .unwrap_or_else(|e| panic!("IncompatibleTransitionsException: {e}"))
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactoryTest.java:53 ComposingTransitionFactoryTest.compose_patch_patch
#[test]
fn compose_patch_patch() {
    // Same flag, will overwrite.
    let composed = compose(
        stub_patch_factory(flag_1(), "value1"),
        stub_patch_factory(flag_1(), "value2"),
    );

    assert!(!composed.is_split());
    let transition = create(&composed);
    let results = apply(&transition);
    assert_eq!(results.len(), 1);
    let result = results.values().next().unwrap();
    assert_eq!(
        result.get_starlark_options().get(&flag_1()),
        Some(&str_value("value2"))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactoryTest.java:75 ComposingTransitionFactoryTest.compose_patch_split
#[test]
fn compose_patch_split() {
    // Different flags, will combine.
    let composed = compose(
        stub_patch_factory(flag_1(), "value1"),
        stub_split_factory(flag_2(), &["value2a", "value2b"]),
    );

    assert!(composed.is_split());
    let transition = create(&composed);
    let results = apply(&transition);
    assert_eq!(results.len(), 2);

    let result0 = results.get("stub_split0").expect("stub_split0");
    assert_eq!(
        result0.get_starlark_options().get(&flag_1()),
        Some(&str_value("value1"))
    );
    assert_eq!(
        result0.get_starlark_options().get(&flag_2()),
        Some(&str_value("value2a"))
    );

    let result1 = results.get("stub_split1").expect("stub_split1");
    assert_eq!(
        result1.get_starlark_options().get(&flag_1()),
        Some(&str_value("value1"))
    );
    assert_eq!(
        result1.get_starlark_options().get(&flag_2()),
        Some(&str_value("value2b"))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactoryTest.java:103 ComposingTransitionFactoryTest.compose_split_patch
#[test]
fn compose_split_patch() {
    // Different flags, will combine.
    let composed = compose(
        stub_split_factory(flag_1(), &["value1a", "value1b"]),
        stub_patch_factory(flag_2(), "value2"),
    );

    assert!(composed.is_split());
    let transition = create(&composed);
    let results = apply(&transition);
    assert_eq!(results.len(), 2);

    let result0 = results.get("stub_split0").expect("stub_split0");
    assert_eq!(
        result0.get_starlark_options().get(&flag_1()),
        Some(&str_value("value1a"))
    );
    assert_eq!(
        result0.get_starlark_options().get(&flag_2()),
        Some(&str_value("value2"))
    );

    let result1 = results.get("stub_split1").expect("stub_split1");
    assert_eq!(
        result1.get_starlark_options().get(&flag_1()),
        Some(&str_value("value1b"))
    );
    assert_eq!(
        result1.get_starlark_options().get(&flag_2()),
        Some(&str_value("value2"))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactoryTest.java:131 ComposingTransitionFactoryTest.compose_split_split
#[test]
fn compose_split_split() {
    // Two split transitions compose into the cross product of their splits, with composed keys.
    let composed = compose(
        stub_split_factory(flag_1(), &["value1a", "value1b"]),
        stub_split_factory(flag_2(), &["value2a", "value2b"]),
    );

    assert!(composed.is_split());
    let transition = create(&composed);
    let results = apply(&transition);
    assert_eq!(
        results.keys().map(String::as_str).collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "stub_split0,stub_split0",
            "stub_split0,stub_split1",
            "stub_split1,stub_split0",
            "stub_split1,stub_split1",
        ])
    );
    let check = |key: &str, value1: &str, value2: &str| {
        let options = results[key].get_starlark_options();
        assert_eq!(options.get(&flag_1()), Some(&str_value(value1)), "{key}");
        assert_eq!(options.get(&flag_2()), Some(&str_value(value2)), "{key}");
    };
    check("stub_split0,stub_split0", "value1a", "value2a");
    check("stub_split0,stub_split1", "value1a", "value2b");
    check("stub_split1,stub_split0", "value1b", "value2a");
    check("stub_split1,stub_split1", "value1b", "value2b");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactoryTest.java:161 ComposingTransitionFactoryTest.compose_noTrans_first
#[test]
fn compose_no_trans_first() {
    let patch = stub_patch_factory(flag_1(), "value");
    let composed = compose(TransitionFactory::NoTransition, patch.clone());

    assert_eq!(composed, patch);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactoryTest.java:171 ComposingTransitionFactoryTest.compose_noTrans_second
#[test]
fn compose_no_trans_second() {
    let patch = stub_patch_factory(flag_1(), "value");
    let composed = compose(patch.clone(), TransitionFactory::NoTransition);

    assert_eq!(composed, patch);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactoryTest.java:271 ComposingTransitionFactoryTest.composed_required_fragments
#[test]
fn composed_required_fragments() {
    let composed = compose(
        transition_factory_with_custom_fragments(vec![&CPP_OPTIONS]),
        transition_factory_with_custom_fragments(vec![&JAVA_OPTIONS]),
    );
    let mut required_fragments = RequiredConfigFragmentsProvider::builder();
    let transition = create(&composed);
    // PORT: Java passes `null` for the option details (no Starlark transition reads them); the
    // Rust parameter is a reference, so the details of empty options stand in.
    let option_details = BuildOptionDetails::for_options(&BuildOptions::builder().build());
    add_required_fragments(&transition, &mut required_fragments, &option_details);
    // `ClassName.getSimpleNameWithOuter` of CppOptions.class and JavaOptions.class.
    assert_eq!(
        required_fragments
            .build()
            .options_classes()
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["CppOptions", "JavaOptions"])
    );
}
