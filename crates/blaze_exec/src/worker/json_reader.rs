//! The part of Gson 2.11.0's `com.google.gson.stream.JsonReader` that the JSON worker protocol
//! uses (`JsonWorkerProtocol`, `JsonWorkerMessageProcessor`), in lenient mode (both call
//! `setLenient(true)`).
//!
//! Gson is a third-party library bundled in Bazel's server jar; its behaviour was read from the
//! bytecode in the oracle's `A-server.jar` (`javap -c -p com/google/gson/stream/JsonReader`).
//! Errors are [`JsonReaderError`]s carrying the Java exception (`MalformedJsonException`,
//! `EOFException`, `IllegalStateException`, `NumberFormatException`) and Gson's message.
//!
//! Gson's char buffer is folded into a char-at-a-time reader over the worker's stdout, decoded
//! as `InputStreamReader(..., UTF_8)` decodes it. Columns count UTF-16 units, as Gson's buffer
//! positions do. Where this reader differed from Gson, the expected results were recorded from
//! Bazel's own Gson on the oracle's JDK (`scripts/exec/gson-lenient-probe`, 2026-12-23; the
//! cases and results are `tests/data/gson_lenient_probe/`, checked by
//! `tests/json_reader_gson_probe_test.rs`).
//!
//! PORT: Gson's buffer holds 1024 chars. Two of its effects depend on how the stream's reads are
//! chunked and are not reproduced: a byte order mark is skipped at every refill that finds one at
//! the buffer's start while nothing but such marks has been read (here: only the stream's first
//! char), and a number literal that fills the whole buffer is not a number (here: a literal of
//! 1024 or more UTF-16 units, which is what that rule gives when the buffer starts at it).

use std::collections::VecDeque;
use std::fmt;
use std::io;

use blaze_protos::jdk::{character_digit, double_parse_double};

use super::error_message::JavaException;
use super::recording_input_stream::InputStream;

/// `JsonToken`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsonToken {
    BeginArray,
    EndArray,
    BeginObject,
    EndObject,
    Name,
    String,
    Number,
    Boolean,
    Null,
    EndDocument,
}

impl fmt::Display for JsonToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            JsonToken::BeginArray => "BEGIN_ARRAY",
            JsonToken::EndArray => "END_ARRAY",
            JsonToken::BeginObject => "BEGIN_OBJECT",
            JsonToken::EndObject => "END_OBJECT",
            JsonToken::Name => "NAME",
            JsonToken::String => "STRING",
            JsonToken::Number => "NUMBER",
            JsonToken::Boolean => "BOOLEAN",
            JsonToken::Null => "NULL",
            JsonToken::EndDocument => "END_DOCUMENT",
        })
    }
}

/// An exception thrown by the reader.
#[derive(Debug)]
pub enum JsonReaderError {
    /// `com.google.gson.stream.MalformedJsonException`.
    Malformed(String),
    /// `java.io.EOFException`.
    Eof(String),
    /// `java.lang.IllegalStateException`.
    IllegalState(String),
    /// `java.lang.NumberFormatException` (Java does not catch it in the worker protocol).
    NumberFormat(String),
    /// An `IOException` of the underlying stream.
    Io(io::Error),
}

impl JsonReaderError {
    /// The Java exception.
    pub fn to_java(&self) -> JavaException {
        match self {
            JsonReaderError::Malformed(m) => {
                JavaException::new("com.google.gson.stream.MalformedJsonException", m.clone())
            }
            JsonReaderError::Eof(m) => JavaException::new("java.io.EOFException", m.clone()),
            JsonReaderError::IllegalState(m) => {
                JavaException::new("java.lang.IllegalStateException", m.clone())
            }
            JsonReaderError::NumberFormat(m) => {
                JavaException::new("java.lang.NumberFormatException", m.clone())
            }
            JsonReaderError::Io(e) => JavaException::from_io_error(e),
        }
    }
}

impl From<io::Error> for JsonReaderError {
    fn from(e: io::Error) -> Self {
        JsonReaderError::Io(e)
    }
}

// JsonScope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    EmptyArray,
    NonemptyArray,
    EmptyObject,
    DanglingName,
    NonemptyObject,
    EmptyDocument,
    NonemptyDocument,
    Closed,
}

#[derive(Clone, Debug, PartialEq)]
enum Peeked {
    BeginObject,
    EndObject,
    BeginArray,
    EndArray,
    True,
    False,
    Null,
    SingleQuoted,
    DoubleQuoted,
    Unquoted,
    /// `PEEKED_BUFFERED`: a value `nextInt` read but could not return (its text).
    Buffered(String),
    /// `PEEKED_LONG`: an integer literal that fits a `long`, consumed when peeked.
    Long(i64),
    /// `PEEKED_NUMBER`: any other number literal (its text), consumed when it is read.
    Number(String),
    SingleQuotedName,
    DoubleQuotedName,
    UnquotedName,
    Eof,
}

/// `com.google.gson.stream.JsonReader` (lenient).
pub struct JsonReader {
    input: Box<dyn FnMut() -> io::Result<Option<char>> + Send>,
    /// One char of look-ahead (Gson's buffer).
    pushback: Vec<char>,
    peeked: Option<Peeked>,
    line_number: i32,
    /// Chars consumed on the current line (Gson's `pos - lineStart`).
    column: i32,
    stack: Vec<Scope>,
    path_names: Vec<Option<String>>,
    path_indices: Vec<i32>,
    closed: bool,
    /// Whether the stream's first char was read (a byte order mark there is skipped).
    first_char_read: bool,
}

/// Gson's buffer length (`new char[1024]`).
const BUFFER_SIZE: usize = 1024;

/// `Long.MIN_VALUE / 10`, the bound `peekNumber` checks before each digit.
const MIN_INCOMPLETE_INTEGER: i64 = i64::MIN / 10;

/// Where `peekNumber` is in a number literal (`NUMBER_CHAR_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NumberChar {
    None,
    Sign,
    Digit,
    Decimal,
    FractionDigit,
    ExpE,
    ExpSign,
    ExpDigit,
}

/// A Java string of UTF-16 units as a Rust string.
///
/// PORT: a Rust string cannot hold an unpaired surrogate, which Java's string keeps (a `\u`
/// escape of one half of a pair). Every use of the reader's strings at the pin encodes them as
/// UTF-8, where the JDK writes `?` for such a unit (`getOutputBytes`,
/// WorkerSpawnRunner.java:216; the probe's cases `escape_lone_high`, `escape_lone_low`,
/// `escape_high_then_raw_bmp`), so the reader writes `?` in its place.
fn utf16_to_string(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied())
        .map(|r| r.unwrap_or('?'))
        .collect()
}

/// `Integer.parseInt(s)`: radix 10, an optional sign, then digits as `Character.digit` reads
/// them (any Unicode decimal digit; the probe's `int_quoted_arabic_digit` and
/// `int_quoted_fullwidth_digit`). `None` is its `NumberFormatException`, which `nextInt` catches.
// Java (JDK): java/lang/Integer.java Integer.parseInt(String, int)
fn java_integer_parse_int(s: &str) -> Option<i32> {
    let units: Vec<u16> = s.encode_utf16().collect();
    let first = *units.first()?;
    let mut i = 0;
    let mut negative = false;
    let mut limit = -i64::from(i32::MAX);
    if first < u16::from(b'0') {
        if first == u16::from(b'-') {
            negative = true;
            limit = i64::from(i32::MIN);
        } else if first != u16::from(b'+') {
            return None;
        }
        if units.len() == 1 {
            return None;
        }
        i = 1;
    }
    let mut result: i64 = 0;
    for &unit in &units[i..] {
        let digit = i64::from(character_digit(unit, 10)?);
        result = result * 10 - digit;
        if result < limit {
            return None;
        }
    }
    Some((if negative { result } else { -result }) as i32)
}

/// `TroubleshootingGuide.createUrl(id)`.
fn troubleshooting_url(id: &str) -> String {
    format!("https://github.com/google/gson/blob/main/Troubleshooting.md#{id}")
}

impl JsonReader {
    /// `new JsonReader(new BufferedReader(new InputStreamReader(stream, UTF_8)))`, then
    /// `setLenient(true)`.
    pub fn new(mut stream: Box<dyn InputStream>) -> JsonReader {
        let mut decoder = Utf8Decoder::default();
        JsonReader {
            input: Box::new(move || decoder.next(&mut *stream)),
            pushback: Vec::new(),
            peeked: None,
            line_number: 0,
            column: 0,
            stack: vec![Scope::EmptyDocument],
            path_names: vec![None],
            path_indices: vec![0],
            closed: false,
            first_char_read: false,
        }
    }

    fn read_char(&mut self) -> io::Result<Option<char>> {
        if let Some(c) = self.pushback.pop() {
            return Ok(Some(c));
        }
        let c = (self.input)()?;
        if !self.first_char_read {
            self.first_char_read = true;
            // A byte order mark first in the stream is passed over and takes no column (the
            // probe's `bom`, `bom_then_error`, `bom_twice`, `bom_second_line`).
            // Java (gson): JsonReader.fillBuffer
            if c == Some('\u{feff}') {
                return (self.input)();
            }
        }
        Ok(c)
    }

    fn consume(&mut self, c: char) {
        if c == '\n' {
            self.line_number += 1;
            self.column = 0;
        } else {
            self.column += c.len_utf16() as i32;
        }
    }

    /// Looks at the next char without consuming it.
    fn peek_char(&mut self) -> io::Result<Option<char>> {
        let c = self.read_char()?;
        if let Some(c) = c {
            self.pushback.push(c);
        }
        Ok(c)
    }

    /// `getPath()`.
    pub fn get_path(&self) -> String {
        let mut result = String::from("$");
        for (i, scope) in self.stack.iter().enumerate() {
            match scope {
                Scope::EmptyArray | Scope::NonemptyArray => {
                    result.push('[');
                    result.push_str(&self.path_indices[i].to_string());
                    result.push(']');
                }
                Scope::EmptyObject | Scope::DanglingName | Scope::NonemptyObject => {
                    result.push('.');
                    if let Some(name) = &self.path_names[i] {
                        result.push_str(name);
                    }
                }
                _ => {}
            }
        }
        result
    }

    /// `locationString()`.
    fn location_string(&self) -> String {
        format!(
            " at line {} column {} path {}",
            self.line_number + 1,
            self.column + 1,
            self.get_path()
        )
    }

    /// `syntaxError(message)`.
    fn syntax_error(&self, message: &str) -> JsonReaderError {
        JsonReaderError::Malformed(format!(
            "{}{}\nSee {}",
            message,
            self.location_string(),
            troubleshooting_url("malformed-json")
        ))
    }

    /// `unexpectedTokenError(expected)`.
    fn unexpected_token_error(&mut self, expected: &str) -> JsonReaderError {
        let peeked = match self.peek() {
            Ok(p) => p,
            Err(e) => return e,
        };
        let troubleshooting_id = if peeked == JsonToken::Null {
            "adapter-not-null-safe"
        } else {
            "unexpected-json-structure"
        };
        JsonReaderError::IllegalState(format!(
            "Expected {} but was {}{}\nSee {}",
            expected,
            peeked,
            self.location_string(),
            troubleshooting_url(troubleshooting_id)
        ))
    }

    fn push(&mut self, scope: Scope) {
        self.stack.push(scope);
        self.path_names.push(None);
        self.path_indices.push(0);
    }

    fn pop(&mut self) {
        self.stack.pop();
        self.path_names.pop();
        self.path_indices.pop();
    }

    fn top(&mut self) -> &mut Scope {
        self.stack.last_mut().expect("scope")
    }

    fn increment_index(&mut self) {
        if let Some(i) = self.path_indices.last_mut() {
            *i += 1;
        }
    }

    // Java (gson): JsonReader.beginArray
    pub fn begin_array(&mut self) -> Result<(), JsonReaderError> {
        if self.do_peek_cached()? == Peeked::BeginArray {
            self.push(Scope::EmptyArray);
            *self.path_indices.last_mut().unwrap() = 0;
            self.peeked = None;
            Ok(())
        } else {
            Err(self.unexpected_token_error("BEGIN_ARRAY"))
        }
    }

    // Java (gson): JsonReader.endArray
    pub fn end_array(&mut self) -> Result<(), JsonReaderError> {
        if self.do_peek_cached()? == Peeked::EndArray {
            self.pop();
            self.peeked = None;
            self.increment_index();
            Ok(())
        } else {
            Err(self.unexpected_token_error("END_ARRAY"))
        }
    }

    // Java (gson): JsonReader.beginObject
    pub fn begin_object(&mut self) -> Result<(), JsonReaderError> {
        if self.do_peek_cached()? == Peeked::BeginObject {
            self.push(Scope::EmptyObject);
            self.peeked = None;
            Ok(())
        } else {
            Err(self.unexpected_token_error("BEGIN_OBJECT"))
        }
    }

    // Java (gson): JsonReader.endObject
    pub fn end_object(&mut self) -> Result<(), JsonReaderError> {
        if self.do_peek_cached()? == Peeked::EndObject {
            self.pop();
            // pop() has also dropped the closed object's name from the path.
            self.peeked = None;
            self.increment_index();
            Ok(())
        } else {
            Err(self.unexpected_token_error("END_OBJECT"))
        }
    }

    // Java (gson): JsonReader.hasNext
    pub fn has_next(&mut self) -> Result<bool, JsonReaderError> {
        let p = self.do_peek_cached()?;
        Ok(p != Peeked::EndObject && p != Peeked::EndArray && p != Peeked::Eof)
    }

    // Java (gson): JsonReader.peek
    pub fn peek(&mut self) -> Result<JsonToken, JsonReaderError> {
        Ok(match self.do_peek_cached()? {
            Peeked::BeginObject => JsonToken::BeginObject,
            Peeked::EndObject => JsonToken::EndObject,
            Peeked::BeginArray => JsonToken::BeginArray,
            Peeked::EndArray => JsonToken::EndArray,
            Peeked::SingleQuotedName | Peeked::DoubleQuotedName | Peeked::UnquotedName => {
                JsonToken::Name
            }
            Peeked::True | Peeked::False => JsonToken::Boolean,
            Peeked::Null => JsonToken::Null,
            Peeked::SingleQuoted
            | Peeked::DoubleQuoted
            | Peeked::Unquoted
            | Peeked::Buffered(_) => JsonToken::String,
            Peeked::Long(_) | Peeked::Number(_) => JsonToken::Number,
            Peeked::Eof => JsonToken::EndDocument,
        })
    }

    fn do_peek_cached(&mut self) -> Result<Peeked, JsonReaderError> {
        if let Some(p) = &self.peeked {
            return Ok(p.clone());
        }
        let p = self.do_peek()?;
        self.peeked = Some(p.clone());
        Ok(p)
    }

    // Java (gson): JsonReader.doPeek
    fn do_peek(&mut self) -> Result<Peeked, JsonReaderError> {
        if self.closed {
            return Err(JsonReaderError::IllegalState(
                "JsonReader is closed".to_string(),
            ));
        }
        let peek_stack = *self.top();
        match peek_stack {
            Scope::EmptyArray => {
                *self.top() = Scope::NonemptyArray;
            }
            Scope::NonemptyArray => {
                // A ',' (or a lenient ';') separates this element from the one before.
                let c = self.next_non_whitespace(true)?;
                match c {
                    ']' => return Ok(Peeked::EndArray),
                    // lenient: ';' as a separator.
                    ';' | ',' => {}
                    _ => return Err(self.syntax_error("Unterminated array")),
                }
            }
            Scope::EmptyObject | Scope::NonemptyObject => {
                *self.top() = Scope::DanglingName;
                // A ',' (or a lenient ';') separates this element from the one before.
                if peek_stack == Scope::NonemptyObject {
                    let c = self.next_non_whitespace(true)?;
                    match c {
                        '}' => return Ok(Peeked::EndObject),
                        ';' | ',' => {}
                        _ => return Err(self.syntax_error("Unterminated object")),
                    }
                }
                let c = self.next_non_whitespace(true)?;
                return match c {
                    '"' => Ok(Peeked::DoubleQuotedName),
                    '\'' => Ok(Peeked::SingleQuotedName),
                    '}' => {
                        if peek_stack != Scope::NonemptyObject {
                            Ok(Peeked::EndObject)
                        } else {
                            Err(self.syntax_error("Expected name"))
                        }
                    }
                    _ => {
                        self.unread(c);
                        if is_literal(c) {
                            Ok(Peeked::UnquotedName)
                        } else {
                            Err(self.syntax_error("Expected name"))
                        }
                    }
                };
            }
            Scope::DanglingName => {
                *self.top() = Scope::NonemptyObject;
                // A ':' (or a lenient '=' / '=>') stands between the name and its value.
                let c = self.next_non_whitespace(true)?;
                match c {
                    ':' => {}
                    '=' => {
                        // lenient: '=>' as a separator.
                        if self.peek_char()? == Some('>') {
                            let c = self.read_char()?.unwrap();
                            self.consume(c);
                        }
                    }
                    _ => return Err(self.syntax_error("Expected ':'")),
                }
            }
            Scope::EmptyDocument => {
                // lenient
                self.consume_non_execute_prefix()?;
                *self.top() = Scope::NonemptyDocument;
            }
            Scope::NonemptyDocument => {
                match self.next_non_whitespace_opt(false)? {
                    None => return Ok(Peeked::Eof),
                    Some(c) => {
                        // lenient: more than one top-level value.
                        self.unread(c);
                    }
                }
            }
            Scope::Closed => {
                return Err(JsonReaderError::IllegalState(
                    "JsonReader is closed".to_string(),
                ));
            }
        }

        let c = self.next_non_whitespace(true)?;
        match c {
            ']' => {
                if peek_stack == Scope::EmptyArray {
                    return Ok(Peeked::EndArray);
                }
                // lenient: an empty element of an array reads as null.
                if peek_stack == Scope::EmptyArray || peek_stack == Scope::NonemptyArray {
                    self.unread(c);
                    return Ok(Peeked::Null);
                }
                return Err(self.syntax_error("Unexpected value"));
            }
            ';' | ',' => {
                // lenient: an empty element of an array reads as null.
                if peek_stack == Scope::EmptyArray || peek_stack == Scope::NonemptyArray {
                    self.unread(c);
                    return Ok(Peeked::Null);
                }
                return Err(self.syntax_error("Unexpected value"));
            }
            '\'' => return Ok(Peeked::SingleQuoted),
            '"' => return Ok(Peeked::DoubleQuoted),
            '[' => return Ok(Peeked::BeginArray),
            '{' => return Ok(Peeked::BeginObject),
            _ => self.unread(c),
        }

        // peekKeyword / peekNumber, then an unquoted literal.
        let literal = self.peek_literal_text()?;
        if literal.is_empty() {
            return Err(self.syntax_error("Expected value"));
        }
        let lower = literal.to_ascii_lowercase();
        if lower == "true" {
            self.skip_literal_chars(literal.chars().count())?;
            return Ok(Peeked::True);
        }
        if lower == "false" {
            self.skip_literal_chars(literal.chars().count())?;
            return Ok(Peeked::False);
        }
        if lower == "null" {
            self.skip_literal_chars(literal.chars().count())?;
            return Ok(Peeked::Null);
        }
        if let Some(peeked) = self.peek_number(&literal)? {
            return Ok(peeked);
        }
        Ok(Peeked::Unquoted)
    }

    /// `consumeNonExecutePrefix()`: once, at the start of the stream (after whitespace and
    /// comments), the five chars `)]}'` and a newline are passed over. They count as five
    /// columns of the first line: the newline does not start a line (the probe's `prefix*`
    /// cases).
    // Java (gson): JsonReader.consumeNonExecutePrefix
    fn consume_non_execute_prefix(&mut self) -> Result<(), JsonReaderError> {
        let c = self.next_non_whitespace(true)?;
        self.unread(c);
        let mut seen = Vec::with_capacity(5);
        while seen.len() < 5 {
            match self.read_char()? {
                Some(c) => seen.push(c),
                None => break,
            }
        }
        if seen == [')', ']', '}', '\'', '\n'] {
            self.column += 5;
            return Ok(());
        }
        for c in seen.into_iter().rev() {
            self.pushback.push(c);
        }
        Ok(())
    }

    /// `peekNumber()` on the literal at the current position: `PEEKED_LONG` (consumed) for an
    /// integer that fits a `long` (not `-0`), `PEEKED_NUMBER` (not consumed) for any other
    /// number, `None` for a literal that is no number (a leading zero before a digit included).
    // Java (gson): JsonReader.peekNumber
    fn peek_number(&mut self, literal: &str) -> io::Result<Option<Peeked>> {
        if literal.encode_utf16().count() >= BUFFER_SIZE {
            return Ok(None);
        }
        let mut value: i64 = 0; // negative, to hold Long.MIN_VALUE
        let mut negative = false;
        let mut fits_in_long = true;
        let mut last = NumberChar::None;
        for c in literal.chars() {
            match c {
                '-' => {
                    if last == NumberChar::None {
                        negative = true;
                        last = NumberChar::Sign;
                    } else if last == NumberChar::ExpE {
                        last = NumberChar::ExpSign;
                    } else {
                        return Ok(None);
                    }
                }
                '+' => {
                    if last == NumberChar::ExpE {
                        last = NumberChar::ExpSign;
                    } else {
                        return Ok(None);
                    }
                }
                'e' | 'E' => {
                    if last == NumberChar::Digit || last == NumberChar::FractionDigit {
                        last = NumberChar::ExpE;
                    } else {
                        return Ok(None);
                    }
                }
                '.' => {
                    if last == NumberChar::Digit {
                        last = NumberChar::Decimal;
                    } else {
                        return Ok(None);
                    }
                }
                _ => {
                    if !c.is_ascii_digit() {
                        return Ok(None);
                    }
                    let digit = i64::from(c as u8 - b'0');
                    if last == NumberChar::Sign || last == NumberChar::None {
                        value = -digit;
                        last = NumberChar::Digit;
                    } else if last == NumberChar::Digit {
                        if value == 0 {
                            // A leading '0' before another digit.
                            return Ok(None);
                        }
                        let new_value = value.wrapping_mul(10).wrapping_sub(digit);
                        fits_in_long &= value > MIN_INCOMPLETE_INTEGER
                            || (value == MIN_INCOMPLETE_INTEGER && new_value < value);
                        value = new_value;
                    } else if last == NumberChar::Decimal {
                        last = NumberChar::FractionDigit;
                    } else if last == NumberChar::ExpE || last == NumberChar::ExpSign {
                        last = NumberChar::ExpDigit;
                    }
                }
            }
        }
        if last == NumberChar::Digit
            && fits_in_long
            && (value != i64::MIN || negative)
            && (value != 0 || !negative)
        {
            self.skip_literal_chars(literal.chars().count())?;
            return Ok(Some(Peeked::Long(if negative {
                value
            } else {
                value.wrapping_neg()
            })));
        }
        if matches!(
            last,
            NumberChar::Digit | NumberChar::FractionDigit | NumberChar::ExpDigit
        ) {
            return Ok(Some(Peeked::Number(literal.to_owned())));
        }
        Ok(None)
    }

    fn unread(&mut self, c: char) {
        self.pushback.push(c);
        // The char was counted by next_non_whitespace; Gson's `pos--` undoes it.
        if c == '\n' {
            // next_non_whitespace never returns a newline.
        } else {
            self.column -= c.len_utf16() as i32;
        }
    }

    /// The literal at the current position, without consuming it.
    fn peek_literal_text(&mut self) -> io::Result<String> {
        let mut chars = Vec::new();
        loop {
            match self.read_char()? {
                Some(c) if is_literal(c) => chars.push(c),
                Some(c) => {
                    self.pushback.push(c);
                    break;
                }
                None => break,
            }
        }
        for c in chars.iter().rev() {
            self.pushback.push(*c);
        }
        Ok(chars.into_iter().collect())
    }

    fn skip_literal_chars(&mut self, n: usize) -> io::Result<()> {
        for _ in 0..n {
            if let Some(c) = self.read_char()? {
                self.consume(c);
            }
        }
        Ok(())
    }

    /// `nextNonWhitespace(throwOnEof)`: the next non-whitespace char, consumed; comments are
    /// skipped (lenient).
    fn next_non_whitespace_opt(
        &mut self,
        throw_on_eof: bool,
    ) -> Result<Option<char>, JsonReaderError> {
        loop {
            let Some(c) = self.read_char()? else {
                if throw_on_eof {
                    return Err(JsonReaderError::Eof(format!(
                        "End of input{}",
                        self.location_string()
                    )));
                }
                return Ok(None);
            };
            self.consume(c);
            match c {
                '\n' | ' ' | '\r' | '\t' => continue,
                '/' => {
                    match self.peek_char()? {
                        Some('*') => {
                            let c = self.read_char()?.unwrap();
                            self.consume(c);
                            // A `/*` comment, up to its `*/`.
                            if !self.skip_to("*/")? {
                                return Err(self.syntax_error("Unterminated comment"));
                            }
                            continue;
                        }
                        Some('/') => {
                            let c = self.read_char()?.unwrap();
                            self.consume(c);
                            // A `//` comment, up to the line's end.
                            self.skip_to_end_of_line()?;
                            continue;
                        }
                        _ => return Ok(Some(c)),
                    }
                }
                '#' => {
                    // lenient: a `#` comment, up to the line's end.
                    self.skip_to_end_of_line()?;
                    continue;
                }
                _ => return Ok(Some(c)),
            }
        }
    }

    fn next_non_whitespace(&mut self, throw_on_eof: bool) -> Result<char, JsonReaderError> {
        match self.next_non_whitespace_opt(throw_on_eof)? {
            Some(c) => Ok(c),
            // Only reachable with throw_on_eof == false, which callers handle via the _opt form.
            None => Err(JsonReaderError::Eof(format!(
                "End of input{}",
                self.location_string()
            ))),
        }
    }

    fn skip_to_end_of_line(&mut self) -> io::Result<()> {
        while let Some(c) = self.read_char()? {
            self.consume(c);
            if c == '\n' || c == '\r' {
                break;
            }
        }
        Ok(())
    }

    fn skip_to(&mut self, to: &str) -> io::Result<bool> {
        let target: Vec<char> = to.chars().collect();
        let mut window: Vec<char> = Vec::new();
        while let Some(c) = self.read_char()? {
            self.consume(c);
            window.push(c);
            if window.len() > target.len() {
                window.remove(0);
            }
            if window == target {
                return Ok(true);
            }
        }
        Ok(false)
    }

    // Java (gson): JsonReader.nextName
    pub fn next_name(&mut self) -> Result<String, JsonReaderError> {
        let result = match self.do_peek_cached()? {
            Peeked::UnquotedName => self.next_unquoted_value()?,
            Peeked::SingleQuotedName => self.next_quoted_value('\'')?,
            Peeked::DoubleQuotedName => self.next_quoted_value('"')?,
            _ => return Err(self.unexpected_token_error("a name")),
        };
        self.peeked = None;
        *self.path_names.last_mut().unwrap() = Some(result.clone());
        Ok(result)
    }

    // Java (gson): JsonReader.nextString
    pub fn next_string(&mut self) -> Result<String, JsonReaderError> {
        let result = match self.do_peek_cached()? {
            Peeked::Unquoted => self.next_unquoted_value()?,
            Peeked::SingleQuoted => self.next_quoted_value('\'')?,
            Peeked::DoubleQuoted => self.next_quoted_value('"')?,
            Peeked::Buffered(text) => text,
            Peeked::Long(value) => value.to_string(),
            Peeked::Number(text) => {
                self.skip_literal_chars(text.chars().count())?;
                text
            }
            _ => return Err(self.unexpected_token_error("a string")),
        };
        self.peeked = None;
        self.increment_index();
        Ok(result)
    }

    // Java (gson): JsonReader.nextInt
    pub fn next_int(&mut self) -> Result<i32, JsonReaderError> {
        let text = match self.do_peek_cached()? {
            Peeked::Long(value) => {
                let result = value as i32;
                if i64::from(result) != value {
                    // The long does not survive the narrowing: it is outside the int range.
                    return Err(JsonReaderError::NumberFormat(format!(
                        "Expected an int but was {}{}",
                        value,
                        self.location_string()
                    )));
                }
                self.peeked = None;
                self.increment_index();
                return Ok(result);
            }
            Peeked::Number(text) => {
                self.skip_literal_chars(text.chars().count())?;
                text
            }
            p @ (Peeked::SingleQuoted | Peeked::DoubleQuoted | Peeked::Unquoted) => {
                let text = match p {
                    Peeked::Unquoted => self.next_unquoted_value()?,
                    Peeked::SingleQuoted => self.next_quoted_value('\'')?,
                    _ => self.next_quoted_value('"')?,
                };
                if let Some(result) = java_integer_parse_int(&text) {
                    self.peeked = None;
                    self.increment_index();
                    return Ok(result);
                }
                text
            }
            _ => return Err(self.unexpected_token_error("an int")),
        };
        self.peeked = Some(Peeked::Buffered(text.clone()));
        // Double.parseDouble's NumberFormatException is not caught (the probe's `int_hex`,
        // `int_inf_word`, `int_quoted_empty`).
        let as_double = double_parse_double(&text).map_err(JsonReaderError::NumberFormat)?;
        // Java's (int) cast: NaN is 0, out-of-range values saturate.
        let result = as_double as i32;
        if f64::from(result) != as_double {
            // The narrowed int is not the double read (a fraction, or outside the int range).
            return Err(JsonReaderError::NumberFormat(format!(
                "Expected an int but was {}{}",
                text,
                self.location_string()
            )));
        }
        self.peeked = None;
        self.increment_index();
        Ok(result)
    }

    /// `skipValue()`: also at the end of an array or object, where it leaves that scope. A name
    /// it skips reads `<skipped>` in the path; a value it skips leaves the name (the probe's
    /// `skip_*` cases).
    // Java (gson): JsonReader.skipValue
    pub fn skip_value(&mut self) -> Result<(), JsonReaderError> {
        let mut count = 0;
        loop {
            match self.do_peek_cached()? {
                Peeked::BeginArray => {
                    self.push(Scope::EmptyArray);
                    count += 1;
                }
                Peeked::BeginObject => {
                    self.push(Scope::EmptyObject);
                    count += 1;
                }
                Peeked::EndArray => {
                    self.pop();
                    count -= 1;
                }
                Peeked::EndObject => {
                    if count == 0 {
                        *self.path_names.last_mut().unwrap() = None;
                    }
                    self.pop();
                    count -= 1;
                }
                Peeked::UnquotedName => {
                    self.next_unquoted_value()?;
                    if count == 0 {
                        *self.path_names.last_mut().unwrap() = Some("<skipped>".to_string());
                    }
                }
                Peeked::SingleQuotedName => {
                    self.next_quoted_value('\'')?;
                    if count == 0 {
                        *self.path_names.last_mut().unwrap() = Some("<skipped>".to_string());
                    }
                }
                Peeked::DoubleQuotedName => {
                    self.next_quoted_value('"')?;
                    if count == 0 {
                        *self.path_names.last_mut().unwrap() = Some("<skipped>".to_string());
                    }
                }
                Peeked::Unquoted => {
                    self.next_unquoted_value()?;
                }
                Peeked::SingleQuoted => {
                    self.next_quoted_value('\'')?;
                }
                Peeked::DoubleQuoted => {
                    self.next_quoted_value('"')?;
                }
                Peeked::Number(text) => {
                    self.skip_literal_chars(text.chars().count())?;
                }
                Peeked::Eof => {
                    // At the end of the stream there is nothing to skip.
                    return Ok(());
                }
                // The other tokens were consumed when they were peeked.
                _ => {}
            }
            self.peeked = None;
            if count <= 0 {
                break;
            }
        }
        self.increment_index();
        Ok(())
    }

    fn next_unquoted_value(&mut self) -> Result<String, JsonReaderError> {
        let mut s = String::new();
        loop {
            match self.read_char()? {
                Some(c) if is_literal(c) => {
                    self.consume(c);
                    s.push(c);
                }
                Some(c) => {
                    self.pushback.push(c);
                    break;
                }
                None => break,
            }
        }
        Ok(s)
    }

    fn next_quoted_value(&mut self, quote: char) -> Result<String, JsonReaderError> {
        // Java builds the string of UTF-16 units: an escape is one unit.
        let mut units: Vec<u16> = Vec::new();
        loop {
            let Some(c) = self.read_char()? else {
                return Err(self.syntax_error("Unterminated string"));
            };
            self.consume(c);
            if c == quote {
                return Ok(utf16_to_string(&units));
            } else if c == '\\' {
                units.push(self.read_escape_character()?);
            } else {
                let mut buf = [0u16; 2];
                units.extend_from_slice(c.encode_utf16(&mut buf));
            }
        }
    }

    /// `readEscapeCharacter()`: the UTF-16 unit the escape after a backslash stands for.
    // Java (gson): JsonReader.readEscapeCharacter
    fn read_escape_character(&mut self) -> Result<u16, JsonReaderError> {
        let Some(c) = self.read_char()? else {
            return Err(self.syntax_error("Unterminated escape sequence"));
        };
        self.consume(c);
        Ok(match c {
            'u' => {
                // The four units after `u` are checked before any is consumed: an error reports
                // the position right after `u` (the probe's `escape_plus_hex`, `escape_bad_hex`).
                let mut chars: Vec<char> = Vec::with_capacity(4);
                let mut units = 0;
                while units < 4 {
                    match self.read_char()? {
                        Some(h) => {
                            units += h.len_utf16();
                            chars.push(h);
                        }
                        None => {
                            for h in chars.into_iter().rev() {
                                self.pushback.push(h);
                            }
                            return Err(self.syntax_error("Unterminated escape sequence"));
                        }
                    }
                }
                let mut result: u16 = 0;
                for &h in &chars {
                    let digit = match h {
                        '0'..='9' => h as u16 - u16::from(b'0'),
                        'a'..='f' => h as u16 - u16::from(b'a') + 10,
                        'A'..='F' => h as u16 - u16::from(b'A') + 10,
                        _ => {
                            let text: Vec<u16> = chars
                                .iter()
                                .collect::<String>()
                                .encode_utf16()
                                .take(4)
                                .collect();
                            return Err(self.syntax_error(&format!(
                                "Malformed Unicode escape \\u{}",
                                utf16_to_string(&text)
                            )));
                        }
                    };
                    result = (result << 4) + digit;
                }
                for h in chars {
                    self.consume(h);
                }
                result
            }
            't' => u16::from(b'\t'),
            'b' => 0x08,
            'n' => u16::from(b'\n'),
            'r' => u16::from(b'\r'),
            'f' => 0x0c,
            '\n' | '\'' | '"' | '\\' | '/' => c as u16,
            _ => return Err(self.syntax_error("Invalid escape sequence")),
        })
    }

    /// `close()`.
    pub fn close(&mut self) {
        self.peeked = None;
        self.stack = vec![Scope::Closed];
        self.closed = true;
    }
}

/// `isLiteral(c)` in lenient mode.
fn is_literal(c: char) -> bool {
    !matches!(
        c,
        '/' | '\\'
            | ';'
            | '#'
            | '='
            | '{'
            | '}'
            | '['
            | ']'
            | ':'
            | ','
            | ' '
            | '\t'
            | '\u{c}'
            | '\r'
            | '\n'
    )
}

/// `InputStreamReader(stream, UTF_8)`: the JDK's UTF-8 decoder, which replaces malformed input
/// with U+FFFD. How many bytes one replacement stands for is the JDK's (an encoded surrogate is
/// one replacement, a byte that cannot start a sequence is one each; the probe's `utf8_*`
/// cases), and it decides with the bytes it has before reading more, as the JDK's decoder does
/// on the bytes in its buffer. At the end of the stream an incomplete sequence is one
/// replacement.
// Java (JDK): sun/nio/cs/UTF_8.java UTF_8.Decoder.decodeArrayLoop
// Java (JDK): java/nio/charset/CharsetDecoder.java CharsetDecoder.decode
#[derive(Default)]
struct Utf8Decoder {
    /// Bytes read and not yet decoded.
    pending: VecDeque<u8>,
    eof: bool,
}

fn is_continuation(b: u8) -> bool {
    b & 0xc0 == 0x80
}

fn is_malformed3_2(b1: u8, b2: u8) -> bool {
    (b1 == 0xe0 && b2 & 0xe0 == 0x80) || !is_continuation(b2)
}

fn is_malformed4_2(b1: u8, b2: u8) -> bool {
    (b1 == 0xf0 && !(0x90..=0xbf).contains(&b2))
        || (b1 == 0xf4 && b2 & 0xf0 != 0x80)
        || !is_continuation(b2)
}

impl Utf8Decoder {
    /// Makes `n` bytes available; false when the stream ends first.
    fn fill(&mut self, stream: &mut dyn InputStream, n: usize) -> io::Result<bool> {
        let mut byte = [0u8; 1];
        while self.pending.len() < n {
            if self.eof || stream.read(&mut byte)? == 0 {
                self.eof = true;
                return Ok(false);
            }
            self.pending.push_back(byte[0]);
        }
        Ok(true)
    }

    /// One replacement for the next `n` bytes.
    fn replace(&mut self, n: usize) -> Option<char> {
        self.pending.drain(..n);
        Some('\u{FFFD}')
    }

    /// The stream ended inside a sequence: one replacement for what is left.
    fn replace_rest(&mut self) -> Option<char> {
        self.pending.clear();
        Some('\u{FFFD}')
    }

    /// The char of the next `n` bytes.
    fn take(&mut self, n: usize, c: u32) -> Option<char> {
        self.pending.drain(..n);
        Some(char::from_u32(c).expect("a well-formed sequence"))
    }

    fn next(&mut self, stream: &mut dyn InputStream) -> io::Result<Option<char>> {
        if !self.fill(stream, 1)? {
            return Ok(None);
        }
        let b1 = self.pending[0];
        if b1 < 0x80 {
            return Ok(self.take(1, u32::from(b1)));
        }
        if b1 >> 5 == 0b110 && b1 & 0x1e != 0 {
            if !self.fill(stream, 2)? {
                return Ok(self.replace_rest());
            }
            let b2 = self.pending[1];
            if !is_continuation(b2) {
                return Ok(self.replace(1));
            }
            return Ok(self.take(2, (u32::from(b1 & 0x1f) << 6) | u32::from(b2 & 0x3f)));
        }
        if b1 >> 4 == 0b1110 {
            if !self.fill(stream, 2)? {
                return Ok(self.replace_rest());
            }
            let b2 = self.pending[1];
            if is_malformed3_2(b1, b2) {
                return Ok(self.replace(1));
            }
            if !self.fill(stream, 3)? {
                return Ok(self.replace_rest());
            }
            let b3 = self.pending[2];
            if !is_continuation(b3) {
                return Ok(self.replace(2));
            }
            let c =
                (u32::from(b1 & 0x0f) << 12) | (u32::from(b2 & 0x3f) << 6) | u32::from(b3 & 0x3f);
            if (0xd800..=0xdfff).contains(&c) {
                return Ok(self.replace(3));
            }
            return Ok(self.take(3, c));
        }
        if b1 >> 3 == 0b11110 {
            if b1 > 0xf4 {
                return Ok(self.replace(1));
            }
            if !self.fill(stream, 2)? {
                return Ok(self.replace_rest());
            }
            let b2 = self.pending[1];
            if is_malformed4_2(b1, b2) {
                return Ok(self.replace(1));
            }
            if !self.fill(stream, 3)? {
                return Ok(self.replace_rest());
            }
            let b3 = self.pending[2];
            if !is_continuation(b3) {
                return Ok(self.replace(2));
            }
            if !self.fill(stream, 4)? {
                return Ok(self.replace_rest());
            }
            let b4 = self.pending[3];
            if !is_continuation(b4) {
                return Ok(self.replace(3));
            }
            let c = (u32::from(b1 & 0x07) << 18)
                | (u32::from(b2 & 0x3f) << 12)
                | (u32::from(b3 & 0x3f) << 6)
                | u32::from(b4 & 0x3f);
            return Ok(self.take(4, c));
        }
        Ok(self.replace(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::recording_input_stream::ByteArrayInputStream;

    fn reader(s: &str) -> JsonReader {
        JsonReader::new(Box::new(ByteArrayInputStream::new(s.as_bytes().to_vec())))
    }

    #[test]
    fn reads_objects_in_sequence() {
        let mut r = reader("{\"exitCode\":1,\"output\":\"hi\"}\n{'requestId': 3}");
        r.begin_object().unwrap();
        assert_eq!(r.next_name().unwrap(), "exitCode");
        assert_eq!(r.next_int().unwrap(), 1);
        assert_eq!(r.next_name().unwrap(), "output");
        assert_eq!(r.next_string().unwrap(), "hi");
        assert!(!r.has_next().unwrap());
        r.end_object().unwrap();
        r.begin_object().unwrap();
        assert_eq!(r.next_name().unwrap(), "requestId");
        assert_eq!(r.next_int().unwrap(), 3);
        r.end_object().unwrap();
    }

    #[test]
    fn eof_message() {
        let mut r = reader("");
        match r.begin_object() {
            Err(JsonReaderError::Eof(m)) => assert_eq!(m, "End of input at line 1 column 1 path $"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn unexpected_token_message() {
        let mut r = reader("garbage");
        match r.begin_object() {
            Err(JsonReaderError::IllegalState(m)) => assert_eq!(
                m,
                "Expected BEGIN_OBJECT but was STRING at line 1 column 1 path $\n\
                 See https://github.com/google/gson/blob/main/Troubleshooting.md#unexpected-json-structure"
            ),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn skips_unknown_values() {
        let mut r = reader("{\"x\":{\"a\":[1,2,{\"b\":null}]},\"exitCode\":0}");
        r.begin_object().unwrap();
        assert_eq!(r.next_name().unwrap(), "x");
        r.skip_value().unwrap();
        assert_eq!(r.next_name().unwrap(), "exitCode");
        assert_eq!(r.next_int().unwrap(), 0);
        r.end_object().unwrap();
    }
}
