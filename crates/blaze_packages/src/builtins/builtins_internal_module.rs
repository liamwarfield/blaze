//! The `_builtins` object of `@_builtins` .bzl files.
//!
//! Java: com/google/devtools/build/lib/packages/BuiltinsInternalModule.java.

use std::fmt;

use allocative::Allocative;
use starlark::any::ProvidesStaticType;
use starlark::environment::{Methods, MethodsBuilder, MethodsStatic};
use starlark::eval::Evaluator;
use starlark::starlark_module;
use starlark::starlark_simple_value;
use starlark::values::list::AllocList;
use starlark::values::{FrozenValue, Heap, NoSerialize, StarlarkValue, Value, starlark_value};

use blaze_starlark::ThreadContext;
use blaze_starlark::semantics::SemanticsValue;

/// `getClass().getName()` of Java's `BuildLanguageOptions.Utf8EnforcementMode`.
// Java: com/google/devtools/build/lib/packages/semantics/BuildLanguageOptions.java:813 BuildLanguageOptions.Utf8EnforcementMode
const UTF8_ENFORCEMENT_MODE_CLASS: &str =
    "com.google.devtools.build.lib.packages.semantics.BuildLanguageOptions$Utf8EnforcementMode";

/// A module accessible only to `@_builtins` .bzls, that permits access to the original
/// (uninjected) native builtins, as well as internal-only symbols not accessible to users.
// Java: com/google/devtools/build/lib/packages/BuiltinsInternalModule.java:40 BuiltinsInternalModule
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub struct BuiltinsInternalModule {
    /// `_builtins.native`.
    #[allocative(skip)]
    uninjected_native_object: FrozenValue,
    /// `_builtins.toplevel`.
    #[allocative(skip)]
    uninjected_toplevel_object: FrozenValue,
    /// `_builtins.internal`.
    #[allocative(skip)]
    internal_object: FrozenValue,
}

starlark_simple_value!(BuiltinsInternalModule);

impl BuiltinsInternalModule {
    /// The three objects must live in heaps referenced by the heap this value is allocated in.
    // Java: com/google/devtools/build/lib/packages/BuiltinsInternalModule.java:49 BuiltinsInternalModule.<init>
    pub fn new(
        uninjected_native_object: FrozenValue,
        uninjected_toplevel_object: FrozenValue,
        internal_object: FrozenValue,
    ) -> Self {
        BuiltinsInternalModule {
            uninjected_native_object,
            uninjected_toplevel_object,
            internal_object,
        }
    }
}

// Java: com/google/devtools/build/lib/packages/BuiltinsInternalModule.java:57 BuiltinsInternalModule.repr
impl fmt::Display for BuiltinsInternalModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<_builtins module>")
    }
}

#[starlark_value(type = "_builtins")]
impl<'v> StarlarkValue<'v> for BuiltinsInternalModule {
    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic =
            MethodsStatic::new("_builtins", builtins_internal_module_methods);
        Some(RES.methods())
    }

    fn get_attr(&self, attribute: &str, _heap: Heap<'v>) -> Option<Value<'v>> {
        match attribute {
            // Java: com/google/devtools/build/lib/packages/BuiltinsInternalModule.java:80 BuiltinsInternalModule.getUninjectedNativeObject
            "native" => Some(self.uninjected_native_object.to_value()),
            // Java: com/google/devtools/build/lib/packages/BuiltinsInternalModule.java:97 BuiltinsInternalModule.getUninjectedToplevelObject
            "toplevel" => Some(self.uninjected_toplevel_object.to_value()),
            // Java: com/google/devtools/build/lib/packages/BuiltinsInternalModule.java:109 BuiltinsInternalModule.getInternalObject
            "internal" => Some(self.internal_object.to_value()),
            _ => None,
        }
    }

    fn dir_attr(&self) -> Vec<String> {
        vec![
            "get_flag".to_owned(),
            "internal".to_owned(),
            "native".to_owned(),
            "toplevel".to_owned(),
        ]
    }
}

#[starlark_module]
fn builtins_internal_module_methods(builder: &mut MethodsBuilder) {
    /// Returns the value of a `StarlarkSemantics` flag, or a default value if it could not be
    /// retrieved.
    // Java: com/google/devtools/build/lib/packages/BuiltinsInternalModule.java:137 BuiltinsInternalModule.getFlag
    fn get_flag<'v>(
        this: Value<'v>,
        name: &str,
        default: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> anyhow::Result<Value<'v>> {
        let _ = this;
        // Java: thread.getSemantics().getGeneric(name, defaultValue)
        let value = ThreadContext::get(eval)?.semantics.get_generic(name);
        let heap = eval.heap();
        // Java: Starlark.fromJava(value, thread.mutability())
        // Java: net/starlark/java/eval/Starlark.java:198 Starlark.fromJava
        Ok(match value {
            // The caller's default is a Starlark value: fromJava returns it as is.
            None => default,
            Some(SemanticsValue::Bool(b)) => Value::new_bool(b),
            Some(SemanticsValue::Str(s)) => heap.alloc_str(&s).to_value(),
            Some(SemanticsValue::Int(i)) => heap.alloc(i),
            Some(SemanticsValue::Long(l)) => heap.alloc(l),
            // StarlarkList.copyOf(mutability, list): a mutable list.
            Some(SemanticsValue::StrList(v)) => heap.alloc(AllocList(v.iter().map(|s| s.as_str()))),
            // A Java enum is no Starlark value: InvalidStarlarkValueException.
            Some(SemanticsValue::Utf8Mode(_)) => {
                crate::attribute::default_values::invalid_starlark_value(
                    UTF8_ENFORCEMENT_MODE_CLASS,
                )
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use blaze_starlark::FileKind;
    use blaze_starlark::Phase;
    use blaze_starlark::StarlarkSemantics;
    use blaze_starlark::ThreadContext;
    use blaze_starlark::eval;
    use blaze_starlark::loader::LoadMap;
    use blaze_starlark::thread::CollectingEvents;
    use starlark::values::FrozenValue;

    use super::BuiltinsInternalModule;

    /// The DEBUG events of a .bzl that sees `_builtins`, run with `semantics`.
    fn printed(src: &str, semantics: StarlarkSemantics) -> Vec<String> {
        let src = src.to_owned();
        eval::run_on_evaluation_thread(move || {
            let events = Arc::new(CollectingEvents::default());
            // Bazel's universe, whose print reports a DEBUG event to the thread's handler.
            let globals = blaze_starlark::env::universe_builder(&semantics)
                .with(|b| {
                    b.set(
                        "_builtins",
                        BuiltinsInternalModule::new(
                            FrozenValue::new_none(),
                            FrozenValue::new_none(),
                            FrozenValue::new_none(),
                        ),
                    )
                })
                .build();
            let ctx = ThreadContext::new(Phase::BzlLoad, Arc::new(semantics), events.clone());
            let compiled = eval::compile(FileKind::Bzl, "exports.bzl", src).unwrap();
            eval::exec_module(
                compiled,
                &globals,
                &LoadMap::new(),
                &ctx,
                &Default::default(),
            )
            .unwrap();
            events
                .take()
                .into_iter()
                .filter(|e| e.kind == "DEBUG")
                .map(|e| e.message)
                .collect()
        })
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:617 BuiltinsInjectionTest.builtinsCanSeeFlags_unset
    #[test]
    fn builtins_can_see_flags_unset() {
        assert_eq!(
            printed(
                "print('experimental_builtins_dummy :: %s' % \n\
                       _builtins.get_flag('experimental_builtins_dummy', None))\n",
                StarlarkSemantics::default(),
            ),
            vec!["experimental_builtins_dummy :: None".to_owned()]
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:634 BuiltinsInjectionTest.builtinsCanSeeFlags_set
    #[test]
    fn builtins_can_see_flags_set() {
        let mut semantics = StarlarkSemantics::default();
        semantics
            .set_flag("experimental_builtins_dummy", "true")
            .unwrap();
        assert_eq!(
            printed(
                "print('experimental_builtins_dummy :: %s' % \n\
                       _builtins.get_flag('experimental_builtins_dummy', None))\n",
                semantics,
            ),
            vec!["experimental_builtins_dummy :: True".to_owned()]
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/BuiltinsInjectionTest.java:650 BuiltinsInjectionTest.builtinsCanSeeFlags_doesNotExist
    #[test]
    fn builtins_can_see_flags_does_not_exist() {
        assert_eq!(
            printed(
                "print('experimental_does_not_exist :: %s' % \n\
                       _builtins.get_flag('experimental_does_not_exist', None))\n",
                StarlarkSemantics::default(),
            ),
            vec!["experimental_does_not_exist :: None".to_owned()]
        );
    }
}
