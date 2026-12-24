//! Java's `toString()` of the objects behind Starlark values that a printer needs for arbitrary
//! values (the allowed values of an attribute, `AllowedValueSet.getErrorReason`): a value gives
//! its text through `StarlarkValue::provide` as a [`JavaToString`] (or, when the text needs a
//! part not yet ported, as a [`JavaToStringLazy`]), and the printer asks for it with
//! [`java_to_string`]. A type whose Java class does not override `toString` builds the text with
//! `blaze_util::java_class::object_to_string` and `identity_hash_code`. Java's `hashCode()` of the
//! object behind a value, where a crate above this one ports its formula (a provider's), comes the
//! same way: the value provides a [`JavaHashCode`] and the reader asks with [`java_hash_code`].
//!
//! Each value type names its own Java class (root's ruling, 2026-12-13: the printer lives in the
//! crate that owns the type).

use starlark::any::ProvidesStaticType;
use starlark::values::Value;

/// Java's `toString()` of the object behind a Starlark value, provided by the value
/// (`demand.provide_value(JavaToString(...))` in its `StarlarkValue::provide`).
#[derive(Clone, Debug, ProvidesStaticType)]
pub struct JavaToString(pub String);

/// [`JavaToString`] made only when a printer asks for the text. `provide` runs for every value
/// request, so a type whose `toString` needs a part not yet ported (an unported `hashCode`)
/// cannot call `unported!` there without breaking paths that print nothing; it provides this
/// closure instead, and the `unported!` inside it fires only at print time (the configuration
/// thread's wish, root 2026-12-13 11:07).
#[derive(ProvidesStaticType)]
pub struct JavaToStringLazy<'v>(pub Box<dyn Fn() -> String + 'v>);

/// Java's `toString()` of the object behind `v`, if its type provides one ([`JavaToString`]
/// first, then [`JavaToStringLazy`]).
// PORT: no Java counterpart (Java calls the object's toString).
pub fn java_to_string<'v>(v: Value<'v>) -> Option<String> {
    if let Some(s) = v.request_value::<JavaToString>() {
        return Some(s.0);
    }
    v.request_value::<JavaToStringLazy<'v>>()
        .map(|lazy| (lazy.0)())
}

/// Java's `hashCode()` of the object behind a Starlark value, provided by the value
/// (`demand.provide_value(JavaHashCode(...))` in its `StarlarkValue::provide`) when the hash is a
/// formula a crate above this one ports (a provider's), so that the transition printer in
/// blaze_config can mix it in.
#[derive(Clone, Copy, Debug, ProvidesStaticType)]
pub struct JavaHashCode(pub i32);

/// Java's `hashCode()` of the object behind `v`, if its type provides one ([`JavaHashCode`]).
// PORT: no Java counterpart (Java calls the object's hashCode).
pub fn java_hash_code(v: Value<'_>) -> Option<i32> {
    v.request_value::<JavaHashCode>().map(|h| h.0)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fmt;

    use allocative::Allocative;
    use starlark::starlark_simple_value;
    use starlark::values::Demand;
    use starlark::values::Heap;
    use starlark::values::NoSerialize;
    use starlark::values::StarlarkValue;
    use starlark::values::starlark_value;

    use super::*;

    thread_local! {
        static CALLS: Cell<usize> = const { Cell::new(0) };
    }

    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    struct LazyProbe;

    starlark_simple_value!(LazyProbe);

    impl fmt::Display for LazyProbe {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("<lazy probe>")
        }
    }

    #[starlark_value(type = "lazy_probe")]
    impl<'v> StarlarkValue<'v> for LazyProbe {
        fn provide(&'v self, demand: &mut Demand<'_, 'v>) {
            demand.provide_value(JavaToStringLazy(Box::new(move || {
                CALLS.with(|c| c.set(c.get() + 1));
                format!("LazyProbe@{}", self as *const LazyProbe as usize != 0)
            })));
        }
    }

    // PORT: no Java counterpart (the lazy form is evaluated only when the text is asked for).
    #[test]
    fn lazy_java_to_string_runs_only_when_printed() {
        Heap::temp(|heap| {
            let v = heap.alloc(LazyProbe);
            CALLS.with(|c| c.set(0));
            // Another request (not for the text) does not run the closure.
            assert!(v.request_value::<JavaToString>().is_none());
            assert_eq!(CALLS.with(|c| c.get()), 0);
            assert_eq!(java_to_string(v).as_deref(), Some("LazyProbe@true"));
            assert_eq!(CALLS.with(|c| c.get()), 1);
        });
    }
}
