//! `com.google.devtools.build.lib.util.io` (the parts ported here).

pub mod timestamp_granularity_monitor;

/// `IOException.getMessage()` of an exception the JDK raised from an OS error: the `strerror`
/// text alone. A `FileOutputStream` write that fails (the BEP file transport's
/// `BufferedOutputStream` over `Path.getOutputStream`) throws `IOException` through
/// `JNU_ThrowIOExceptionWithLastError(env, "Write error")`, whose message is the last error's
/// text, with no prefix or errno; the oracle prints "Unable to write all BEP events to file due
/// to 'No space left on device'" for `--build_event_binary_file=/dev/full`. `std`'s `Display`
/// appends ` (os error <n>)`, which is dropped here. An error that is not an OS error keeps the
/// message Blaze gave it.
// Java: (JDK native) java.base/share/native/libjava/io_util.c writeBytes, jni_util.c JNU_ThrowIOExceptionWithLastError
pub fn io_exception_message(e: &std::io::Error) -> String {
    let text = e.to_string();
    match text.rfind(" (os error ") {
        Some(i) if e.raw_os_error().is_some() => text[..i].to_owned(),
        _ => text,
    }
}

/// The text of `java.nio.file.Path.of(input)` on the server's Unix file system
/// (`Path.toString()`): `UnixPath` normalises the input at construction: each run of `/`
/// becomes one, and a trailing `/` is removed unless the path is the root. `.` and `..` are
/// kept, and the empty path stays empty.
///
/// PORT: a NUL character, which makes `normalizeAndCheck` throw `InvalidPathException`, is the
/// caller's to reject; this is only the normalisation.
// Java (JDK): java.base/unix/classes/sun/nio/fs/UnixPath.java UnixPath.normalizeAndCheck, UnixPath.normalize
pub fn unix_path_normalize(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut previous = '\0';
    for c in input.chars() {
        if !(c == '/' && previous == '/') {
            out.push(c);
        }
        previous = c;
    }
    if out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Path.of(input).toString()` on the oracle's JDK 25.0.2 (work/sweep-2/ioerr-probe,
    /// PathProbe.java, path-oracle-jdk.txt).
    #[test]
    fn unix_path_normalize_is_the_jdk_unix_path_text() {
        for (input, want) in [
            ("a//b", "a/b"),
            ("a/", "a"),
            ("a///b//", "a/b"),
            ("/", "/"),
            ("//", "/"),
            ("///a", "/a"),
            ("", ""),
            ("./a/../b/.", "./a/../b/."),
        ] {
            assert_eq!(unix_path_normalize(input), want, "{input:?}");
        }
    }

    #[test]
    fn io_exception_message_of_an_os_error_is_its_strerror_text() {
        // ENOSPC, as a write to /dev/full raises it.
        let e = std::io::Error::from_raw_os_error(28);
        assert_eq!(io_exception_message(&e), "No space left on device");
        let e = std::io::Error::from_raw_os_error(2);
        assert_eq!(io_exception_message(&e), "No such file or directory");
    }

    #[test]
    fn io_exception_message_of_another_error_is_its_message() {
        let e = std::io::Error::other("Task was cancelled. (os error 28)");
        assert_eq!(
            io_exception_message(&e),
            "Task was cancelled. (os error 28)"
        );
    }
}
