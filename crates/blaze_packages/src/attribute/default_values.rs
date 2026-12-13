//! The default-computing objects of an attribute as Starlark values: Java's
//! `Attribute.ComputedDefault` and `Attribute.LateBoundDefault` implement `StarlarkValue`
//! (Attribute.java:1275, :1616), so `Starlark.fromJava` and `starlarkifyValue` hand them to
//! Starlark as they are. `StarlarkComputedDefaultTemplate` and `MaterializingDefault` do not
//! (`Starlark.fromJava` fails with `InvalidStarlarkValueException`).
//!
//! Java's `type()` of such an object is its class's simple name, or the `@StarlarkBuiltin` name
//! of an annotated interface it implements (`Starlark.classType`); starlark-rust's type name is
//! static per Rust type, so each Java class has its own wrapper here. A wrapper holds the
//! object itself, so equality is identity as in Java (`Object.equals`).

use std::fmt;
use std::sync::Arc;

use allocative::Allocative;
use starlark::any::ProvidesStaticType;
use starlark::starlark_simple_value;
use starlark::values::{Heap, NoSerialize, StarlarkValue, Value, ValueLike, starlark_value};

use crate::attribute::computed_default::{
    ComputedDefault, ComputedDefaultKind, LateBoundDefault, LateBoundDefaultKind,
};

/// The class Java's `StarlarkComputedDefault` objects have (`getClass().getName()`).
// Java: com/google/devtools/build/lib/packages/Attribute.java:1523 Attribute.StarlarkComputedDefault
pub const STARLARK_COMPUTED_DEFAULT_CLASS: &str =
    "com.google.devtools.build.lib.packages.Attribute$StarlarkComputedDefault";

/// The native `ComputedDefault` classes that implement `NativeComputedDefaultApi`
/// (`@StarlarkBuiltin(name = "NativeComputedDefault")`).
// Java: com/google/devtools/build/lib/rules/cpp/CcStarlarkInternal.java:330 CcStarlarkInternal.StlComputedDefault
const NATIVE_COMPUTED_DEFAULT_API_CLASSES: &[&str] =
    &["com.google.devtools.build.lib.rules.cpp.CcStarlarkInternal$StlComputedDefault"];

/// Java `Class.isAnonymousClass` of a binary class name: an anonymous class is `Outer$<n>`.
pub fn is_anonymous_java_class(class_name: &str) -> bool {
    class_name
        .rsplit_once('$')
        .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// `getClass().getName()` of the Java object `computed_default` ports.
pub fn computed_default_class_name(computed_default: &ComputedDefault) -> &'static str {
    match computed_default.kind() {
        ComputedDefaultKind::Starlark(_) => STARLARK_COMPUTED_DEFAULT_CLASS,
        // PORT: every native computed default names its Java class at construction
        // (`ComputedDefault::new_native`).
        ComputedDefaultKind::Native(_) => computed_default
            .java_class_name()
            .expect("a native ComputedDefault names its Java class"),
    }
}

/// Java `computedDefault.repr`: `StarlarkValue.repr`'s `<unknown object CLASS>`.
// Java: net/starlark/java/eval/StarlarkValue.java:50 StarlarkValue.repr
pub fn computed_default_repr(computed_default: &ComputedDefault) -> String {
    format!(
        "<unknown object {}>",
        computed_default_class_name(computed_default)
    )
}

/// Java `lateBoundDefault.repr`: `StarlarkLateBoundDefault`'s own, else `StarlarkValue.repr`'s
/// `<unknown object CLASS>`.
// Java: net/starlark/java/eval/StarlarkValue.java:50 StarlarkValue.repr
pub fn late_bound_default_repr(late_bound: &LateBoundDefault) -> String {
    if late_bound.is_starlark_late_bound_default() {
        // Java: com/google/devtools/build/lib/analysis/starlark/StarlarkLateBoundDefault.java:124 StarlarkLateBoundDefault.repr
        "<late-bound default>".to_owned()
    } else {
        format!(
            "<unknown object {}>",
            late_bound
                .java_class_name()
                .expect("a LateBoundDefault names its Java class")
        )
    }
}

macro_rules! default_object_value {
    ($(#[$meta:meta])* $name:ident, $inner:ty, $type_name:literal, $repr:path) => {
        $(#[$meta])*
        #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
        pub struct $name(#[allocative(skip)] pub Arc<$inner>);

        starlark_simple_value!($name);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&$repr(&self.0))
            }
        }

        #[starlark_value(type = $type_name)]
        impl<'v> StarlarkValue<'v> for $name {
            // Java: StarlarkValue objects without equals of their own compare by identity.
            fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
                Ok(other
                    .downcast_ref::<$name>()
                    .is_some_and(|o| Arc::ptr_eq(&self.0, &o.0)))
            }
        }
    };
}

default_object_value!(
    /// Java `Attribute.StarlarkComputedDefault` (`type()`: its simple name).
    StarlarkComputedDefaultValue,
    ComputedDefault,
    "StarlarkComputedDefault",
    computed_default_repr
);
default_object_value!(
    /// A native `ComputedDefault` implementing `NativeComputedDefaultApi`.
    // Java: com/google/devtools/build/lib/starlarkbuildapi/NativeComputedDefaultApi.java:25 NativeComputedDefaultApi
    NativeComputedDefaultValue,
    ComputedDefault,
    "NativeComputedDefault",
    computed_default_repr
);
default_object_value!(
    /// An anonymous native `ComputedDefault` subclass (`type()`: `Class.getSimpleName`, empty).
    AnonymousComputedDefaultValue,
    ComputedDefault,
    "",
    computed_default_repr
);
default_object_value!(
    /// Java `StarlarkLateBoundDefault` (`configuration_field`), a `LateBoundDefaultApi`.
    // Java: com/google/devtools/build/lib/starlarkbuildapi/LateBoundDefaultApi.java:22 LateBoundDefaultApi
    StarlarkLateBoundDefaultValue,
    LateBoundDefault,
    "LateBoundDefault",
    late_bound_default_repr
);
default_object_value!(
    // Java: com/google/devtools/build/lib/packages/Attribute.java:1720 Attribute.LabelLateBoundDefault
    LabelLateBoundDefaultValue,
    LateBoundDefault,
    "LabelLateBoundDefault",
    late_bound_default_repr
);
default_object_value!(
    // Java: com/google/devtools/build/lib/packages/Attribute.java:1789 Attribute.LabelListLateBoundDefault
    LabelListLateBoundDefaultValue,
    LateBoundDefault,
    "LabelListLateBoundDefault",
    late_bound_default_repr
);
default_object_value!(
    // Java: com/google/devtools/build/lib/packages/Attribute.java:1710 Attribute.AlwaysNullLateBoundDefault
    AlwaysNullLateBoundDefaultValue,
    LateBoundDefault,
    "AlwaysNullLateBoundDefault",
    late_bound_default_repr
);

/// Java `Starlark.fromJava(computedDefault)`: the object itself.
// Java: net/starlark/java/eval/Starlark.java:198 Starlark.fromJava
pub fn computed_default_to_starlark<'v>(
    computed_default: &Arc<ComputedDefault>,
    heap: Heap<'v>,
) -> Value<'v> {
    let c = computed_default.clone();
    match computed_default.kind() {
        ComputedDefaultKind::Starlark(_) => heap.alloc(StarlarkComputedDefaultValue(c)),
        ComputedDefaultKind::Native(_) => {
            let class = computed_default_class_name(computed_default);
            if NATIVE_COMPUTED_DEFAULT_API_CLASSES.contains(&class) {
                heap.alloc(NativeComputedDefaultValue(c))
            } else if is_anonymous_java_class(class) {
                heap.alloc(AnonymousComputedDefaultValue(c))
            } else {
                // Every named ComputedDefault subclass in the main source at the pin is one of
                // the kinds above: CcStarlarkInternal.java:330 StlComputedDefault (a
                // NativeComputedDefaultApi) and Attribute.java:1523 StarlarkComputedDefault
                // (ComputedDefaultKind::Starlark); every other ComputedDefault is an anonymous
                // class (Class.isAnonymousClass).
                unreachable!(
                    "native ComputedDefault class {class}: the named subclasses at the pin are \
                     CcStarlarkInternal.java:330 StlComputedDefault and Attribute.java:1523 \
                     StarlarkComputedDefault; every other one is anonymous"
                )
            }
        }
    }
}

/// Java `Starlark.fromJava(lateBoundDefault)`: the object itself.
// Java: net/starlark/java/eval/Starlark.java:198 Starlark.fromJava
pub fn late_bound_default_to_starlark<'v>(
    late_bound: &Arc<LateBoundDefault>,
    heap: Heap<'v>,
) -> Value<'v> {
    let l = late_bound.clone();
    if late_bound.is_starlark_late_bound_default() {
        return heap.alloc(StarlarkLateBoundDefaultValue(l));
    }
    match late_bound.kind() {
        LateBoundDefaultKind::Label => heap.alloc(LabelLateBoundDefaultValue(l)),
        LateBoundDefaultKind::LabelList => heap.alloc(LabelListLateBoundDefaultValue(l)),
        LateBoundDefaultKind::AlwaysNull => heap.alloc(AlwaysNullLateBoundDefaultValue(l)),
    }
}

/// Java `Starlark.fromJava` of an object that is no Starlark value: `InvalidStarlarkValueException`
/// (an `IllegalArgumentException`), thrown as Blaze's ports throw unchecked Java exceptions.
// Java: net/starlark/java/eval/Starlark.java:220 Starlark.fromJava
// Java: net/starlark/java/eval/Starlark.java:106 Starlark.InvalidStarlarkValueException.<init>
pub fn invalid_starlark_value(java_class: &str) -> ! {
    panic!(
        "net.starlark.java.eval.Starlark$InvalidStarlarkValueException: invalid Starlark value: class {java_class}"
    )
}

/// `getClass().getName()` of Java's `StarlarkComputedDefaultTemplate`.
// Java: com/google/devtools/build/lib/packages/Attribute.java:1370 Attribute.StarlarkComputedDefaultTemplate
pub const STARLARK_COMPUTED_DEFAULT_TEMPLATE_CLASS: &str =
    "com.google.devtools.build.lib.packages.Attribute$StarlarkComputedDefaultTemplate";

/// `getClass().getName()` of Java's `MaterializingDefault`.
// Java: com/google/devtools/build/lib/packages/MaterializingDefault.java:26 MaterializingDefault
pub const MATERIALIZING_DEFAULT_CLASS: &str =
    "com.google.devtools.build.lib.packages.MaterializingDefault";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anonymous_class_names() {
        assert!(is_anonymous_java_class(
            "com.google.devtools.build.lib.analysis.BaseRuleClasses$2"
        ));
        assert!(!is_anonymous_java_class(
            "com.google.devtools.build.lib.rules.cpp.CcStarlarkInternal$StlComputedDefault"
        ));
        assert!(!is_anonymous_java_class("com.example.Plain"));
    }

    #[test]
    fn late_bound_defaults_repr_and_type_as_java() {
        Heap::temp(|heap| {
            let label = Arc::new(LateBoundDefault::label_from_target_configuration(
                "CppConfiguration",
                None,
            ));
            let v = late_bound_default_to_starlark(&label, heap);
            assert_eq!(
                v.to_repr(),
                "<unknown object com.google.devtools.build.lib.packages.Attribute$LabelLateBoundDefault>"
            );
            assert_eq!(v.get_type(), "LabelLateBoundDefault");
            // Identity: the same object is equal to itself, another one is not.
            assert!(
                v.equals(late_bound_default_to_starlark(&label, heap))
                    .unwrap()
            );
            let other = Arc::new(LateBoundDefault::label_from_target_configuration(
                "CppConfiguration",
                None,
            ));
            assert!(
                !v.equals(late_bound_default_to_starlark(&other, heap))
                    .unwrap()
            );

            let starlark = Arc::new(
                LateBoundDefault::label_from_target_configuration("CppConfiguration", None)
                    .with_resolver_name("configuration_field:cpp:cc_toolchain"),
            );
            let v = late_bound_default_to_starlark(&starlark, heap);
            assert_eq!(v.to_repr(), "<late-bound default>");
            assert_eq!(v.get_type(), "LateBoundDefault");
        });
    }

    #[test]
    #[should_panic(
        expected = "InvalidStarlarkValueException: invalid Starlark value: class com.google.devtools.build.lib.packages.MaterializingDefault"
    )]
    fn materializing_default_is_no_starlark_value() {
        invalid_starlark_value(MATERIALIZING_DEFAULT_CLASS)
    }
}
