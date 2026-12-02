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
/// PORT: the configured target is kept by what is read of it: its label
/// (`DependencyProducer.evaluateMaterializerTargets`) and its configuration checksum (with the
/// label, `AbstractConfiguredTarget.toString`, which `Either.toString` prints).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaterializedDep {
    ConfiguredTarget {
        label: Label,
        /// `getConfigurationChecksum()` (null without a configuration).
        configuration_checksum: Option<String>,
    },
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

impl fmt::Display for MaterializedDep {
    /// `Either.toString`: `LeftEither` prints "left injection of " and the configured target
    /// (`AbstractConfiguredTarget.toString`), `RightEither` "right injection of " and the dormant
    /// dependency (`DormantDependency.toString`).
    // Java: com/google/devtools/build/lib/util/Either.java:98 Either.LeftEither.toString
    // Java: com/google/devtools/build/lib/util/Either.java:134 Either.RightEither.toString
    // Java: com/google/devtools/build/lib/analysis/configuredtargets/AbstractConfiguredTarget.java:111 AbstractConfiguredTarget.toString
    // Java: com/google/devtools/build/lib/analysis/DormantDependency.java:62 DormantDependency.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MaterializedDep::ConfiguredTarget {
                label,
                configuration_checksum,
            } => write!(
                f,
                "left injection of ConfiguredTarget({label}, {})",
                configuration_checksum.as_deref().unwrap_or("null")
            ),
            MaterializedDep::Dormant(d) => {
                write!(
                    f,
                    "right injection of <dormant dependency {}>",
                    d.get_label()
                )
            }
        }
    }
}

/// An element of `MaterializedDepsInfo.deps` as Starlark sees it: the Java `Either` object
/// itself (`Starlark.fromJava` copies the list without converting its elements). It is not a
/// Starlark value in Java; what Starlark can do with it is print it (`Printer.repr` of a
/// non-Starlark value is its `toString()`), compare it (`Object.equals`) and name its type
/// (`Starlark.type`: the class's simple name, `LeftEither` or `RightEither`).
macro_rules! either_value {
    ($name:ident, $type_name:literal) => {
        #[derive(Clone, Debug, ProvidesStaticType, NoSerialize, Allocative)]
        pub struct $name {
            #[allocative(skip)]
            dep: MaterializedDep,
        }

        starlark_simple_value!($name);

        impl fmt::Display for $name {
            // Java: net/starlark/java/eval/Printer.java:216 Printer.repr
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.dep, f)
            }
        }

        // Java: net/starlark/java/eval/Starlark.java:415 Starlark.classType (getSimpleName)
        #[starlark_value(type = $type_name)]
        impl<'v> StarlarkValue<'v> for $name {
            // Either.equals: the same side and an equal value.
            fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
                Ok(other
                    .downcast_ref::<$name>()
                    .is_some_and(|o| o.dep == self.dep))
            }

            // Either.hashCode (Objects.hashCode of the value), reached when the info is hashed
            // (NativeInfo.hashCode over its legacy fields).
            fn write_hash(
                &self,
                hasher: &mut starlark_map::StarlarkHasher,
            ) -> starlark::Result<()> {
                use std::hash::Hash;
                self.dep.label().hash(hasher);
                Ok(())
            }
        }
    };
}

// Java: com/google/devtools/build/lib/util/Either.java:67 Either.LeftEither
either_value!(LeftEither, "LeftEither");
// Java: com/google/devtools/build/lib/util/Either.java:103 Either.RightEither
either_value!(RightEither, "RightEither");

/// `Either.ofLeft` / `Either.ofRight` as the Starlark value of one dependency.
fn alloc_either<'v>(dep: &MaterializedDep, heap: Heap<'v>) -> Value<'v> {
    match dep {
        MaterializedDep::ConfiguredTarget { .. } => heap.alloc(LeftEither { dep: dep.clone() }),
        MaterializedDep::Dormant(_) => heap.alloc(RightEither { dep: dep.clone() }),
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
            "deps" => Some(heap.alloc(starlark::values::list::AllocList(
                self.deps.iter().map(|dep| alloc_either(dep, heap)),
            ))),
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
                configuration_checksum: configured_target.get_configuration_checksum(),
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
