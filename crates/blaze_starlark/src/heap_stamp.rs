//! Liveness stamps of frozen heaps, for values held without a reference to their heap.
//!
//! PORT: Blaze-only (decision D7). Java's values hold their objects with ordinary references, so
//! nothing can outlive what it points to. Blaze holds some frozen values without their heap (a
//! `StarlarkCallable` in a rule class, attribute, aspect or transition: see
//! crates/blaze_packages `rule_class::starlark_callable`); another holder must keep the heap
//! alive, and a mistake in that ownership is a read of freed memory, found only by a crash
//! (the server-mode crash of checkpoints 49-50, 2026-12-03).
//!
//! In a debug build, every module executed through BZL_LOAD, and every BUILD module
//! (`eval::exec_build_module`, [`begin_module`]), gets a sentinel value on its frozen heap
//! ([`mark`]); the sentinel's `Drop` runs when the heap is freed and clears a flag. A
//! [`HeapStamp`] names that flag: a handle made with a stamp asserts on every use that the heap
//! is still alive ([`HeapStamp::check`]), so a holder that outlived its heap panics with a
//! message at the first use, before it reads freed memory. A stamp of a heap that was never
//! marked is [`HeapStamp::UNKNOWN`] and checks nothing.
//!
//! In a release build a stamp is empty and every function here does nothing.

use starlark::values::FrozenHeap;
use starlark::values::FrozenHeapRef;

use crate::thread::ThreadContext;

/// The liveness flag of one frozen heap (debug builds), or nothing (release builds).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct HeapStamp(#[cfg(debug_assertions)] u32);

impl HeapStamp {
    /// No known heap: [`HeapStamp::check`] passes.
    pub const UNKNOWN: HeapStamp = HeapStamp(
        #[cfg(debug_assertions)]
        0,
    );

    /// Panics (debug builds) if the heap this stamp names was freed. `what` names the holder
    /// for the message.
    #[inline]
    pub fn check(self, what: &str) {
        #[cfg(debug_assertions)]
        imp::check(self.0, what);
        #[cfg(not(debug_assertions))]
        let _ = what;
    }

    /// Whether the heap is alive (always true for [`HeapStamp::UNKNOWN`] and in release builds).
    pub fn is_alive(self) -> bool {
        #[cfg(debug_assertions)]
        {
            imp::is_alive(self.0)
        }
        #[cfg(not(debug_assertions))]
        {
            true
        }
    }
}

/// Puts a sentinel on `heap` (a module's frozen heap, before the module executes) and returns
/// its stamp. Release builds: [`HeapStamp::UNKNOWN`], nothing allocated.
pub fn mark(heap: &FrozenHeap) -> HeapStamp {
    #[cfg(debug_assertions)]
    {
        HeapStamp(imp::mark(heap))
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = heap;
        HeapStamp::UNKNOWN
    }
}

/// Records that `owner` (the frozen heap of a module after freezing) carries `stamp`, for
/// [`of_owner`].
pub fn register_owner(owner: &FrozenHeapRef, stamp: HeapStamp) {
    #[cfg(debug_assertions)]
    imp::register_owner(owner, stamp.0);
    #[cfg(not(debug_assertions))]
    let _ = (owner, stamp);
}

/// The stamp of a live heap registered with [`register_owner`], else [`HeapStamp::UNKNOWN`].
/// The caller holds `owner`, so the heap is alive: an entry whose flag is cleared belongs to
/// an earlier heap at the same address and is not used.
pub fn of_owner(owner: &FrozenHeapRef) -> HeapStamp {
    #[cfg(debug_assertions)]
    {
        HeapStamp(imp::of_owner(owner))
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = owner;
        HeapStamp::UNKNOWN
    }
}

/// The stamp of the module the thread is executing (set by BZL_LOAD with [`set_current`]),
/// else [`HeapStamp::UNKNOWN`].
pub fn current(ctx: &ThreadContext) -> HeapStamp {
    ctx.get_thread_local::<HeapStamp>()
        .unwrap_or(HeapStamp::UNKNOWN)
}

/// Records `stamp` as the stamp of the module `ctx` executes.
pub fn set_current(ctx: &ThreadContext, stamp: HeapStamp) {
    ctx.set_thread_local(Some(stamp));
}

/// [`current`], for a handle made now: the thread also records that a handle was taken, for
/// [`end_module`]. The record is a plain flag, kept in every build (the stamp is debug-only).
pub fn current_for_handle(ctx: &ThreadContext) -> HeapStamp {
    ctx.set_thread_local(Some(HandleTaken));
    current(ctx)
}

/// Starts the execution of a module whose heap is kept only when something needs it (a BUILD
/// module, `eval::exec_build_module`): marks `heap`, makes its stamp current and forgets an
/// earlier record of [`current_for_handle`]. Returns the stamp (debug builds; release builds:
/// [`HeapStamp::UNKNOWN`]).
pub fn begin_module(ctx: &ThreadContext, heap: &FrozenHeap) -> HeapStamp {
    let stamp = mark(heap);
    set_current(ctx, stamp);
    ctx.set_thread_local::<HandleTaken>(None);
    stamp
}

/// Ends [`begin_module`]: whether a handle was taken ([`current_for_handle`]) since then, in
/// every build. Forgets that record and makes `previous` (the stamp current before
/// [`begin_module`]) current again, so the next module the thread executes inherits neither.
pub fn end_module(ctx: &ThreadContext, previous: HeapStamp) -> bool {
    let taken = ctx.get_thread_local::<HandleTaken>().is_some();
    ctx.set_thread_local::<HandleTaken>(None);
    set_current(ctx, previous);
    taken
}

/// The record of [`current_for_handle`]: a handle was taken in the module being executed.
#[derive(Clone, Copy, Debug)]
struct HandleTaken;

#[cfg(debug_assertions)]
mod imp {
    use std::collections::HashMap;
    use std::hash::BuildHasher;
    use std::sync::LazyLock;
    use std::sync::Mutex;
    use std::sync::RwLock;
    use std::sync::atomic::AtomicBool;
    use std::sync::atomic::Ordering;

    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::starlark_simple_value;
    use starlark::values::FrozenHeap;
    use starlark::values::FrozenHeapRef;
    use starlark::values::NoSerialize;
    use starlark::values::StarlarkValue;
    use starlark::values::starlark_value;

    /// The flags, by index; index 0 is [`super::HeapStamp::UNKNOWN`] and stays true. Flags are
    /// never removed (debug builds only: one per executed module).
    static FLAGS: LazyLock<RwLock<Vec<&'static AtomicBool>>> =
        LazyLock::new(|| RwLock::new(vec![&*Box::leak(Box::new(AtomicBool::new(true)))]));
    /// Registered owners, by the address of their heap (`FrozenHeapRef`'s hash is the address).
    static OWNERS: LazyLock<Mutex<HashMap<u64, u32>>> = LazyLock::new(Default::default);

    fn flags() -> std::sync::RwLockReadGuard<'static, Vec<&'static AtomicBool>> {
        FLAGS.read().unwrap_or_else(|e| e.into_inner())
    }

    /// The sentinel: dropped with the frozen heap it lives on.
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    struct HeapSentinel(u32);

    starlark_simple_value!(HeapSentinel);

    impl std::fmt::Display for HeapSentinel {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "<heap sentinel {}>", self.0)
        }
    }

    #[starlark_value(type = "heap_sentinel")]
    impl<'v> StarlarkValue<'v> for HeapSentinel {}

    impl Drop for HeapSentinel {
        fn drop(&mut self) {
            if let Some(flag) = flags().get(self.0 as usize) {
                flag.store(false, Ordering::Release);
            }
        }
    }

    pub(super) fn mark(heap: &FrozenHeap) -> u32 {
        let index = {
            let mut w = FLAGS.write().unwrap_or_else(|e| e.into_inner());
            w.push(Box::leak(Box::new(AtomicBool::new(true))));
            (w.len() - 1) as u32
        };
        heap.alloc(HeapSentinel(index));
        index
    }

    pub(super) fn is_alive(index: u32) -> bool {
        flags()
            .get(index as usize)
            .is_none_or(|f| f.load(Ordering::Acquire))
    }

    pub(super) fn check(index: u32, what: &str) {
        if index != 0 && !is_alive(index) {
            panic!(
                "{what}: the frozen heap of this value was freed while the value was still held \
                 (a holder without a reference to the heap outlived it; decision D7, \
                 blaze_starlark::heap_stamp)"
            );
        }
    }

    fn key(owner: &FrozenHeapRef) -> u64 {
        std::hash::BuildHasherDefault::<std::collections::hash_map::DefaultHasher>::default()
            .hash_one(owner)
    }

    pub(super) fn register_owner(owner: &FrozenHeapRef, index: u32) {
        if index == 0 {
            return;
        }
        OWNERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key(owner), index);
    }

    pub(super) fn of_owner(owner: &FrozenHeapRef) -> u32 {
        let index = OWNERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key(owner))
            .copied()
            .unwrap_or(0);
        if is_alive(index) { index } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use starlark::values::FrozenHeap;

    use super::*;

    #[test]
    fn a_stamp_dies_with_its_heap() {
        let heap = FrozenHeap::new();
        let stamp = mark(&heap);
        let owner = heap.into_ref();
        register_owner(&owner, stamp);
        assert!(stamp.is_alive());
        assert_eq!(of_owner(&owner), stamp);
        stamp.check("test");
        drop(owner);
        #[cfg(debug_assertions)]
        {
            assert!(!stamp.is_alive());
            let r = std::panic::catch_unwind(|| stamp.check("a test holder"));
            assert!(r.is_err());
        }
    }

    /// Not a Java test: the record that a handle was taken belongs to one module (begin_module
    /// forgets an earlier record, end_module forgets it and puts back the stamp that was current
    /// before), also on a thread context that executes several modules, in every build.
    #[test]
    fn blaze_only_a_handle_record_belongs_to_one_module() {
        let ctx = ThreadContext::new(
            crate::Phase::Loading,
            std::sync::Arc::new(crate::StarlarkSemantics::default()),
            std::sync::Arc::new(crate::thread::CollectingEvents::default()),
        );
        let (first, second, third) = (FrozenHeap::new(), FrozenHeap::new(), FrozenHeap::new());
        let s1 = begin_module(&ctx, &first);
        assert_eq!(current(&ctx), s1);
        assert_eq!(current_for_handle(&ctx), s1);
        assert!(end_module(&ctx, HeapStamp::UNKNOWN));
        assert_eq!(current(&ctx), HeapStamp::UNKNOWN);
        // The next module does not inherit the record.
        begin_module(&ctx, &second);
        assert!(!end_module(&ctx, HeapStamp::UNKNOWN));
        // A record left outside a module (a module that unwound) is forgotten by begin_module.
        current_for_handle(&ctx);
        begin_module(&ctx, &third);
        assert!(!end_module(&ctx, HeapStamp::UNKNOWN));
        // end_module puts back the stamp that was current before begin_module.
        let outer = begin_module(&ctx, &first);
        begin_module(&ctx, &second);
        assert!(!end_module(&ctx, outer));
        assert_eq!(current(&ctx), outer);
        assert!(!end_module(&ctx, HeapStamp::UNKNOWN));
    }

    #[test]
    fn the_unknown_stamp_checks_nothing() {
        HeapStamp::UNKNOWN.check("test");
        assert!(HeapStamp::UNKNOWN.is_alive());
    }
}
