//! The handle by which immutable model types hold Starlark objects (rule implementation
//! functions, computed-default callbacks, initializers, transitions, aspects, macro
//! implementations): crates/blaze_packages/DESIGN.md "Rule classes from rule()".

use std::fmt;

use starlark::docs::DocItem;
use starlark::docs::DocMember;
use starlark::values::FrozenHeapRef;
use starlark::values::FrozenValue;
use starlark::values::OwnedFrozenValue;
use starlark::values::ValueLike;

use crate::starlark_defs::value_cell::StarlarkValueCell;

/// A frozen Starlark value (usually a function) held by a [`crate::rule_class::RuleClass`],
/// [`crate::attribute::Attribute`] or macro class. Java stores the `StarlarkCallable` /
/// `StarlarkFunction` object itself.
///
/// Values are only ever handed out from frozen .bzl modules, and the bare [`FrozenValue`] does
/// not own the module's heap. What keeps that heap alive (decision D7, stages 3-4):
/// - a module of `@_builtins`: BZL_LOAD's `KeepAlive` slot of the build arena
///   (`blaze_sky_loading::bzl_load`), released only when no evaluator exists (every
///   `SkyframeExecutor` and every `BzlLoadFunction` holds a lease) and only by the server, after
///   a command has ended;
/// - any other module: the holder of the handle's rule class, attribute, macro class or
///   transition. A target holds its `Arc<PackageDeclarations>`, whose `module_heaps` are the
///   heaps of the modules the package loaded (each referencing the heaps of its own loads); an
///   analysis or aspect evaluation adds those heaps to its module's frozen heap, so providers
///   and actions made from it keep them; a repository rule's `RepoDefinition::owned_heaps`; a
///   top-level `--aspects` aspect, `KeptBzlHeaps` of the build arena; a handle made during an
///   evaluation, the `BzlLoadValue` or package that evaluation holds;
/// - a memo that copies a handle out of those holders (`StarlarkTransitionCache`; a
///   transition object's conversion is kept in the object itself and dies with its heap) is per
///   command (`ArenaSlot::PER_COMMAND`): emptied after each command, while the command's
///   holders are still alive. A memo kept across commands would outlive a module reloaded in a
///   later command (the crash of checkpoints 49-50, 2026-12-03). // PORT: keep-alive
///
/// The handle records the arena generation it was made in and checks it at every read, so a
/// handle that outlived its arena (a holder that broke the rules of `blaze_util::build_arena`)
/// is a crash with a message, not a read of freed memory. In a debug build the handle also
/// records the liveness stamp of the heap of the module that made it, when known
/// (`blaze_starlark::heap_stamp`): a handle used after that module's heap was freed (a holder
/// that broke the ownership rules above within the arena's life) panics with a message.
#[derive(Clone, Copy)]
pub struct StarlarkCallable(
    FrozenValue,
    blaze_util::build_arena::ArenaStamp,
    blaze_starlark::heap_stamp::HeapStamp,
);

/// Equality of the values (the stamps of two live handles are equal). Starlark equality reads
/// both values, so both handles are checked first.
impl PartialEq for StarlarkCallable {
    fn eq(&self, other: &Self) -> bool {
        self.raw_value() == other.raw_value()
    }
}

impl Eq for StarlarkCallable {}

impl StarlarkCallable {
    /// Wraps a value of a frozen module whose heap is kept alive (see the type docs). The
    /// heap is not known: only the arena stamp is checked.
    // PORT: keep-alive
    pub fn new(value: FrozenValue) -> Self {
        Self::with_heap_stamp(value, blaze_starlark::heap_stamp::HeapStamp::UNKNOWN)
    }

    /// [`StarlarkCallable::new`] for a value kept alive by the heap that `stamp` names (the
    /// module that made the handle, or the owner of the value it was taken from).
    // PORT: keep-alive
    pub fn with_heap_stamp(
        value: FrozenValue,
        stamp: blaze_starlark::heap_stamp::HeapStamp,
    ) -> Self {
        StarlarkCallable(value, blaze_util::build_arena::ArenaStamp::current(), stamp)
    }

    /// [`StarlarkCallable::new`] for a value of an owned frozen value (the stamp of its owner,
    /// if the owner is a module heap BZL_LOAD marked).
    // PORT: keep-alive
    pub fn of_owned(value: FrozenValue, owned: &OwnedFrozenValue) -> Self {
        Self::with_heap_stamp(value, blaze_starlark::heap_stamp::of_owner(owned.owner()))
    }

    /// The liveness stamp of the heap that keeps the value alive (debug builds).
    pub fn heap_stamp(&self) -> blaze_starlark::heap_stamp::HeapStamp {
        self.2
    }

    /// The frozen value, resolved through a filled `starlark_defs::value_cell` cell (the
    /// cell itself while its module is not yet frozen).
    // PORT: rule()/attr() hand out handles to cells filled when the defining module freezes.
    pub fn value(&self) -> FrozenValue {
        let raw = self.raw_value();
        match raw.to_value().downcast_ref::<StarlarkValueCell>() {
            Some(cell) => cell.get().unwrap_or(raw),
            None => raw,
        }
    }

    /// The handle's own value (a cell for values of a module not frozen when the handle was
    /// made).
    pub fn raw_value(&self) -> FrozenValue {
        self.1.check("StarlarkCallable");
        self.2.check("StarlarkCallable");
        self.0
    }

    /// The value as an [`OwnedFrozenValue`] for `blaze_starlark::eval::call_frozen`.
    pub fn to_owned_frozen_value(&self) -> OwnedFrozenValue {
        // SAFETY: the value lives on a frozen heap kept alive by the holder of this handle (the
        // builtins keep-alive of BZL_LOAD, a package's `module_heaps`, a repository definition's
        // `owned_heaps`, `KeptBzlHeaps`: see the type docs; PORT: keep-alive), and the result is
        // used no longer than that holder (a call during the evaluation that holds it, a
        // per-command memo, or the converted form a transition object keeps, which dies with the
        // object), so an empty owner reference is sufficient.
        unsafe { OwnedFrozenValue::new(FrozenHeapRef::default(), self.value()) }
    }

    /// Java `StarlarkCallable.getName()`: "the form this callable value should take in a stack
    /// trace" (a `def` function's name; a builtin's method name, BuiltinFunction.getName; the
    /// other callables' own getName), which is the interpreter's call-stack name of the value
    /// (Blaze's callables implement it as Java's getName).
    // Java: net/starlark/java/eval/StarlarkCallable.java:201 StarlarkCallable.getName
    // Java: net/starlark/java/eval/BuiltinFunction.java:187 BuiltinFunction.getName
    pub fn get_name(&self) -> String {
        let value = self.value().to_value();
        match value.function_name() {
            Some(name) => name.to_owned(),
            None => value.callable_name(),
        }
    }

    /// Java `StarlarkFunction.getParameterNames()`: all parameter names in run-time order
    /// (non-keyword-only, keyword-only, `*args`, `**kwargs`).
    // Java: net/starlark/java/eval/StarlarkFunction.java StarlarkFunction.getParameterNames
    pub fn get_parameter_names(&self) -> Vec<String> {
        parameter_names_of(self.value().to_value())
    }
}

/// [`StarlarkCallable::get_parameter_names`] of a function value, also one of a module not
/// frozen yet (a computed default called while the BUILD thread that made it runs).
// Java: net/starlark/java/eval/StarlarkFunction.java StarlarkFunction.getParameterNames
pub fn parameter_names_of(value: starlark::values::Value<'_>) -> Vec<String> {
    match value.documentation() {
        DocItem::Member(DocMember::Function(f)) => {
            let p = &f.params;
            p.pos_only
                .iter()
                .chain(p.pos_or_named.iter())
                .chain(p.named_only.iter())
                .chain(p.args.iter())
                .chain(p.kwargs.iter())
                .map(|d| d.name.clone())
                .collect()
        }
        _ => unreachable!(
            "StarlarkFunction.getParameterNames of a non-function: its callers hold a \
                 StarlarkFunction (StarlarkCallbackHelper.java:58), made only after `instanceof \
                 StarlarkFunction` (StarlarkAttrModule.java:358, StarlarkRuleClassFunctions.java:1030)"
        ),
    }
}

impl fmt::Debug for StarlarkCallable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StarlarkCallable({})", self.raw_value())
    }
}

/// Not a Java test: the debug-build heap check (`blaze_starlark::heap_stamp`) of a handle whose
/// module heap was freed while the handle was still held (the use-after-free of checkpoints
/// 49-50, 2026-12-03, as a message instead of a read of freed memory).
#[cfg(test)]
mod tests {
    use starlark::values::FrozenHeap;

    use super::*;

    #[test]
    fn a_handle_checks_that_its_module_heap_is_alive() {
        let heap = FrozenHeap::new();
        let stamp = blaze_starlark::heap_stamp::mark(&heap);
        let value = heap.alloc("implementation");
        let owner = heap.into_ref();
        blaze_starlark::heap_stamp::register_owner(&owner, stamp);
        // SAFETY: `value` lives on `owner`'s heap.
        let owned = unsafe { OwnedFrozenValue::new(owner.clone(), value) };
        let handle = StarlarkCallable::of_owned(value, &owned);
        assert_eq!(handle.heap_stamp(), stamp);
        assert_eq!(handle.raw_value(), value);
        drop(owned);
        drop(owner);
        if cfg!(debug_assertions) {
            let read = std::panic::catch_unwind(|| handle.raw_value());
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
}

#[cfg(test)]
mod get_name_tests {
    use super::*;

    /// Java `BuiltinFunction.getName()` is the method name (BuiltinFunction.java:187).
    #[test]
    fn get_name_of_a_builtin_is_its_method_name() {
        let env =
            crate::builtins::env::env_from_globals(&starlark::environment::Globals::standard());
        let len = env.get("len").expect("len");
        let value = len.value.value().unpack_frozen().expect("frozen");
        assert_eq!(
            StarlarkCallable::of_owned(value, &len.value).get_name(),
            "len"
        );
    }
}
