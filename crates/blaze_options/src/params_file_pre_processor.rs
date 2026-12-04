//! Port of `ParamsFilePreProcessor`, `UnquotedParamsFilePreProcessor` and
//! `ShellQuotedParamsFilePreProcessor` (`com.google.devtools.common.options`): the
//! [`ArgsPreProcessor`]s that replace an argument list made of one `@<path>` with the arguments
//! of that params file.
//!
//! Java reads the file through a `java.nio.file.FileSystem`; here that is a [`NioFileSystem`],
//! which resolves a relative path against its working directory (the default file system's is
//! the process's). The path text in messages is Java's `UnixPath.toString`: the argument with
//! repeated slashes collapsed and a trailing slash dropped.
//!
//! The file is decoded as UTF-8 (Java's `UTF_8` decoder reports malformed input), and the
//! arguments are the decoded (Unicode) strings, as Java's are.
// Java: com/google/devtools/common/options/ParamsFilePreProcessor.java:31 ParamsFilePreProcessor

use std::path::PathBuf;

use crate::exception::OptionsParsingException;
use crate::parser::{ArgAndFallbackData, ArgsPreProcessor};

// Java: com/google/devtools/common/options/ParamsFilePreProcessor.java:33 ParamsFilePreProcessor.ERROR_MESSAGE_FORMAT
/// `"Error reading params file: %s %s"`.
pub fn error_message(path: &impl std::fmt::Display, cause: &str) -> String {
    format!("Error reading params file: {path} {cause}")
}

// Java: com/google/devtools/common/options/ParamsFilePreProcessor.java:35 ParamsFilePreProcessor.TOO_MANY_ARGS_ERROR_MESSAGE_FORMAT
/// `"A params file must be the only argument: %s"`, with Java's `List.toString` of `args`.
pub fn too_many_args_error_message(args: &[String]) -> String {
    format!(
        "A params file must be the only argument: [{}]",
        args.join(", ")
    )
}

// Java: com/google/devtools/common/options/ParamsFilePreProcessor.java:38 ParamsFilePreProcessor.UNFINISHED_QUOTE_MESSAGE_FORMAT
/// `"Unfinished quote %s at %s"`.
pub fn unfinished_quote_message(quote: &str, position: i64) -> String {
    format!("Unfinished quote {quote} at {position}")
}

/// The `java.nio.file.FileSystem` a params file is read from.
#[derive(Clone, Debug)]
pub struct NioFileSystem {
    working_directory: PathBuf,
}

impl NioFileSystem {
    /// `FileSystems.getDefault()`: relative paths are resolved against the process's working
    /// directory when the file is opened.
    pub fn get_default() -> NioFileSystem {
        NioFileSystem {
            working_directory: PathBuf::new(),
        }
    }

    /// A file system whose relative paths resolve against `working_directory` (Jimfs's
    /// working directory in Java's tests).
    pub fn with_working_directory(working_directory: impl Into<PathBuf>) -> NioFileSystem {
        NioFileSystem {
            working_directory: working_directory.into(),
        }
    }

    /// `getPath(first)`.
    ///
    /// Panics with Java's `InvalidPathException` for a NUL character (`UnixPath.checkNotNul`).
    // Java (JDK): sun/nio/fs/UnixPath.java UnixPath.normalizeAndCheck
    pub fn get_path(&self, input: &str) -> NioPath {
        if input.contains('\0') {
            panic!("java.nio.file.InvalidPathException: Nul character not allowed: {input}");
        }
        let mut text = String::with_capacity(input.len());
        let mut previous = '\0';
        for c in input.chars() {
            if !(c == '/' && previous == '/') {
                text.push(c);
            }
            previous = c;
        }
        if text.len() > 1 && text.ends_with('/') {
            text.pop();
        }
        let resolved = self
            .working_directory
            .join(&*blaze_util::string_encoding::internal_to_platform(&text));
        NioPath { text, resolved }
    }
}

/// A `java.nio.file.Path` of a [`NioFileSystem`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NioPath {
    /// `toString()`.
    text: String,
    /// The file the path names.
    resolved: PathBuf,
}

impl std::fmt::Display for NioPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl NioPath {
    /// The file the path names.
    pub fn as_path(&self) -> &std::path::Path {
        &self.resolved
    }

    /// `Files.newBufferedReader(path, UTF_8)` read to the end: the file's text, or the
    /// `IOException`'s message.
    ///
    /// PORT: the messages are the JDK's: `NoSuchFileException` and `AccessDeniedException` carry
    /// the path, any other error opening the file is a `FileSystemException` ("<path>: <reason>"),
    /// a read error is the OS error text, and malformed UTF-8 is `MalformedInputException`
    /// ("Input length = <n>"). A malformed sequence is reported however far the reader got
    /// before it, since every reader here reads to the end of the file.
    // Java (JDK): sun/nio/fs/UnixException.java UnixException.translateToIOException
    fn read_utf8(&self) -> Result<String, String> {
        use std::io::Read;
        let mut file = match std::fs::File::open(&self.resolved) {
            Ok(file) => file,
            Err(e) => {
                return Err(match e.kind() {
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
                        self.text.clone()
                    }
                    _ => format!("{}: {}", self.text, os_error_text(&e)),
                });
            }
        };
        let mut bytes = Vec::new();
        if let Err(e) = file.read_to_end(&mut bytes) {
            return Err(os_error_text(&e));
        }
        let len = bytes.len();
        match String::from_utf8(bytes) {
            Ok(text) => Ok(text),
            Err(e) => {
                let e = e.utf8_error();
                Err(match e.error_len() {
                    Some(n) => format!("Input length = {n}"),
                    // A sequence cut off by the end of the file: the decoder reports the bytes
                    // left over.
                    // Java (JDK): sun/nio/cs/StreamDecoder.java StreamDecoder.implRead
                    None => format!("Input length = {}", len - e.valid_up_to()),
                })
            }
        }
    }
}

/// The JDK's text of an errno (`strerror`): Rust's text without its " (os error N)".
fn os_error_text(e: &std::io::Error) -> String {
    let text = e.to_string();
    match (e.raw_os_error(), text.rfind(" (os error ")) {
        (Some(_), Some(i)) => text[..i].to_string(),
        _ => text,
    }
}

/// The `parse` of a [`ParamsFilePreProcessor`]: the params file's argument tokens, or the
/// message of the `IOException` or `RuntimeException` it threw.
// Java: com/google/devtools/common/options/ParamsFilePreProcessor.java:84 ParamsFilePreProcessor.parse
pub trait ParamsFileParser: Send + Sync {
    fn parse(&self, params_file: &NioPath) -> Result<Vec<String>, String>;
}

/// Defines an [`ArgsPreProcessor`] that will determine if the arguments list contains a "params"
/// file that contains a list of options to be parsed.
///
/// Params files are used when the argument list of `Option` exceed the shells commandline
/// length. A params file argument is defined as a path starting with @. It will also be the only
/// entry in an argument list.
// Java: com/google/devtools/common/options/ParamsFilePreProcessor.java:31 ParamsFilePreProcessor
pub struct ParamsFilePreProcessor<P: ParamsFileParser> {
    fs: NioFileSystem,
    parser: P,
}

impl<P: ParamsFileParser> ParamsFilePreProcessor<P> {
    // Java: com/google/devtools/common/options/ParamsFilePreProcessor.java:42 ParamsFilePreProcessor.<init>
    pub fn new(fs: NioFileSystem, parser: P) -> Self {
        ParamsFilePreProcessor { fs, parser }
    }
}

impl<P: ParamsFileParser> ArgsPreProcessor for ParamsFilePreProcessor<P> {
    /// Parses the param file path and replaces the arguments list with the contents if one
    /// exists.
    // Java: com/google/devtools/common/options/ParamsFilePreProcessor.java:54 ParamsFilePreProcessor.preProcess
    fn pre_process(
        &self,
        args: Vec<ArgAndFallbackData>,
    ) -> Result<Vec<ArgAndFallbackData>, OptionsParsingException> {
        if !args.is_empty() && args[0].arg.starts_with('@') {
            if args.len() > 1 {
                let all: Vec<String> = args.iter().map(|a| a.arg.clone()).collect();
                return Err(OptionsParsingException::with_argument(
                    too_many_args_error_message(&all),
                    args[0].arg.clone(),
                ));
            }
            let path = self.fs.get_path(&args[0].arg[1..]);
            return match self.parser.parse(&path) {
                Ok(parsed) => Ok(ArgAndFallbackData::wrap_with_fallback_data(
                    parsed,
                    args[0].fallback_data.clone(),
                )),
                Err(message) => Err(OptionsParsingException::with_argument_and_cause(
                    error_message(&path, &message),
                    args[0].arg.clone(),
                    message,
                )),
            };
        }
        Ok(args)
    }
}

/// A [`ParamsFilePreProcessor`] that processes a parameter file using the
/// `ParameterFile.ParameterFileType.UNQUOTED` format. This format assumes each parameter is on a
/// separate line and does not perform any special handling on non-newline whitespace or special
/// characters.
// Java: com/google/devtools/common/options/UnquotedParamsFilePreProcessor.java:29 UnquotedParamsFilePreProcessor
pub struct UnquotedParamsFilePreProcessor;

impl UnquotedParamsFilePreProcessor {
    // Java: com/google/devtools/common/options/UnquotedParamsFilePreProcessor.java:31 UnquotedParamsFilePreProcessor.<init>
    pub fn new(fs: NioFileSystem) -> ParamsFilePreProcessor<UnquotedParamsFilePreProcessor> {
        ParamsFilePreProcessor::new(fs, UnquotedParamsFilePreProcessor)
    }
}

impl ParamsFileParser for UnquotedParamsFilePreProcessor {
    // Java: com/google/devtools/common/options/UnquotedParamsFilePreProcessor.java:36 UnquotedParamsFilePreProcessor.parse
    fn parse(&self, params_file: &NioPath) -> Result<Vec<String>, String> {
        // Files.readAllLines(paramsFile, UTF_8): BufferedReader.readLine, so a line ends at
        // "\n", "\r" or "\r\n", and a last line without a terminator counts when not empty.
        let text = params_file.read_utf8()?;
        let mut lines = Vec::new();
        let mut rest = text.as_str();
        while !rest.is_empty() {
            match rest.find(['\n', '\r']) {
                Some(i) => {
                    lines.push(rest[..i].to_string());
                    let skip = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
                    rest = &rest[i + skip..];
                }
                None => {
                    lines.push(rest.to_string());
                    rest = "";
                }
            }
        }
        Ok(lines)
    }
}

/// A [`ParamsFilePreProcessor`] that processes a parameter file using the
/// `ParameterFile.ParameterFileType.SHELL_QUOTED` format. This format assumes each parameter is
/// separated by whitespace and is quoted using singe quotes (`'`) if it contains any special
/// characters or is an empty string.
// Java: com/google/devtools/common/options/ShellQuotedParamsFilePreProcessor.java:33 ShellQuotedParamsFilePreProcessor
pub struct ShellQuotedParamsFilePreProcessor;

impl ShellQuotedParamsFilePreProcessor {
    // Java: com/google/devtools/common/options/ShellQuotedParamsFilePreProcessor.java:35 ShellQuotedParamsFilePreProcessor.<init>
    pub fn new(fs: NioFileSystem) -> ParamsFilePreProcessor<ShellQuotedParamsFilePreProcessor> {
        ParamsFilePreProcessor::new(fs, ShellQuotedParamsFilePreProcessor)
    }
}

impl ParamsFileParser for ShellQuotedParamsFilePreProcessor {
    // Java: com/google/devtools/common/options/ShellQuotedParamsFilePreProcessor.java:40 ShellQuotedParamsFilePreProcessor.parse
    fn parse(&self, params_file: &NioPath) -> Result<Vec<String>, String> {
        let mut args = Vec::new();
        let mut reader = ShellQuotedReader::new(params_file.read_utf8()?);
        while let Some(arg) = reader.read_arg()? {
            args.push(arg);
        }
        Ok(args)
    }
}

/// Java's `(char) -1`: what `read()` returns at the end of the input.
const EOF: u16 = 0xFFFF;

/// The pushback buffer size of Java's `new PushbackReader(reader, 10)`.
const PUSHBACK_SIZE: usize = 10;

// Java: com/google/devtools/common/options/ShellQuotedParamsFilePreProcessor.java:52 ShellQuotedParamsFilePreProcessor.ShellQuotedReader
struct ShellQuotedReader {
    /// The file's UTF-16 code units (Java reads `char`s).
    chars: Vec<u16>,
    next: usize,
    /// `PushbackReader`'s buffer, last pushed on top.
    pushback: Vec<u16>,
    position: i64,
}

impl ShellQuotedReader {
    // Java: com/google/devtools/common/options/ShellQuotedParamsFilePreProcessor.java:57 ShellQuotedParamsFilePreProcessor.ShellQuotedReader.<init>
    fn new(text: String) -> ShellQuotedReader {
        ShellQuotedReader {
            chars: text.encode_utf16().collect(),
            next: 0,
            pushback: Vec::new(),
            position: -1,
        }
    }

    // Java: com/google/devtools/common/options/ShellQuotedParamsFilePreProcessor.java:61 ShellQuotedParamsFilePreProcessor.ShellQuotedReader.read
    fn read(&mut self) -> u16 {
        let value = match self.pushback.pop() {
            Some(c) => c,
            None => match self.chars.get(self.next) {
                Some(&c) => {
                    self.next += 1;
                    c
                }
                None => EOF,
            },
        };
        self.position += 1;
        value
    }

    // Java: com/google/devtools/common/options/ShellQuotedParamsFilePreProcessor.java:67 ShellQuotedParamsFilePreProcessor.ShellQuotedReader.unread
    fn unread(&mut self, value: u16) -> Result<(), String> {
        // Java (JDK): java/io/PushbackReader.java PushbackReader.unread
        if self.pushback.len() >= PUSHBACK_SIZE {
            return Err("Pushback buffer overflow".to_string());
        }
        self.pushback.push(value);
        self.position -= 1;
        Ok(())
    }

    // Java: com/google/devtools/common/options/ShellQuotedParamsFilePreProcessor.java:72 ShellQuotedParamsFilePreProcessor.ShellQuotedReader.hasNext
    fn has_next(&mut self) -> Result<bool, String> {
        let value = self.read();
        let has_next = value != EOF;
        self.unread(value)?;
        Ok(has_next)
    }

    // Java: com/google/devtools/common/options/ShellQuotedParamsFilePreProcessor.java:84 ShellQuotedParamsFilePreProcessor.ShellQuotedReader.readArg
    fn read_arg(&mut self) -> Result<Option<String>, String> {
        if !self.has_next()? {
            return Ok(None);
        }

        let mut arg: Vec<u16> = Vec::new();

        let mut quote_start: i64 = -1;
        let mut quoted = false;
        loop {
            let current = self.read();
            if current == EOF {
                break;
            }
            if quoted {
                if current == u16::from(b'\'') {
                    let escaped_quote_remainder = [self.read(), self.read(), self.read()];
                    if escaped_quote_remainder == [u16::from(b'\\'), 39, 39] {
                        arg.push(u16::from(b'\''));
                    } else {
                        // StringBuilder.reverse() keeps a surrogate pair in order; the three
                        // chars are pushed back so that they are read again in order.
                        for c in reverse_utf16(&escaped_quote_remainder) {
                            self.unread(c)?;
                        }
                        quoted = false;
                        quote_start = -1;
                    }
                } else {
                    arg.push(current);
                }
            } else if current == u16::from(b'\'') {
                quoted = true;
                quote_start = self.position;
            } else if current == u16::from(b'\r') {
                let next = self.read();
                if next == u16::from(b'\n') {
                    return Ok(Some(String::from_utf16_lossy(&arg)));
                } else {
                    self.unread(next)?;
                    return Ok(Some(String::from_utf16_lossy(&arg)));
                }
            } else if is_java_whitespace(current) {
                return Ok(Some(String::from_utf16_lossy(&arg)));
            } else {
                arg.push(current);
            }
        }
        if quoted {
            return Err(unfinished_quote_message("'", quote_start));
        }
        Ok(Some(String::from_utf16_lossy(&arg)))
    }
}

/// `new StringBuilder().append(a).append(b).append(c).reverse()`: reversed, except that a
/// surrogate pair keeps its order.
// Java (JDK): java/lang/AbstractStringBuilder.java AbstractStringBuilder.reverse
fn reverse_utf16(chars: &[u16; 3]) -> Vec<u16> {
    let mut out: Vec<u16> = chars.iter().rev().copied().collect();
    let is_high = |c: u16| (0xD800..0xDC00).contains(&c);
    let is_low = |c: u16| (0xDC00..0xE000).contains(&c);
    let mut i = 0;
    while i + 1 < out.len() {
        if is_low(out[i]) && is_high(out[i + 1]) {
            out.swap(i, i + 1);
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

/// `Character.isWhitespace(char)`: a Unicode space, line or paragraph separator other than the
/// non-breaking ones (U+00A0, U+2007, U+202F), or one of U+0009–U+000D and U+001C–U+001F.
// Java (JDK): java/lang/Character.java Character.isWhitespace
fn is_java_whitespace(c: u16) -> bool {
    match char::from_u32(u32::from(c)) {
        Some(c) => {
            matches!(c, '\t'..='\r' | '\u{1C}'..='\u{1F}')
                || (c.is_whitespace()
                    && !matches!(c, '\u{85}' | '\u{A0}' | '\u{2007}' | '\u{202F}'))
        }
        // A lone surrogate.
        None => false,
    }
}
