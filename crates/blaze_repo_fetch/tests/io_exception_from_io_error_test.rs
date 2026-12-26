//! How `IoException::from(io::Error)` treats an interrupted call. The downloader makes its
//! `InterruptedIOException` only from the thread's interrupt status
//! (InterruptibleInputStream.java:83-85) and stops retrying on it, so an interrupted system call
//! (EINTR, an error with an OS code) must not take that kind. Java has no such split, because no
//! Java code turns an OS error code into an `InterruptedIOException`.
//!
//! Not a Java test, and not oracle-checked.

use std::io;

use blaze_repo_fetch::errors::{IoException, IoExceptionKind};

#[test]
fn blaze_only_a_raw_eintr_is_not_an_interrupted_io_exception() {
    // An interruption the port makes itself (no OS code) is an `InterruptedIOException`.
    let made = IoException::from(io::Error::new(io::ErrorKind::Interrupted, "x"));
    assert_eq!(made.kind, IoExceptionKind::InterruptedIOException);

    // An `IoException` tunnelled through `std::io` comes back with its own kind.
    let tunnelled = IoException::of(IoExceptionKind::InterruptedIOException, "t").into_io_error();
    assert_eq!(
        IoException::from(tunnelled).kind,
        IoExceptionKind::InterruptedIOException
    );

    // An interrupted system call is a plain `IOException` with the OS error's text.
    let eintr = io::Error::from_raw_os_error(libc::EINTR);
    let eintr_message = eintr.to_string();
    let converted = IoException::from(eintr);
    assert_eq!(converted.kind, IoExceptionKind::IOException);
    assert_eq!(converted.get_message(), eintr_message);
}
