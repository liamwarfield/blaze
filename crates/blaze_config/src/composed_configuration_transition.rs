//! Port of `starlarkbuildapi/config/ConfigurationTransitionApi.java` (`transition.and_then`) and
//! `starlarkbuildapi/config/ComposedConfigurationTransition.java`.
//!
//! Every Starlark value that is a Java `ConfigurationTransitionApi` (the value of `transition()`,
//! `config.exec()`, `config.target()`, `config.none()`, a feature flag transition and a
//! composition) provides [`TransitionApiMarker`] and has the `and_then` method of
//! [`transition_api_methods`].

use std::fmt;

use allocative::Allocative;
use blaze_starlark::Location;
use starlark::any::ProvidesStaticType;
use starlark::coerce::Coerce;
use starlark::environment::{Methods, MethodsBuilder, MethodsStatic};
use starlark::eval::Evaluator;
use starlark::starlark_complex_value;
use starlark::starlark_module;
use starlark::values::{
    Demand, Freeze, FreezeResult, Freezer, FrozenValue, NoSerialize, StarlarkValue, Trace, Value,
    ValueLifetimeless, ValueLike, starlark_value,
};

/// Provided (`StarlarkValue::provide`) by every value that is a Java `ConfigurationTransitionApi`.
#[derive(Debug, Clone, Copy, ProvidesStaticType)]
pub struct TransitionApiMarker;

/// Java `x instanceof ConfigurationTransitionApi`.
pub fn is_transition_api(v: Value) -> bool {
    v.request_value::<TransitionApiMarker>().is_some()
}

/// The methods every `ConfigurationTransitionApi` value has.
pub fn transition_api_methods_static() -> &'static Methods {
    static RES: MethodsStatic = MethodsStatic::new("transition", transition_api_methods);
    RES.methods()
}

#[starlark_module]
pub fn transition_api_methods(builder: &mut MethodsBuilder) {
    /// Returns a new transition that applies this transition followed by the given one.
    // Java: com/google/devtools/build/lib/starlarkbuildapi/config/ConfigurationTransitionApi.java:51 ConfigurationTransitionApi.andThen
    fn and_then<'v>(
        this: Value<'v>,
        #[starlark(require = pos)] transition: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        // The interpreter's type check of the `ConfigurationTransitionApi` parameter.
        // Java: net/starlark/java/eval/BuiltinFunction.java:405 BuiltinFunction.checkParamValue
        if !is_transition_api(transition) {
            return Err(starlark::Error::new_other(anyhow::anyhow!(
                "in call to and_then(), parameter 'transition' got value of type '{}', want \
                 'transition'",
                transition.get_type()
            )));
        }
        // thread.getCallerLocation()
        let location = blaze_starlark::env::caller_location(eval).unwrap_or_else(Location::builtin);
        Ok(ComposedConfigurationTransition::compose(
            this,
            transition,
            location,
            eval.heap(),
        ))
    }
}

/// A `ConfigurationTransitionApi` formed by composing transitions with `transition.and_then`.
///
/// The elements are applied in order: the first reads the original configuration and each
/// subsequent transition reads the build settings produced by the previous one. Nested
/// compositions are flattened, so [`ComposedConfigurationTransitionGen::get_elements`] is always a
/// flat chain of non-composed transitions.
// Java: com/google/devtools/build/lib/starlarkbuildapi/config/ComposedConfigurationTransition.java:30 ComposedConfigurationTransition
#[derive(Debug, Trace, ProvidesStaticType, NoSerialize, Allocative)]
#[repr(C)]
pub struct ComposedConfigurationTransitionGen<V: ValueLifetimeless> {
    elements: Vec<V>,
    #[trace(unsafe_ignore)]
    #[allocative(skip)]
    location: Location,
}

starlark_complex_value!(pub ComposedConfigurationTransition);

// SAFETY: `repr(C)` and FrozenValue/Value have the same layout.
unsafe impl<'v> Coerce<ComposedConfigurationTransitionGen<Value<'v>>>
    for ComposedConfigurationTransitionGen<FrozenValue>
{
}

impl<'v> Freeze for ComposedConfigurationTransition<'v> {
    type Frozen = FrozenComposedConfigurationTransition;
    fn freeze(self, freezer: &Freezer) -> FreezeResult<FrozenComposedConfigurationTransition> {
        Ok(ComposedConfigurationTransitionGen {
            elements: self
                .elements
                .into_iter()
                .map(|v| v.freeze(freezer))
                .collect::<FreezeResult<Vec<_>>>()?,
            location: self.location,
        })
    }
}

impl<'v> ComposedConfigurationTransition<'v> {
    // Java: com/google/devtools/build/lib/starlarkbuildapi/config/ComposedConfigurationTransition.java:35 ComposedConfigurationTransition.<init>
    // Java: com/google/devtools/build/lib/starlarkbuildapi/config/ComposedConfigurationTransition.java:41 ComposedConfigurationTransition.compose
    pub fn compose(
        first: Value<'v>,
        second: Value<'v>,
        location: Location,
        heap: starlark::values::Heap<'v>,
    ) -> Value<'v> {
        let mut elements = Vec::new();
        flatten(first, &mut elements);
        flatten(second, &mut elements);
        heap.alloc_complex(ComposedConfigurationTransitionGen { elements, location })
    }
}

// Java: com/google/devtools/build/lib/starlarkbuildapi/config/ComposedConfigurationTransition.java:49 ComposedConfigurationTransition.flatten
fn flatten<'v>(transition: Value<'v>, elements: &mut Vec<Value<'v>>) {
    if let Some(composed) = ComposedConfigurationTransition::from_value(transition) {
        elements.extend(composed.get_elements());
    } else {
        elements.push(transition);
    }
}

impl<'v, V: ValueLike<'v>> ComposedConfigurationTransitionGen<V> {
    /// Returns the flattened chain of transitions, in application order.
    // Java: com/google/devtools/build/lib/starlarkbuildapi/config/ComposedConfigurationTransition.java:60 ComposedConfigurationTransition.getElements
    pub fn get_elements(&self) -> Vec<Value<'v>> {
        self.elements.iter().map(|v| v.to_value()).collect()
    }

    /// Returns the Starlark location of the `and_then` call that produced this composition.
    // Java: com/google/devtools/build/lib/starlarkbuildapi/config/ComposedConfigurationTransition.java:65 ComposedConfigurationTransition.getLocation
    pub fn get_location(&self) -> &Location {
        &self.location
    }
}

impl<V: ValueLifetimeless> fmt::Display for ComposedConfigurationTransitionGen<V> {
    // Java: com/google/devtools/build/lib/starlarkbuildapi/config/ComposedConfigurationTransition.java:69 ComposedConfigurationTransition.repr
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<transition object>")
    }
}

#[starlark_value(type = "transition")]
impl<'v, V: ValueLike<'v>> StarlarkValue<'v> for ComposedConfigurationTransitionGen<V>
where
    Self: ProvidesStaticType<'v>,
{
    fn get_methods() -> Option<&'static Methods> {
        Some(transition_api_methods_static())
    }

    fn provide(&'v self, demand: &mut Demand<'_, 'v>) {
        demand.provide_value(TransitionApiMarker);
    }
}
