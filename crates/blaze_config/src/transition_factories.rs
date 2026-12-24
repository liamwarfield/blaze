//! Starlark values for the native transition factories exposed to .bzl files (Java
//! `ExecutionTransitionFactory` from `config.exec()`, `NoTransition.getFactory()` from
//! `config.target()`, `NoConfigTransition.getFactory()` from `config.none()`).
//!
//! Creating transitions belongs to analysis (W4); the loading phase only needs their identity.

use std::fmt;

use allocative::Allocative;
use starlark::any::ProvidesStaticType;
use starlark::starlark_simple_value;
use starlark::values::NoSerialize;
use starlark::values::StarlarkValue;
use starlark::values::Value;
use starlark::values::ValueLike;
use starlark::values::starlark_value;

/// Java `DeclaredExecGroup.DEFAULT_EXEC_GROUP_NAME` (the exec group of
/// `ExecutionTransitionFactory.createFactory()`).
// Java: com/google/devtools/build/lib/packages/DeclaredExecGroup.java:57 DeclaredExecGroup.DEFAULT_EXEC_GROUP_NAME
pub const DEFAULT_EXEC_GROUP_NAME: &str = "default-exec-group";

/// Java `TransitionFactory.TransitionType`.
// Java: com/google/devtools/build/lib/analysis/config/transitions/TransitionFactory.java:42 TransitionFactory.TransitionType
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransitionType {
    Any,
    Rule,
    Attribute,
}

impl TransitionType {
    // Java: com/google/devtools/build/lib/analysis/config/transitions/TransitionFactory.java:50 TransitionFactory.TransitionType.isCompatibleWith
    pub fn is_compatible_with(self, other: TransitionType) -> bool {
        if self == TransitionType::Any {
            return true;
        }
        if other == TransitionType::Any {
            return true;
        }
        self == other
    }
}

/// The value of `config.exec(exec_group)` (Java `ExecutionTransitionFactory`).
// PORT: skipped, not used at the pin (a debugging aid of b/288258583, only named in a FunctionTransitionUtil comment): ComparingTransition.<init>, ComparingTransition.patch, ComparingTransition.prettyClassName, ComparingTransition.compare, ComparingTransition.serialize, ComparingTransition.serializeUserDefinedOption, ComparingTransition.reasonForOverride, ComparingTransition.visit
// PORT: skipped, not used at the pin (no caller outside its BUILD file): ConfigAwareAspectBuilder.<init>, ConfigAwareAspectBuilder.of, ConfigAwareAspectBuilder.originalBuilder
// Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java:51 ExecutionTransitionFactory
#[derive(Debug, Clone, PartialEq, Eq, Hash, ProvidesStaticType, NoSerialize, Allocative)]
pub struct ExecutionTransitionFactory {
    exec_group: String,
}

starlark_simple_value!(ExecutionTransitionFactory);

impl ExecutionTransitionFactory {
    // Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java:55 ExecutionTransitionFactory.createFactory
    pub fn create_factory() -> Self {
        ExecutionTransitionFactory {
            exec_group: DEFAULT_EXEC_GROUP_NAME.to_owned(),
        }
    }

    // Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java:60 ExecutionTransitionFactory.createFactory
    pub fn create_factory_for(exec_group: &str) -> Self {
        ExecutionTransitionFactory {
            exec_group: exec_group.to_owned(),
        }
    }

    // Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java ExecutionTransitionFactory.getExecGroup
    pub fn get_exec_group(&self) -> &str {
        &self.exec_group
    }

    /// Java `transitionType()`: ATTRIBUTE.
    // Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java ExecutionTransitionFactory.transitionType
    pub fn transition_type(&self) -> TransitionType {
        TransitionType::Attribute
    }
}

impl fmt::Display for ExecutionTransitionFactory {
    // PORT: Java has no repr override; Starlark's default repr of a StarlarkValue without one.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<ExecTransitionFactory object>")
    }
}

#[starlark_value(type = "ExecTransitionFactory")]
impl<'v> StarlarkValue<'v> for ExecutionTransitionFactory {
    // ConfigurationTransitionApi: `and_then`.
    fn get_methods() -> Option<&'static starlark::environment::Methods> {
        Some(crate::composed_configuration_transition::transition_api_methods_static())
    }

    fn provide(&'v self, demand: &mut starlark::values::Demand<'_, 'v>) {
        demand.provide_value(crate::composed_configuration_transition::TransitionApiMarker);
        // Java's toString: ExecutionTransitionFactory overrides neither toString nor hashCode,
        // and createFactory makes a new object per call: the class name and its identity hash.
        // Oracle: debugger-fix/probe-pa/p1e-cfg.txt row r18 (`config.exec()`).
        // PORT: java-identity-hash (blaze_util::java_class::identity_hash_code).
        // Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java:51 ExecutionTransitionFactory
        demand.provide_value(blaze_starlark::java_object::JavaToStringLazy(Box::new(
            move || {
                blaze_util::java_class::object_to_string(
                    "com.google.devtools.build.lib.analysis.config.ExecutionTransitionFactory",
                    blaze_util::java_class::identity_hash_code(self),
                )
            },
        )));
    }

    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        Ok(other
            .downcast_ref::<ExecutionTransitionFactory>()
            .is_some_and(|o| o == self))
    }
}

/// Which `config.target()` / `config.none()` factory a [`NativeTransitionFactory`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Allocative)]
pub enum NativeTransitionKind {
    /// Java `NoTransition.getFactory()`.
    NoTransition,
    /// Java `NoConfigTransition.getFactory()`.
    NoConfigTransition,
}

/// The value of `config.target()` / `config.none()`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, ProvidesStaticType, NoSerialize, Allocative)]
pub struct NativeTransitionFactory {
    pub kind: NativeTransitionKind,
}

starlark_simple_value!(NativeTransitionFactory);

impl NativeTransitionFactory {
    /// Both are `TransitionType.ANY`.
    pub fn transition_type(&self) -> TransitionType {
        TransitionType::Any
    }
}

impl fmt::Display for NativeTransitionFactory {
    // PORT: Java has no repr override; Starlark's default repr of a StarlarkValue without one.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<transition object>")
    }
}

#[starlark_value(type = "transition")]
impl<'v> StarlarkValue<'v> for NativeTransitionFactory {
    // ConfigurationTransitionApi: `and_then`.
    fn get_methods() -> Option<&'static starlark::environment::Methods> {
        Some(crate::composed_configuration_transition::transition_api_methods_static())
    }

    fn provide(&'v self, demand: &mut starlark::values::Demand<'_, 'v>) {
        demand.provide_value(crate::composed_configuration_transition::TransitionApiMarker);
        // Java's toString: both factories are records without components, whose toString is the
        // simple class name and `[]`. Oracle: debugger-fix/probe-pa/p1e-cfg.txt rows r19
        // (`config.target()`) and r20 (`config.none()`).
        // Java: com/google/devtools/build/lib/analysis/config/transitions/NoTransition.java:61 NoTransition.Factory
        // Java: com/google/devtools/build/lib/analysis/config/transitions/NoConfigTransition.java:84 NoConfigTransition.Factory
        demand.provide_value(blaze_starlark::java_object::JavaToStringLazy(Box::new(
            move || "Factory[]".to_owned(),
        )));
    }

    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        Ok(other
            .downcast_ref::<NativeTransitionFactory>()
            .is_some_and(|o| o == self))
    }
}

#[cfg(test)]
mod java_to_string_tests {
    use super::*;

    /// `config.target()` and `config.none()` print `Factory[]` (oracle: p1e-cfg.txt r19, r20).
    #[test]
    fn native_transition_factories_print_their_record() {
        starlark::environment::Module::with_temp_heap(|module| {
            for kind in [
                NativeTransitionKind::NoTransition,
                NativeTransitionKind::NoConfigTransition,
            ] {
                let v = module.heap().alloc(NativeTransitionFactory { kind });
                assert_eq!(
                    blaze_starlark::java_object::java_to_string(v).as_deref(),
                    Some("Factory[]")
                );
            }
        });
    }

    /// `config.exec()` prints its class name and an identity hash (oracle: p1e-cfg.txt r18,
    /// `ExecutionTransitionFactory@68118112`); two factories are two objects.
    #[test]
    fn exec_transition_factory_prints_class_and_identity_hash() {
        starlark::environment::Module::with_temp_heap(|module| {
            let heap = module.heap();
            let a = heap.alloc(ExecutionTransitionFactory::create_factory());
            let b = heap.alloc(ExecutionTransitionFactory::create_factory());
            let text = |v| blaze_starlark::java_object::java_to_string(v).expect("a text");
            let (ta, tb) = (text(a), text(b));
            let hex = ta
                .strip_prefix(
                    "com.google.devtools.build.lib.analysis.config.ExecutionTransitionFactory@",
                )
                .expect("the class name");
            assert!(
                !hex.is_empty() && hex.chars().all(|ch| ch.is_ascii_hexdigit()),
                "{ta}"
            );
            assert_eq!(ta, text(a));
            assert_ne!(ta, tb);
        });
    }
}
