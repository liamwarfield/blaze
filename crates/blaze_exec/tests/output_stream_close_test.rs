//! Blaze tests (no Java test behind them) for the closable output stream at the plain
//! `getOutputStream` sites of this crate: where Java closes the file's stream (and so can raise
//! the close's `IOException`), the port reports the close's error too. The failing close comes
//! from a `FaultInjectingFileSystem` over an `InMemoryFileSystem`.

use std::io::{self, Write};
use std::sync::Arc;

use blaze_exec::analysis::actions::file_system_utils::create_empty_file;
use blaze_exec::util::file_out_err::FileOutErr;
use blaze_vfs::testing::{FaultInjectingFileSystem, Hooks};
use blaze_vfs::{
    DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, OutputStream,
};

/// The injected failure: `new IOException("oh no!")`, as the tests of `FileWriteStrategyTest`
/// make it.
fn injected_exception() -> io::Error {
    io::Error::other("oh no!")
}

/// A file stream whose writes succeed and whose `close()` throws the injected failure.
struct FailingCloseStream;

impl Write for FailingCloseStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl OutputStream for FailingCloseStream {
    fn close(self: Box<Self>) -> io::Result<()> {
        Err(injected_exception())
    }
}

/// A file system on which opening `failing_path` for writing gives a [`FailingCloseStream`].
fn file_system_with_failing_close(failing_path: &'static str) -> FileSystemRef {
    let hooks = Hooks {
        get_output_stream_for_close: Some(Box::new(
            move |path: &str, _append: bool, _internal: bool| {
                (path == failing_path).then(|| {
                    let stream: Box<dyn OutputStream> = Box::new(FailingCloseStream);
                    Ok(stream)
                })
            },
        )),
        ..Default::default()
    };
    let file_system: FileSystemRef = FaultInjectingFileSystem::new(
        Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256)),
        hooks,
    );
    file_system
        .get_path("/out")
        .create_directory_and_parents()
        .unwrap();
    file_system
}

/// `FileRecordingOutputStream.close()` closes the file's stream and throws what that close
/// throws.
// Java: com/google/devtools/build/lib/util/io/FileOutErr.java:538 FileOutErr.FileRecordingOutputStream.close
#[test]
fn blaze_only_file_out_err_close_reports_the_close_error() {
    let file_system = file_system_with_failing_close("/out/stdout");
    let out_err = FileOutErr::new(
        file_system.get_path("/out/stdout"),
        file_system.get_path("/out/stderr"),
    );
    out_err.write_out(b"hello").unwrap();

    let e = out_err.close().unwrap_err();

    assert_eq!(e.to_string(), "oh no!");
}

/// After a close, the stream is a closed `FileOutputStream`: closing it again does nothing.
// Java: com/google/devtools/build/lib/util/io/FileOutErr.java:538 FileOutErr.FileRecordingOutputStream.close
#[test]
fn blaze_only_file_out_err_second_close_does_nothing() {
    let file_system = file_system_with_failing_close("/out/stdout");
    let out_err = FileOutErr::new(
        file_system.get_path("/out/stdout"),
        file_system.get_path("/out/stderr"),
    );
    out_err.write_out(b"hello").unwrap();
    out_err.close().unwrap_err();

    out_err.close().unwrap();
}

/// `createEmptyFile` is `getOutputStream().close()`: the close's error is thrown.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:285 FileSystemUtils.createEmptyFile
#[test]
fn blaze_only_create_empty_file_reports_the_close_error() {
    let file_system = file_system_with_failing_close("/out/empty");

    let e = create_empty_file(&file_system.get_path("/out/empty")).unwrap_err();

    assert_eq!(e.to_string(), "oh no!");
}
