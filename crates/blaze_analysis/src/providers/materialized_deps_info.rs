//! Port of `analysis/MaterializedDepsInfo.java`.

use std::fmt;

use allocative::Allocative;
use blaze_cmdline::Label;
use blaze_packages::starlark_defs::builtin_providers::{BuiltinProviderId, MATERIALIZED_DEPS_INFO};
use blaze_starlark::structs::DeeplyImmutable;
use starlark::any::ProvidesStaticType;
use starlark::eval::{Arguments, Evaluator};
use starlark::starlark_simple_value;
use starlark::values::{
    Demand, Heap, NoSerialize, StarlarkValue, Value, ValueLike, starlark_value,
};

use crate::configuredtargets::target_value::StarlarkTarget;
use crate::dormant_dependency::DormantDependency;
use crate::info::InfoProviderKey;
use crate::providers::default_info::named_args;

fn errorf(msg: String) -> starlark::Error {
    starlark::Error::new_other(anyhow::anyhow!("{msg}"))
}

/// One dependency to be materialized: Java `Either<ConfiguredTarget, DormantDependency>`.
///
/// PORT: the configured target is kept by its label (`ConfiguredTarget.getLabel()`), the only
/// thing its reader (`DependencyProducer.evaluateMaterializerTargets`) uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaterializedDep {
    ConfiguredTarget { label: Label },
    Dormant(DormantDependency),
}

impl MaterializedDep {
    /// `dependency.map(ConfiguredTarget::getLabel, DormantDependency::getLabel)`.
    pub fn label(&self) -> &Label {
        match self {
            MaterializedDep::ConfiguredTarget { label, .. } => label,
            MaterializedDep::Dormant(d) => d.get_label(),
        }
    }
}

/// The class `Starlark.checkValid` names when `Starlark.fromJava` copies the list of `Either`
/// objects into a Starlark list (`StarlarkList.copyOf` checks each element; the first one fails,
/// since an `Either` is not a Starlark value).
// Java: net/starlark/java/eval/StarlarkList.java:161 StarlarkList.checkElemsValid
// Java: net/starlark/java/eval/Starlark.java:135 Starlark.checkValid
fn either_class_name(dep: &MaterializedDep) -> &'static str {
    match dep {
        MaterializedDep::ConfiguredTarget { .. } => {
            "com.google.devtools.build.lib.util.Either$LeftEither"
        }
        MaterializedDep::Dormant(_) => "com.google.devtools.build.lib.util.Either$RightEither",
    }
}

/// The provider returned from materializer rules to materialize dependencies.
// Java: com/google/devtools/build/lib/analysis/MaterializedDepsInfo.java:29 MaterializedDepsInfo
#[derive(Clone, Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub struct MaterializedDepsInfo {
    /// The dependencies to be materialized.
    #[allocative(skip)]
    deps: Vec<MaterializedDep>,
}

starlark_simple_value!(MaterializedDepsInfo);

impl MaterializedDepsInfo {
    /// The dependencies to be materialized. These may be ConfiguredTarget or DormantDependency
    /// objects.
    // Java: com/google/devtools/build/lib/analysis/MaterializedDepsInfo.java:48 MaterializedDepsInfo.getDeps
    pub fn get_deps(&self) -> &[MaterializedDep] {
        &self.deps
    }

    /// The provider of a Starlark value, if it is one.
    pub fn of(v: Value<'_>) -> Option<&MaterializedDepsInfo> {
        v.downcast_ref::<MaterializedDepsInfo>()
    }
}

impl fmt::Display for MaterializedDepsInfo {
    // Java: com/google/devtools/build/lib/packages/NativeInfo.java:125 NativeInfo.repr: the
    // `deps` field's value is a list of Java `Either` objects, each printed by its `toString()`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = String::new();
        crate::info::native_info_collect_repr(self, &mut s);
        f.write_str(&s)
    }
}

// Java: com/google/devtools/build/lib/starlarkbuildapi/MaterializedDepsInfoApi.java:34 MaterializedDepsInfoApi
#[starlark_value(type = "MaterializedDepsInfo")]
impl<'v> StarlarkValue<'v> for MaterializedDepsInfo {
    // Java: com/google/devtools/build/lib/starlarkbuildapi/MaterializedDepsInfoApi.java:43 MaterializedDepsInfoApi.getDeps
    fn get_attr(&self, attribute: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        match attribute {
            // Starlark.fromJava(getDeps(), mutability): StarlarkList.copyOf of the Java `Either`
            // objects (a new mutable list per read).
            // Java: net/starlark/java/eval/Starlark.java:213 Starlark.fromJava
            "deps" => {
                // `Starlark.fromJava(getDeps(), mutability)`: `StarlarkList.copyOf` rejects the
                // first element, a Java `Either` (not a Starlark value), with an unchecked
                // InvalidStarlarkValueException that Bazel reports as a crash
                // (`Starlark.UncheckedEvalException`; oracle: FATAL, exit 37). An empty list
                // reads as `[]`.
                // Java: net/starlark/java/eval/Starlark.java:213 Starlark.fromJava
                if let Some(first) = self.deps.first() {
                    panic!(
                        "InvalidStarlarkValueException: invalid Starlark value: class {}",
                        either_class_name(first)
                    );
                }
                Some(heap.alloc(starlark::values::list::AllocList::EMPTY))
            }
            _ => None,
        }
    }

    fn has_attr(&self, attribute: &str, _heap: Heap<'v>) -> bool {
        attribute == "deps"
    }

    fn dir_attr(&self) -> Vec<String> {
        vec!["deps".to_owned()]
    }

    // Java: com/google/devtools/build/lib/packages/NativeInfo.java:97 NativeInfo.equals
    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        crate::info::native_info_equals(self, &MATERIALIZED_DEPS_INFO.key(), other)
    }

    // Java: com/google/devtools/build/lib/packages/NativeInfo.java:115 NativeInfo.hashCode
    fn write_hash(&self, hasher: &mut starlark_map::StarlarkHasher) -> starlark::Result<()> {
        crate::info::native_info_write_hash(self, &MATERIALIZED_DEPS_INFO.key(), hasher)
    }

    // Java: com/google/devtools/build/lib/packages/NativeInfo.java:125 NativeInfo.repr
    fn collect_repr(&self, collector: &mut String) {
        crate::info::native_info_collect_repr(self, collector)
    }

    // Java: com/google/devtools/build/lib/analysis/MaterializedDepsInfo.java:52 MaterializedDepsInfo.getProvider
    fn provide(&'v self, demand: &mut Demand<'_, 'v>) {
        demand.provide_value(InfoProviderKey(MATERIALIZED_DEPS_INFO.key()));
        demand.provide_value(DeeplyImmutable);
    }
}

/// The `MaterializedDepsInfo(deps)` constructor.
// Java: com/google/devtools/build/lib/analysis/MaterializedDepsInfo.java:66 MaterializedDepsInfo.Provider.materializedDepsInfo
pub fn materialized_deps_info_constructor<'v>(
    _id: &BuiltinProviderId,
    _me: Value<'v>,
    args: &Arguments<'v, '_>,
    eval: &mut Evaluator<'v, '_, '_>,
) -> starlark::Result<Value<'v>> {
    let [dependencies] = named_args("MaterializedDepsInfo", ["deps"], 1, args, eval)?;
    let Some(dependencies) = dependencies else {
        return Err(errorf(
            "MaterializedDepsInfo() missing 1 required positional argument: deps".to_owned(),
        ));
    };
    // @ParamType(type = Sequence.class): list, tuple or range.
    let items: Vec<Value<'v>> =
        if let Some(l) = starlark::values::list::ListRef::from_value(dependencies) {
            l.iter().collect()
        } else if let Some(t) = starlark::values::tuple::TupleRef::from_value(dependencies) {
            t.iter().collect()
        } else if dependencies.get_type() == "range" {
            dependencies.iterate(eval.heap())?.collect()
        } else {
            return Err(errorf(format!(
                "in call to MaterializedDepsInfo(), parameter 'deps' got value of type '{}', want \
             'sequence'",
                dependencies.get_type()
            )));
        };
    let mut deps = Vec::with_capacity(items.len());
    for (index, dependency) in items.into_iter().enumerate() {
        // Note that materializer rules can depend only on dependency_resolution_rule or dormant
        // dependencies, so the ConfiguredTargets here should be dependency_resolution_rules.
        if let Some(configured_target) = StarlarkTarget::configured_target_of(dependency) {
            deps.push(MaterializedDep::ConfiguredTarget {
                label: configured_target.get_label(),
            });
        } else if let Some(dormant) = DormantDependency::of(dependency) {
            deps.push(MaterializedDep::Dormant(dormant.clone()));
        } else {
            return Err(errorf(format!(
                "MaterializedDepsInfo dependencies must be Target objects (retrieved from \
                 ctx.attr) or DormantDependency objects (from attr.dormant_label() or \
                 attr.dormant_label_list() attributes), but got {} at index {index}",
                dependency.get_type()
            )));
        }
    }
    Ok(eval.heap().alloc(MaterializedDepsInfo { deps }))
}
