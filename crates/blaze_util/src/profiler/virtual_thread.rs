//! The mark that makes the current OS thread answer as one of Java's virtual threads (gaps row
//! 34, root's ruling of 2026-12-23).
//!
//! PORT: Java runs some work on virtual threads: repository fetching and module extensions
//! (`WorkerSkyKeyComputeState`), the downloads of a repository context, the background uploads of
//! the remote cache. The profiler treats such a thread apart: its tasks go on a borrowed lane
//! named after the thread (`Profiler.borrowLane`), and the trace writer posts no thread record for
//! it (`JsonTraceFileWriter.enqueue`). Blaze runs that work on OS threads, often inline on the
//! SkyFunction's thread. The code that starts the work wraps its body in [`run_as_virtual_thread`]
//! with the name Java gives the virtual thread; while the body runs, the current thread answers
//! as that virtual thread ([`is_virtual`], [`current_name`]).
//!
//! Each marked body is one virtual thread: the profiler's per-thread state for it (the lane
//! prefix and the borrowed lane, Java's two thread-locals at Profiler.java:1089-1101) starts empty
//! and is dropped when the body ends, as a virtual thread's thread-locals end with the thread. A
//! mark that encloses the body is restored afterwards (the inner body is another thread).

use std::cell::RefCell;
use std::sync::Arc;

use super::profiler::BorrowedLane;

/// The per-thread state of one marked body.
pub(crate) struct VirtualThread {
    /// The name Java gives the thread.
    pub(crate) name: String,
    /// Java's `virtualThreadPrefix` thread-local: computed once per thread, never removed.
    pub(crate) prefix: Option<String>,
    /// Java's `borrowedLane` thread-local.
    pub(crate) borrowed_lane: BorrowedLaneSlot,
}

/// The states of Java's `borrowedLane` thread-local (`ThreadLocal.withInitial`): not yet
/// computed (or removed), computed as null (the profiler was not active: it stays null for the
/// thread, since only a release removes it), or a lane.
pub(crate) enum BorrowedLaneSlot {
    Unset,
    Null,
    Lane(Arc<BorrowedLane>),
}

thread_local! {
    static CURRENT: RefCell<Option<VirtualThread>> = const { RefCell::new(None) };
}

/// Runs `body` as the virtual thread named `name`: while it runs, [`is_virtual`] is true and
/// [`current_name`] is `name` on this thread.
pub fn run_as_virtual_thread<R>(name: &str, body: impl FnOnce() -> R) -> R {
    struct Restore(Option<VirtualThread>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            CURRENT.with(|current| *current.borrow_mut() = previous);
        }
    }
    let previous = CURRENT.with(|current| {
        current.borrow_mut().replace(VirtualThread {
            name: name.to_string(),
            prefix: None,
            borrowed_lane: BorrowedLaneSlot::Unset,
        })
    });
    let _restore = Restore(previous);
    body()
}

/// `Thread.currentThread().isVirtual()`.
pub fn is_virtual() -> bool {
    CURRENT.with(|current| current.borrow().is_some())
}

/// The name of the virtual thread this thread runs as, if it runs as one.
pub fn current_name() -> Option<String> {
    CURRENT.with(|current| current.borrow().as_ref().map(|vt| vt.name.clone()))
}

/// Calls `f` with the current virtual thread's state (`None` on a thread that is not marked).
/// `f` must not call back into this module or into code that does (the trace writer's enqueue).
pub(crate) fn with_current<R>(f: impl FnOnce(Option<&mut VirtualThread>) -> R) -> R {
    CURRENT.with(|current| f(current.borrow_mut().as_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blaze_only_a_thread_is_virtual_only_inside_the_body() {
        assert!(!is_virtual());
        let inside = run_as_virtual_thread("foo-0", || (is_virtual(), current_name()));
        assert_eq!(inside, (true, Some("foo-0".to_string())));
        assert!(!is_virtual());
        assert_eq!(current_name(), None);
    }

    #[test]
    fn blaze_only_an_enclosing_mark_is_restored_after_the_inner_body() {
        run_as_virtual_thread("outer-0", || {
            let inner = run_as_virtual_thread("inner-0", current_name);
            assert_eq!(inner, Some("inner-0".to_string()));
            assert_eq!(current_name(), Some("outer-0".to_string()));
        });
    }

    #[test]
    fn blaze_only_the_mark_is_restored_when_the_body_panics() {
        let result = std::panic::catch_unwind(|| run_as_virtual_thread("foo-0", || panic!("x")));
        assert!(result.is_err());
        assert!(!is_virtual());
    }
}
