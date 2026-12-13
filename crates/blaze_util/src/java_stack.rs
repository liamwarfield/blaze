//! The Java thread stack a recursive port runs out of: where Java code recurses without a limit
//! and throws `StackOverflowError` when its thread's stack is used up (`json.encode`, `json.decode`,
//! `proto.encode_text`), the port measures its own thread's real stack instead of counting levels.
//!
//! PORT: Java's evaluation threads have HotSpot's default `ThreadStackSize` (1 MiB; the client
//! sets no `-Xss`); Blaze evaluates Starlark on threads with a much larger stack
//! (`blaze_starlark::eval::EVAL_STACK_SIZE`), and Rust frames are not Java frames, so no depth
//! is the same. A recursion fails where the thread's real stack runs out (with HotSpot's guard
//! zone left) or once it has used a budget of stack below its entry, whichever comes first.

/// HotSpot's guard zone at the end of a Java thread's stack, in bytes: `StackRedPages` (1) +
/// `StackYellowPages` (2) + `StackReservedPages` (1) + `StackShadowPages` (20) pages of 4 KiB (the
/// oracle's JVM, `-XX:+PrintFlagsFinal`). A Java method entered with less stack than that throws
/// StackOverflowError.
pub const JAVA_STACK_GUARD_BYTES: usize = (1 + 2 + 1 + 20) * 4096;

/// HotSpot's default `ThreadStackSize` on Linux x86-64: 1 MiB (the oracle's JVM,
/// `-XX:+PrintFlagsFinal`), the whole stack of a Java evaluation thread.
pub const JAVA_THREAD_STACK_BYTES: usize = 1 << 20;

/// The bytes of stack left to the current thread below this call (its stack grows down), from
/// the thread's stack bounds (`pthread_getattr_np`, cached per thread); 0 if they are unknown.
pub fn remaining_stack() -> usize {
    thread_local! {
        static STACK_LOW: usize = {
            // SAFETY: `attr` is initialized by pthread_getattr_np before it is read and destroyed
            // after; the out-pointers are valid locals.
            unsafe {
                let mut attr: libc::pthread_attr_t = std::mem::zeroed();
                if libc::pthread_getattr_np(libc::pthread_self(), &mut attr) != 0 {
                    0
                } else {
                    let mut addr: *mut libc::c_void = std::ptr::null_mut();
                    let mut size: libc::size_t = 0;
                    let rc = libc::pthread_attr_getstack(&attr, &mut addr, &mut size);
                    libc::pthread_attr_destroy(&mut attr);
                    if rc != 0 { 0 } else { addr as usize }
                }
            }
        };
    }
    let marker = 0u8;
    let sp = std::ptr::addr_of!(marker) as usize;
    STACK_LOW.with(|low| sp.saturating_sub(*low))
}

/// A recursion's stack measure, taken at its entry: [`JavaStack::overflows`] is true where Java
/// would throw StackOverflowError.
#[derive(Clone, Copy, Debug)]
pub struct JavaStack {
    at_entry: usize,
    budget: usize,
}

impl JavaStack {
    /// The measure of a recursion entered here that may use at most `budget` bytes of stack
    /// below this point.
    pub fn enter(budget: usize) -> JavaStack {
        JavaStack {
            at_entry: remaining_stack(),
            budget,
        }
    }

    /// Whether a recursive call made here overflows: less than HotSpot's guard zone left on the
    /// thread, or more than the budget used since the entry.
    pub fn overflows(&self) -> bool {
        let remaining = remaining_stack();
        remaining < JAVA_STACK_GUARD_BYTES || self.at_entry.saturating_sub(remaining) > self.budget
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The check reads the current thread's real stack: on a thread of (at least) Java's default
    /// 1 MiB, what is left shrinks by what each frame takes.
    #[test]
    fn remaining_stack_is_the_threads_stack_left() {
        fn deeper(n: usize) -> usize {
            let buf = [0u8; 1024];
            std::hint::black_box(&buf);
            if n == 0 {
                remaining_stack()
            } else {
                deeper(n - 1)
            }
        }
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(|| {
                // glibc may hand out a cached stack larger than the size asked for.
                let top = remaining_stack();
                assert!(top > 0, "{top}");
                let below = deeper(100);
                assert!(below + 100 * 1024 <= top, "{below} {top}");
                assert!(top - below < 512 << 10, "{below} {top}");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// A recursion overflows once it has used its budget below the entry, or when the thread's
    /// stack is nearly used up, whichever comes first.
    #[test]
    fn overflows_at_the_budget_or_the_guard_zone() {
        fn depth_reached(stack: &JavaStack, n: usize) -> usize {
            let buf = [0u8; 1024];
            std::hint::black_box(&buf);
            if stack.overflows() {
                n
            } else {
                depth_reached(stack, n + 1)
            }
        }
        std::thread::Builder::new()
            .stack_size(8 << 20)
            .spawn(|| {
                // The budget comes first: about 256 KiB of 1 KiB frames.
                let by_budget = depth_reached(&JavaStack::enter(256 << 10), 0);
                assert!((100..=256).contains(&by_budget), "{by_budget}");
                // The thread's stack comes first: it stops before the guard zone.
                let by_stack = depth_reached(&JavaStack::enter(usize::MAX), 0);
                assert!(by_stack > by_budget, "{by_stack}");
                assert!(remaining_stack() > JAVA_STACK_GUARD_BYTES);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
