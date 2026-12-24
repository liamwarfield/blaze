//! Ports of `OutputFormatter.java`, `StreamedFormatter.java`, `AbstractUnorderedFormatter.java`
//! and `TextOutputFormatterCallback.java`.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use blaze_events::EventHandler;
use blaze_optdefs::command::query_options::{OrderOutput, QueryOptions};
use blaze_packages::target::{LabelPrinter, Target};
use blaze_query_engine::callback::{OutputFormatterError, process_all_targets};
use blaze_query_engine::{
    OutputFormatterCallback, QueryException, QueryExpression, ThreadSafeOutputFormatterCallback,
};
use blaze_vfs::DigestHashFunction;
use parking_lot::Mutex;

use crate::common::abstract_blaze_query_environment::AbstractBlazeQueryEnvironment;
use crate::query::aspectresolvers::aspect_resolver::AspectResolver;
use crate::query::blaze_query_environment::{TargetDigraph, TargetNode};
use crate::query::output::format_utils;

/// Java `OutputStream`, shared between the command and the callbacks it creates, and between
/// threads where Java writes from more than one (aquery's parallel output,
/// ActionGraphProtoOutputFormatterCallback.java:158, writes from its consumer thread).
///
/// The mutex stands for the lock Java takes on each call into the stream it writes to: the
/// per-call lock of the `BufferedOutputStream` that wraps query's output when it can be buffered
/// (QueryCommand.java:125), and on the server the `synchronized` `onNext` that every write of the
/// client's stdout reaches (GrpcServerImpl.java:177, through `RpcOutputStream.write`, :272). Each
/// `write`/`flush` call locks it once (`out.lock()`, as one Java call); code that keeps a writer
/// across many writes uses [`PerCallWriter`], which does the same.
pub type OutputStream = Arc<Mutex<dyn Write + Send>>;

/// Write the bytes to the stream, mapping the error to the formatter error type.
pub fn write_all(out: &OutputStream, bytes: &[u8]) -> std::io::Result<()> {
    out.lock().write_all(bytes)
}

/// The stream as a `Write` that locks it once for each call, the grain of Java's stream lock
/// (see [`OutputStream`]); for code that hands one writer to many writes.
pub struct PerCallWriter<'a>(pub &'a OutputStream);

impl Write for PerCallWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().write(buf)
    }

    /// One Java `write(byte[])` call: the whole buffer under one lock.
    fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()> {
        self.0.lock().write_all(buf)
    }

    /// One Java `printf`/`println` call: the whole formatted text under one lock.
    fn write_fmt(&mut self, args: std::fmt::Arguments<'_>) -> std::io::Result<()> {
        self.0.lock().write_fmt(args)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.lock().flush()
    }
}

/// Interface for classes which order, format and print the result of a Blaze graph query.
// Java: com/google/devtools/build/lib/query2/query/output/OutputFormatter.java:31 OutputFormatter
pub trait OutputFormatter {
    /// Returns the user-visible name of the output formatter.
    // Java: com/google/devtools/build/lib/query2/query/output/OutputFormatter.java:37 OutputFormatter.getName
    fn get_name(&self) -> &'static str;

    /// Returns true iff the output formatter's output can be buffered.
    // Java: com/google/devtools/build/lib/query2/query/output/OutputFormatter.java:40 OutputFormatter.canBeBuffered
    fn can_be_buffered(&self) -> bool {
        true
    }

    /// Throws an exception if the specified expression cannot be used with this formatter.
    // Java: com/google/devtools/build/lib/query2/query/output/OutputFormatter.java:47 OutputFormatter.verifyCompatible
    fn verify_compatible(
        &self,
        _env: &dyn AbstractBlazeQueryEnvironment,
        _expr: &QueryExpression,
    ) -> Result<(), QueryException> {
        Ok(())
    }

    /// Format the result (a set of target nodes implicitly ordered according to the graph
    /// maintained by the QueryEnvironment), and print it to "out".
    ///
    /// The default is `AbstractUnorderedFormatter.output`, for the formatters that are
    /// `StreamedFormatter`s; the others override it.
    // Java: com/google/devtools/build/lib/query2/query/output/OutputFormatter.java:54 OutputFormatter.output
    // Java: com/google/devtools/build/lib/query2/query/output/AbstractUnorderedFormatter.java:43 AbstractUnorderedFormatter.output
    fn output(
        &self,
        options: &QueryOptions,
        result: &TargetDigraph,
        out: OutputStream,
        aspect_resolver: Arc<dyn AspectResolver>,
        event_handler: Option<Arc<dyn EventHandler>>,
        hash_function: DigestHashFunction,
        label_printer: &LabelPrinter,
    ) -> Result<(), OutputFormatterError> {
        let streamed = self
            .as_streamed_formatter()
            .unwrap_or_else(|| panic!("AbstractMethodError: {}.output(Digraph)", self.get_name()));
        streamed.set_options(options, aspect_resolver, hash_function);
        streamed.set_event_handler(event_handler);
        process_all_targets(
            &*streamed.create_post_facto_stream_callback(out, options, label_printer),
            &get_ordered_targets(result, options),
        )
    }

    /// Java `formatter instanceof StreamedFormatter`.
    fn as_streamed_formatter(&self) -> Option<&dyn StreamedFormatter> {
        None
    }
}

/// An `OutputFormatter` that can output results as they are computed.
// Java: com/google/devtools/build/lib/query2/query/output/StreamedFormatter.java:28 StreamedFormatter
pub trait StreamedFormatter {
    /// Specifies options to be used by subsequent calls to `create_stream_callback`.
    // Java: com/google/devtools/build/lib/query2/query/output/StreamedFormatter.java:30 StreamedFormatter.setOptions
    fn set_options(
        &self,
        options: &QueryOptions,
        aspect_resolver: Arc<dyn AspectResolver>,
        hash_function: DigestHashFunction,
    );

    /// Sets `EventHandler` for outputting messages.
    // Java: com/google/devtools/build/lib/query2/query/output/StreamedFormatter.java:34 StreamedFormatter.setEventHandler
    fn set_event_handler(&self, event_handler: Option<Arc<dyn EventHandler>>);

    /// Returns a `ThreadSafeOutputFormatterCallback` whose `process` outputs formatted targets
    /// to the given `out`.
    ///
    /// Takes any options specified via the most recent call to `set_options` into
    /// consideration.
    ///
    /// Intended to be use for streaming out during evaluation of a query.
    // Java: com/google/devtools/build/lib/query2/query/output/StreamedFormatter.java:44 StreamedFormatter.createStreamCallback
    fn create_stream_callback(
        &self,
        out: OutputStream,
        options: &QueryOptions,
        env: &dyn AbstractBlazeQueryEnvironment,
    ) -> Box<dyn ThreadSafeOutputFormatterCallback<Target>>;

    /// Same as `create_stream_callback`, but intended to be used for outputting the
    /// already-computed result of a query.
    // Java: com/google/devtools/build/lib/query2/query/output/StreamedFormatter.java:52 StreamedFormatter.createPostFactoStreamCallback
    fn create_post_facto_stream_callback(
        &self,
        out: OutputStream,
        options: &QueryOptions,
        label_printer: &LabelPrinter,
    ) -> Box<dyn OutputFormatterCallback<Target>>;
}

/// The targets of `result` in the order `--order_output` asks for.
// Java: com/google/devtools/build/lib/query2/query/output/AbstractUnorderedFormatter.java:59 AbstractUnorderedFormatter.getOrderedTargets
pub fn get_ordered_targets(result: &TargetDigraph, options: &QueryOptions) -> Vec<Target> {
    if options.order_output == OrderOutput::FULL {
        // Get targets in total order, the difference here from topological ordering is the
        // sorting of nodes before post-order visitation (which ensures determinism at a time
        // cost).
        let ordering = |a: &TargetNode, b: &TargetNode| format_utils::target_ordering(&a.0, &b.0);
        result
            .get_topological_order_by(&ordering)
            .into_iter()
            .map(|n| result.get_label(n).0.clone())
            .collect()
    } else if options.order_output == OrderOutput::DEPS {
        // Get targets in topological order.
        result
            .get_topological_order()
            .into_iter()
            .map(|n| result.get_label(n).0.clone())
            .collect()
    } else {
        result
            .get_labels()
            .into_iter()
            .map(|t| t.0.clone())
            .collect()
    }
}

/// Java `TextOutputFormatterCallback`'s writer, `new BufferedWriter(new OutputStreamWriter(out))`,
/// flushed by `close`: three layers, each writing on to the next at its own flush points.
///
/// - `BufferedWriter` keeps up to 8,192 chars (UTF-16 code units) and hands them on when full and
///   on `flush`. Its buffer starts at the full size: the callback is made on a command thread,
///   which is a platform thread (GrpcServerImpl's cached thread pool), not a virtual one.
/// - `OutputStreamWriter` is a `StreamEncoder` with the default charset, ISO-8859-1 on Bazel's
///   server (`-Dfile.encoding=ISO-8859-1`), replacing what it cannot map with `?`: an internal
///   string leaves as its raw bytes, a char above U+00FF (or a surrogate pair) as one `?`. Its
///   byte buffer starts at 512 bytes and grows up to 8,192; it writes to the stream when the next
///   byte does not fit, and on `flush`.
/// - The stream is the command's (a 16 KiB `BufferedOutputStream`, see `doQuery`).
///
/// A failed write keeps what each layer had buffered, as the JDK does.
///
/// PORT: the JDK sources read are those of JDK 25.0.1 (Zulu 25.30); the oracle's server runs
/// 25.0.2.
// Java: com/google/devtools/build/lib/query2/query/output/TextOutputFormatterCallback.java:26 TextOutputFormatterCallback
// Java (JDK): java/io/BufferedWriter.java BufferedWriter
pub struct TextWriter {
    /// `cb[0..nextChar]` of the `BufferedWriter`.
    ///
    /// PORT: `cb`'s lock covers both layers: each call holds it from start to end, and `encoder`
    /// is only taken while `cb` is held, so the order is always `cb` then `encoder`. On the Java
    /// side only `Writer`'s stated contract is relied on: a writer's methods take the monitor of
    /// its `lock` field (java/io/Writer.java:154, JDK 25.0.2). Rust needs the locks because the
    /// callbacks sharing this writer are `Sync`.
    cb: Mutex<Vec<u16>>,
    encoder: Mutex<StreamEncoder>,
}

/// `BufferedWriter.DEFAULT_MAX_BUFFER_SIZE` (also its initial size on a platform thread).
const BUFFERED_WRITER_MAX_CHARS: usize = 8192;

impl TextWriter {
    // Java: com/google/devtools/build/lib/query2/query/output/TextOutputFormatterCallback.java:30 TextOutputFormatterCallback.<init>
    pub fn new(out: OutputStream) -> Self {
        TextWriter {
            cb: Mutex::new(Vec::with_capacity(BUFFERED_WRITER_MAX_CHARS)),
            encoder: Mutex::new(StreamEncoder::new(out)),
        }
    }

    /// Java `writer.append(s)`: `Writer.append(csq)` is `write(String.valueOf(csq))`.
    // Java (JDK): java/io/BufferedWriter.java BufferedWriter.write(String, int, int)
    pub fn append(&self, s: &str) -> std::io::Result<&Self> {
        let units: Vec<u16> = s.encode_utf16().collect();
        let mut cb = self.cb.lock();
        // growIfNeeded(len): the buffer is already at its maximum size.
        let (mut b, t) = (0, units.len());
        while b < t {
            let d = (BUFFERED_WRITER_MAX_CHARS - cb.len()).min(t - b);
            cb.extend_from_slice(&units[b..b + d]);
            b += d;
            if cb.len() >= BUFFERED_WRITER_MAX_CHARS {
                self.flush_buffer(&mut cb)?;
            }
        }
        Ok(self)
    }

    // Java (JDK): java/io/BufferedWriter.java BufferedWriter.flushBuffer
    fn flush_buffer(&self, cb: &mut Vec<u16>) -> std::io::Result<()> {
        if cb.is_empty() {
            return Ok(());
        }
        self.encoder.lock().write(cb)?;
        cb.clear();
        Ok(())
    }

    /// Java `writer.flush()` (`TextOutputFormatterCallback.close`).
    // Java: com/google/devtools/build/lib/query2/query/output/TextOutputFormatterCallback.java:36 TextOutputFormatterCallback.close
    // Java (JDK): java/io/BufferedWriter.java BufferedWriter.flush
    pub fn flush(&self) -> std::io::Result<()> {
        let mut cb = self.cb.lock();
        self.flush_buffer(&mut cb)?;
        self.encoder.lock().flush()
    }

    /// `flushBuffer()` of the `BufferedWriter` and then of its `OutputStreamWriter`: the chars
    /// and bytes they hold reach the stream, which is not flushed.
    // Java (JDK 25.0.1): java.base java/io/BufferedWriter.java:163 BufferedWriter.flushBuffer
    // Java (JDK 25.0.1): java.base java/io/OutputStreamWriter.java:178 OutputStreamWriter.flushBuffer
    // Java (JDK 25.0.1): java.base sun/nio/cs/StreamEncoder.java:98 StreamEncoder.flushBuffer
    pub fn flush_buffers(&self) -> std::io::Result<()> {
        let mut cb = self.cb.lock();
        self.flush_buffer(&mut cb)?;
        self.encoder.lock().impl_flush_buffer()
    }
}

/// `new PrintStream(out)`: no automatic flushing, the default charset (ISO-8859-1 on Bazel's
/// server; `out` is never a `PrintStream` here). `print(String)` hands the string through the
/// print stream's `BufferedWriter` and `OutputStreamWriter` and empties both, so each print
/// reaches `out` at once (in pieces of the encoder's buffer when it is long). An `IOException`
/// from `out` does not leave the print stream: it sets `trouble`, the bytes of that write are
/// dropped, and later prints write again; `checkError` flushes `out` and reports `trouble`.
///
/// PORT: Java catches `InterruptedIOException` apart and interrupts the thread again
/// (PrintStream.java:671-672, :544-545); the port's streams have no such error (`write_all`
/// retries `ErrorKind::Interrupted`), so every error sets `trouble`.
// Java (JDK 25.0.1): java.base java/io/PrintStream.java:108 PrintStream.<init>(boolean, OutputStream)
pub struct PrintStream {
    out: OutputStream,
    /// `textOut`, over `charOut`, over this print stream's own `write(byte[], int, int)`.
    text_out: TextWriter,
    trouble: Arc<AtomicBool>,
}

/// The print stream as the `OutputStream` of its `OutputStreamWriter`.
struct PrintStreamBytes {
    out: OutputStream,
    trouble: Arc<AtomicBool>,
}

impl Write for PrintStreamBytes {
    // Java (JDK 25.0.1): java.base java/io/PrintStream.java:535 PrintStream.write(byte[], int, int)
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.out.lock().write_all(buf).is_err() {
            self.trouble.store(true, Ordering::SeqCst);
        }
        Ok(buf.len())
    }

    // Java (JDK 25.0.1): java.base java/io/PrintStream.java:402 PrintStream.flush
    fn flush(&mut self) -> std::io::Result<()> {
        if self.out.lock().flush().is_err() {
            self.trouble.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
}

impl PrintStream {
    // Java (JDK 25.0.1): java.base java/io/PrintStream.java:137 PrintStream.<init>(OutputStream)
    pub fn new(out: OutputStream) -> Self {
        let trouble = Arc::new(AtomicBool::new(false));
        let bytes: OutputStream = Arc::new(Mutex::new(PrintStreamBytes {
            out: out.clone(),
            trouble: trouble.clone(),
        }));
        PrintStream {
            out,
            text_out: TextWriter::new(bytes),
            trouble,
        }
    }

    // Java (JDK 25.0.1): java.base java/io/PrintStream.java:837 PrintStream.print(String)
    // Java (JDK 25.0.1): java.base java/io/PrintStream.java:660 PrintStream.write(String)
    pub fn print(&self, s: &str) {
        if self
            .text_out
            .append(s)
            .and_then(|w| w.flush_buffers())
            .is_err()
        {
            self.trouble.store(true, Ordering::SeqCst);
        }
    }

    // Java (JDK 25.0.1): java.base java/io/PrintStream.java:402 PrintStream.flush
    pub fn flush(&self) {
        if self.out.lock().flush().is_err() {
            self.trouble.store(true, Ordering::SeqCst);
        }
    }

    // Java (JDK 25.0.1): java.base java/io/PrintStream.java:448 PrintStream.checkError
    pub fn check_error(&self) -> bool {
        self.flush();
        self.trouble.load(Ordering::SeqCst)
    }
}

/// `StreamEncoder.INITIAL_BYTE_BUFFER_CAPACITY`.
const STREAM_ENCODER_INITIAL_BYTE_BUFFER_CAPACITY: usize = 512;
/// `StreamEncoder.MAX_BYTE_BUFFER_CAPACITY`.
const STREAM_ENCODER_MAX_BYTE_BUFFER_CAPACITY: usize = 8192;

/// The `StreamEncoder` of an `OutputStreamWriter` with the ISO-8859-1 charset, whose encoder
/// replaces malformed input and unmappable characters with its replacement, `?`.
// Java (JDK): sun/nio/cs/StreamEncoder.java StreamEncoder
// Java (JDK): sun/nio/cs/ISO_8859_1.java ISO_8859_1.Encoder
struct StreamEncoder {
    out: OutputStream,
    /// `bb[0..position]`.
    bb: Vec<u8>,
    /// `bb.capacity()` (its limit while encoding).
    capacity: usize,
    /// `leftoverChar` while `haveLeftoverChar`: the first char of a surrogate pair.
    leftover_char: Option<u16>,
}

/// What `CharsetEncoder.encode` returns here (the REPLACE actions never report an error).
enum CoderResult {
    Underflow,
    Overflow,
}

impl StreamEncoder {
    fn new(out: OutputStream) -> StreamEncoder {
        StreamEncoder {
            out,
            bb: Vec::with_capacity(STREAM_ENCODER_INITIAL_BYTE_BUFFER_CAPACITY),
            capacity: STREAM_ENCODER_INITIAL_BYTE_BUFFER_CAPACITY,
            leftover_char: None,
        }
    }

    // Java (JDK): sun/nio/cs/StreamEncoder.java StreamEncoder.write(char[], int, int)
    fn write(&mut self, cbuf: &[u16]) -> std::io::Result<()> {
        if cbuf.is_empty() {
            return Ok(());
        }
        self.impl_write(cbuf)
    }

    // Java (JDK): sun/nio/cs/StreamEncoder.java StreamEncoder.flush
    fn flush(&mut self) -> std::io::Result<()> {
        self.impl_flush_buffer()?;
        self.out.lock().flush()
    }

    // Java (JDK): sun/nio/cs/StreamEncoder.java StreamEncoder.writeBytes
    fn write_bytes(&mut self) -> std::io::Result<()> {
        if !self.bb.is_empty() {
            self.out.lock().write_all(&self.bb)?;
        }
        self.bb.clear();
        Ok(())
    }

    /// `flushLeftoverChar(cb, false)` (the writer is flushed, never closed, so the end of input
    /// is never reached here).
    // Java (JDK): sun/nio/cs/StreamEncoder.java StreamEncoder.flushLeftoverChar
    fn flush_leftover_char(&mut self, cb: &[u16], cb_pos: &mut usize) -> std::io::Result<()> {
        let Some(leftover) = self.leftover_char else {
            return Ok(());
        };
        let mut lcb = vec![leftover];
        if *cb_pos < cb.len() {
            lcb.push(cb[*cb_pos]);
            *cb_pos += 1;
        }
        let mut lcb_pos = 0;
        while lcb_pos < lcb.len() {
            match self.encode(&lcb, &mut lcb_pos) {
                CoderResult::Underflow => {
                    if lcb_pos < lcb.len() {
                        let c = lcb[lcb_pos];
                        self.leftover_char = Some(c);
                        if *cb_pos < cb.len() {
                            lcb = vec![c, cb[*cb_pos]];
                            *cb_pos += 1;
                            lcb_pos = 0;
                            continue;
                        }
                        return Ok(());
                    }
                    break;
                }
                CoderResult::Overflow => {
                    self.write_bytes()?;
                    continue;
                }
            }
        }
        self.leftover_char = None;
        Ok(())
    }

    // Java (JDK): sun/nio/cs/StreamEncoder.java StreamEncoder.implWrite(CharBuffer)
    fn impl_write(&mut self, cb: &[u16]) -> std::io::Result<()> {
        let mut pos = 0;
        if self.leftover_char.is_some() {
            self.flush_leftover_char(cb, &mut pos)?;
        }
        self.grow_byte_buffer_if_needed(cb.len() - pos)?;
        while pos < cb.len() {
            match self.encode(cb, &mut pos) {
                CoderResult::Underflow => {
                    if cb.len() - pos == 1 {
                        // `leftoverChar = cb.get()`; the buffer is not read again.
                        self.leftover_char = Some(cb[pos]);
                    }
                    break;
                }
                CoderResult::Overflow => {
                    self.write_bytes()?;
                    continue;
                }
            }
        }
        Ok(())
    }

    // Java (JDK): sun/nio/cs/StreamEncoder.java StreamEncoder.growByteBufferIfNeeded
    fn grow_byte_buffer_if_needed(&mut self, len: usize) -> std::io::Result<()> {
        if self.capacity < STREAM_ENCODER_MAX_BYTE_BUFFER_CAPACITY {
            // len * Math.round(encoder.maxBytesPerChar()): ISO-8859-1's is 1.0.
            let new_cap = len.min(STREAM_ENCODER_MAX_BYTE_BUFFER_CAPACITY);
            if new_cap > self.capacity {
                self.impl_flush_buffer()?;
                self.bb = Vec::with_capacity(new_cap);
                self.capacity = new_cap;
            }
        }
        Ok(())
    }

    // Java (JDK): sun/nio/cs/StreamEncoder.java StreamEncoder.implFlushBuffer
    fn impl_flush_buffer(&mut self) -> std::io::Result<()> {
        if !self.bb.is_empty() {
            self.write_bytes()?;
        }
        Ok(())
    }

    /// `encoder.encode(src, bb, false)` with the REPLACE actions and the replacement `?`.
    // Java (JDK): java/nio/charset/CharsetEncoder.java CharsetEncoder.encode(CharBuffer, ByteBuffer, boolean)
    fn encode(&mut self, src: &[u16], pos: &mut usize) -> CoderResult {
        loop {
            // ISO_8859_1.Encoder.encodeArrayLoop
            let dlen = self.capacity - self.bb.len();
            let slen = src.len() - *pos;
            let len = dlen.min(slen);
            let ret = src[*pos..*pos + len]
                .iter()
                .take_while(|c| **c <= 0xFF)
                .count();
            self.bb
                .extend(src[*pos..*pos + ret].iter().map(|c| *c as u8));
            *pos += ret;
            // The length of the malformed or unmappable input to replace.
            let length = if ret != len {
                // Surrogate.Parser.parse
                let c = src[*pos];
                if is_high_surrogate(c) {
                    if src.len() - *pos < 2 {
                        return CoderResult::Underflow;
                    }
                    if is_low_surrogate(src[*pos + 1]) {
                        2
                    } else {
                        1
                    }
                } else {
                    1
                }
            } else if len < slen {
                return CoderResult::Overflow;
            } else {
                return CoderResult::Underflow;
            };
            // CodingErrorAction.REPLACE
            if self.capacity - self.bb.len() < 1 {
                return CoderResult::Overflow;
            }
            self.bb.push(b'?');
            *pos += length;
        }
    }
}

// Java (JDK): java/lang/Character.java Character.isHighSurrogate
fn is_high_surrogate(c: u16) -> bool {
    (0xD800..=0xDBFF).contains(&c)
}

// Java (JDK): java/lang/Character.java Character.isLowSurrogate
fn is_low_surrogate(c: u16) -> bool {
    (0xDC00..=0xDFFF).contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The oracle's `query //:all --output=label_kind` on the byte-strings workspace
    // (~/.cache/blaze/work/bytes-out/query_label_kind.txt) prints `//:fg_é` as its raw bytes
    // 66 67 5F C3 A9, and `--output=build` prints the byte FF of `"é\377"` as FF: the writer
    // encodes the internal string's chars as Latin-1.
    #[test]
    fn text_writer_writes_internal_strings_as_raw_bytes() {
        let buffer = Arc::new(Mutex::new(Vec::<u8>::new()));
        let out: OutputStream = buffer.clone();
        let writer = TextWriter::new(out);
        writer
            .append("//:fg_\u{c3}\u{a9}")
            .unwrap()
            .append(" \u{c3}\u{a9}\u{f0}\u{9f}\u{90}\u{b7}\u{ff}\n")
            .unwrap();
        writer.flush().unwrap();
        assert_eq!(
            &*buffer.lock(),
            b"//:fg_\xc3\xa9 \xc3\xa9\xf0\x9f\x90\xb7\xff\n"
        );
    }

    // A Unicode char above U+00FF (only a Java literal can hold one) becomes '?' in the
    // default-charset writer.
    #[test]
    fn text_writer_replaces_chars_above_latin1() {
        let buffer = Arc::new(Mutex::new(Vec::<u8>::new()));
        let out: OutputStream = buffer.clone();
        let writer = TextWriter::new(out);
        writer.append("a\u{1f437}b").unwrap();
        writer.flush().unwrap();
        assert_eq!(&*buffer.lock(), b"a?b");
    }

    /// A stream that records the size of each write.
    struct RecordingStream(Arc<Mutex<Vec<usize>>>);

    impl Write for RecordingStream {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().push(buf.len());
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn writes_of(appends: &[usize]) -> Vec<usize> {
        let writes = Arc::new(Mutex::new(Vec::new()));
        let out: OutputStream = Arc::new(Mutex::new(RecordingStream(writes.clone())));
        let writer = TextWriter::new(out);
        for n in appends {
            writer.append(&"a".repeat(*n)).unwrap();
        }
        assert!(writes.lock().is_empty() || appends.iter().sum::<usize>() >= 16384);
        writer.flush().unwrap();
        std::mem::take(&mut *writes.lock())
    }

    // BufferedWriter hands on 8,192 chars when full; StreamEncoder keeps a full 8,192-byte
    // buffer until the next byte does not fit, so the stream sees each 8,192 bytes one hand-on
    // later, and the rest on flush (JDK 25 BufferedWriter.write(String, int, int),
    // StreamEncoder.implWrite).
    #[test]
    fn text_writer_hands_on_8192_bytes_a_buffer_late() {
        assert_eq!(writes_of(&[20000]), vec![8192, 8192, 3616]);
        assert_eq!(writes_of(&[8192]), vec![8192]);
        assert_eq!(writes_of(&[8191, 1, 8192, 1]), vec![8192, 8192, 1]);
    }

    // Below 8,192 chars nothing reaches the stream before flush; the encoder's buffer grows from
    // 512 bytes to the length handed on (StreamEncoder.growByteBufferIfNeeded).
    #[test]
    fn text_writer_writes_short_output_on_flush() {
        assert_eq!(writes_of(&[3]), vec![3]);
        assert_eq!(writes_of(&[300, 300]), vec![600]);
        assert_eq!(writes_of(&[]), Vec::<usize>::new());
    }

    /// A stream whose writes all fail with EPIPE, counting the attempts.
    struct BrokenStream(Arc<Mutex<usize>>);

    impl Write for BrokenStream {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            *self.0.lock() += 1;
            Err(std::io::Error::from_raw_os_error(32))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    // The append that makes the encoder write fails, and every later append fails again
    // without growing the buffers: each layer keeps what it had (BufferedWriter's nextChar and
    // StreamEncoder's bb are reset only after a successful write).
    #[test]
    fn text_writer_fails_at_the_write_and_keeps_its_buffers() {
        let attempts = Arc::new(Mutex::new(0));
        let out: OutputStream = Arc::new(Mutex::new(BrokenStream(attempts.clone())));
        let writer = TextWriter::new(out);
        writer.append(&"a".repeat(16383)).unwrap();
        assert_eq!(*attempts.lock(), 0);
        let e = writer.append("bb").err().expect("the write fails");
        assert_eq!(e.raw_os_error(), Some(32));
        assert_eq!(*attempts.lock(), 1);
        assert_eq!(writer.cb.lock().len(), BUFFERED_WRITER_MAX_CHARS);
        assert_eq!(
            writer.encoder.lock().bb.len(),
            STREAM_ENCODER_MAX_BYTE_BUFFER_CAPACITY
        );
        assert!(writer.append("c").is_err());
        assert_eq!(*attempts.lock(), 2);
        assert!(writer.flush().is_err());
    }

    // PrintStream.write(String) empties textOut and charOut after each print (JDK 25.0.1
    // PrintStream.java:660), so every print reaches the stream at once; a long one goes in the
    // encoder's 8,192-byte pieces.
    #[test]
    fn print_stream_writes_each_print_at_once() {
        let writes = Arc::new(Mutex::new(Vec::new()));
        let out: OutputStream = Arc::new(Mutex::new(RecordingStream(writes.clone())));
        let print_stream = PrintStream::new(out);
        print_stream.print("0 //a:b\n");
        assert_eq!(*writes.lock(), vec![8]);
        print_stream.print("1 //a:c\n");
        assert_eq!(*writes.lock(), vec![8, 8]);
        print_stream.print(&"a".repeat(20000));
        assert_eq!(*writes.lock(), vec![8, 8, 8192, 8192, 3616]);
        assert!(!print_stream.check_error());
    }

    // A failed write sets `trouble` inside PrintStream.write(byte[], int, int) (JDK 25.0.1
    // PrintStream.java:535); the encoder then drops those bytes, so the next print writes only
    // its own, and checkError reports the error.
    #[test]
    fn print_stream_keeps_going_after_a_failed_write() {
        let attempts = Arc::new(Mutex::new(0));
        let out: OutputStream = Arc::new(Mutex::new(BrokenStream(attempts.clone())));
        let print_stream = PrintStream::new(out);
        print_stream.print("a");
        assert_eq!(*attempts.lock(), 1);
        print_stream.print("b");
        assert_eq!(*attempts.lock(), 2);
        assert!(print_stream.text_out.cb.lock().is_empty());
        assert!(print_stream.text_out.encoder.lock().bb.is_empty());
        assert!(print_stream.check_error());
    }

    /// A stream that accepts writes and fails to flush.
    struct UnflushableStream;

    impl Write for UnflushableStream {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::from_raw_os_error(28))
        }
    }

    // checkError flushes `out` first (JDK 25.0.1 PrintStream.java:448), and a failed flush
    // sets `trouble` (:402).
    #[test]
    fn print_stream_check_error_flushes_out() {
        let out: OutputStream = Arc::new(Mutex::new(UnflushableStream));
        let print_stream = PrintStream::new(out);
        print_stream.print("0 //a:b\n");
        assert!(print_stream.check_error());
    }

    // A surrogate pair split by BufferedWriter's hand-on stays with the encoder as its leftover
    // char and becomes one `?` with the next hand-on (StreamEncoder.flushLeftoverChar).
    #[test]
    fn text_writer_joins_a_surrogate_pair_split_across_hand_ons() {
        let buffer = Arc::new(Mutex::new(Vec::<u8>::new()));
        let out: OutputStream = buffer.clone();
        let writer = TextWriter::new(out);
        writer.append(&"a".repeat(8191)).unwrap();
        writer.append("\u{1f437}b").unwrap();
        writer.flush().unwrap();
        let bytes = buffer.lock();
        assert_eq!(bytes.len(), 8193);
        assert_eq!(&bytes[8190..], b"a?b");
    }
}
