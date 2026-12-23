//! Port of `AsynchronousMessageOutputStreamTest`.
// Java: src/test/java/com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStreamTest.java:43 AsynchronousMessageOutputStreamTest
//
// The Mockito setup and check (`initMocks`, `validateMocks`) have nothing to check: the class
// declares no mocks.

use std::cell::Cell;
use std::io::{self, Read, Write};
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Barrier};
use std::time::{SystemTime, UNIX_EPOCH};

use blaze_exec::exec::io::{AsynchronousMessageOutputStream, OutputStream};
use blaze_protos::bazel_flags::FlagInfo;
use blaze_protos::java::parse_delimited_from;
use blaze_util::uncaught_exception::panic_message;
use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem};

const RAND_CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxzy0123456789-";
const RAND_STRING_LENGTH: usize = 10;

thread_local! {
    /// `ThreadLocalRandom.current()`: a xorshift generator seeded from the clock and the thread.
    static RANDOM: Cell<u64> = Cell::new({
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let local = 0u8;
        (nanos ^ (&local as *const u8 as u64)) | 1
    });
}

/// `Random.nextInt(bound)`.
fn next_int(bound: usize) -> usize {
    RANDOM.with(|r| {
        let mut x = r.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        r.set(x);
        (x % bound as u64) as usize
    })
}

/// `Random.nextBoolean()`.
fn next_boolean() -> bool {
    next_int(2) == 1
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStreamTest.java:58 AsynchronousMessageOutputStreamTest.generateRandomMessage
fn generate_random_message() -> FlagInfo {
    let mut b = FlagInfo {
        name: generate_random_string() + "a", // Name is required, cannot be empty.
        has_negative_flag: Some(next_boolean()),
        documentation: Some(generate_random_string()),
        ..Default::default()
    };
    let commands_size = next_int(5);
    for _ in 0..commands_size {
        b.commands.push(generate_random_string());
    }
    b
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStreamTest.java:70 AsynchronousMessageOutputStreamTest.generateRandomString
fn generate_random_string() -> String {
    let len = next_int(RAND_STRING_LENGTH + 1);
    (0..len)
        .map(|_| RAND_CHARS[next_int(RAND_CHARS.len())] as char)
        .collect()
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStreamTest.java:80 AsynchronousMessageOutputStreamTest.testConcurrentProtoWrites
#[test]
fn test_concurrent_proto_writes() {
    let filename = "/logFile";
    let file_system: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    let log_path = file_system.get_path(filename);
    let out = AsynchronousMessageOutputStream::<FlagInfo>::new_for_path(&log_path).unwrap();
    let messages: Vec<FlagInfo> = (0..100).map(|_| generate_random_message()).collect();
    let writers = messages.len() / 10;
    // `CountDownLatch(writers.length)`: every writer counts down, then waits for the others.
    let start = Barrier::new(writers);
    std::thread::scope(|s| {
        for i in 0..writers {
            let start_index = i * 10;
            let (out, messages, start) = (&out, &messages, &start);
            s.spawn(move || {
                start.wait();
                for message in &messages[start_index..start_index + 10] {
                    out.write(message);
                }
            });
        }
    });
    out.close().unwrap();
    let mut bytes = Vec::new();
    file_system
        .get_path(filename)
        .get_input_stream()
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    let mut input = bytes.as_slice();
    let mut read_messages = Vec::new();
    for _ in 0..messages.len() {
        read_messages.push(
            parse_delimited_from::<FlagInfo>(&mut input)
                .unwrap()
                .expect("a message"),
        );
    }
    // containsExactlyElementsIn: the same messages, in any order.
    let mut remaining = read_messages;
    for message in &messages {
        let index = remaining
            .iter()
            .position(|m| m == message)
            .unwrap_or_else(|| panic!("missing message {message:?}"));
        remaining.remove(index);
    }
    assert!(remaining.is_empty(), "unexpected messages {remaining:?}");
}

/// How a failing stream fails.
#[derive(Clone, Copy)]
enum Fail {
    /// `throw new IOException("foo")`.
    Io,
    /// `throw new RuntimeException("foo")`: a panic.
    Unchecked,
}

fn fail(how: Fail) -> io::Error {
    match how {
        Fail::Io => io::Error::other("foo"),
        Fail::Unchecked => panic!("foo"),
    }
}

/// The anonymous `OutputStream` of the failure tests: `write` and `close` each either succeed
/// or fail the given way.
struct FailingOutputStream {
    write_fails: Option<Fail>,
    close_fails: Option<Fail>,
}

impl Write for FailingOutputStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self.write_fails {
            Some(how) => Err(fail(how)),
            None => Ok(buf.len()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl OutputStream for FailingOutputStream {
    fn close(self: Box<Self>) -> io::Result<()> {
        match self.close_fails {
            Some(how) => Err(fail(how)),
            None => Ok(()),
        }
    }
}

fn failing_stream(
    write_fails: Option<Fail>,
    close_fails: Option<Fail>,
) -> AsynchronousMessageOutputStream<FlagInfo> {
    AsynchronousMessageOutputStream::new(
        "",
        Box::new(FailingOutputStream {
            write_fails,
            close_fails,
        }),
    )
}

/// `assertThrows(RuntimeException.class, () -> out.close())`, then its message.
fn close_panic_message(out: &AsynchronousMessageOutputStream<FlagInfo>) -> String {
    match panic::catch_unwind(AssertUnwindSafe(|| out.close())) {
        Ok(result) => panic!("expected a panic, got {result:?}"),
        Err(payload) => panic_message(&*payload),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStreamTest.java:124 AsynchronousMessageOutputStreamTest.testFailedClosePropagatesIOException
#[test]
fn test_failed_close_propagates_io_exception() {
    let out = failing_stream(None, Some(Fail::Io));
    out.write(&generate_random_message());
    let expected = out.close().unwrap_err();
    assert_eq!(expected.to_string(), "foo");
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStreamTest.java:142 AsynchronousMessageOutputStreamTest.testFailedClosePropagatesUncheckedException
#[test]
fn test_failed_close_propagates_unchecked_exception() {
    let out = failing_stream(None, Some(Fail::Unchecked));
    out.write(&generate_random_message());
    assert_eq!(close_panic_message(&out), "foo");
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStreamTest.java:160 AsynchronousMessageOutputStreamTest.testFailedWritePropagatesIOException
#[test]
fn test_failed_write_propagates_io_exception() {
    let out = failing_stream(Some(Fail::Io), None);
    out.write(&generate_random_message());
    out.write(&generate_random_message());
    let expected = out.close().unwrap_err();
    assert_eq!(expected.to_string(), "foo");
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStreamTest.java:179 AsynchronousMessageOutputStreamTest.testFailedWritePropagatesUncheckedException
#[test]
fn test_failed_write_propagates_unchecked_exception() {
    let out = failing_stream(Some(Fail::Unchecked), None);
    out.write(&generate_random_message());
    out.write(&generate_random_message());
    assert_eq!(close_panic_message(&out), "foo");
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStreamTest.java:198 AsynchronousMessageOutputStreamTest.testWriteAfterCloseThrowsException
#[test]
fn test_write_after_close_throws_exception() {
    // `new ByteArrayOutputStream()`.
    let out = AsynchronousMessageOutputStream::<FlagInfo>::new(
        "",
        Box::new(blaze_exec::exec::io::FlushingOutputStream(Vec::<u8>::new())),
    );
    out.write(&generate_random_message());
    out.close().unwrap();

    // assertThrows(IllegalStateException.class, ...).
    let payload = panic::catch_unwind(AssertUnwindSafe(|| out.write(&generate_random_message())))
        .expect_err("expected IllegalStateException");
    assert_eq!(panic_message(&*payload), "IllegalStateException");
}
