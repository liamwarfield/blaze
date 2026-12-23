//! Port of `lib/util/io/AsynchronousMessageOutputStream.java`.

use std::io::{self, BufWriter, Write};
use std::marker::PhantomData;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;

use blaze_protos::JavaMessage;
use blaze_util::uncaught_exception::panic_message;
use blaze_vfs::Path;
use parking_lot::Mutex;

use super::{FlushingOutputStream, MessageOutputStream, OutputStream};

/// State shared with the writer thread.
struct Shared {
    /// `closeFuture.isDone()`.
    close_done: AtomicBool,
    /// `exception.get() != null`.
    exception_set: AtomicBool,
    /// The outcome of `closeFuture`; the first failure wins (`SettableFuture.setException` on a
    /// done future is a no-op).
    close_result: Mutex<Option<Result<(), Failure>>>,
}

/// The cause of a failed `closeFuture`. An `io::Error` and a panic payload are not `Clone`, so
/// each keeps what `close` needs to raise it again on every call.
enum Failure {
    /// An `IOException`: its kind and message.
    Io(io::ErrorKind, String),
    /// A `RuntimeException`: a panic of the stream, with its message.
    Unchecked(String),
}

impl Failure {
    fn of_io(e: io::Error) -> Failure {
        Failure::Io(e.kind(), e.to_string())
    }
}

/// An output stream supporting asynchronous writes of length-delimited protocol buffer messages,
/// backed by a file. Thread-safe.
///
/// The `LinkedBlockingDeque` of Java is an unbounded channel; the `POISON_PILL` is the
/// disconnection of the channel's sender.
// Java: com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStream.java:40 AsynchronousMessageOutputStream
pub struct AsynchronousMessageOutputStream<T> {
    sender: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    writer_thread: Mutex<Option<thread::JoinHandle<()>>>,
    shared: Arc<Shared>,
    _marker: PhantomData<fn(&T)>,
}

impl<T: JavaMessage> AsynchronousMessageOutputStream<T> {
    /// `new AsynchronousMessageOutputStream(Path)`: a 100 kB buffered stream to the file.
    // Java: com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStream.java:52 AsynchronousMessageOutputStream.<init>
    pub fn new_for_path(path: &Path) -> io::Result<AsynchronousMessageOutputStream<T>> {
        Ok(Self::new(
            path.get_path_string(),
            Box::new(FlushingOutputStream(BufWriter::with_capacity(
                // Use a buffer of 100 kByte, scientifically chosen at random.
                100000,
                path.get_output_stream()?,
            ))),
        ))
    }

    /// `new AsynchronousMessageOutputStream(String name, OutputStream out)`.
    // Java: com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStream.java:59 AsynchronousMessageOutputStream.<init>
    pub fn new(name: &str, mut out: Box<dyn OutputStream>) -> AsynchronousMessageOutputStream<T> {
        let (sender, receiver) = mpsc::channel::<Vec<u8>>();
        let shared = Arc::new(Shared {
            close_done: AtomicBool::new(false),
            exception_set: AtomicBool::new(false),
            close_result: Mutex::new(None),
        });
        let thread_shared = Arc::clone(&shared);
        let writer_thread = thread::Builder::new()
            .name(format!("async-file-writer:{name}"))
            .spawn(move || {
                let write_loop = panic::catch_unwind(AssertUnwindSafe(|| -> io::Result<()> {
                    while let Ok(data) = receiver.recv() {
                        out.write_all(&data)?;
                    }
                    Ok(())
                }));
                // catch (Exception e): exception.set(e); closeFuture.setException(e).
                // Java: com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStream.java:70 AsynchronousMessageOutputStream.<init>
                let write_failure = match write_loop {
                    Ok(Ok(())) => None,
                    Ok(Err(e)) => Some(Failure::of_io(e)),
                    Err(payload) => Some(Failure::Unchecked(panic_message(&*payload))),
                };
                if let Some(failure) = write_failure {
                    thread_shared.exception_set.store(true, Ordering::SeqCst);
                    *thread_shared.close_result.lock() = Some(Err(failure));
                    thread_shared.close_done.store(true, Ordering::SeqCst);
                }
                // finally: out.close(), then closeFuture.set(null) or setException(e); both are
                // no-ops when a write failure completed the future already.
                // Java: com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStream.java:73 AsynchronousMessageOutputStream.<init>
                let close_outcome = match panic::catch_unwind(AssertUnwindSafe(move || out.close()))
                {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(e)) => Err(Failure::of_io(e)),
                    Err(payload) => Err(Failure::Unchecked(panic_message(&*payload))),
                };
                let mut close_result = thread_shared.close_result.lock();
                if close_result.is_none() {
                    *close_result = Some(close_outcome);
                }
                drop(close_result);
                thread_shared.close_done.store(true, Ordering::SeqCst);
            })
            .expect("failed to start the async-file-writer thread");
        AsynchronousMessageOutputStream {
            sender: Mutex::new(Some(sender)),
            writer_thread: Mutex::new(Some(writer_thread)),
            shared,
            _marker: PhantomData,
        }
    }

    /// Writes a protocol buffer message in the same format as `MessageLite.writeDelimitedTo`.
    ///
    /// The writes are guaranteed to land in the output file in the same order that they were
    /// called; however, some writes may fail, leaving the file partially corrupted. In case a
    /// write fails, an error will be propagated in close, but remaining writes will be allowed to
    /// continue.
    // Java: com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStream.java:96 AsynchronousMessageOutputStream.write
    pub fn write(&self, m: &T) {
        if self.shared.close_done.load(Ordering::SeqCst) {
            if self.shared.exception_set.load(Ordering::SeqCst) {
                // There was a previous write failure. Silently return without doing anything.
                return;
            } else {
                // Attempted to write after closing.
                panic!("IllegalStateException");
            }
        }

        let size = m.get_serialized_size();
        let mut bos = Vec::with_capacity(size + 5);
        m.write_delimited_to(&mut bos);

        // Java enqueues even after the poison pill (and the entry is never written); a closed
        // channel drops it the same way.
        if let Some(sender) = self.sender.lock().as_ref() {
            let _ = sender.send(bos);
        }
    }

    /// Closes the stream and blocks until all pending writes are completed.
    ///
    /// Returns an error if any of the writes or the close itself have failed with an I/O error;
    /// a panic of the stream (Java's `RuntimeException`) is raised again here.
    // Java: com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStream.java:129 AsynchronousMessageOutputStream.close
    pub fn close(&self) -> io::Result<()> {
        // closeAsync(): the poison pill (the close future is the writer thread joined below; no
        // other caller at the pin uses closeAsync).
        // Java: com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStream.java:146 AsynchronousMessageOutputStream.closeAsync
        self.sender.lock().take();
        let handle = self.writer_thread.lock().take();
        if let Some(handle) = handle
            && handle.join().is_err()
        {
            return Err(io::Error::other("async-file-writer thread panicked"));
        }
        // Throwables.throwIfInstanceOf(cause, IOException.class), then RuntimeException.class.
        // Java: com/google/devtools/build/lib/util/io/AsynchronousMessageOutputStream.java:134 AsynchronousMessageOutputStream.close
        let unchecked = match &*self.shared.close_result.lock() {
            Some(Err(Failure::Io(kind, message))) => {
                return Err(io::Error::new(*kind, message.clone()));
            }
            Some(Err(Failure::Unchecked(message))) => message.clone(),
            _ => return Ok(()),
        };
        panic::resume_unwind(Box::new(unchecked))
    }
}

impl<T: JavaMessage> MessageOutputStream<T> for AsynchronousMessageOutputStream<T> {
    fn write(&mut self, m: &T) -> io::Result<()> {
        AsynchronousMessageOutputStream::write(self, m);
        Ok(())
    }

    fn close(&mut self) -> io::Result<()> {
        AsynchronousMessageOutputStream::close(self)
    }
}

impl<T> Drop for AsynchronousMessageOutputStream<T> {
    fn drop(&mut self) {
        // PORT: Java leaves the writer thread blocked on the queue forever when a stream is never
        // closed; disconnecting lets it finish the pending writes and exit.
        self.sender.get_mut().take();
    }
}
