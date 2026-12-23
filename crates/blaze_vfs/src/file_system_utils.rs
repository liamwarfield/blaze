//! Port of the parts of `lib/vfs/FileSystemUtils.java` that have no other home in Blaze: the
//! working directory, the ISO-8859-1 line writers and the read of a file of known size.
//!
//! PORT: Java's `FileSystemUtils` is one class; Blaze's ports of its other methods sit next to
//! their callers (see the `FileSystemUtils.java` markers across the crates).

use std::fmt;
use std::io::{self, Read, Write};

use blaze_util::string_encoding::{latin1_encode_lossy, platform_to_internal};

use crate::file_system::{FileSystemExt, FileSystemRef};
use crate::path::Path;
use crate::path_fragment::PathFragment;

/// Returns the current working directory (Java's system property `user.dir`) as a path of `fs`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:245 FileSystemUtils.getWorkingDirectory
pub fn get_working_directory(fs: &FileSystemRef) -> Path {
    fs.get_path_fragment(&get_working_directory_fragment())
}

/// Returns the current working directory (Java's system property `user.dir`, "/" when it is not
/// set), reencoded from the platform encoding to the internal representation.
///
/// PORT: `user.dir` is the working directory of the JVM; here it is the process's working
/// directory, read when called.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:253 FileSystemUtils.getWorkingDirectory
pub fn get_working_directory_fragment() -> PathFragment {
    match std::env::current_dir() {
        Ok(cwd) => PathFragment::create(&platform_to_internal(cwd.as_os_str())),
        Err(_) => PathFragment::create("/"),
    }
}

/// Writes lines to `file` using ISO-8859-1 encoding.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:674 FileSystemUtils.writeIsoLatin1
pub fn write_iso_latin1(file: &Path, lines: &[&str]) -> io::Result<()> {
    write_lines_as_iso_latin1(file, lines, false)
}

/// Appends lines to `file` using ISO-8859-1 encoding.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:682 FileSystemUtils.appendIsoLatin1
pub fn append_iso_latin1(file: &Path, lines: &[&str]) -> io::Result<()> {
    write_lines_as_iso_latin1(file, lines, true)
}

/// `writeLinesAs` / `appendLinesAs` with `ISO_8859_1`: creates the parent directories, then
/// writes every line followed by '\n' (a char above U+00FF becomes '?', as the charset's
/// encoder does).
///
/// PORT: Java's two methods take any charset; their only Blaze callers here write ISO-8859-1.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:723 FileSystemUtils.writeLinesAs
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:731 FileSystemUtils.appendLinesAs
fn write_lines_as_iso_latin1(file: &Path, lines: &[&str], append: bool) -> io::Result<()> {
    if let Some(parent) = file.get_parent_directory() {
        parent.create_directory_and_parents()?;
    }
    let mut out = file.get_output_stream_with(append, false)?;
    for line in lines {
        out.write_all(&latin1_encode_lossy(line))?;
        out.write_all(b"\n")?;
    }
    out.flush()
}

/// Reads the contents of `path`, which must be exactly `file_size` bytes long.
///
/// The check is meant to catch a file system that returns truncated contents, or a file that
/// was truncated or appended to concurrently: fewer bytes is a [`ShortReadIOException`], more a
/// [`LongReadIOException`].
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:868 FileSystemUtils.readWithKnownFileSize
pub fn read_with_known_file_size(path: &Path, file_size: i64) -> io::Result<Vec<u8>> {
    assert!(
        file_size >= 0,
        "IllegalArgumentException: fileSize needs to be >=0, but it is {file_size}"
    );
    if file_size > i32::MAX as i64 {
        return Err(io::Error::other(
            "Cannot read file with size larger than 2GB",
        ));
    }
    let size = file_size as usize;
    let mut bytes = vec![0u8; size];
    let mut input = io::BufReader::new(path.get_input_stream()?);
    // ByteStreams.read: reads until `size` bytes or the end of the stream.
    let mut read = 0;
    while read < size {
        match input.read(&mut bytes[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    if read != size {
        return Err(io::Error::other(ShortReadIOException {
            path: path.get_path_string().to_owned(),
            file_size: size as i32,
            num_bytes_read: read as i32,
        }));
    }
    let mut eof = [0u8; 1];
    let more = loop {
        match input.read(&mut eof) {
            Ok(n) => break n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    };
    if more != 0 {
        return Err(io::Error::other(LongReadIOException {
            path: path.get_path_string().to_owned(),
            file_size: size as i32,
        }));
    }
    Ok(bytes)
}

/// The error of [`read_with_known_file_size`] when fewer bytes than expected are read. Carried
/// as the inner error of an [`io::Error`]; detect it with [`ShortReadIOException::is`].
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:829 FileSystemUtils.ShortReadIOException
#[derive(Debug, Clone)]
pub struct ShortReadIOException {
    pub path: String,
    pub file_size: i32,
    pub num_bytes_read: i32,
}

impl ShortReadIOException {
    /// Whether `e` is a `ShortReadIOException`.
    pub fn is(e: &io::Error) -> bool {
        e.get_ref()
            .is_some_and(|r| r.downcast_ref::<ShortReadIOException>().is_some())
    }
}

impl fmt::Display for ShortReadIOException {
    // Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:834 ShortReadIOException.<init>
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Unexpected short read from file '{}' (expected {}, got {} bytes)",
            self.path, self.file_size, self.num_bytes_read
        )
    }
}

impl std::error::Error for ShortReadIOException {}

/// The error of [`read_with_known_file_size`] when more bytes than expected could be read.
/// Carried as the inner error of an [`io::Error`]; detect it with [`LongReadIOException::is`].
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:847 FileSystemUtils.LongReadIOException
#[derive(Debug, Clone)]
pub struct LongReadIOException {
    pub path: String,
    pub file_size: i32,
}

impl LongReadIOException {
    /// Whether `e` is a `LongReadIOException`.
    pub fn is(e: &io::Error) -> bool {
        e.get_ref()
            .is_some_and(|r| r.downcast_ref::<LongReadIOException>().is_some())
    }
}

impl fmt::Display for LongReadIOException {
    // Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:851 LongReadIOException.<init>
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "File '{}' is unexpectedly longer than {} bytes)",
            self.path, self.file_size
        )
    }
}

impl std::error::Error for LongReadIOException {}
