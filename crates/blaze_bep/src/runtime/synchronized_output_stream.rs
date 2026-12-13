//! Port of `runtime/SynchronizedOutputStream.java`: the command's stdout or stderr as the build
//! event streamer collects it into progress events.

use std::io;
use std::sync::{Arc, OnceLock};

use blaze_events::OutputStream;
use blaze_util::check_argument;
use parking_lot::Mutex;

use crate::runtime::build_event_streamer::BuildEventStreamer;

/// What the stream calls on its `BuildEventStreamer` (a trait so that tests can stand in for the
/// streamer, as Java's tests mock it).
pub trait ProgressStreamer: Send + Sync {
    /// `canBufferProgressWrite(isStderr)`.
    fn can_buffer_progress_write(&self, is_stderr: bool) -> bool;
    /// `flush()`.
    fn flush(&self);
}

impl ProgressStreamer for BuildEventStreamer {
    fn can_buffer_progress_write(&self, is_stderr: bool) -> bool {
        BuildEventStreamer::can_buffer_progress_write(self, is_stderr)
    }

    fn flush(&self) {
        BuildEventStreamer::flush(self)
    }
}

/// `OutputStream` suitably synchronized for producer-consumer use cases. The method
/// [`SynchronizedOutputStream::read_and_reset`] allows to read the bytes accumulated so far and
/// simultaneously truncate precisely the bytes read. Moreover, upon such a reset the amount of
/// memory retained is reset to a small constant.
///
/// This class is expected to be used with the `BuildEventStreamer`.
// Java: com/google/devtools/build/lib/runtime/SynchronizedOutputStream.java:38 SynchronizedOutputStream
pub struct SynchronizedOutputStream {
    /// The maximal amount of bytes we intend to store in the buffer. However, the requirement
    /// that a single write be written in one go is more important, so the actual size we store
    /// in this buffer can be the maximum (not the sum) of this value and the amount of bytes
    /// written in a single call to the `write` method.
    max_buffered_length: i32,
    /// `Splitter.fixedLength(Math.max(maxChunkSize, maxBufferedLength))`.
    max_chunk_size: usize,
    is_stderr: bool,
    buf: Mutex<Vec<u8>>,
    /// The event streamer that is supposed to flush stdout/stderr.
    streamer: OnceLock<Arc<dyn ProgressStreamer>>,
}

impl SynchronizedOutputStream {
    // Java: com/google/devtools/build/lib/runtime/SynchronizedOutputStream.java:58 SynchronizedOutputStream.<init>
    pub fn new(max_buffered_length: i32, max_chunk_size: i32, is_stderr: bool) -> Self {
        check_argument!(max_chunk_size > 0);
        SynchronizedOutputStream {
            max_buffered_length,
            max_chunk_size: max_chunk_size.max(max_buffered_length) as usize,
            is_stderr,
            buf: Mutex::new(Vec::with_capacity(64)),
            streamer: OnceLock::new(),
        }
    }

    // Java: com/google/devtools/build/lib/runtime/SynchronizedOutputStream.java:67 SynchronizedOutputStream.registerStreamer
    pub fn register_streamer(&self, streamer: Arc<dyn ProgressStreamer>) {
        let _ = self.streamer.set(streamer);
    }

    /// Read the contents of the stream and simultaneously clear them. Also, reset the amount of
    /// memory retained to a constant amount.
    // Java: com/google/devtools/build/lib/runtime/SynchronizedOutputStream.java:75 SynchronizedOutputStream.readAndReset
    pub fn read_and_reset(&self) -> Vec<String> {
        let bytes = std::mem::replace(&mut *self.buf.lock(), Vec::with_capacity(64));
        // `new String(buf, 0, count, UTF_8)`: Java's decoder replaces each malformed sequence
        // with U+FFFD, as `from_utf8_lossy` does.
        let content = String::from_utf8_lossy(&bytes).into_owned();
        if content.is_empty() {
            return Vec::new();
        }
        // maxChunkSizeSplitter.split(content): pieces of maxChunkSize UTF-16 code units, the
        // last shorter (Splitter.fixedLength counts Java chars).
        split_fixed_length_utf16(&content, self.max_chunk_size)
    }
}

/// `Splitter.fixedLength(n).split(s)` on a Java string: pieces of `n` UTF-16 code units, the last
/// one shorter. A boundary can fall between the two surrogates of a character outside the Basic
/// Multilingual Plane; each half is then a lone surrogate, which the proto's UTF-8 encoder (Java's
/// `String.getBytes(UTF_8)` fallback of `Utf8.encode`) writes as `?`. A Rust string cannot hold a
/// lone surrogate, so the halves are the `?` they become on the wire.
// Java: com/google/common/base/Splitter.java Splitter.fixedLength
pub fn split_fixed_length_utf16(content: &str, n: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut units = 0usize;
    for c in content.chars() {
        let len = c.len_utf16();
        if units + len <= n {
            current.push(c);
            units += len;
        } else if units < n {
            // The high surrogate ends this chunk, the low surrogate starts the next one.
            current.push('?');
            chunks.push(std::mem::take(&mut current));
            current.push('?');
            units = 1;
        } else {
            chunks.push(std::mem::take(&mut current));
            current.push(c);
            units = len;
        }
        if units == n {
            chunks.push(std::mem::take(&mut current));
            units = 0;
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

impl OutputStream for SynchronizedOutputStream {
    // Java: com/google/devtools/build/lib/runtime/SynchronizedOutputStream.java:91 SynchronizedOutputStream.write
    fn write(&self, buffer: &[u8]) -> io::Result<()> {
        let count = buffer.len() as i64;
        let mut should_flush = false;
        // As we have to do the flushing outside the synchronized block, we have to expect other
        // writes to come immediately after flushing, so we have to do the check inside a while
        // loop.
        let mut did_write = false;
        while !did_write {
            {
                let mut buf = self.buf.lock();
                let this_count = buf.len() as i64;
                let streamer = self
                    .streamer
                    .get()
                    .unwrap_or_else(|| panic!("NullPointerException: streamer"));
                if (this_count + count < self.max_buffered_length as i64 || this_count == 0)
                    && streamer.can_buffer_progress_write(self.is_stderr)
                {
                    buf.extend_from_slice(buffer);
                    did_write = true;
                } else {
                    should_flush = true;
                }
                if buf.len() as i64 >= self.max_buffered_length as i64 {
                    should_flush = true;
                }
            }
            if should_flush && let Some(streamer) = self.streamer.get() {
                streamer.flush();
                should_flush = false;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    // Java: src/test/java/com/google/devtools/build/lib/runtime/SynchronizedOutputStreamTest.java
    use super::*;

    /// The mocked streamer: always accepts buffering; `flush` runs the given callback.
    struct MockStreamer {
        on_flush: Mutex<Option<Box<dyn FnMut() + Send>>>,
    }

    impl ProgressStreamer for MockStreamer {
        fn can_buffer_progress_write(&self, is_stderr: bool) -> bool {
            assert!(!is_stderr);
            true
        }

        fn flush(&self) {
            if let Some(f) = self.on_flush.lock().as_mut() {
                f();
            }
        }
    }

    #[test]
    fn test_read_and_reset_returns_chunked_writes_since_last_call() {
        let under_test = SynchronizedOutputStream::new(5, 5, false);
        under_test.register_streamer(Arc::new(MockStreamer {
            on_flush: Mutex::new(None),
        }));

        under_test.write(b"abcdefgh").unwrap();
        assert_eq!(under_test.read_and_reset(), vec!["abcde", "fgh"]);

        assert!(under_test.read_and_reset().is_empty());

        under_test.write(b"ijk").unwrap();
        assert_eq!(under_test.read_and_reset(), vec!["ijk"]);
    }

    #[test]
    fn test_write_flushes_streamer_when_max_buffered_length_reached() {
        let under_test = Arc::new(SynchronizedOutputStream::new(3, 3, false));
        let writes: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
        let (stream, sink) = (under_test.clone(), writes.clone());
        under_test.register_streamer(Arc::new(MockStreamer {
            on_flush: Mutex::new(Some(Box::new(move || {
                sink.lock().push(stream.read_and_reset());
            }))),
        }));

        under_test.write(b"abcdefgh").unwrap();
        under_test.write(b"ij").unwrap();
        under_test.write(b"kl").unwrap();

        assert_eq!(
            *writes.lock(),
            vec![
                vec!["abc".to_string(), "def".to_string(), "gh".to_string()],
                // The write of {'k', 'j'} would have put the buffer over size, so {'i', 'j'} was
                // flushed.
                vec!["ij".to_string()],
            ]
        );
    }

    #[test]
    fn test_uses_max_of_max_buffered_size_and_max_chunk_size_for_chunking() {
        let under_test = SynchronizedOutputStream::new(2, 1, false);
        under_test.register_streamer(Arc::new(MockStreamer {
            on_flush: Mutex::new(None),
        }));

        under_test.write(b"abcd").unwrap();
        assert_eq!(under_test.read_and_reset(), vec!["ab", "cd"]);
    }

    #[test]
    #[ignore = "not applicable (root, 2026-12-04, java-ignored): @Ignore in Java: b/154242266 - BES doesn't handle binary stdout/err correctly"]
    fn test_handles_arbitrary_binary_data_correctly() {
        let under_test = SynchronizedOutputStream::new(1, 1, false);
        let input = [0xffu8];
        under_test.write(&input).unwrap();
        let result = under_test.read_and_reset();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].as_bytes(), &input);
    }

    /// Not a Java test: Splitter.fixedLength counts UTF-16 units (review 2026-11-25 S2-4).
    /// "a😀b" is 4 units; a split after 2 units cuts the surrogate pair, whose halves the proto
    /// encoder writes as `?`.
    #[test]
    fn split_counts_utf16_units() {
        assert_eq!(split_fixed_length_utf16("abcd", 2), vec!["ab", "cd"]);
        assert_eq!(split_fixed_length_utf16("a😀b", 2), vec!["a?", "?b"]);
        assert_eq!(split_fixed_length_utf16("😀b", 2), vec!["😀", "b"]);
        assert_eq!(split_fixed_length_utf16("😀", 1), vec!["?", "?"]);
        assert_eq!(split_fixed_length_utf16("ab😀", 3), vec!["ab?", "?"]);
        assert!(split_fixed_length_utf16("", 3).is_empty());
    }
}
