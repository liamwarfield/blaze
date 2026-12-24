//! Ports of `analysis/config/transitions/*` (`ConfigurationTransition`, `PatchTransition`,
//! `SplitTransition`, `NoTransition`, `NoConfigTransition`, `ComposingTransitionFactory`,
//! `TransitionFactory`, `TransitionUtil`), `analysis/config/ExecutionTransitionFactory`,
//! `analysis/starlark/StarlarkAttributeTransitionProvider`,
//! `analysis/starlark/StarlarkRuleTransitionProvider`,
//! `analysis/test/TestTrimmingTransitionFactory` and
//! `rules/config/ConfigFeatureFlagTaggedTrimmingTransitionFactory`.
//!
//! PORT: Java's open `ConfigurationTransition` / `TransitionFactory` hierarchies are closed here.
//! A loading-phase `blaze_packages::attribute::TransitionFactory` is turned into a
//! [`ConfigurationTransition`] by [`create_attribute_transition`] /
//! [`create_rule_transition`] (Java `TransitionFactory.create(data)`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, LazyLock};

use blaze_build_config::build_options::{BuildOptions, BuildOptionsView};
use blaze_build_config::feature_flag_value::FeatureFlagValue;
use blaze_build_config::fragment_options_class::{
    CONFIG_FEATURE_FLAG_OPTIONS, CORE_OPTIONS, FragmentOptionsClass,
};
use blaze_build_config::function_transition_util::{
    TransitionAttrObject, apply_and_validate_with_attrs, exec_transition_patch,
    exec_transition_required_fragments, get_affected_by_starlark_transition_via_diff,
    update_affected_by_starlark_transition,
};
use blaze_build_config::starlark_transition::{
    StarlarkDefinedConfigTransition, TransitionData, TransitionKind,
};
use blaze_build_config::transitions::{
    EMPTY_OPTIONS, test_trimming_required_fragments, test_trimming_trim_view,
};
use blaze_cmdline::{Label, LabelRepoContext};
use blaze_config::transitions::{
    StarlarkDefinedConfigTransition as LoadingTransition, TransitionKind as LoadingTransitionKind,
};
use blaze_events::{Event, EventHandler};
use blaze_optdefs::fragment::config_feature_flag_options::ConfigFeatureFlagOptions;
use blaze_optdefs::fragment::core_options::{CoreOptions, CoreOptionsOutputDirectoryNamingScheme};
use blaze_optdefs::fragment::test_configuration::TestConfigurationTestOptions;
use blaze_packages::attribute::transition_factory::{
    NativeFactoryPayload, NativeFactoryPayloadRef,
};
use blaze_packages::attribute::{
    Attribute, AttributeMap, NonconfigurableAttributeMapper, NonconfiguredAttributeMapper,
    RawAttributeMapper, TransitionFactory,
};
use blaze_packages::native_rules::base_rule_classes::TAGGED_TRIMMING_ATTR;
use blaze_packages::rule_class::StarlarkCallable;
use blaze_packages::target::{Rule, RuleOrMacroInstance};
use blaze_packages::types::{AttrValue, Type};
use blaze_starlark::structs::{StarlarkInfo, StructProvider};
use indexmap::IndexMap;
use starlark::values::{FrozenHeapRef, Heap, OwnedFrozenValue, Value};

use crate::config::config_matching_provider::ConfigMatchingProvider;
use crate::config::configured_attribute_mapper::{
    AttributeResolutionResult, ConfiguredAttributeMapper,
};

pub use blaze_build_config::starlark_transition::PATCH_TRANSITION_KEY;

/// Java `TransitionFactory.TransitionCreationException` (a `RuntimeException`).
// Java: com/google/devtools/build/lib/analysis/config/transitions/TransitionFactory.java:35 TransitionFactory.TransitionCreationException
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TransitionCreationException(pub String);

// -------------------------------------------------------------------------------------------
// Transition data.

/// Data an attribute transition factory reads (Java `packages/AttributeTransitionData`).
// Java: com/google/devtools/build/lib/packages/AttributeTransitionData.java:33 AttributeTransitionData
#[derive(Clone, Default)]
pub struct AttributeTransitionData<'a> {
    /// Java `attributes()`: the configured attributes of the target the attribute belongs to.
    pub attributes: Option<&'a ConfiguredAttributeMapper>,
    /// Java `executionPlatform()`.
    pub execution_platform: Option<Label>,
    /// Java `analysisData()`: the Starlark exec transition provider (`null` when the build
    /// uses native exec transition logic).
    pub analysis_data: Option<Arc<StarlarkAttributeTransitionProvider>>,
}

/// Data a rule transition factory reads (Java `packages/RuleTransitionData`).
///
/// PORT: `blaze_packages::rule_class::RuleTransitionData` omits the config conditions; this is
/// the full Java record.
// Java: com/google/devtools/build/lib/packages/RuleTransitionData.java:28 RuleTransitionData
#[derive(Clone)]
pub struct RuleTransitionData {
    pub rule: Arc<Rule>,
    pub config_conditions: Arc<IndexMap<blaze_cmdline::Label, ConfigMatchingProvider>>,
    pub config_hash: String,
}

impl RuleTransitionData {
    // Java: com/google/devtools/build/lib/packages/RuleTransitionData.java:38 RuleTransitionData.create
    pub fn create(
        rule: Arc<Rule>,
        config_conditions: Arc<IndexMap<blaze_cmdline::Label, ConfigMatchingProvider>>,
        config_hash: String,
    ) -> RuleTransitionData {
        RuleTransitionData {
            rule,
            config_conditions,
            config_hash,
        }
    }
}

// -------------------------------------------------------------------------------------------
// Configuration transitions.

/// The `attr` struct a Starlark transition implementation receives (Java `StructImpl
/// attrObject`): Starlark attribute names to their (resolved) values.
#[derive(Clone, Debug)]
pub struct TransitionAttributes {
    pub entries: Vec<(String, Option<AttrValue>)>,
    /// Java's `errorMessageForUnknownField` of the struct.
    pub no_attr_error: &'static str,
}

/// Java `StarlarkAttributesCollection.ERROR_MESSAGE_FOR_NO_ATTR`.
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttributesCollection.java:67 StarlarkAttributesCollection.ERROR_MESSAGE_FOR_NO_ATTR
const ERROR_MESSAGE_FOR_NO_ATTR: &str =
    "No attribute '%s' in attr. Make sure you declared a rule attribute with this name.";

const RULE_TRANSITION_NO_ATTR: &str = "No attribute '%s'. Either this attribute does not exist for this rule or the attribute was not resolved because it is set by a select that reads flags the transition may set.";

impl TransitionAttrObject for TransitionAttributes {
    fn alloc<'v>(&self, heap: Heap<'v>) -> Value<'v> {
        // Java: StructProvider.STRUCT.create(attributes, errorMessageForUnknownField).
        let fields: Vec<(String, Value<'v>)> = self
            .entries
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    transition_attr_value_to_starlark(v.as_ref(), heap),
                )
            })
            .collect();
        heap.alloc(StarlarkInfo::with_message(
            heap.alloc(StructProvider),
            fields,
            self.no_attr_error,
        ))
    }
}

/// Java `Attribute.valueToStarlark` for the `attr` object of a Starlark transition.
///
/// PORT: Java's `ComputedDefault` and `LateBoundDefault` are `StarlarkValue`s, so
/// `Starlark.fromJava` returns them unchanged and the transition sees an opaque object.
/// `blaze_packages`' `Attribute::value_to_starlark` leaves these unported; until it gains them,
/// they are wrapped here in [`OpaqueAttributeDefault`] and every other value goes through it.
// Java: com/google/devtools/build/lib/packages/Attribute.java:2442 Attribute.valueToStarlark
fn transition_attr_value_to_starlark<'v>(v: Option<&AttrValue>, heap: Heap<'v>) -> Value<'v> {
    use blaze_packages::attribute::computed_default::{ComputedDefaultKind, LateBoundDefaultKind};
    match v {
        Some(AttrValue::ComputedDefault(c)) => match c.kind() {
            ComputedDefaultKind::Starlark(_) => heap.alloc(StarlarkComputedDefaultValue),
            // Java: a native rule's own `ComputedDefault` subclass (often anonymous).
            ComputedDefaultKind::Native(_) => heap.alloc(OpaqueAttributeDefault {
                java_class_name: c
                    .java_class_name()
                    .expect("a native ComputedDefault carries its Java class"),
            }),
        },
        Some(AttrValue::LateBound(l)) => match l.kind() {
            LateBoundDefaultKind::Label => heap.alloc(LabelLateBoundDefaultValue),
            LateBoundDefaultKind::LabelList => heap.alloc(LabelListLateBoundDefaultValue),
            LateBoundDefaultKind::AlwaysNull => heap.alloc(AlwaysNullLateBoundDefaultValue),
        },
        _ => Attribute::value_to_starlark(v, heap),
    }
}

/// A Java `ComputedDefault` / `LateBoundDefault` subclass seen as a Starlark value: it declares
/// no Starlark method or field; `type()` is the class's simple name (`Starlark.classType`) and
/// `repr` the default `<unknown object <class name>>` (analysis review S2-15).
// Java: net/starlark/java/eval/Starlark.java:337 Starlark.classType
// Java: net/starlark/java/eval/StarlarkValue.java:37 StarlarkValue.repr
macro_rules! attribute_default_value {
    ($name:ident, $type_name:literal, $java_class:literal) => {
        #[derive(
            Debug,
            starlark::any::ProvidesStaticType,
            starlark::values::NoSerialize,
            allocative::Allocative,
        )]
        struct $name;

        starlark::starlark_simple_value!($name);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!("<unknown object ", $java_class, ">"))
            }
        }

        #[starlark::values::starlark_value(type = $type_name)]
        impl<'v> starlark::values::StarlarkValue<'v> for $name {}
    };
}

// Java: com/google/devtools/build/lib/packages/Attribute.java:1523 Attribute.StarlarkComputedDefault
attribute_default_value!(
    StarlarkComputedDefaultValue,
    "StarlarkComputedDefault",
    "com.google.devtools.build.lib.packages.Attribute$StarlarkComputedDefault"
);
// Java: com/google/devtools/build/lib/packages/Attribute.java:1720 Attribute.LabelLateBoundDefault
attribute_default_value!(
    LabelLateBoundDefaultValue,
    "LabelLateBoundDefault",
    "com.google.devtools.build.lib.packages.Attribute$LabelLateBoundDefault"
);
// Java: com/google/devtools/build/lib/packages/Attribute.java:1789 Attribute.LabelListLateBoundDefault
attribute_default_value!(
    LabelListLateBoundDefaultValue,
    "LabelListLateBoundDefault",
    "com.google.devtools.build.lib.packages.Attribute$LabelListLateBoundDefault"
);
// Java: com/google/devtools/build/lib/packages/Attribute.java:1710 Attribute.AlwaysNullLateBoundDefault
attribute_default_value!(
    AlwaysNullLateBoundDefaultValue,
    "AlwaysNullLateBoundDefault",
    "com.google.devtools.build.lib.packages.Attribute$AlwaysNullLateBoundDefault"
);

/// A native rule's own `ComputedDefault` subclass (often anonymous, such as
/// `BaseRuleClasses$1`), whose Java class blaze_packages records with the default.
/// PORT: open S2: `type()` of this value answers "unknown" (starlark-rust's type name is
/// static); Java's `Starlark.type` answers the binary name for an anonymous class
/// (`com.google.devtools.build.lib.analysis.BaseRuleClasses$1`, oracle probe
/// ~/.cache/blaze/work/debugger-fix/probe-pa/a3.txt) and the simple name otherwise. A
/// starlark-rust patch for a dynamic type name is a candidate on the patch owner's list.
// Java: com/google/devtools/build/lib/packages/Attribute.java:1275 Attribute.ComputedDefault
#[derive(
    Debug, starlark::any::ProvidesStaticType, starlark::values::NoSerialize, allocative::Allocative,
)]
struct OpaqueAttributeDefault {
    /// `getClass().getName()`.
    #[allocative(skip)]
    java_class_name: &'static str,
}

starlark::starlark_simple_value!(OpaqueAttributeDefault);

// Java: net/starlark/java/eval/StarlarkValue.java:51 StarlarkValue.repr
impl fmt::Display for OpaqueAttributeDefault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<unknown object {}>", self.java_class_name)
    }
}

#[starlark::values::starlark_value(type = "unknown")]
impl<'v> starlark::values::StarlarkValue<'v> for OpaqueAttributeDefault {}

/// A Starlark-defined transition bound to its `attr` object (Java
/// `StarlarkAttributeTransitionProvider.FunctionSplitTransition` and
/// `StarlarkRuleTransitionProvider.FunctionPatchTransition`, both `StarlarkTransition`s).
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTransition.java:42 StarlarkTransition
#[derive(Clone)]
pub struct StarlarkTransition {
    pub definition: Arc<StarlarkDefinedConfigTransition>,
    pub kind: StarlarkTransitionKind,
    pub attr_object: Arc<TransitionAttributes>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarlarkTransitionKind {
    /// Java `FunctionSplitTransition` of a `StarlarkAttributeTransitionProvider`.
    FunctionSplit {
        allow_immutable_flag_changes: bool,
        is_exec_transition_provider: bool,
    },
    /// Java `FunctionPatchTransition` of a `StarlarkRuleTransitionProvider`.
    FunctionPatch,
}

impl StarlarkTransition {
    /// Returns true if the transition is an exec transition.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttributeTransitionProvider.java:162 FunctionSplitTransition.isExecTransition
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:260 FunctionPatchTransition.isExecTransition
    pub fn is_exec_transition(&self) -> bool {
        match self.kind {
            StarlarkTransitionKind::FunctionSplit {
                is_exec_transition_provider,
                ..
            } => is_exec_transition_provider,
            StarlarkTransitionKind::FunctionPatch => false,
        }
    }

    /// The inputs of the starlark transition as a set of canonicalized labels.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTransition.java:58 StarlarkTransition.getInputs
    pub fn get_inputs(&self) -> Vec<Label> {
        self.definition
            .get_inputs_canonicalized_to_given()
            .iter()
            .map(|(l, _)| l.clone())
            .collect()
    }

    /// The outputs of the starlark transition as a set of canonicalized labels.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTransition.java:63 StarlarkTransition.getOutputs
    pub fn get_outputs(&self) -> Vec<Label> {
        self.definition
            .get_outputs_canonicalized_to_given()
            .iter()
            .map(|(l, _)| l.clone())
            .collect()
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTransition.java:50 StarlarkTransition.getName
    pub fn get_name(&self) -> String {
        format!(
            "Starlark transition:{}",
            match self.definition.get_location() {
                Some(l) => l.to_string(),
                None => "null".to_owned(),
            }
        )
    }

    /// Identity for caching: the definition (one instance per transition object, for the
    /// object's life, see [`starlark_defined_config_transition_of`]; a `StarlarkTransitionCache`
    /// entry keyed by it keeps the definition, so the address names no other one while the
    /// entry lives) and the attribute values it sees.
    // equals/hashCode: the same StarlarkDefinedConfigTransition (identity) and, for a bound
    // transition, equal attribute objects.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTransition.java:356 StarlarkTransition.equals
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTransition.java:369 StarlarkTransition.hashCode
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:265 StarlarkRuleTransitionProvider.FunctionPatchTransition.equals
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:276 StarlarkRuleTransitionProvider.FunctionPatchTransition.hashCode
    fn cache_key(&self) -> String {
        use md5::Digest;
        struct Md5Writer(md5::Md5);
        impl fmt::Write for Md5Writer {
            fn write_str(&mut self, s: &str) -> fmt::Result {
                self.0.update(s.as_bytes());
                Ok(())
            }
        }
        let mut w = Md5Writer(md5::Md5::new());
        let _ = fmt::write(&mut w, format_args!("{:?}", self.attr_object.entries));
        let digest = w.0.finalize();
        format!(
            "{:p}/{:?}/{:x}",
            Arc::as_ptr(&self.definition),
            self.kind,
            digest
        )
    }

    /// Identity for `starlark_build_settings_cache`: inputs/outputs depend only on the transition
    /// definition, not on per-rule attribute values.
    // PORT: no Java counterpart (performance, 43a077f9): the key of
    // `starlark_build_settings_cache`.
    fn build_settings_cache_key(&self) -> String {
        format!("{:p}", Arc::as_ptr(&self.definition))
    }
}

impl fmt::Debug for StarlarkTransition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.get_name())
    }
}

/// A configuration transition (Java `ConfigurationTransition` and its implementations).
// Java: com/google/devtools/build/lib/analysis/config/transitions/ConfigurationTransition.java:29 ConfigurationTransition
#[derive(Clone, Debug)]
pub enum ConfigurationTransition {
    /// Java `NoTransition.INSTANCE`.
    // Java: com/google/devtools/build/lib/analysis/config/transitions/NoTransition.java:29 NoTransition.<init>
    NoTransition,
    /// Java `NoConfigTransition.INSTANCE`.
    // Java: com/google/devtools/build/lib/analysis/config/transitions/NoConfigTransition.java:64 NoConfigTransition.<init>
    NoConfigTransition,
    /// Java `ComposingTransitionFactory.ComposingTransition`.
    // Java: com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactory.java:147 ComposingTransitionFactory.ComposingTransition.<init>
    // PORT: skipped, only ComparingTransition reads it (not used at the pin): ComposingTransitionFactory.ComposingTransition.reasonForOverride
    Composing(Box<ConfigurationTransition>, Box<ConfigurationTransition>),
    /// Java `ExecutionTransitionFactory.ExecTransitionFinalizer`.
    // Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java:161 ExecutionTransitionFactory.ExecTransitionFinalizer.<init>
    ExecTransitionFinalizer {
        execution_platform: Option<Label>,
        main_transition: StarlarkTransition,
    },
    /// Java `TestTrimmingTransitionFactory.TestTrimmingTransition`.
    TestTrimming { testonly: bool },
    /// Java `ConfigFeatureFlagTaggedTrimmingTransitionFactory.ConfigFeatureFlagTaggedTrimmingTransition`.
    // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTaggedTrimmingTransitionFactory.java:53 ConfigFeatureFlagTaggedTrimmingTransitionFactory.ConfigFeatureFlagTaggedTrimmingTransition.<init>
    // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTaggedTrimmingTransitionFactory.java:85 ConfigFeatureFlagTaggedTrimmingTransitionFactory.ConfigFeatureFlagTaggedTrimmingTransition.equals
    // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTaggedTrimmingTransitionFactory.java:93 ConfigFeatureFlagTaggedTrimmingTransitionFactory.ConfigFeatureFlagTaggedTrimmingTransition.hashCode
    ConfigFeatureFlagTaggedTrimming { flags: BTreeSet<Label> },
    /// Java `ConfigFeatureFlagTransitionFactory.ConfigFeatureFlagValuesTransition`: the flag
    /// values (an `ImmutableSortedMap`, natural label order).
    // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactory.java:73 ConfigFeatureFlagTransitionFactory.ConfigFeatureFlagValuesTransition.<init>
    // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactory.java:77 ConfigFeatureFlagTransitionFactory.ConfigFeatureFlagValuesTransition.<init>
    // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactory.java:108 ConfigFeatureFlagTransitionFactory.ConfigFeatureFlagValuesTransition.equals
    // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactory.java:114 ConfigFeatureFlagTransitionFactory.ConfigFeatureFlagValuesTransition.hashCode
    ConfigFeatureFlagValues {
        flag_values: BTreeMap<Label, String>,
    },
    /// Java `StarlarkTransition` subclasses.
    Starlark(StarlarkTransition),
    /// A `PatchTransition` or `SplitTransition` class of test code (see [`NativeTransition`]).
    Native(Arc<dyn NativeTransition>),
}

impl ConfigurationTransition {
    /// Returns the option classes this transition requires to apply.
    // Java: com/google/devtools/build/lib/analysis/config/transitions/ConfigurationTransition.java:42 ConfigurationTransition.requiresOptionFragments
    pub fn requires_option_fragments(&self) -> Vec<FragmentOptionsClass> {
        match self {
            // Java: com/google/devtools/build/lib/analysis/config/transitions/NoConfigTransition.java:67 NoConfigTransition.requiresOptionFragments
            ConfigurationTransition::NoConfigTransition => vec![&CORE_OPTIONS],
            // Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java:183 ExecTransitionFinalizer.requiresOptionFragments
            ConfigurationTransition::ExecTransitionFinalizer { .. } => {
                exec_transition_required_fragments()
            }
            // Java: com/google/devtools/build/lib/analysis/test/TestTrimmingTransitionFactory.java:70 TestTrimmingTransition.requiresOptionFragments
            ConfigurationTransition::TestTrimming { .. } => test_trimming_required_fragments(),
            // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTaggedTrimmingTransitionFactory.java:59 ConfigFeatureFlagTaggedTrimmingTransitionFactory.ConfigFeatureFlagTaggedTrimmingTransition.requiresOptionFragments
            ConfigurationTransition::ConfigFeatureFlagTaggedTrimming { .. } => {
                vec![&CONFIG_FEATURE_FLAG_OPTIONS, &CORE_OPTIONS]
            }
            // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactory.java:84 ConfigFeatureFlagValuesTransition.requiresOptionFragments
            ConfigurationTransition::ConfigFeatureFlagValues { .. } => {
                vec![&CONFIG_FEATURE_FLAG_OPTIONS]
            }
            ConfigurationTransition::NoTransition
            | ConfigurationTransition::Composing(..)
            | ConfigurationTransition::Starlark(_) => Vec::new(),
            // Java: com/google/devtools/build/lib/analysis/config/transitions/ConfigurationTransition.java:42 ConfigurationTransition.requiresOptionFragments
            ConfigurationTransition::Native(t) => t.requires_option_fragments(),
        }
    }

    /// Java `NoTransition.isInstance(transition)`.
    // Java: com/google/devtools/build/lib/analysis/config/transitions/NoTransition.java:56 NoTransition.isInstance
    pub fn is_no_transition(&self) -> bool {
        matches!(self, ConfigurationTransition::NoTransition)
    }

    /// Whether a part of this transition is named by an address in [`Self::cache_key`] or
    /// [`Self::build_settings_cache_key`]: a [`NativeTransition`] (compared by object identity)
    /// or a Starlark transition (its definition, by the address of its `Arc`). A cache keyed by
    /// those keeps such a transition with its entry, as Java's key holds the transition, so the
    /// address names no other transition while the entry lives.
    pub fn holds_object_identity(&self) -> bool {
        let mut found = false;
        self.visit(&mut |t| {
            found |= matches!(
                t,
                ConfigurationTransition::Native(_) | ConfigurationTransition::Starlark(_)
            )
        });
        found
    }

    /// The objects [`Self::cache_key`] and [`Self::build_settings_cache_key`] name by address:
    /// this transition, its Starlark transitions without the attribute values they see. A cache
    /// entry keeps this and not the transition: the key holds a digest of the attribute values,
    /// and the values are those of a whole target, one set for each edge with a transition.
    // PORT: no Java counterpart (performance): Java's key holds the transition, in a cache with
    // soft values.
    pub fn identity_objects(&self) -> ConfigurationTransition {
        static NO_ATTRIBUTES: std::sync::LazyLock<Arc<TransitionAttributes>> =
            std::sync::LazyLock::new(|| {
                Arc::new(TransitionAttributes {
                    entries: Vec::new(),
                    no_attr_error: ERROR_MESSAGE_FOR_NO_ATTR,
                })
            });
        let without_attributes = |t: &StarlarkTransition| StarlarkTransition {
            definition: t.definition.clone(),
            kind: t.kind,
            attr_object: NO_ATTRIBUTES.clone(),
        };
        match self {
            ConfigurationTransition::Composing(t1, t2) => ConfigurationTransition::Composing(
                Box::new(t1.identity_objects()),
                Box::new(t2.identity_objects()),
            ),
            ConfigurationTransition::ExecTransitionFinalizer {
                execution_platform,
                main_transition,
            } => ConfigurationTransition::ExecTransitionFinalizer {
                execution_platform: execution_platform.clone(),
                main_transition: without_attributes(main_transition),
            },
            ConfigurationTransition::Starlark(t) => {
                ConfigurationTransition::Starlark(without_attributes(t))
            }
            other => other.clone(),
        }
    }

    // Java: com/google/devtools/build/lib/analysis/config/transitions/ConfigurationTransition.java:89 ConfigurationTransition.getName
    pub fn get_name(&self) -> String {
        match self {
            ConfigurationTransition::NoTransition => "NoTransition".to_owned(),
            ConfigurationTransition::NoConfigTransition => "NoConfigTransition".to_owned(),
            // Java: com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactory.java:192 ComposingTransition.getName
            ConfigurationTransition::Composing(t1, t2) => {
                format!("({} + {})", t1.get_name(), t2.get_name())
            }
            // Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java:168 ExecTransitionFinalizer.getName
            ConfigurationTransition::ExecTransitionFinalizer { .. } => "exec".to_owned(),
            ConfigurationTransition::TestTrimming { .. } => "TestTrimmingTransition".to_owned(),
            ConfigurationTransition::ConfigFeatureFlagTaggedTrimming { .. } => {
                "ConfigFeatureFlagTaggedTrimmingTransition".to_owned()
            }
            // ConfigurationTransition.getName: getClass().getSimpleName().
            ConfigurationTransition::ConfigFeatureFlagValues { .. } => {
                "ConfigFeatureFlagValuesTransition".to_owned()
            }
            ConfigurationTransition::Starlark(t) => t.get_name(),
            // Java: com/google/devtools/build/lib/analysis/config/transitions/ConfigurationTransition.java:89 ConfigurationTransition.getName
            ConfigurationTransition::Native(t) => t.get_name(),
        }
    }

    /// Visits this transition and its components (Java `visit(Visitor)`); `visitor` receives
    /// every leaf transition.
    // Java: com/google/devtools/build/lib/analysis/config/transitions/ConfigurationTransition.java:94 ConfigurationTransition.visit
    pub fn visit(&self, visitor: &mut dyn FnMut(&ConfigurationTransition)) {
        match self {
            // Java: com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactory.java:198 ComposingTransition.visit
            ConfigurationTransition::Composing(t1, t2) => {
                t1.visit(visitor);
                t2.visit(visitor);
            }
            // Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java:178 ExecTransitionFinalizer.visit
            ConfigurationTransition::ExecTransitionFinalizer {
                main_transition, ..
            } => visitor(&ConfigurationTransition::Starlark(main_transition.clone())),
            other => visitor(other),
        }
    }

    /// Visits the Starlark transitions of this transition (Java `StarlarkTransitionVisitor`).
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTransition.java:387 StarlarkTransition.StarlarkTransitionVisitor.accept
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkTransition.java:393 StarlarkTransition.StarlarkTransitionVisitor.accept
    pub fn visit_starlark(&self, visitor: &mut dyn FnMut(&StarlarkTransition)) {
        self.visit(&mut |t| {
            if let ConfigurationTransition::Starlark(s) = t {
                visitor(s);
            }
        });
    }

    /// Identity of this transition for `StarlarkTransitionCache` (Java `equals`/`hashCode`).
    pub fn cache_key(&self) -> String {
        match self {
            ConfigurationTransition::NoTransition => "NoTransition".to_owned(),
            ConfigurationTransition::NoConfigTransition => "NoConfigTransition".to_owned(),
            // Java: com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactory.java:204 ComposingTransitionFactory.ComposingTransition.hashCode
            // Java: com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactory.java:209 ComposingTransitionFactory.ComposingTransition.equals
            ConfigurationTransition::Composing(t1, t2) => {
                format!("({} + {})", t1.cache_key(), t2.cache_key())
            }
            ConfigurationTransition::ExecTransitionFinalizer {
                execution_platform,
                main_transition,
            } => format!(
                "exec({}, {})",
                Label::print(execution_platform.as_ref()),
                main_transition.cache_key()
            ),
            ConfigurationTransition::TestTrimming { testonly } => {
                format!("TestTrimming({testonly})")
            }
            ConfigurationTransition::ConfigFeatureFlagTaggedTrimming { flags } => {
                format!("ConfigFeatureFlagTaggedTrimmingTransition{{flags={flags:?}}}")
            }
            // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactory.java:119 ConfigFeatureFlagValuesTransition.toString
            ConfigurationTransition::ConfigFeatureFlagValues { flag_values } => format!(
                "ConfigFeatureFlagValuesTransition{{flagValues={{{}}}}}",
                flag_values
                    .iter()
                    .map(|(k, v)| format!("{}={}", k, v))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ConfigurationTransition::Starlark(t) => t.cache_key(),
            // Object.equals / Object.hashCode: the test transition classes define neither
            // (PostAnalysisQueryTest.java:732 FooPatchTransition, the anonymous SplitTransition
            // of :772 and PatchTransition of ConfiguredTargetQuerySemanticsTest.java:650), so a
            // transition equals only itself. See `holds_object_identity`.
            ConfigurationTransition::Native(t) => {
                format!("{}@{:p}", t.get_name(), Arc::as_ptr(t) as *const ())
            }
        }
    }

    /// Compact identity for `StarlarkTransitionCache::starlark_build_settings_cache`, depending
    /// only on the Starlark transition definitions visited by `visit_starlark`.
    pub fn build_settings_cache_key(&self) -> String {
        let mut key = String::new();
        self.visit_starlark(&mut |t| {
            if !key.is_empty() {
                key.push(',');
            }
            key.push_str(&t.build_settings_cache_key());
        });
        key
    }

    // PORT: skipped, no caller at the pin (documentation the interface asks implementers for): PatchTransition.reasonForOverride, SplitTransition.reasonForOverride
    // PORT: skipped, no caller at the pin: SplitTransition.equals
    /// Applies the transition to the options (Java `apply(BuildOptionsView, EventHandler)`).
    /// Errors are reported to `event_handler`.
    // Java: com/google/devtools/build/lib/analysis/config/transitions/ConfigurationTransition.java:71 ConfigurationTransition.apply
    ///
    /// `Err(TransitionInterrupted)`: a Starlark implementation's evaluation was cancelled (Java's
    /// `InterruptedException`, which passes through `apply` without an event).
    /// Like [`Self::apply`], returning shared `Arc<BuildOptions>` so no-op transitions
    /// (`NoTransition`, `NoConfigTransition`, no-op `TestTrimming`, no-op
    /// `ConfigFeatureFlagTaggedTrimming`, and `Composing` of them) avoid cloning all fragment
    /// options and recomputing checksums.
    // PORT: no Java counterpart (performance, d52c52e1): `apply` keeping the shared options of a
    // no-op transition.
    pub fn apply_arc(
        &self,
        build_options: &Arc<BuildOptions>,
        event_handler: &dyn EventHandler,
    ) -> Result<
        IndexMap<String, Arc<BuildOptions>>,
        blaze_build_config::starlark_transition::TransitionInterrupted,
    > {
        static EMPTY_OPTIONS_ARC: std::sync::LazyLock<Arc<BuildOptions>> =
            std::sync::LazyLock::new(|| {
                let opts = EMPTY_OPTIONS.clone();
                let _ = opts.checksum();
                Arc::new(opts)
            });
        match self {
            ConfigurationTransition::NoTransition => {
                let mut m = IndexMap::with_capacity(1);
                m.insert(PATCH_TRANSITION_KEY.to_owned(), Arc::clone(build_options));
                return Ok(m);
            }
            ConfigurationTransition::NoConfigTransition => {
                let mut m = IndexMap::with_capacity(1);
                m.insert(
                    PATCH_TRANSITION_KEY.to_owned(),
                    Arc::clone(&*EMPTY_OPTIONS_ARC),
                );
                return Ok(m);
            }
            ConfigurationTransition::TestTrimming { testonly } => {
                let is_noop = match build_options.get::<TestConfigurationTestOptions>() {
                    None => true,
                    Some(original_test_options) => {
                        !original_test_options.trim_test_configuration
                            || (original_test_options
                                .experimental_retain_test_configuration_across_testonly
                                && *testonly)
                    }
                };
                if is_noop {
                    let mut m = IndexMap::with_capacity(1);
                    m.insert(PATCH_TRANSITION_KEY.to_owned(), Arc::clone(build_options));
                    return Ok(m);
                }
            }
            ConfigurationTransition::ConfigFeatureFlagTaggedTrimming { .. } => {
                let is_noop = build_options
                    .get::<ConfigFeatureFlagOptions>()
                    .is_none_or(|o| !o.enforce_transitive_configs_for_config_feature_flag);
                if is_noop {
                    let mut m = IndexMap::with_capacity(1);
                    m.insert(PATCH_TRANSITION_KEY.to_owned(), Arc::clone(build_options));
                    return Ok(m);
                }
            }
            ConfigurationTransition::ConfigFeatureFlagValues { .. } => {
                if !build_options.contains(&CONFIG_FEATURE_FLAG_OPTIONS) {
                    let mut m = IndexMap::with_capacity(1);
                    m.insert(PATCH_TRANSITION_KEY.to_owned(), Arc::clone(build_options));
                    return Ok(m);
                }
            }
            ConfigurationTransition::Composing(t1, t2) => {
                // Java: com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactory.java:169 ComposingTransition.apply
                let transition1_output = t1.apply_arc(build_options, event_handler)?;
                if transition1_output.len() == 1 {
                    let (key1, value1) = transition1_output.into_iter().next().expect("len 1");
                    let transition2_output = t2.apply_arc(&value1, event_handler)?;
                    if key1 == PATCH_TRANSITION_KEY {
                        return Ok(transition2_output);
                    }
                    let mut to_options = IndexMap::with_capacity(transition2_output.len());
                    for (key2, value2) in transition2_output {
                        let key = compose_keys(&key1, &key2);
                        if to_options.contains_key(&key) {
                            panic!(
                                "IllegalArgumentException: Multiple entries with same key: {key}"
                            );
                        }
                        to_options.insert(key, value2);
                    }
                    return Ok(to_options);
                }
                let mut to_options: IndexMap<String, Arc<BuildOptions>> = IndexMap::new();
                for (key1, value1) in &transition1_output {
                    let transition2_output = t2.apply_arc(value1, event_handler)?;
                    for (key2, value2) in transition2_output {
                        let key = compose_keys(key1, &key2);
                        if to_options.contains_key(&key) {
                            panic!(
                                "IllegalArgumentException: Multiple entries with same key: {key}"
                            );
                        }
                        to_options.insert(key, value2);
                    }
                }
                return Ok(to_options);
            }
            _ => {}
        }
        Ok(self
            .apply(&restrict(self, build_options), event_handler)?
            .into_iter()
            .map(|(k, v)| (k, Arc::new(v)))
            .collect())
    }

    pub fn apply(
        &self,
        build_options: &BuildOptionsView,
        event_handler: &dyn EventHandler,
    ) -> Result<
        IndexMap<String, BuildOptions>,
        blaze_build_config::starlark_transition::TransitionInterrupted,
    > {
        match self {
            ConfigurationTransition::Composing(t1, t2) => {
                // Java: com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactory.java:169 ComposingTransition.apply
                let mut to_options: IndexMap<String, BuildOptions> = IndexMap::new();
                let transition1_output =
                    t1.apply(&restrict(t1, build_options.underlying()), event_handler)?;
                for (key1, value1) in &transition1_output {
                    let transition2_output = t2.apply(&restrict(t2, value1), event_handler)?;
                    for (key2, value2) in transition2_output {
                        let key = compose_keys(key1, &key2);
                        if to_options.contains_key(&key) {
                            panic!(
                                "IllegalArgumentException: Multiple entries with same key: {key}"
                            );
                        }
                        to_options.insert(key, value2);
                    }
                }
                Ok(to_options)
            }
            ConfigurationTransition::Starlark(t) => match t.kind {
                StarlarkTransitionKind::FunctionSplit {
                    allow_immutable_flag_changes,
                    is_exec_transition_provider,
                } => {
                    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttributeTransitionProvider.java:141 FunctionSplitTransition.split
                    // Starlark transitions already have logic to enforce they only access
                    // declared inputs and outputs. Rather than complicate BuildOptionsView with
                    // more access points to BuildOptions, we just use the original BuildOptions
                    // and trust the transition's enforcement logic.
                    let options = build_options.underlying();
                    let res = apply_and_validate_with_attrs(
                        options,
                        &t.definition,
                        allow_immutable_flag_changes,
                        is_exec_transition_provider,
                        &*t.attr_object,
                        event_handler,
                    )?;
                    let res = match res {
                        Some(r) => r,
                        None => {
                            let mut m = IndexMap::new();
                            m.insert("error".to_owned(), options.clone());
                            m
                        }
                    };
                    // Java: com/google/devtools/build/lib/analysis/config/transitions/SplitTransition.java:63 SplitTransition.apply
                    blaze_util::check_state!(
                        !res.is_empty(),
                        "Split transition output may not be empty"
                    );
                    Ok(res)
                }
                StarlarkTransitionKind::FunctionPatch => {
                    Ok(singleton(self.patch(build_options, event_handler)?))
                }
            },
            // Java: com/google/devtools/build/lib/analysis/config/transitions/SplitTransition.java:63 SplitTransition.apply
            ConfigurationTransition::Native(t) if t.is_split() => {
                let split_options = t.split(build_options, event_handler);
                if split_options.is_empty() {
                    panic!("VerifyException: Split transition output may not be empty");
                }
                Ok(split_options)
            }
            _ => Ok(singleton(self.patch(build_options, event_handler)?)),
        }
    }

    /// Java `PatchTransition.patch` of the patch transitions; `Err` when a Starlark
    /// implementation's evaluation was cancelled (Java's `InterruptedException`).
    fn patch(
        &self,
        options: &BuildOptionsView,
        event_handler: &dyn EventHandler,
    ) -> Result<BuildOptions, blaze_build_config::starlark_transition::TransitionInterrupted> {
        let interrupted = std::cell::Cell::new(false);
        let result = self.patch_reporting(options, event_handler, &interrupted);
        if interrupted.get() {
            return Err(blaze_build_config::starlark_transition::TransitionInterrupted);
        }
        Ok(result)
    }

    /// The body of [`Self::patch`]: sets `interrupted` (and returns the input options) when a
    /// Starlark implementation's evaluation was cancelled.
    fn patch_reporting(
        &self,
        options: &BuildOptionsView,
        event_handler: &dyn EventHandler,
        interrupted: &std::cell::Cell<bool>,
    ) -> BuildOptions {
        match self {
            // Java: com/google/devtools/build/lib/analysis/config/transitions/NoTransition.java:32 NoTransition.patch
            ConfigurationTransition::NoTransition => options.underlying().clone(),
            // Java: com/google/devtools/build/lib/analysis/config/transitions/NoConfigTransition.java:72 NoConfigTransition.patch
            ConfigurationTransition::NoConfigTransition => EMPTY_OPTIONS.clone(),
            // Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java:192 ExecTransitionFinalizer.patch
            ConfigurationTransition::ExecTransitionFinalizer {
                execution_platform,
                main_transition,
            } => match exec_transition_patch(
                execution_platform.as_ref(),
                &main_transition.definition,
                options,
                event_handler,
            ) {
                Ok(o) => o,
                Err(blaze_build_config::starlark_transition::TransitionInterrupted) => {
                    interrupted.set(true);
                    options.underlying().clone()
                }
            },
            // Java: com/google/devtools/build/lib/analysis/test/TestTrimmingTransitionFactory.java:75 TestTrimmingTransition.patch
            ConfigurationTransition::TestTrimming { testonly } => {
                let Some(original_test_options) = options.get::<TestConfigurationTestOptions>()
                else {
                    return options.underlying().clone();
                };
                if !original_test_options.trim_test_configuration
                    || (original_test_options
                        .experimental_retain_test_configuration_across_testonly
                        && *testonly)
                {
                    return options.underlying().clone();
                }
                test_trimming_trim_view(options)
            }
            // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactory.java:89 ConfigFeatureFlagValuesTransition.patch
            ConfigurationTransition::ConfigFeatureFlagValues { flag_values } => {
                if !options.contains(&CONFIG_FEATURE_FLAG_OPTIONS) {
                    return options.underlying().clone();
                }
                let values: IndexMap<Label, String> = flag_values
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                let mut to_options =
                    FeatureFlagValue::replace_flag_values(options.underlying(), &values);
                // In legacy mode, need to update `affected by Starlark transition` to include
                // changed flags.
                if to_options
                    .get::<CoreOptions>()
                    .expect("CoreOptions")
                    .output_directory_naming_scheme
                    == CoreOptionsOutputDirectoryNamingScheme::LEGACY
                {
                    let changed = get_affected_by_starlark_transition_via_diff(
                        &to_options,
                        options.underlying(),
                    );
                    update_affected_by_starlark_transition(
                        to_options.get_mut::<CoreOptions>().expect("CoreOptions"),
                        &changed,
                    );
                }
                to_options
            }
            // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTaggedTrimmingTransitionFactory.java:64 ConfigFeatureFlagTaggedTrimmingTransition.patch
            ConfigurationTransition::ConfigFeatureFlagTaggedTrimming { flags } => {
                let Some(config_feature_flag_options) = options.get::<ConfigFeatureFlagOptions>()
                else {
                    return options.underlying().clone();
                };
                if !config_feature_flag_options.enforce_transitive_configs_for_config_feature_flag {
                    return options.underlying().clone();
                }
                let mut to_options =
                    FeatureFlagValue::trim_flag_values(options.underlying(), flags);
                // In legacy mode, need to update `affected by Starlark transition` to include
                // changed flags.
                if to_options
                    .get::<CoreOptions>()
                    .expect("CoreOptions")
                    .output_directory_naming_scheme
                    == CoreOptionsOutputDirectoryNamingScheme::LEGACY
                {
                    let changed = get_affected_by_starlark_transition_via_diff(
                        &to_options,
                        options.underlying(),
                    );
                    update_affected_by_starlark_transition(
                        to_options.get_mut::<CoreOptions>().expect("CoreOptions"),
                        &changed,
                    );
                }
                to_options
            }
            // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:232 FunctionPatchTransition.patch
            ConfigurationTransition::Starlark(t) => {
                // Starlark transitions already have logic to enforce they only access declared
                // inputs and outputs. Rather than complicate BuildOptionsView with more access
                // points to BuildOptions, we just use the original BuildOptions and trust the
                // transition's enforcement logic.
                let build_options = options.underlying();
                let result = apply_and_validate_with_attrs(
                    build_options,
                    &t.definition,
                    // allowImmutableFlagChanges() is false for a rule transition.
                    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:90 StarlarkRuleTransitionProvider.allowImmutableFlagChanges
                    /* allow_non_configurable_flag_changes= */
                    false,
                    t.is_exec_transition(),
                    &*t.attr_object,
                    event_handler,
                );
                let result = match result {
                    Ok(Some(result)) => result,
                    Ok(None) => return build_options.clone(),
                    Err(blaze_build_config::starlark_transition::TransitionInterrupted) => {
                        interrupted.set(true);
                        return build_options.clone();
                    }
                };
                if result.len() != 1 {
                    event_handler.handle(&Event::error_at(
                        t.definition.get_location().map(to_event_location),
                        "Rule transition only allowed to return a single transitioned configuration.",
                    ));
                    return build_options.clone();
                }
                result.into_values().next().unwrap()
            }
            // Java: com/google/devtools/build/lib/analysis/config/transitions/PatchTransition.java:69 PatchTransition.patch
            ConfigurationTransition::Native(t) => t.patch(options, event_handler),
            ConfigurationTransition::Composing(..) => {
                unreachable!("ComposingTransition is not a PatchTransition")
            }
        }
    }
}

/// `PatchTransition.apply`: `Collections.singletonMap(PATCH_TRANSITION_KEY, patch(...))`.
// Java: com/google/devtools/build/lib/analysis/config/transitions/PatchTransition.java:73 PatchTransition.apply
fn singleton(options: BuildOptions) -> IndexMap<String, BuildOptions> {
    let mut m = IndexMap::new();
    m.insert(PATCH_TRANSITION_KEY.to_owned(), options);
    m
}

/// Composes a new key out of two given keys. If either transition is a patch (1:1) its
/// placeholder `PATCH_TRANSITION_KEY` is absorbed; if both transitions split, the keys are
/// joined by a comma so the composition produces the cross product of their splits.
// Java: com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactory.java:221 ComposingTransition.composeKeys
fn compose_keys(key1: &str, key2: &str) -> String {
    if key1 == PATCH_TRANSITION_KEY {
        return key2.to_owned();
    }
    if key2 == PATCH_TRANSITION_KEY {
        return key1.to_owned();
    }
    format!("{key1},{key2}")
}

/// Returns a `BuildOptionsView` restricted to the transition's required fragments.
// Java: com/google/devtools/build/lib/analysis/config/transitions/TransitionUtil.java:27 TransitionUtil.restrict
pub fn restrict<'a>(
    transition: &ConfigurationTransition,
    options: &'a BuildOptions,
) -> BuildOptionsView<'a> {
    BuildOptionsView::new(options, transition.requires_option_fragments())
}

/// `blaze_starlark::Location` → event location.
pub fn to_event_location(location: &blaze_starlark::Location) -> blaze_events::Location {
    blaze_events::Location::new(
        location.file.clone(),
        location.line as i32,
        location.column as i32,
    )
}

// -------------------------------------------------------------------------------------------
// Starlark transition providers.

/// Java `StarlarkAttributeTransitionProvider` (and `StarlarkExecTransitionProvider`, the
/// provider of the Starlark exec transition: immutable flag changes allowed, an exec transition
/// provider).
// PORT: skipped, no transition caching or deduplication in Blaze (nothing compares transitions): StarlarkAttributeTransitionProvider.hashCode
// PORT: skipped, no transition caching (as above): StarlarkAttributeTransitionProvider.FunctionSplitTransition.equals, StarlarkAttributeTransitionProvider.FunctionSplitTransition.hashCode
// PORT: skipped, implied by the type (an attribute transition provider is always a split transition; blaze_packages' TransitionFactory kind): StarlarkAttributeTransitionProvider.transitionType, StarlarkAttributeTransitionProvider.isSplit
// PORT: skipped, not a Starlark value in Blaze (an attribute's `cfg` is not readable from Starlark): StarlarkAttributeTransitionProvider.repr
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttributeTransitionProvider.java:52 StarlarkAttributeTransitionProvider
#[derive(Clone, Debug)]
pub struct StarlarkAttributeTransitionProvider {
    pub starlark_defined_config_transition: Arc<StarlarkDefinedConfigTransition>,
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttributeTransitionProvider.java:83 StarlarkAttributeTransitionProvider.allowImmutableFlagChanges
    pub allow_immutable_flag_changes: bool,
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttributeTransitionProvider.java:87 StarlarkAttributeTransitionProvider.isExecTransitionProvider
    pub is_exec_transition_provider: bool,
}

impl StarlarkAttributeTransitionProvider {
    pub fn new(definition: Arc<StarlarkDefinedConfigTransition>) -> Self {
        StarlarkAttributeTransitionProvider {
            starlark_defined_config_transition: definition,
            allow_immutable_flag_changes: false,
            is_exec_transition_provider: false,
        }
    }

    /// Java `StarlarkExecTransitionLoader.StarlarkExecTransitionProvider`.
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkExecTransitionLoader.java:118 StarlarkExecTransitionLoader.StarlarkExecTransitionProvider
    pub fn new_exec(definition: Arc<StarlarkDefinedConfigTransition>) -> Self {
        StarlarkAttributeTransitionProvider {
            starlark_defined_config_transition: definition,
            // Java: com/google/devtools/build/lib/analysis/config/StarlarkExecTransitionLoader.java:124 StarlarkExecTransitionLoader.StarlarkExecTransitionProvider.allowImmutableFlagChanges
            allow_immutable_flag_changes: true,
            // Java: com/google/devtools/build/lib/analysis/config/StarlarkExecTransitionLoader.java:130 StarlarkExecTransitionLoader.StarlarkExecTransitionProvider.isExecTransitionProvider
            is_exec_transition_provider: true,
        }
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttributeTransitionProvider.java:62 StarlarkAttributeTransitionProvider.getStarlarkDefinedConfigTransitionForTesting
    #[cfg(any(test, feature = "testing"))]
    pub fn get_starlark_defined_config_transition_for_testing(
        &self,
    ) -> &Arc<StarlarkDefinedConfigTransition> {
        &self.starlark_defined_config_transition
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttributeTransitionProvider.java:72 StarlarkAttributeTransitionProvider.create
    pub fn create(&self, attribute_map: Option<&ConfiguredAttributeMapper>) -> StarlarkTransition {
        // TODO(bazel-team): consider caching transition instances to save CPU time, similar to
        // what's done in StarlarkRuleTransitionProvider. This could benefit builds that apply
        // transitions over many build graph edges.
        // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttributeTransitionProvider.java:110 FunctionSplitTransition.<init>
        let mut attributes: Vec<(String, Option<AttrValue>)> = Vec::new();
        if let Some(attribute_map) = attribute_map {
            for attribute in attribute_map.get_attribute_names() {
                let type_ = attribute_map
                    .get_attribute_type(&attribute)
                    .expect("attribute type");
                let val = attribute_map.get(&attribute, type_);
                // PORT: Java swallows `InvalidStarlarkValueException` for values that have no
                // Starlark form (native targets only); every `AttrValue` has one here.
                let name = Attribute::get_starlark_name(&attribute);
                if let Some(e) = attributes.iter_mut().find(|(k, _)| *k == name) {
                    e.1 = val;
                } else {
                    attributes.push((name, val));
                }
            }
        }
        StarlarkTransition {
            definition: self.starlark_defined_config_transition.clone(),
            kind: StarlarkTransitionKind::FunctionSplit {
                allow_immutable_flag_changes: self.allow_immutable_flag_changes,
                is_exec_transition_provider: self.is_exec_transition_provider,
            },
            attr_object: Arc::new(TransitionAttributes {
                entries: attributes,
                no_attr_error: ERROR_MESSAGE_FOR_NO_ATTR,
            }),
        }
    }
}

/// Java `StarlarkRuleTransitionProvider`.
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:59 StarlarkRuleTransitionProvider
#[derive(Clone, Debug)]
pub struct StarlarkRuleTransitionProvider {
    pub starlark_defined_config_transition: Arc<StarlarkDefinedConfigTransition>,
}

impl StarlarkRuleTransitionProvider {
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:68 StarlarkRuleTransitionProvider.getStarlarkDefinedConfigTransitionForTesting
    #[cfg(any(test, feature = "testing"))]
    pub fn get_starlark_defined_config_transition_for_testing(
        &self,
    ) -> &Arc<StarlarkDefinedConfigTransition> {
        &self.starlark_defined_config_transition
    }

    // transitionType() is RULE: the provider is used only as a rule transition (`cfg` of a rule).
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:86 StarlarkRuleTransitionProvider.transitionType
    /// Java `create(ruleData)`.
    ///
    /// PORT: `StarlarkDefinedConfigTransition.createRuleTransition` caches the transition per
    /// `RuleTransitionData`; recreating it yields an equal transition.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:73 StarlarkRuleTransitionProvider.create
    pub fn create(&self, rule_data: &RuleTransitionData) -> StarlarkTransition {
        self.create_transition(rule_data)
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:94 StarlarkRuleTransitionProvider.createTransition
    fn create_transition(&self, rule_data: &RuleTransitionData) -> StarlarkTransition {
        let rule = &rule_data.rule;
        let config_conditions = &rule_data.config_conditions;
        let config_hash = &rule_data.config_hash;
        let mut attributes: Vec<(String, Option<AttrValue>)> = Vec::new();
        let attribute_mapper = RawAttributeMapper::of(&**rule as &dyn RuleOrMacroInstance);
        let configured_attribute_mapper = ConfiguredAttributeMapper::of_hash(
            rule.clone(),
            config_conditions.clone(),
            config_hash.clone(),
            false,
        );
        let transition_outputs = self.starlark_defined_config_transition.get_outputs();

        for attribute in rule.get_attribute_provider().get_attributes() {
            // If the value is present, even if it is null, add to the attribute map.
            let mut val = attribute_mapper.get_raw_attribute_value_of(rule, attribute);
            if let Some(AttrValue::SelectorList(sl)) = &val {
                let sl = sl.clone();
                match self.handle_configured_attribute(
                    config_conditions,
                    &configured_attribute_mapper,
                    &transition_outputs,
                    attribute,
                    &sl,
                ) {
                    // Skip this attribute.
                    None => continue,
                    Some(resolved) => val = resolved,
                }
            }
            let name = Attribute::get_starlark_name(&attribute.get_public_name());
            if let Some(e) = attributes.iter_mut().find(|(k, _)| *k == name) {
                e.1 = val;
            } else {
                attributes.push((name, val));
            }
        }

        // new FunctionPatchTransition(attrObject)
        // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:219 StarlarkRuleTransitionProvider.FunctionPatchTransition.<init>
        StarlarkTransition {
            definition: self.starlark_defined_config_transition.clone(),
            kind: StarlarkTransitionKind::FunctionPatch,
            attr_object: Arc::new(TransitionAttributes {
                entries: attributes,
                no_attr_error: RULE_TRANSITION_NO_ATTR,
            }),
        }
    }

    /// `None` is Java's `Result.failure()`; `Some(resolved)` is `Result.success(resolved)`.
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:140 StarlarkRuleTransitionProvider.Result.failure
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:144 StarlarkRuleTransitionProvider.Result.success
    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:149 StarlarkRuleTransitionProvider.handleConfiguredAttribute
    fn handle_configured_attribute(
        &self,
        config_conditions: &IndexMap<Label, ConfigMatchingProvider>,
        configured_attribute_mapper: &ConfiguredAttributeMapper,
        transition_outputs: &[String],
        attribute: &Attribute,
        val: &blaze_packages::types::BuildTypeSelectorList,
    ) -> Option<Option<AttrValue>> {
        // If there are no configConditions then nothing is resolvable.
        if config_conditions.is_empty() {
            return None;
        }

        // If any of the select keys reference the outputs, this isn't resolvable.
        if Self::select_branches_reference_outputs(config_conditions, transition_outputs, val) {
            return None;
        }

        // Resolve the attribute, ignoring any failures. They will be reported (and fail
        // analysis) later in the rule analysis.
        match configured_attribute_mapper.get_resolved_attribute_of(attribute) {
            AttributeResolutionResult::Failure(_) => None,
            AttributeResolutionResult::Success(v) => Some(v),
        }
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:175 StarlarkRuleTransitionProvider.selectBranchesReferenceOutputs
    fn select_branches_reference_outputs(
        config_conditions: &IndexMap<Label, ConfigMatchingProvider>,
        transition_outputs: &[String],
        val: &blaze_packages::types::BuildTypeSelectorList,
    ) -> bool {
        for label in val.get_key_labels() {
            let config_matching_provider = config_conditions
                .get(&label)
                .expect("NullPointerException: config condition of a select key");
            if Self::check_if_attribute_select_on_a_flag_transition_changes(
                config_matching_provider,
                transition_outputs,
            ) {
                return true;
            }
        }
        false
    }

    // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProvider.java:189 StarlarkRuleTransitionProvider.checkIfAttributeSelectOnAFlagTransitionChanges
    fn check_if_attribute_select_on_a_flag_transition_changes(
        config_matching_provider: &ConfigMatchingProvider,
        transition_outputs: &[String],
    ) -> bool {
        // check settingMap
        let native_flag_labels: std::collections::HashSet<String> = config_matching_provider
            .settings_map()
            .iter()
            .map(|(key, _)| format!("//command_line_option:{key}"))
            .collect();
        // check flags values
        let flag_labels: std::collections::HashSet<String> = config_matching_provider
            .flag_settings_map()
            .keys()
            .map(|flag| flag.get_canonical_form())
            .collect();

        for output in transition_outputs {
            if native_flag_labels.contains(output) || flag_labels.contains(output) {
                return true;
            }
        }
        false
    }
}

// -------------------------------------------------------------------------------------------
// Converting loading-phase transition objects.

/// The `StarlarkDefinedConfigTransition` of a loading-phase transition object held in a
/// `TransitionFactory::Starlark` (W3's `blaze_config::transitions` value), converted with
/// `StarlarkDefinedConfigTransition::from_parts`.
///
/// PORT: Java's analysis uses the `transition()` object itself; Blaze's analysis has its own
/// type (blaze_build_config), so it converts. The conversion lives in the object and dies with
/// it: made once per object, kept in the object's slot
/// (`blaze_config::transitions::FrozenStarlarkDefinedConfigTransition::get_or_init_converted`),
/// dropped when the object's frozen heap is freed. One object so has one converted transition
/// whatever handle or module reaches it (Java's one instance); another object (a module loaded
/// again, the same file in another module) has its own; and nothing names an object by its
/// address. A holder that copied the `Arc` (a graph value, a `StarlarkTransitionCache` entry)
/// may outlive the object; the conversion carries the stamp of the object's heap (debug builds),
/// so a read through such a holder after that heap is freed panics.
pub fn starlark_defined_config_transition_of(
    transition: &StarlarkCallable,
) -> Arc<StarlarkDefinedConfigTransition> {
    let value = transition.value().to_value();
    let object = starlark::values::ValueLike::downcast_ref::<
        blaze_config::transitions::FrozenStarlarkDefinedConfigTransition,
    >(value)
    .unwrap_or_else(|| {
        panic!(
            "IllegalStateException: transition factory holds a non-transition value {}",
            value
        )
    });
    // The initialiser reads the object's data and values and calls nothing that converts a
    // transition, so it does not re-enter this object's slot.
    let converted = object.get_or_init_converted(|| convert_loading_transition(transition));
    Arc::downcast::<StarlarkDefinedConfigTransition>(converted).unwrap_or_else(|_| {
        panic!("IllegalStateException: a transition object's converted form has another type")
    })
}

/// The conversion of the object `transition` names (see
/// [`starlark_defined_config_transition_of`]).
// PORT: no Java counterpart (see `starlark_defined_config_transition_of`).
fn convert_loading_transition(
    transition: &StarlarkCallable,
) -> Arc<dyn std::any::Any + Send + Sync> {
    let frozen = transition.value();
    let value = frozen.to_value();
    let loading = LoadingTransition::from_value(value).unwrap_or_else(|| {
        panic!(
            "IllegalStateException: transition factory holds a non-transition value {}",
            value
        )
    });
    let data = loading.data();
    let kind = match data.kind {
        LoadingTransitionKind::Regular => TransitionKind::Regular,
        LoadingTransitionKind::Exec => TransitionKind::Exec,
        LoadingTransitionKind::AnalysisTest => TransitionKind::AnalysisTest,
    };
    // An AnalysisTestTransition has no implementation function; its object stands in (never
    // called).
    let implementation = match kind {
        TransitionKind::AnalysisTest => frozen.to_value().unpack_frozen().expect("frozen"),
        _ => loading
            .get_impl()
            .and_then(|v| v.unpack_frozen())
            .expect("a regular transition has a frozen implementation"),
    };
    // SAFETY: both values live on the frozen heap of the module that made the object, or on
    // the heap of a module it loaded, which that heap keeps (PORT: keep-alive, as
    // `StarlarkCallable::to_owned_frozen_value` relies on). The converted transition is held by
    // the object's slot, which lives no longer than that heap, and by holders that copy the
    // `Arc`: graph values that depend on the package or .bzl value holding the heap (dirtied
    // with it, dropped with the graph), and `StarlarkTransitionCache` entries (emptied after
    // each command; after a graph dropped inside a command they are not read, as a hit needs
    // this same `Arc`, which only a live object or a live graph value hands out).
    // `StarlarkDefinedConfigTransition::from_parts` stamps the transition with the arena
    // generation and the stamp of the object's heap, and checks both at every read of the
    // object or the implementation, so a holder past an arena release, or (debug builds) past
    // the object's heap, fails loudly.
    let implementation = unsafe { OwnedFrozenValue::new(FrozenHeapRef::default(), implementation) };
    // AnalysisTestTransition.changedSettings: the dict values are Starlark objects, frozen in
    // the transition's module heap; the transition's handle is their owner (same keep-alive as
    // `implementation` above), so a value without a Java counterpart (a `range`) keeps its
    // Starlark object for its Java text (RangeList.toString).
    // Java: com/google/devtools/build/lib/analysis/config/StarlarkDefinedConfigTransition.java:312 StarlarkDefinedConfigTransition.AnalysisTestTransition.changedSettings
    let settings_owner = transition.to_owned_frozen_value();
    let changed_settings: Vec<(String, blaze_build_config::starlark_transition::JavaObject)> =
        loading
            .changed_settings()
            .map(|(k, v)| {
                (
                    k.to_owned(),
                    blaze_build_config::starlark_transition::to_java_object_owned(
                        v,
                        Some(&settings_owner),
                    ),
                )
            })
            .collect();
    Arc::new(StarlarkDefinedConfigTransition::from_parts(
        transition.to_owned_frozen_value(),
        implementation,
        TransitionData {
            kind,
            inputs_canonicalized_to_given: data
                .inputs_canonicalized_to_given
                .iter()
                .map(|(l, g)| (l.clone(), g.clone()))
                .collect(),
            outputs_canonicalized_to_given: data
                .outputs_canonicalized_to_given
                .iter()
                .map(|(l, g)| (l.clone(), g.clone()))
                .collect(),
            parent_label: data.parent_label.clone(),
            location: Some(data.location.clone()),
            package_context: data.package_context.clone(),
            repo_mapping: data.package_context.repo_mapping().clone(),
            changed_settings,
            semantics: data.semantics.clone(),
        },
        // The object's heap, not the handle's module: a module that re-exports the object
        // (loads it and names it) can be freed before the object's own module.
        loading.heap_stamp(),
    ))
}

// -------------------------------------------------------------------------------------------
// Native transitions and transition factories of test code.

/// A `PatchTransition` or `SplitTransition` class of test code (`FooPatchTransition` and the
/// split transition of `FooSplitTransitionFactory` in PostAnalysisQueryTest.java:732/:772, the
/// patch transition of `RemoveTestOptionsTransitionFactory` in
/// ConfiguredTargetQuerySemanticsTest.java:650). Every transition class of the pin's main
/// sources has its own [`ConfigurationTransition`] variant.
///
/// A transition equals only itself (the test classes define no `equals`).
// Java: com/google/devtools/build/lib/analysis/config/transitions/PatchTransition.java:57 PatchTransition
// Java: com/google/devtools/build/lib/analysis/config/transitions/SplitTransition.java:39 SplitTransition
pub trait NativeTransition: fmt::Debug + Send + Sync {
    /// Java `getName()`; the interface's default is the class's simple name (`""` for an
    /// anonymous class).
    // Java: com/google/devtools/build/lib/analysis/config/transitions/ConfigurationTransition.java:89 ConfigurationTransition.getName
    fn get_name(&self) -> String;

    /// Java `requiresOptionFragments()`; the interface's default is empty.
    // Java: com/google/devtools/build/lib/analysis/config/transitions/ConfigurationTransition.java:42 ConfigurationTransition.requiresOptionFragments
    fn requires_option_fragments(&self) -> Vec<FragmentOptionsClass> {
        Vec::new()
    }

    /// `true` for a `SplitTransition`, `false` for a `PatchTransition`.
    fn is_split(&self) -> bool;

    /// Java `PatchTransition.patch`; called only when `!is_split()`.
    // Java: com/google/devtools/build/lib/analysis/config/transitions/PatchTransition.java:69 PatchTransition.patch
    fn patch(
        &self,
        _options: &BuildOptionsView,
        _event_handler: &dyn EventHandler,
    ) -> BuildOptions {
        unreachable!(
            "{} is a SplitTransition, not a PatchTransition",
            self.get_name()
        )
    }

    /// Java `SplitTransition.split`; called only when `is_split()`.
    // Java: com/google/devtools/build/lib/analysis/config/transitions/SplitTransition.java:50 SplitTransition.split
    fn split(
        &self,
        _options: &BuildOptionsView,
        _event_handler: &dyn EventHandler,
    ) -> IndexMap<String, BuildOptions> {
        unreachable!(
            "{} is a PatchTransition, not a SplitTransition",
            self.get_name()
        )
    }
}

/// A `TransitionFactory` class of test code (`FooPatchAttrTransitionFactory`,
/// `FooPatchRuleTransitionFactory`, `FooSplitTransitionFactory` in
/// PostAnalysisQueryTest.java:680/:706/:760, `RemoveTestOptionsTransitionFactory` in
/// ConfiguredTargetQuerySemanticsTest.java:645, the trimming factory of
/// TransitionsOutputFormatterTest.java:224): the payload of `TransitionFactory::Native`. A
/// factory equals only itself (the test classes define no `equals`), which
/// `TransitionFactory`'s equality gives by comparing the payloads' `Arc`s.
// Java: com/google/devtools/build/lib/analysis/config/transitions/TransitionFactory.java:65 TransitionFactory.create
// Java: com/google/devtools/build/lib/analysis/config/transitions/TransitionFactory.java:71 TransitionFactory.transitionType
pub enum NativeTestTransitionFactory {
    /// `TransitionFactory<AttributeTransitionData>` (`transitionType()` ATTRIBUTE).
    Attribute(Box<dyn Fn(&AttributeTransitionData<'_>) -> ConfigurationTransition + Send + Sync>),
    /// `TransitionFactory<RuleTransitionData>` (`transitionType()` RULE).
    Rule(Box<dyn Fn(&RuleTransitionData) -> ConfigurationTransition + Send + Sync>),
}

impl fmt::Debug for NativeTestTransitionFactory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NativeTestTransitionFactory::Attribute(_) => {
                write!(f, "NativeTestTransitionFactory::Attribute")
            }
            NativeTestTransitionFactory::Rule(_) => write!(f, "NativeTestTransitionFactory::Rule"),
        }
    }
}

impl NativeFactoryPayload for NativeTestTransitionFactory {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl NativeTestTransitionFactory {
    /// An attribute transition factory named `name` (the Java class's simple name) whose
    /// `create` is `create`; `is_split` is the class's `isSplit()`.
    // Java: com/google/devtools/build/lib/analysis/config/transitions/TransitionFactory.java:85 TransitionFactory.isSplit
    pub fn attribute(
        name: &str,
        is_split: bool,
        create: impl Fn(&AttributeTransitionData<'_>) -> ConfigurationTransition + Send + Sync + 'static,
    ) -> TransitionFactory {
        TransitionFactory::native_for_testing(
            name.to_owned(),
            /* is_tool= */ false,
            is_split,
            Arc::new(NativeTestTransitionFactory::Attribute(Box::new(create))),
        )
    }

    /// A rule transition factory named `name` (the Java class's simple name) whose `create` is
    /// `create` (a rule transition factory is never a split).
    pub fn rule(
        name: &str,
        create: impl Fn(&RuleTransitionData) -> ConfigurationTransition + Send + Sync + 'static,
    ) -> TransitionFactory {
        TransitionFactory::native_for_testing(
            name.to_owned(),
            /* is_tool= */ false,
            /* is_split= */ false,
            Arc::new(NativeTestTransitionFactory::Rule(Box::new(create))),
        )
    }
}

/// The data a native factory is created with: Java's `T data` of `TransitionFactory<T>`.
enum NativeTransitionData<'d, 'a> {
    Attribute(&'d AttributeTransitionData<'a>),
    Rule(&'d RuleTransitionData),
}

// -------------------------------------------------------------------------------------------
// TransitionFactory.create.

/// Java `TransitionFactory<AttributeTransitionData>.create(data)` for the loading-phase factory
/// of an attribute.
// Java: com/google/devtools/build/lib/analysis/config/transitions/TransitionFactory.java:65 TransitionFactory.create
pub fn create_attribute_transition(
    factory: &TransitionFactory,
    data: &AttributeTransitionData<'_>,
) -> Result<ConfigurationTransition, TransitionCreationException> {
    Ok(match factory {
        // Java: com/google/devtools/build/lib/analysis/config/transitions/NoTransition.java:64 NoTransition.Factory.create
        TransitionFactory::NoTransition | TransitionFactory::Target => {
            ConfigurationTransition::NoTransition
        }
        TransitionFactory::Exec { .. } => execution_transition_factory_create(data)?,
        TransitionFactory::Starlark { transition, .. } => ConfigurationTransition::Starlark(
            StarlarkAttributeTransitionProvider::new(starlark_defined_config_transition_of(
                transition,
            ))
            .create(data.attributes),
        ),
        // Java: com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactory.java:103 ComposingTransitionFactory.create
        TransitionFactory::Composing { first, second } => {
            let transition1 = create_attribute_transition(first, data)?;
            let transition2 = create_attribute_transition(second, data)?;
            ConfigurationTransition::Composing(Box::new(transition1), Box::new(transition2))
        }
        TransitionFactory::Native { name, payload, .. } => create_native(
            name,
            payload.as_ref(),
            NativeTransitionData::Attribute(data),
        ),
        TransitionFactory::ConfigFeatureFlag { .. } => {
            panic!("IllegalStateException: ConfigFeatureFlagTransitionFactory is a rule transition")
        }
    })
}

// PORT: skipped, a cache only (the rule transition of a Starlark transition is built again for each target; it is a pure function of the target's attributes): StarlarkDefinedConfigTransition.createRuleTransition
/// Java `TransitionFactory<RuleTransitionData>.create(data)` for the loading-phase factory of a
/// rule class.
// Java: com/google/devtools/build/lib/analysis/config/transitions/TransitionFactory.java:65 TransitionFactory.create
pub fn create_rule_transition(
    factory: &TransitionFactory,
    data: &RuleTransitionData,
) -> ConfigurationTransition {
    match factory {
        TransitionFactory::NoTransition | TransitionFactory::Target => {
            ConfigurationTransition::NoTransition
        }
        TransitionFactory::Starlark { transition, .. } => ConfigurationTransition::Starlark(
            StarlarkRuleTransitionProvider {
                starlark_defined_config_transition: starlark_defined_config_transition_of(
                    transition,
                ),
            }
            .create(data),
        ),
        TransitionFactory::Composing { first, second } => ConfigurationTransition::Composing(
            Box::new(create_rule_transition(first, data)),
            Box::new(create_rule_transition(second, data)),
        ),
        TransitionFactory::Native { name, payload, .. } => {
            create_native(name, payload.as_ref(), NativeTransitionData::Rule(data))
        }
        TransitionFactory::ConfigFeatureFlag { attribute_name } => {
            config_feature_flag_transition_factory_create(attribute_name, data)
        }
        TransitionFactory::Exec { .. } => {
            panic!("IllegalStateException: ExecutionTransitionFactory is not a rule transition")
        }
    }
}

// Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactory.java:138 ConfigFeatureFlagTransitionFactory.create
fn config_feature_flag_transition_factory_create(
    attribute_name: &str,
    rule_data: &RuleTransitionData,
) -> ConfigurationTransition {
    let attrs = NonconfiguredAttributeMapper::of(&rule_data.rule);
    if attrs.is_attribute_value_explicitly_specified(attribute_name) {
        let flag_values = match attrs.get(attribute_name, Type::LabelKeyedStringDict) {
            Some(AttrValue::LabelKeyedStringDict(m)) => m.into_iter().collect(),
            other => panic!(
                "ClassCastException: {} of {} is {:?}, not a label-keyed string dict",
                attribute_name,
                rule_data.rule.get_label(),
                other
            ),
        };
        ConfigurationTransition::ConfigFeatureFlagValues { flag_values }
    } else {
        ConfigurationTransition::NoTransition
    }
}

fn create_native(
    name: &str,
    payload: Option<&NativeFactoryPayloadRef>,
    data: NativeTransitionData<'_, '_>,
) -> ConfigurationTransition {
    if let Some(payload) = payload {
        // A factory class of test code.
        // Java: com/google/devtools/build/lib/analysis/config/transitions/TransitionFactory.java:65 TransitionFactory.create
        let factory = payload
            .0
            .as_any()
            .downcast_ref::<NativeTestTransitionFactory>()
            .unwrap_or_else(|| {
                panic!("native transition factory {name}: payload {payload:?} has no create")
            });
        return match (factory, data) {
            (
                NativeTestTransitionFactory::Attribute(create),
                NativeTransitionData::Attribute(d),
            ) => create(d),
            (NativeTestTransitionFactory::Rule(create), NativeTransitionData::Rule(d)) => create(d),
            // The factory's type parameter is checked by javac.
            _ => panic!(
                "ClassCastException: transition factory {name} ({factory:?}) is given the data of \
                 another transition type"
            ),
        };
    }
    match name {
        // Java: com/google/devtools/build/lib/analysis/config/transitions/NoConfigTransition.java:87 NoConfigTransition.Factory.create
        "NoConfigTransition" => ConfigurationTransition::NoConfigTransition,
        // Every TransitionFactory class at the pin has its own variant (Composing, Exec,
        // ConfigFeatureFlag, the Starlark providers, ...) or is NoConfigTransition; blaze_packages
        // creates `Native` without a payload only for NoConfigTransition, so this is reached by
        // no build.
        other => unreachable!(
            "native transition factory {other}: blaze_packages makes TransitionFactory::Native \
             without a payload only for NoConfigTransition (NoConfigTransition.java:77 \
             getFactory); every other TransitionFactory class at the pin has its own variant"
        ),
    }
}

/// Java `ExecutionTransitionFactory.create(dataWithTargetAttributes)`.
// Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java:77 ExecutionTransitionFactory.create
fn execution_transition_factory_create(
    data_with_target_attributes: &AttributeTransitionData<'_>,
) -> Result<ConfigurationTransition, TransitionCreationException> {
    // Delete AttributeTransitionData.attributes() so the exec transition doesn't try to read the
    // attributes of the target it's attached to. This is for two reasons:
    //
    //   1) While per-target exec transitions may be interesting, we're not ready to expose that
    //      level of API flexibility
    //   2) No need for StarlarkTransitionCache misses due to different StarlarkTransition
    //      instances bound to different attributes that shouldn't affect output.
    let data = AttributeTransitionData {
        attributes: None,
        execution_platform: data_with_target_attributes.execution_platform.clone(),
        analysis_data: data_with_target_attributes.analysis_data.clone(),
    };

    let Some(starlark_exec_transition_provider) = &data.analysis_data else {
        // TODO: https://github.com/bazelbuild/rules_license/issues/148 - This is a temporary hack
        // to prevent the license() rule's license_kinds attribute from failing.
        //
        // license() rules are already configured in NoConfigTransition. So when they traverse
        // 'cfg = "exec"' on their license_kind attribute, without this special case they'd
        // throw the below TransitionCreationException.
        let has_license_kinds = data_with_target_attributes
            .attributes
            .expect("NullPointerException: attributes")
            .has("license_kinds");
        if has_license_kinds {
            return Ok(ConfigurationTransition::NoConfigTransition);
        }
        return Err(TransitionCreationException(
            "expected a Starlark exec transition definition, but was null".to_owned(),
        ));
    };

    // PORT: Java's `transitionInstanceCache` only shares instances; equal transitions are
    // created here instead.
    Ok(ConfigurationTransition::ExecTransitionFinalizer {
        execution_platform: data.execution_platform.clone(),
        main_transition: starlark_exec_transition_provider.create(data.attributes),
    })
}

/// Returns the exec group of the `ExecutionTransitionFactory` within the given (possibly
/// composed) transition factory, or `None` if there is none.
// Java: com/google/devtools/build/lib/analysis/DependencyResolutionHelpers.java:263 DependencyResolutionHelpers.findExecutionTransitionFactory
pub fn find_execution_transition_factory(factory: &TransitionFactory) -> Option<String> {
    match factory {
        TransitionFactory::Exec { exec_group } => Some(exec_group.clone().unwrap_or_else(|| {
            blaze_config::transition_factories::DEFAULT_EXEC_GROUP_NAME.to_owned()
        })),
        TransitionFactory::Composing { first, second } => {
            // A composition contains at most one native transition, so there is at most one
            // match; Java keeps the last one visited.
            let a = find_execution_transition_factory(first);
            let b = find_execution_transition_factory(second);
            b.or(a)
        }
        _ => None,
    }
}

// -------------------------------------------------------------------------------------------
// Trimming transition factories (Java `ConfiguredRuleClassProvider.getTrimmingTransitionFactory`).

/// The trimming transition factory of a rule class provider (Java
/// `ConfiguredRuleClassProvider.trimmingTransitionFactory`).
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:387 ConfiguredRuleClassProvider.Builder.addTrimmingTransitionFactory
#[derive(Clone, Debug, Default)]
pub enum TrimmingTransitionFactory {
    /// The factories Bazel's rule sets register (see [`create_trimming_transition`]).
    #[default]
    Bazel,
    /// `overrideTrimmingTransitionFactoryForTesting(factory)`: `trimmingTransitionFactory =
    /// null`, then `addTrimmingTransitionFactory(factory)`, which keeps `factory` alone.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:414 ConfiguredRuleClassProvider.Builder.overrideTrimmingTransitionFactoryForTesting
    OverriddenForTesting(TransitionFactory),
}

/// The rule-trimming transition factories Bazel's rule sets register, in registration order
/// (`CoreRules`: `TestTrimmingTransitionFactory`; `ConfigRules`:
/// `ConfigFeatureFlagTaggedTrimmingTransitionFactory(TAGGED_TRIMMING_ATTR)`), composed with
/// `ComposingTransitionFactory.ofUnchecked`.
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:387 ConfiguredRuleClassProvider.Builder.addTrimmingTransitionFactory
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:789 ConfiguredRuleClassProvider.getTrimmingTransitionFactory
pub fn create_trimming_transition(
    trimming_transition_factory: &TrimmingTransitionFactory,
    rule_data: &RuleTransitionData,
) -> ConfigurationTransition {
    if let TrimmingTransitionFactory::OverriddenForTesting(factory) = trimming_transition_factory {
        return create_rule_transition(factory, rule_data);
    }
    // ComposingTransitionFactory.create(t1, t2): both are rule factories, neither is
    // NoTransition.getFactory().
    // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTaggedTrimmingTransitionFactory.java:105 ConfigFeatureFlagTaggedTrimmingTransitionFactory.<init>
    // Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTaggedTrimmingTransitionFactory.java:156 ConfigFeatureFlagTaggedTrimmingTransitionFactory.transitionType
    ConfigurationTransition::Composing(
        Box::new(test_trimming_transition_factory_create(rule_data)),
        Box::new(
            config_feature_flag_tagged_trimming_transition_factory_create(
                TAGGED_TRIMMING_ATTR,
                rule_data,
            ),
        ),
    )
}

/// Java `ComposingTransitionFactory.ofUnchecked(ruleClassFactory, trimmingTransitionFactory)
/// .create(ruleData)` as `RuleTransitionApplier.computeTransition` does it.
// Java: com/google/devtools/build/lib/analysis/producers/RuleTransitionApplier.java:247 RuleTransitionApplier.computeTransition
pub fn create_rule_transition_with_trimming(
    rule_class_factory: &TransitionFactory,
    trimming_transition_factory: &TrimmingTransitionFactory,
    rule_data: &RuleTransitionData,
) -> ConfigurationTransition {
    // Java: com/google/devtools/build/lib/analysis/config/transitions/ComposingTransitionFactory.java:50 ComposingTransitionFactory.of
    // The trimming factories are RULE transitions and not tools (addTrimmingTransitionFactory
    // rejects a split), so the compatibility checks pass for every rule class factory.
    if rule_class_factory.is_no_transition() {
        // Since transitionFactory1 causes no changes, use transitionFactory2 directly.
        return create_trimming_transition(trimming_transition_factory, rule_data);
    }
    if let TrimmingTransitionFactory::OverriddenForTesting(factory) = trimming_transition_factory
        && factory.is_no_transition()
    {
        // Since transitionFactory2 causes no changes, use transitionFactory1 directly.
        return create_rule_transition(rule_class_factory, rule_data);
    }
    ConfigurationTransition::Composing(
        Box::new(create_rule_transition(rule_class_factory, rule_data)),
        Box::new(create_trimming_transition(
            trimming_transition_factory,
            rule_data,
        )),
    )
}

/// The labels in `TestOptions` (Java `TEST_OPTIONS`: the option names of `TestOptions`).
// Java: com/google/devtools/build/lib/analysis/test/TestTrimmingTransitionFactory.java:43 TestTrimmingTransitionFactory.TEST_OPTIONS
fn test_options_names() -> Vec<&'static str> {
    blaze_build_config::fragment_options_class::TEST_OPTIONS
        .get_option_definitions()
        .map(|d| d.get_option_name())
        .collect()
}

// Java: com/google/devtools/build/lib/analysis/test/TestTrimmingTransitionFactory.java:46 TestTrimmingTransitionFactory.TRANSITIVE_CONFIG_TO_TRIGGER_SKIP
static TRANSITIVE_CONFIG_TO_TRIGGER_SKIP: LazyLock<Label> =
    LazyLock::new(|| Label::parse_canonical_unchecked("//command_line_option/fragment:test"));

/// Java `AliasProvider.mayBeAlias(rule)`: the rule class can have any provider.
// Java: com/google/devtools/build/lib/analysis/AliasProvider.java:168 AliasProvider.mayBeAlias
pub fn may_be_alias(rule: &Rule) -> bool {
    let provider_set = rule.get_rule_class_object().get_advertised_providers();
    provider_set.can_have_any_provider()
        || provider_set
            .get_builtin_providers()
            .contains("AliasProvider")
        || provider_set
            .get_builtin_providers()
            .contains("LateBoundAliasProvider")
}

// Java: com/google/devtools/build/lib/analysis/test/TestTrimmingTransitionFactory.java:93 TestTrimmingTransitionFactory.create
fn test_trimming_transition_factory_create(
    rule_data: &RuleTransitionData,
) -> ConfigurationTransition {
    let rule = &rule_data.rule;
    let rule_class = rule.get_rule_class_object();
    if rule_class
        .get_configuration_fragment_policy()
        .is_legal_configuration_fragment("TestConfiguration", None)
        || may_be_alias(rule)
    {
        return ConfigurationTransition::NoTransition;
    }

    if let Some(option_reference_function) = rule_class.get_option_reference_function() {
        let test_options = test_options_names();
        for referenced_options in option_reference_function(rule) {
            if test_options.contains(&referenced_options.as_str()) {
                return ConfigurationTransition::NoTransition;
            }
        }
    }

    let attrs = NonconfigurableAttributeMapper::of(&**rule as &dyn RuleOrMacroInstance);

    if attrs.has_typed(TAGGED_TRIMMING_ATTR, Type::NodepLabelList) {
        if let Some(AttrValue::LabelList(entries)) =
            attrs.get(TAGGED_TRIMMING_ATTR, Type::NodepLabelList)
        {
            for entry in entries {
                if entry == *TRANSITIVE_CONFIG_TO_TRIGGER_SKIP {
                    return ConfigurationTransition::NoTransition;
                }
            }
        }
    }

    if attrs.has_typed("testonly", Type::Boolean)
        && matches!(
            attrs.get("testonly", Type::Boolean),
            Some(AttrValue::Bool(true))
        )
    {
        return ConfigurationTransition::TestTrimming { testonly: true };
    }
    ConfigurationTransition::TestTrimming { testonly: false }
}

// Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTaggedTrimmingTransitionFactory.java:110 ConfigFeatureFlagTaggedTrimmingTransitionFactory.create
fn config_feature_flag_tagged_trimming_transition_factory_create(
    attribute_name: &str,
    rule_data: &RuleTransitionData,
) -> ConfigurationTransition {
    let rule = &rule_data.rule;
    let attrs = NonconfiguredAttributeMapper::of(rule);
    let rule_class = rule.get_rule_class_object();

    if may_be_alias(rule) {
        // As a convenience, do not require transitive_config to be set for alias rule.
        return ConfigurationTransition::NoTransition;
    }

    // Java: ConfigRuleClasses.ConfigFeatureFlagRule.RULE_NAME
    if rule_class.get_name() == "config_feature_flag" {
        let mut flags = BTreeSet::new();
        flags.insert(rule.get_label().clone());
        return ConfigurationTransition::ConfigFeatureFlagTaggedTrimming { flags };
    }

    let mut required_labels: BTreeSet<Label> = BTreeSet::new();
    if attrs.is_attribute_value_explicitly_specified(attribute_name) {
        if let Some(AttrValue::LabelList(entries)) = attrs.get(attribute_name, Type::NodepLabelList)
        {
            // Entries starting with //command_line_option[:/] represent native options and are
            // not relevant for this transition. Non-existent flags already do not error so this
            // skipping is done out of an abundance of caution and as a statement of intent for
            // the future.
            for entry in entries {
                let package_name = entry.get_package_name();
                if package_name == "command_line_option"
                    || package_name.starts_with("command_line_option/")
                {
                    continue;
                }
                required_labels.insert(entry);
            }
        }
    }
    if let TransitionFactory::ConfigFeatureFlag { attribute_name } =
        rule_class.get_transition_factory()
    {
        let setting_attribute = attribute_name;
        // Because the process of setting a flag also creates a dependency on that flag, we need
        // to include all the set flags, even if they aren't actually declared as used by this
        // rule.
        if let Some(AttrValue::LabelKeyedStringDict(m)) =
            attrs.get(setting_attribute, Type::LabelKeyedStringDict)
        {
            required_labels.extend(m.into_keys());
        }
    }

    // Java returns `ConfigFeatureFlagTaggedTrimmingTransition.EMPTY` for an empty set.
    ConfigurationTransition::ConfigFeatureFlagTaggedTrimming {
        flags: required_labels,
    }
}

/// Java `ConfiguredRuleClassProvider.getToolchainTaggedTrimmingTransition()`
/// (`ConfigFeatureFlagTaggedTrimmingTransition.EMPTY`, set by `ConfigRules`).
// Java: com/google/devtools/build/lib/rules/config/ConfigRules.java:37 ConfigRules.init
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:401 ConfiguredRuleClassProvider.Builder.setToolchainTaggedTrimmingTransition
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:799 ConfiguredRuleClassProvider.getToolchainTaggedTrimmingTransition
pub fn toolchain_tagged_trimming_transition() -> ConfigurationTransition {
    ConfigurationTransition::ConfigFeatureFlagTaggedTrimming {
        flags: BTreeSet::new(),
    }
}

/// Java `toolchainTaggedTrimmingTransition.patch(new BuildOptionsView(options,
/// requiresOptionFragments()), listener)`.
pub fn patch_toolchain_tagged_trimming(
    options: &BuildOptions,
    event_handler: &dyn EventHandler,
) -> BuildOptions {
    let transition = toolchain_tagged_trimming_transition();
    transition
        .patch(&restrict(&transition, options), event_handler)
        .expect("the tagged trimming transition evaluates no Starlark")
}

/// Like [`patch_toolchain_tagged_trimming`], reusing `options` directly (preserving its cached
/// checksum) when feature-flag tagged trimming is inactive (Java returns `options.underlying()`).
// PORT: no Java counterpart (performance, d52c52e1): `patch_toolchain_tagged_trimming` keeping the
// shared options when inactive.
pub fn patch_toolchain_tagged_trimming_arc(
    options: &Arc<BuildOptions>,
    event_handler: &dyn EventHandler,
) -> Arc<BuildOptions> {
    if options
        .get::<ConfigFeatureFlagOptions>()
        .is_none_or(|o| !o.enforce_transitive_configs_for_config_feature_flag)
    {
        return Arc::clone(options);
    }
    Arc::new(patch_toolchain_tagged_trimming(options, event_handler))
}

/// Java `TestTrimmingTransition.INSTANCE.patch(new BuildOptionsView(buildOptions,
/// TestTrimmingTransition.INSTANCE.requiresOptionFragments()), eventHandler)`, where `INSTANCE` is
/// `TESTONLY_FALSE`.
// Java: com/google/devtools/build/lib/analysis/BuildView.java:986 BuildView.getPatchedOptions
// Java: com/google/devtools/build/lib/analysis/test/TestTrimmingTransitionFactory.java:61 TestTrimmingTransitionFactory.TestTrimmingTransition.INSTANCE
pub fn patch_test_trimming_instance(
    options: &BuildOptions,
    event_handler: &dyn EventHandler,
) -> Result<BuildOptions, blaze_build_config::starlark_transition::TransitionInterrupted> {
    let transition = ConfigurationTransition::TestTrimming { testonly: false };
    transition.patch(&restrict(&transition, options), event_handler)
}

#[cfg(test)]
mod tests {
    use super::*;

    // PORT: no Java counterpart: a unit test of `composeKeys` (main source,
    // ComposingTransitionFactory.java:221); ComposingTransitionFactoryTest has no such test.
    #[test]
    fn compose_keys_absorbs_patch_keys() {
        assert_eq!(compose_keys("", "x"), "x");
        assert_eq!(compose_keys("a", ""), "a");
        assert_eq!(compose_keys("a", "x"), "a,x");
        assert_eq!(compose_keys("", ""), "");
    }

    #[test]
    fn requires_option_fragments_of_native_transitions() {
        assert!(
            ConfigurationTransition::NoTransition
                .requires_option_fragments()
                .is_empty()
        );
        assert_eq!(
            ConfigurationTransition::NoConfigTransition
                .requires_option_fragments()
                .len(),
            1
        );
    }
}

/// Not Java tests: the conversion of a transition object lives in the object (Blaze-only, see
/// [`starlark_defined_config_transition_of`]).
#[cfg(test)]
mod converted_transition_tests {
    use super::*;
    use blaze_starlark::heap_stamp::{self, HeapStamp};
    use starlark::environment::{FrozenModule, Module};
    use starlark::values::FrozenHeap;

    /// A module as BZL_LOAD makes one (its frozen heap marked, the stamp registered for the
    /// frozen module) whose global `tr` is a `transition()` object made while it executed.
    fn module_with_transition() -> (FrozenModule, HeapStamp) {
        let (module, stamp) = Module::with_temp_heap(|module| {
            let stamp = heap_stamp::mark(module.frozen_heap());
            let heap = module.heap();
            let mapping = blaze_cmdline::repository_mapping::EMPTY.clone();
            let transition = LoadingTransition::new_regular_transition(
                heap.alloc("stand-in for the implementation function (never called)"),
                &[],
                &[],
                Arc::new(blaze_starlark::StarlarkSemantics::default()),
                Label::parse_canonical_unchecked("//a:defs.bzl"),
                blaze_starlark::Location::builtin(),
                &mapping,
                &[],
                stamp,
            )
            .expect("a transition");
            module.set("tr", heap.alloc(transition));
            (module.freeze().expect("freezes"), stamp)
        });
        heap_stamp::register_owner(module.frozen_heap(), stamp);
        (module, stamp)
    }

    /// The module's `tr` with the handle a rule class or attribute of the module would hold.
    fn handle(module: &FrozenModule) -> (OwnedFrozenValue, StarlarkCallable) {
        let owned = module.get("tr").expect("tr");
        let frozen = owned.value().unpack_frozen().expect("frozen");
        let handle = StarlarkCallable::of_owned(frozen, &owned);
        (owned, handle)
    }

    /// (t1) One object converted twice, and through a second handle of its module, gives one
    /// converted transition.
    #[test]
    fn blaze_only_one_object_converted_twice_gives_one_converted_transition() {
        let (module, _) = module_with_transition();
        let (_owned, first) = handle(&module);
        let a = starlark_defined_config_transition_of(&first);
        let b = starlark_defined_config_transition_of(&first);
        assert!(Arc::ptr_eq(&a, &b));
        let (_owned2, second) = handle(&module);
        assert!(Arc::ptr_eq(
            &a,
            &starlark_defined_config_transition_of(&second)
        ));
    }

    /// (t1, across modules; review C-2) One object reached from two live modules (B loads A and
    /// names A's object) gives one converted transition, carrying A's stamp, not B's.
    #[test]
    fn blaze_only_one_object_from_two_modules_gives_one_converted_transition() {
        let (module_a, stamp_a) = module_with_transition();
        let heap_b = FrozenHeap::new();
        let stamp_b = heap_stamp::mark(&heap_b);
        heap_b.add_reference(module_a.frozen_heap());
        let heap_b = heap_b.into_ref();
        let (owned, from_a) = handle(&module_a);
        let from_b = StarlarkCallable::with_heap_stamp(
            owned.value().unpack_frozen().expect("frozen"),
            stamp_b,
        );
        let b = starlark_defined_config_transition_of(&from_b);
        let a = starlark_defined_config_transition_of(&from_a);
        assert!(Arc::ptr_eq(&a, &b));
        // B goes first: the conversion B made still reads, as A's heap is alive.
        drop(heap_b);
        if cfg!(debug_assertions) {
            assert_ne!(stamp_a, stamp_b);
            assert!(!stamp_b.is_alive());
        }
        assert_eq!(a.object().value(), owned.value());
    }

    /// (t2) The same `transition()` in two modules gives two objects and two converted
    /// transitions.
    #[test]
    fn blaze_only_two_modules_give_two_converted_transitions() {
        let (module_1, _) = module_with_transition();
        let (module_2, _) = module_with_transition();
        let (_owned_1, handle_1) = handle(&module_1);
        let (_owned_2, handle_2) = handle(&module_2);
        assert!(!Arc::ptr_eq(
            &starlark_defined_config_transition_of(&handle_1),
            &starlark_defined_config_transition_of(&handle_2)
        ));
    }

    /// (t3) The conversion is dropped with the object: once the module's heap is freed, no
    /// holder is left (review C-1 of 58b: the memo kept it, keyed by an address a later heap
    /// could take).
    #[test]
    fn blaze_only_the_conversion_dies_with_its_module_heap() {
        let (module, stamp) = module_with_transition();
        let (owned, handle) = handle(&module);
        let weak = Arc::downgrade(&starlark_defined_config_transition_of(&handle));
        assert!(weak.upgrade().is_some(), "the object holds its conversion");
        drop(owned);
        drop(module);
        // No cycle: the conversion's handles do not own the module's heap.
        if cfg!(debug_assertions) {
            assert!(!stamp.is_alive(), "the module's heap was freed");
        }
        assert!(
            weak.upgrade().is_none(),
            "the conversion was dropped with the object's heap"
        );
    }

    /// The replaced value: a module loaded again after a change. The old conversion is gone with
    /// the old module's heap; the new object's conversion is a new `Arc` (the old one's `Weak`
    /// keeps its allocation, so the new one cannot take its address).
    #[test]
    fn blaze_only_a_reloaded_module_gives_a_new_conversion_and_the_old_one_dies() {
        let (old_module, _) = module_with_transition();
        let (old_owned, old_handle) = handle(&old_module);
        let old = Arc::downgrade(&starlark_defined_config_transition_of(&old_handle));
        drop(old_owned);
        drop(old_module);
        let (new_module, _) = module_with_transition();
        let (_new_owned, new_handle) = handle(&new_module);
        let new = starlark_defined_config_transition_of(&new_handle);
        assert!(old.upgrade().is_none(), "the old conversion was dropped");
        assert!(!std::ptr::eq(Arc::as_ptr(&new), old.as_ptr()));
    }

    /// A holder of the conversion that outlived the object (a graph value, a cache entry after a
    /// graph was dropped inside a command) panics at its first read instead of reading freed
    /// memory (debug builds).
    #[cfg(debug_assertions)]
    #[test]
    fn blaze_only_a_holder_past_the_object_panics_at_its_first_read() {
        let (module, stamp) = module_with_transition();
        let (owned, handle) = handle(&module);
        let held = starlark_defined_config_transition_of(&handle);
        drop(owned);
        drop(module);
        assert!(!stamp.is_alive());
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = held.object();
        }));
        let message = read.expect_err("a read after the heap was freed must panic");
        let message = message
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        assert!(
            message.contains("the frozen heap of this value was freed"),
            "{message}"
        );
    }
}

#[cfg(test)]
mod attribute_default_value_tests {
    use super::*;

    // Java Starlark.type / repr of an Attribute.StarlarkComputedDefault and of the late-bound
    // defaults seen by a transition's `attr` (analysis review S2-15).
    #[test]
    fn computed_and_late_bound_defaults_have_their_java_names() {
        starlark::values::Heap::temp(|heap| {
            let v = heap.alloc(StarlarkComputedDefaultValue);
            assert_eq!(v.get_type(), "StarlarkComputedDefault");
            assert_eq!(
                v.to_repr(),
                "<unknown object com.google.devtools.build.lib.packages.Attribute$StarlarkComputedDefault>"
            );
            assert_eq!(
                heap.alloc(LabelLateBoundDefaultValue).get_type(),
                "LabelLateBoundDefault"
            );
            assert_eq!(
                heap.alloc(LabelListLateBoundDefaultValue).get_type(),
                "LabelListLateBoundDefault"
            );
            assert_eq!(
                heap.alloc(AlwaysNullLateBoundDefaultValue).to_repr(),
                "<unknown object com.google.devtools.build.lib.packages.Attribute$AlwaysNullLateBoundDefault>"
            );
        });
    }

    // Java StarlarkValue.repr of BaseRuleClasses' native computed defaults seen by a rule
    // transition's `attr` (expected strings from the oracle,
    // ~/.cache/blaze/work/debugger-fix/probe-pa/a3.txt: `str` and `repr` of `attr.testonly`,
    // `attr.deprecation` and `attr.package_metadata` left unset).
    // PORT: no Java counterpart (oracle probe).
    #[test]
    fn native_computed_defaults_print_their_java_class() {
        use blaze_packages::native_rules::base_rule_classes::{
            DEPRECATION_DEFAULT, PACKAGE_METADATA_DEFAULT, TESTONLY_DEFAULT,
        };
        starlark::values::Heap::temp(|heap| {
            for (default, class) in [
                (&*TESTONLY_DEFAULT, "BaseRuleClasses$1"),
                (&*DEPRECATION_DEFAULT, "BaseRuleClasses$2"),
                (&*PACKAGE_METADATA_DEFAULT, "BaseRuleClasses$4"),
            ] {
                let v = transition_attr_value_to_starlark(
                    Some(&AttrValue::ComputedDefault(default.clone())),
                    heap,
                );
                let expected =
                    format!("<unknown object com.google.devtools.build.lib.analysis.{class}>");
                assert_eq!(v.to_repr(), expected);
                assert_eq!(v.to_str(), expected);
            }
        });
    }
}
