//! Handles for Starlark values that model objects (rule classes, attributes, aspects lists,
//! transition factories) must hold before the defining .bzl module is frozen.
//!
//! PORT: Java model objects hold the live `StarlarkFunction`/`StarlarkAspect`/... object. In
//! Blaze they hold a [`StarlarkCallable`] (a `FrozenValue`, DESIGN.md "Rule classes from
//! rule()"). A `RuleClass` is built at export time (Java builds it in `export`), while its
//! implementation function and the rest are still unfrozen values of the module being
//! evaluated. So the builtins allocate a [`StarlarkValueCell`] on the module's frozen heap
//! (`Evaluator::frozen_heap`, which becomes part of the frozen module; who keeps that module's
//! heap alive is listed at `StarlarkCallable`: a package's `module_heaps`, the `BzlLoadValue`,
//! the builtins keep-alive — PORT: keep-alive), hand out a `StarlarkCallable` pointing at the
//! cell, and fill the
//! cell with the frozen value when the Starlark object holding the original value is frozen
//! ([`PendingValue`]). Values that are already frozen (loaded from another .bzl) are used
//! directly.
//!
//! Model code must call [`resolve`] (or `StarlarkCallable::value`, once A1 makes it unwrap
//! cells) before downcasting. Calling the cell forwards to the value, so `call_frozen` on an
//! unresolved handle also works.

use std::fmt;
use std::sync::OnceLock;

use allocative::Allocative;
use starlark::any::ProvidesStaticType;
use starlark::eval::Arguments;
use starlark::eval::Evaluator;
use starlark::starlark_simple_value;
use starlark::values::FreezeResult;
use starlark::values::Freezer;
use starlark::values::FrozenValue;
use starlark::values::NoSerialize;
use starlark::values::StarlarkValue;
use starlark::values::Trace;
use starlark::values::Value;
use starlark::values::ValueLike;
use starlark::values::starlark_value;

use blaze_starlark::ThreadContext;

use crate::rule_class::StarlarkCallable;

/// A frozen slot that receives a value's frozen form when the defining module freezes.
#[derive(ProvidesStaticType, NoSerialize, Allocative)]
pub struct StarlarkValueCell {
    #[allocative(skip)]
    inner: OnceLock<FrozenValue>,
}

starlark_simple_value!(StarlarkValueCell);

impl fmt::Debug for StarlarkValueCell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.inner.get() {
            Some(v) => write!(f, "StarlarkValueCell({v})"),
            None => write!(f, "StarlarkValueCell(<unfrozen>)"),
        }
    }
}

impl fmt::Display for StarlarkValueCell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.inner.get() {
            Some(v) => write!(f, "{v}"),
            None => write!(f, "<unfrozen value>"),
        }
    }
}

impl StarlarkValueCell {
    /// The frozen value, once the module holding the original was frozen.
    pub fn get(&self) -> Option<FrozenValue> {
        self.inner.get().copied()
    }

    fn fill(&self, v: FrozenValue) {
        // Idempotent: freezing memoizes, so every holder fills the same value.
        let _ = self.inner.set(v);
    }
}

#[starlark_value(type = "StarlarkValueCell")]
impl<'v> StarlarkValue<'v> for StarlarkValueCell {
    fn invoke(
        &self,
        _me: Value<'v>,
        args: &Arguments<'v, '_>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        match self.get() {
            Some(v) => v.to_value().invoke(args, eval),
            None => Err(super::util::errorf(
                "internal error: Starlark value used before its module was frozen",
            )),
        }
    }
}

/// The value behind a handle: a filled cell's value, the handle's value otherwise. `None` for a
/// cell whose module has not been frozen yet.
pub fn resolve(c: StarlarkCallable) -> Option<FrozenValue> {
    let v = c.value();
    match v.downcast_ref::<StarlarkValueCell>() {
        Some(cell) => cell.get(),
        None => Some(v),
    }
}

/// True if both handles denote the same Starlark object (Java reference equality of the held
/// objects): the same cell, or the same frozen value.
pub fn same_object(a: StarlarkCallable, b: StarlarkCallable) -> bool {
    if a == b {
        return true;
    }
    match (resolve(a), resolve(b)) {
        (Some(x), Some(y)) => x.to_value().ptr_eq(y.to_value()),
        _ => false,
    }
}

/// A value captured into a model object, with the handle the model object holds.
#[derive(Debug, Clone, Copy, Trace, Allocative)]
pub struct PendingValue<'v> {
    pub value: Value<'v>,
    #[trace(unsafe_ignore)]
    #[allocative(skip)]
    pub handle: StarlarkCallable,
}

impl<'v> PendingValue<'v> {
    /// The handle for `value`: the value itself if already frozen, else a new cell on the
    /// module's frozen heap. A cell is also recorded with the module
    /// (`blaze_starlark::eval::register_pending_freeze`): a module that is not a .bzl file's
    /// (a BUILD file's, where `testing.analysis_test` builds a rule class) fills it when it is
    /// frozen, and a module that is discarded reports it.
    pub fn new(value: Value<'v>, eval: &Evaluator<'v, '_, '_>) -> PendingValue<'v> {
        // The module's heap (marked by BZL_LOAD) keeps the cell, and the heaps of the modules it
        // loaded, which hold an already frozen value.
        let stamp = ThreadContext::get(eval)
            .map(blaze_starlark::heap_stamp::current)
            .unwrap_or(blaze_starlark::heap_stamp::HeapStamp::UNKNOWN);
        let handle = match value.unpack_frozen() {
            Some(fv) => StarlarkCallable::with_heap_stamp(fv, stamp),
            None => {
                let cell = eval.frozen_heap().alloc(StarlarkValueCell {
                    inner: OnceLock::new(),
                });
                blaze_starlark::eval::register_pending_freeze(eval, value, cell, fill_cell, || {
                    pending_site(value, eval)
                });
                StarlarkCallable::with_heap_stamp(cell, stamp)
            }
        };
        PendingValue { value, handle }
    }

    /// Freezes the value and fills the cell. Returns the frozen value.
    pub fn freeze(self, freezer: &Freezer) -> FreezeResult<FrozenValue> {
        let fv = self.value.freeze(freezer)?;
        if let Some(cell) = self.handle.value().downcast_ref::<StarlarkValueCell>() {
            cell.fill(fv);
        }
        Ok(fv)
    }
}

/// Fills `cell` (a [`StarlarkValueCell`]) with `value`, its value's frozen form.
// PORT: no Java counterpart (Java's model objects hold the live value).
fn fill_cell(cell: FrozenValue, value: FrozenValue) {
    if let Some(cell) = cell.downcast_ref::<StarlarkValueCell>() {
        cell.fill(value);
    }
}

/// The value a cell stands for and where it was taken, for the panic of a discarded module.
// PORT: no Java counterpart (the message of a Blaze-only assertion).
fn pending_site(value: Value, eval: &Evaluator) -> String {
    format!(
        "the value {} (type '{}') taken at {}",
        value.to_repr(),
        value.get_type(),
        eval.call_stack_top_location()
            .map_or_else(|| "an unknown location".to_owned(), |l| l.to_string())
    )
}

/// Freezes every pending value (filling their cells).
pub fn freeze_all(pending: Vec<PendingValue>, freezer: &Freezer) -> FreezeResult<()> {
    for p in pending {
        p.freeze(freezer)?;
    }
    Ok(())
}
