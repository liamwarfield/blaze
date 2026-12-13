//! What a task of an executor throws: Java's `Throwable`, as the classes of `lib/concurrent`
//! receive it from a `Runnable`.
//!
//! PORT: a Java `Runnable` throws only unchecked throwables, a `RuntimeException` or an `Error`,
//! and `AbstractQueueVisitor` catches them, classifies them (`ErrorClassifier.classify`) and
//! rethrows the most severe one in the thread that awaits quiescence
//! (`Throwables.propagateIfPossible`). A Rust task throws by panicking, so a [`Throwable`] is the
//! payload of a panic, caught with `catch_unwind` and rethrown with `resume_unwind`, which keeps
//! the payload: a caller that throws a typed exception does so with `std::panic::panic_any`, and
//! whoever catches it again finds the same value ([`Throwable::downcast_ref`], Java's
//! `instanceof`).
//!
//! Java's `instanceof Error` is decided by the payload's type: a [`JavaError`] payload is an
//! `Error`, any other payload (a plain `panic!` message, a failed `check_state!`, an `unwrap` on
//! nothing, a typed exception) is an `Exception`. The Rust counterparts of Java's own errors
//! (`OutOfMemoryError`, `StackOverflowError`) abort the process instead of unwinding, and the
//! checks that Java writes as `Preconditions` throw exceptions (`IllegalStateException`,
//! `IllegalArgumentException`, `NullPointerException`), as their Rust ports' panics are read
//! here. Code that ports a Java `throw new SomeError(...)` panics with a [`JavaError`].

use std::any::Any;
use std::fmt;

/// A Java `Error` (`java.lang.Error` or a subclass) thrown by ported code: the payload of
/// `std::panic::panic_any(JavaError::new(..))`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaError {
    /// The Java class, as `Throwable.toString` prints it (`java.lang.Error` for `new Error(..)`).
    pub class_name: String,
    /// `Throwable.getMessage()`.
    pub message: Option<String>,
}

impl JavaError {
    /// `new Error(message)`.
    pub fn new(message: impl Into<String>) -> JavaError {
        JavaError {
            class_name: "java.lang.Error".to_string(),
            message: Some(message.into()),
        }
    }
}

impl fmt::Display for JavaError {
    // Java (JDK): java/lang/Throwable.java Throwable.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.message {
            Some(message) => write!(f, "{}: {}", self.class_name, message),
            None => f.write_str(&self.class_name),
        }
    }
}

/// A throwable caught from a task: the payload of its panic.
pub struct Throwable(Box<dyn Any + Send>);

impl Throwable {
    /// The throwable a caught panic carries.
    pub fn from_panic(payload: Box<dyn Any + Send>) -> Throwable {
        Throwable(payload)
    }

    /// `e instanceof Error`: the payload is a [`JavaError`] (see the module's PORT note).
    pub fn is_error(&self) -> bool {
        self.0.is::<JavaError>()
    }

    /// `e instanceof T`, with the value: the payload is a `T`.
    pub fn downcast_ref<T: Any>(&self) -> Option<&T> {
        self.0.downcast_ref::<T>()
    }

    /// The payload, to be thrown again (`std::panic::resume_unwind`) or examined.
    pub fn into_payload(self) -> Box<dyn Any + Send> {
        self.0
    }

    /// Throws it again in the current thread, with the same payload
    /// (`Throwables.propagateIfPossible` of an unchecked throwable).
    pub fn rethrow(self) -> ! {
        std::panic::resume_unwind(self.0)
    }

    /// A copy to throw while this one is kept, for a holder that Java throws more than once (the
    /// same object each time): `Some` for a [`JavaError`] payload, a
    /// [`RejectedExecutionException`](super::executor::RejectedExecutionException) (what an
    /// executor's `execute` throws when it refuses a task) and a panic message (a `String` or a
    /// `&'static str`), `None` for any other payload.
    ///
    /// PORT: no Java counterpart. `resume_unwind` moves the payload out, and a payload of an
    /// unknown type cannot be copied, so a holder throws a copy where it can; a catcher compares
    /// payloads by value (`downcast_ref`), so a copy is the same throwable to it.
    pub fn try_clone(&self) -> Option<Throwable> {
        if let Some(e) = self.0.downcast_ref::<JavaError>() {
            Some(Throwable(Box::new(e.clone())))
        } else if let Some(e) = self
            .0
            .downcast_ref::<super::executor::RejectedExecutionException>()
        {
            Some(Throwable(Box::new(e.clone())))
        } else if let Some(s) = self.0.downcast_ref::<String>() {
            Some(Throwable(Box::new(s.clone())))
        } else {
            self.0
                .downcast_ref::<&'static str>()
                .map(|s| Throwable(Box::new(*s)))
        }
    }

    /// `Throwable.toString()` for a [`JavaError`]; the message of any other panic.
    pub fn message(&self) -> String {
        if let Some(e) = self.0.downcast_ref::<JavaError>() {
            e.to_string()
        } else {
            crate::uncaught_exception::panic_message(&*self.0)
        }
    }
}

impl fmt::Debug for Throwable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Throwable").field(&self.message()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caught(f: impl FnOnce()) -> Throwable {
        Throwable::from_panic(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
                .expect_err("the closure panics"),
        )
    }

    #[test]
    fn a_java_error_payload_is_an_error() {
        let t = caught(|| std::panic::panic_any(JavaError::new("bad!")));
        assert!(t.is_error());
        assert_eq!(t.message(), "java.lang.Error: bad!");
        assert_eq!(t.downcast_ref::<JavaError>(), Some(&JavaError::new("bad!")));
    }

    #[test]
    fn a_copy_has_the_same_payload() {
        let t = caught(|| std::panic::panic_any(JavaError::new("bad!")));
        let copy = t.try_clone().expect("a JavaError is copied");
        assert_eq!(
            copy.downcast_ref::<JavaError>(),
            Some(&JavaError::new("bad!"))
        );
        let t = caught(|| panic!("IllegalStateException: {}", 7));
        assert_eq!(
            t.try_clone().expect("a String is copied").message(),
            "IllegalStateException: 7"
        );
        let t = caught(|| panic!("no"));
        assert_eq!(t.try_clone().expect("a &str is copied").message(), "no");
        let rejected = super::super::executor::RejectedExecutionException {
            message: "refused".to_string(),
        };
        let t = caught(|| std::panic::panic_any(rejected.clone()));
        let copy = t
            .try_clone()
            .expect("a RejectedExecutionException is copied");
        assert_eq!(
            copy.downcast_ref::<super::super::executor::RejectedExecutionException>(),
            Some(&rejected)
        );
        #[derive(Debug)]
        struct Typed;
        let t = caught(|| std::panic::panic_any(Typed));
        assert!(t.try_clone().is_none());
    }

    #[test]
    fn a_panic_message_is_an_exception() {
        let t = caught(|| panic!("IllegalStateException: no"));
        assert!(!t.is_error());
        assert_eq!(t.message(), "IllegalStateException: no");
    }

    #[test]
    fn rethrow_keeps_the_payload() {
        #[derive(Debug, PartialEq)]
        struct MyException(u32);
        let t = caught(|| std::panic::panic_any(MyException(7)));
        let again = caught(move || t.rethrow());
        assert_eq!(again.downcast_ref::<MyException>(), Some(&MyException(7)));
    }
}
