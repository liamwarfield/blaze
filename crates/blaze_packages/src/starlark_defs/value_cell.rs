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

use std::cell::Cell;
use std::cell::RefCell;
use std::fmt;
use std::sync::OnceLock;

use allocative::Allocative;
use starlark::any::ProvidesStaticType;
use starlark::environment::Module;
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
        // The module's heap (marked by BZL_LOAD, or by exec_build_module for a BUILD file, which
        // then keeps it: heap_stamp::current_for_handle) keeps the cell, and the heaps of the
        // modules it loaded, which hold an already frozen value.
        let stamp = ThreadContext::get(eval)
            .map(blaze_starlark::heap_stamp::current_for_handle)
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

// -------------------------------------------------------------------------------------------
// The values of the running thread behind cells not filled yet

/// One scope of [`with_live_values`]: the running thread's module and the cells not filled yet
/// with their values, whose lifetime is erased while they are on the stack of scopes.
// PORT: no Java counterpart (Java's model objects hold the live values).
struct LiveScope {
    /// Unique among this thread's scopes: the guard that ends a scope checks that it is the
    /// innermost one.
    generation: u64,
    module: *const Module<'static>,
    entries: Vec<(FrozenValue, Value<'static>)>,
}

thread_local! {
    /// The scopes of [`with_live_values`] now open on this thread, innermost last.
    static LIVE_SCOPES: RefCell<Vec<LiveScope>> = const { RefCell::new(Vec::new()) };
    static NEXT_LIVE_GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// Ends its scope when [`with_live_values`]'s function returns or unwinds.
struct LiveScopeGuard {
    generation: u64,
}

impl Drop for LiveScopeGuard {
    fn drop(&mut self) {
        let popped = LIVE_SCOPES.with(|s| s.borrow_mut().pop().map(|scope| scope.generation));
        if popped != Some(self.generation) && !std::thread::panicking() {
            panic!(
                "internal error: the scope of live values {} ended while {popped:?} was the \
                 innermost",
                self.generation
            );
        }
    }
}

/// Runs `f` with the values behind the cells of `values` that are not filled yet reachable
/// through [`with_live_value`]. `module` is the running thread's module, whose heap holds the
/// values. Java's model objects hold the live function, which a callback calls while the thread
/// that made it still runs: a computed default of a rule class that `testing.analysis_test` made
/// in a BUILD thread is called when the rule is created
/// (`StarlarkComputedDefaultTemplate.invokeCallback`), before the cell holding it is filled.
///
/// The scopes form a stack: the innermost scope holding a cell answers. A scope ends when `f`
/// returns or unwinds, and a value is read only while its scope is open.
// PORT: no Java counterpart (Java's model objects hold the live values; Blaze's hold cells filled
// when the module is frozen, decision D7).
pub fn with_live_values<'v, R>(
    module: &Module<'v>,
    values: impl IntoIterator<Item = (StarlarkCallable, Value<'v>)>,
    f: impl FnOnce() -> R,
) -> R {
    let entries: Vec<(FrozenValue, Value<'static>)> = values
        .into_iter()
        .filter_map(|(handle, value)| {
            let cell = handle.raw_value();
            cell.downcast_ref::<StarlarkValueCell>()
                .is_some_and(|c| c.get().is_none())
                // SAFETY: the erased value is read back only by `with_live_value` while this
                // scope is open (the guard below closes it on return and unwind), and is handed
                // out only to a function generic over the lifetime (see `with_live_value`).
                .then(|| {
                    (cell, unsafe {
                        std::mem::transmute::<Value<'v>, Value<'static>>(value)
                    })
                })
        })
        .collect();
    if entries.is_empty() {
        return f();
    }
    let generation = NEXT_LIVE_GENERATION.with(|g| {
        let n = g.get();
        g.set(n + 1);
        n
    });
    LIVE_SCOPES.with(|s| {
        s.borrow_mut().push(LiveScope {
            generation,
            module: module as *const Module<'v> as *const Module<'static>,
            entries,
        })
    });
    let _guard = LiveScopeGuard { generation };
    f()
}

/// Calls `f` with the running thread's module and the value behind `handle`, a cell not filled
/// yet, from the innermost open scope of [`with_live_values`] that holds it. `None` if no open
/// scope holds it.
// PORT: no Java counterpart (Java's model objects hold the live values).
pub fn with_live_value<R>(
    handle: StarlarkCallable,
    f: impl for<'v> FnOnce(&Module<'v>, Value<'v>) -> R,
) -> Option<R> {
    let cell = handle.raw_value().to_value();
    let (module, value) = LIVE_SCOPES.with(|s| {
        s.borrow().iter().rev().find_map(|scope| {
            scope
                .entries
                .iter()
                .find(|(c, _)| c.to_value().ptr_eq(cell))
                .map(|(_, v)| (scope.module, *v))
        })
    })?;
    // SAFETY: the scope that holds `value` is open (scopes are removed by their guard when
    // `with_live_values`'s function returns or unwinds, and this frame runs inside it), so
    // `module`, borrowed by that frame, is alive. The values are on that module's heap, which no
    // collection moves while a native call runs (blaze_starlark::eval::call_live cites the
    // vendored interpreter's lines). `f` is generic over the lifetime, so neither the module nor
    // a value escapes it (`R` cannot name the lifetime).
    let module: &Module<'static> = unsafe { &*module };
    Some(f(module, value))
}

/// Not Java tests: the scopes of live values (root's conditions of 2026-12-13 on the
/// computed-default S1): the innermost scope holding a cell answers, a scope ends on return and
/// on unwind, a cell outside every scope is not found, and a handle that is not a cell not
/// filled yet opens no scope.
#[cfg(test)]
mod live_value_tests {
    use std::panic::AssertUnwindSafe;

    use starlark::values::FrozenHeap;

    use super::*;

    fn cell(heap: &FrozenHeap) -> StarlarkCallable {
        StarlarkCallable::new(heap.alloc(StarlarkValueCell {
            inner: OnceLock::new(),
        }))
    }

    fn read(handle: StarlarkCallable) -> Option<String> {
        with_live_value(handle, |_, v| v.unpack_str().expect("a string").to_owned())
    }

    fn open_scopes() -> usize {
        LIVE_SCOPES.with(|s| s.borrow().len())
    }

    #[test]
    fn the_innermost_scope_holding_a_cell_answers_and_scopes_end_on_return() {
        let frozen = FrozenHeap::new();
        let (a, b) = (cell(&frozen), cell(&frozen));
        Module::with_temp_heap(|module| {
            let outer_a = module.heap().alloc("outer a");
            let inner_a = module.heap().alloc("inner a");
            let inner_b = module.heap().alloc("inner b");
            assert_eq!(read(a), None);
            with_live_values(&module, [(a, outer_a)], || {
                assert_eq!(read(a).as_deref(), Some("outer a"));
                assert_eq!(read(b), None);
                with_live_values(&module, [(a, inner_a), (b, inner_b)], || {
                    assert_eq!(open_scopes(), 2);
                    assert_eq!(read(a).as_deref(), Some("inner a"));
                    assert_eq!(read(b).as_deref(), Some("inner b"));
                });
                assert_eq!(read(a).as_deref(), Some("outer a"));
                assert_eq!(read(b), None);
            });
            assert_eq!(read(a), None);
            assert_eq!(open_scopes(), 0);
        });
    }

    #[test]
    fn a_scope_ends_when_its_function_unwinds() {
        let frozen = FrozenHeap::new();
        let a = cell(&frozen);
        Module::with_temp_heap(|module| {
            let v = module.heap().alloc("a");
            let unwound = std::panic::catch_unwind(AssertUnwindSafe(|| {
                with_live_values(&module, [(a, v)], || {
                    assert_eq!(read(a).as_deref(), Some("a"));
                    panic!("unwind through the scope")
                })
            }));
            assert!(unwound.is_err());
            assert_eq!(read(a), None);
            assert_eq!(open_scopes(), 0);
        });
    }

    #[test]
    fn a_handle_that_is_not_an_unfilled_cell_opens_no_scope() {
        let frozen = FrozenHeap::new();
        let plain = StarlarkCallable::new(frozen.alloc("frozen"));
        let filled = cell(&frozen);
        if let Some(c) = filled.raw_value().downcast_ref::<StarlarkValueCell>() {
            c.fill(frozen.alloc("filled"));
        }
        Module::with_temp_heap(|module| {
            let v = module.heap().alloc("x");
            with_live_values(&module, [(plain, v), (filled, v)], || {
                assert_eq!(open_scopes(), 0);
                assert_eq!(read(plain), None);
                assert_eq!(read(filled), None);
            });
        });
    }
}

/// Not Java tests: a BUILD module's heap and the handles its thread makes (decision D7; root's
/// conditions of 2026-12-23 on the BUILD-heap counterpart of BZL_LOAD's heap stamp).
#[cfg(test)]
mod build_heap_tests {
    use std::sync::Arc;

    use blaze_starlark::FileKind;
    use blaze_starlark::Phase;
    use blaze_starlark::StarlarkSemantics;
    use blaze_starlark::ThreadContext;
    use blaze_starlark::env::NativeRegistry;
    use blaze_starlark::eval;
    use blaze_starlark::heap_stamp;
    use blaze_starlark::loader::LoadMap;
    use blaze_starlark::thread::CollectingEvents;
    use starlark::environment::GlobalsBuilder;
    use starlark::starlark_module;
    use starlark::values::FrozenHeapRef;
    use starlark::values::none::NoneType;

    use super::*;

    thread_local! {
        static HANDLES: RefCell<Vec<StarlarkCallable>> = const { RefCell::new(Vec::new()) };
    }

    #[starlark_module]
    fn keep_function(builder: &mut GlobalsBuilder) {
        /// Makes a handle for `value` as a rule class does (`PendingValue::new`) and keeps it.
        fn keep<'v>(
            value: Value<'v>,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> starlark::Result<NoneType> {
            let handle = PendingValue::new(value, eval).handle;
            HANDLES.with(|h| h.borrow_mut().push(handle));
            Ok(NoneType)
        }
    }

    fn thread_context(phase: Phase) -> ThreadContext {
        ThreadContext::new(
            phase,
            Arc::new(StarlarkSemantics::default()),
            Arc::new(CollectingEvents::default()),
        )
    }

    /// Runs `build` as a BUILD file whose environment has `keep` and which may load `:a.bzl`
    /// (`def f(): pass`). Returns the heap exec_build_module kept, the handles `keep` made, and
    /// the loads (they hold a.bzl's heap).
    fn run_build(build: &str) -> (Option<FrozenHeapRef>, Vec<StarlarkCallable>, LoadMap) {
        HANDLES.with(|h| h.borrow_mut().clear());
        let semantics = StarlarkSemantics::default();
        let bzl = eval::compile(FileKind::Bzl, "a.bzl", "def f():\n    pass\n".to_owned())
            .expect("a.bzl compiles");
        let bzl_globals =
            NativeRegistry::with_blaze_starlark_builtins().build(FileKind::Bzl, &semantics);
        let a = eval::exec_module(
            bzl,
            &bzl_globals,
            &LoadMap::new(),
            &thread_context(Phase::BzlLoad),
            &Default::default(),
        )
        .expect("a.bzl runs");
        let mut loads = LoadMap::new();
        loads.insert(":a.bzl", a);
        let mut registry = NativeRegistry::with_blaze_starlark_builtins();
        registry.register(&[FileKind::Build], keep_function);
        let globals = registry.build(FileKind::Build, &semantics);
        let compiled =
            eval::compile(FileKind::Build, "BUILD", build.to_owned()).expect("BUILD compiles");
        let (result, heap) = eval::exec_build_module(
            compiled,
            &globals,
            &loads,
            &thread_context(Phase::Loading),
            &Default::default(),
        );
        result.expect("BUILD runs");
        let handles = HANDLES.with(|h| h.borrow_mut().drain(..).collect());
        (heap, handles, loads)
    }

    /// A BUILD module whose thread handed out a cell (for a list it made: BUILD files may not
    /// define functions) is kept, and its heap is registered under the stamp the handle carries
    /// (debug builds: a real stamp; release builds: both unknown).
    #[test]
    fn blaze_only_a_kept_build_module_carries_the_stamp_of_its_handles() {
        eval::run_on_evaluation_thread(|| {
            let (heap, handles, _loads) = run_build("keep([1])\n");
            let heap = heap.expect("the module whose thread handed out a cell is kept");
            assert_eq!(handles.len(), 1);
            let stamp = handles[0].heap_stamp();
            #[cfg(debug_assertions)]
            assert_ne!(stamp, heap_stamp::HeapStamp::UNKNOWN);
            assert_eq!(heap_stamp::of_owner(&heap), stamp);
            stamp.check("the handle of a kept BUILD module");
            assert!(stamp.is_alive());
        });
    }

    /// A value frozen on a loaded module's heap, given a handle from the BUILD thread: the BUILD
    /// module is kept in every build, and the handle's check passes while the returned heap is
    /// held (debug builds: the handle carries the BUILD module's stamp, which dies with that heap).
    #[test]
    fn blaze_only_a_handle_to_a_loaded_frozen_value_keeps_the_build_heap() {
        eval::run_on_evaluation_thread(|| {
            let (heap, handles, loads) = run_build("load(':a.bzl', 'f')\nkeep(f)\n");
            let heap = heap.expect("a BUILD module whose thread took a handle is kept");
            assert_eq!(handles.len(), 1);
            let stamp = handles[0].heap_stamp();
            #[cfg(debug_assertions)]
            assert_ne!(stamp, heap_stamp::HeapStamp::UNKNOWN);
            assert_eq!(heap_stamp::of_owner(&heap), stamp);
            stamp.check("a handle to a loaded function");
            assert!(stamp.is_alive());
            assert_eq!(handles[0].get_name(), "f");
            drop(heap);
            #[cfg(debug_assertions)]
            assert!(!stamp.is_alive());
            drop(loads);
        });
    }
}
