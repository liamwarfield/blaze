//! How google-auth-library 1.24.1 reads a credentials file: google-http-client 1.44.2's
//! `JsonObjectParser.parseAndClose(stream, UTF_8, GenericJson.class)` over Gson 2.11.0's
//! `JsonReader` (`GsonFactory`, read leniency off: `Strictness.LEGACY_STRICT`).
//!
//! Ported are the paths that decide what is accepted and the text of every failure: the reader's
//! state machine with its positions, paths and messages; `GsonParser.nextToken`, which turns an
//! end of input met by `peek()` into the end of the document; and `JsonParser.parse` /
//! `parseValue` / `parseMap` / `parseArray` for a `GenericJson` destination, whose
//! `IllegalArgumentException`s are rethrown with the current key as their message. The values come
//! out as [`JavaJson`], the Java objects the parser stores (`String`, `BigDecimal`, `Boolean`,
//! `ArrayList`, `ArrayMap`, the null sentinel of `Object`). In legacy-strict mode every lenient
//! branch of the reader throws, so those branches end in [`JsonReader::check_lenient`].
// Java: com/google/gson/stream/JsonReader.java JsonReader (gson 2.11.0)
// Java: com/google/api/client/json/gson/GsonParser.java GsonParser (google-http-client-gson 1.44.2)
// Java: com/google/api/client/json/JsonParser.java JsonParser (google-http-client 1.44.2)

use std::io;

/// A value as `JsonParser` stores it in a `GenericJson` with no declared fields.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum JavaJson {
    /// `java.lang.String`.
    String(String),
    /// `java.math.BigDecimal`, as the text it was made from.
    Number(String),
    /// `java.lang.Boolean`.
    Boolean(bool),
    /// `java.util.ArrayList`.
    Array(Vec<JavaJson>),
    /// `com.google.api.client.util.ArrayMap` (a nested object) or the `GenericJson` itself: keys
    /// in first-insertion order, a repeated key keeps its place and takes the last value.
    Object(Vec<(String, JavaJson)>),
    /// `Data.nullOf(Object.class)`, the sentinel a JSON `null` becomes.
    Null,
}

impl JavaJson {
    /// The value as `serde_json`, for the credentials code: a number by its text (an integer
    /// that fits `i64`/`u64` as such, any other as `f64`), the null sentinel as `null`.
    pub(crate) fn to_serde(&self) -> serde_json::Value {
        use serde_json::Value;
        match self {
            JavaJson::String(s) => Value::String(s.clone()),
            JavaJson::Number(text) => {
                let number = text
                    .parse::<i64>()
                    .ok()
                    .map(serde_json::Number::from)
                    .or_else(|| text.parse::<u64>().ok().map(serde_json::Number::from))
                    .or_else(|| {
                        text.parse::<f64>()
                            .ok()
                            .and_then(serde_json::Number::from_f64)
                    });
                number.map(Value::Number).unwrap_or(Value::Null)
            }
            JavaJson::Boolean(b) => Value::Bool(*b),
            JavaJson::Array(items) => Value::Array(items.iter().map(JavaJson::to_serde).collect()),
            JavaJson::Object(entries) => Value::Object(
                entries
                    .iter()
                    .map(|(k, v)| (k.clone(), v.to_serde()))
                    .collect(),
            ),
            JavaJson::Null => Value::Null,
        }
    }
}

/// The text of the `ClassCastException` of casting `value` (a value the parser stored, seen
/// through `serde_json`) to `target` (a class of `java.base`, such as `java.lang.String`), as
/// the JDK 25 of the pin writes it.
// Java: java/lang/ClassCastException (hotspot SharedRuntime::generate_class_cast_message)
/// [`class_cast_message`] of a value as the library's parser gave it.
pub(crate) fn class_cast_message_of(value: &JavaJson, target: &str) -> String {
    let (class, in_java_base) = match value {
        JavaJson::String(_) => ("java.lang.String", true),
        JavaJson::Number(_) => ("java.math.BigDecimal", true),
        JavaJson::Boolean(_) => ("java.lang.Boolean", true),
        JavaJson::Array(_) => ("java.util.ArrayList", true),
        JavaJson::Object(_) => ("com.google.api.client.util.ArrayMap", false),
        JavaJson::Null => ("java.lang.Object", true),
    };
    class_cast_text(class, in_java_base, target)
}

pub(crate) fn class_cast_message(value: &serde_json::Value, target: &str) -> String {
    use serde_json::Value;
    let (class, in_java_base) = match value {
        Value::String(_) => ("java.lang.String", true),
        Value::Number(_) => ("java.math.BigDecimal", true),
        Value::Bool(_) => ("java.lang.Boolean", true),
        Value::Array(_) => ("java.util.ArrayList", true),
        Value::Object(_) => ("com.google.api.client.util.ArrayMap", false),
        Value::Null => ("java.lang.Object", true),
    };
    class_cast_text(class, in_java_base, target)
}

fn class_cast_text(class: &str, in_java_base: bool, target: &str) -> String {
    if in_java_base {
        format!(
            "class {class} cannot be cast to class {target} ({class} and {target} are in module java.base of loader 'bootstrap')"
        )
    } else {
        format!(
            "class {class} cannot be cast to class {target} ({class} is in unnamed module of loader 'app'; {target} is in module java.base of loader 'bootstrap')"
        )
    }
}

/// A `RuntimeException` (`IllegalArgumentException`, `NullPointerException`,
/// `ClassCastException`) thrown while reading credentials: the callers that catch only
/// `IOException` let it through (`DefaultCredentialsProvider`), `GoogleAuthUtils` reports its
/// message.
#[derive(Debug)]
pub(crate) struct JavaRuntimeException {
    /// The Java class (`Throwable.toString()` starts with it).
    pub(crate) class: &'static str,
    /// `getMessage()`: `None` for an exception made without a message (a bare `checkNotNull`).
    pub(crate) message: Option<String>,
}

impl JavaRuntimeException {
    /// `Throwable.toString()`: the class name, followed by ": " and the message when there is
    /// one.
    // Java (JDK): java/lang/Throwable.java Throwable.toString
    pub(crate) fn to_java_string(&self) -> String {
        match &self.message {
            Some(message) => format!("{}: {message}", self.class),
            None => self.class.to_string(),
        }
    }
}

/// The message, as a string concatenation shows `getMessage()`: "null" when there is none.
impl std::fmt::Display for JavaRuntimeException {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message.as_deref().unwrap_or("null"))
    }
}

impl std::error::Error for JavaRuntimeException {}

pub(crate) const CLASS_CAST_EXCEPTION: &str = "java.lang.ClassCastException";
pub(crate) const ILLEGAL_ARGUMENT_EXCEPTION: &str = "java.lang.IllegalArgumentException";
pub(crate) const ILLEGAL_STATE_EXCEPTION: &str = "java.lang.IllegalStateException";
pub(crate) const NULL_POINTER_EXCEPTION: &str = "java.lang.NullPointerException";
pub(crate) const NUMBER_FORMAT_EXCEPTION: &str = "java.lang.NumberFormatException";
pub(crate) const INDEX_OUT_OF_BOUNDS_EXCEPTION: &str = "java.lang.IndexOutOfBoundsException";
pub(crate) const STRING_INDEX_OUT_OF_BOUNDS_EXCEPTION: &str =
    "java.lang.StringIndexOutOfBoundsException";

/// An `io::Error` carrying a [`JavaRuntimeException`] of `class`.
pub(crate) fn runtime_exception(class: &'static str, message: impl Into<String>) -> io::Error {
    io::Error::other(JavaRuntimeException {
        class,
        message: Some(message.into()),
    })
}

/// An `io::Error` carrying a [`JavaRuntimeException`] of `class` made without a message.
pub(crate) fn runtime_exception_without_message(class: &'static str) -> io::Error {
    io::Error::other(JavaRuntimeException {
        class,
        message: None,
    })
}

/// The [`JavaRuntimeException`] `e` carries, if it is one (not an `IOException`).
pub(crate) fn as_runtime_exception(e: &io::Error) -> Option<&JavaRuntimeException> {
    e.get_ref()
        .and_then(|inner| inner.downcast_ref::<JavaRuntimeException>())
}

/// Whether `e` is a [`JavaRuntimeException`] (not an `IOException`).
pub(crate) fn is_runtime_exception(e: &io::Error) -> bool {
    as_runtime_exception(e).is_some()
}

/// What `JsonObjectParser.parseAndClose(stream, UTF_8, GenericJson.class)` throws.
#[derive(Debug, PartialEq)]
pub(crate) enum ParseError {
    /// An `IOException` of the reader (`MalformedJsonException`).
    Io(String),
    /// `IllegalArgumentException` (with the message `JsonParser` gives it).
    IllegalArgument(String),
    /// `NullPointerException` (a `switch` on a null token).
    NullPointer(String),
}

impl ParseError {
    pub(crate) fn into_io_error(self) -> io::Error {
        match self {
            ParseError::Io(message) => crate::common::errors::io_exception(message),
            ParseError::IllegalArgument(message) => {
                runtime_exception(ILLEGAL_ARGUMENT_EXCEPTION, message)
            }
            ParseError::NullPointer(message) => runtime_exception(NULL_POINTER_EXCEPTION, message),
        }
    }
}

/// `new JsonObjectParser(GsonFactory.getDefaultInstance()).parseAndClose(stream, UTF_8,
/// GenericJson.class)`: the object of a credentials file, or what the parser throws. A JSON
/// `null` document is an empty object (`Data.nullOf(GenericJson.class)`); text after the first
/// value is not read.
// Java: com/google/api/client/json/JsonObjectParser.java JsonObjectParser.parseAndClose
pub(crate) fn parse_generic_json(bytes: &[u8]) -> Result<Vec<(String, JavaJson)>, ParseError> {
    // new InputStreamReader(in, UTF_8): malformed input becomes U+FFFD.
    let text = String::from_utf8_lossy(bytes);
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut parser = GsonParser::new(JsonReader::new(units));
    // JsonParser.parse(dataType, close): startParsing(), then parseValue
    parser.start_parsing()?;
    match parser.parse_value(Destination::GenericJson)? {
        JavaJson::Object(entries) => Ok(entries),
        _ => unreachable!("a GenericJson destination gives an object or fails"),
    }
}

// ---------------------------------------------------------------------------------------------
// Gson's JsonReader, legacy-strict.

const PEEKED_NONE: u8 = 0;
const PEEKED_BEGIN_OBJECT: u8 = 1;
const PEEKED_END_OBJECT: u8 = 2;
const PEEKED_BEGIN_ARRAY: u8 = 3;
const PEEKED_END_ARRAY: u8 = 4;
const PEEKED_TRUE: u8 = 5;
const PEEKED_FALSE: u8 = 6;
const PEEKED_NULL: u8 = 7;
const PEEKED_DOUBLE_QUOTED: u8 = 9;
const PEEKED_DOUBLE_QUOTED_NAME: u8 = 13;
const PEEKED_LONG: u8 = 15;
const PEEKED_NUMBER: u8 = 16;
const PEEKED_EOF: u8 = 17;

const NUMBER_CHAR_NONE: u8 = 0;
const NUMBER_CHAR_SIGN: u8 = 1;
const NUMBER_CHAR_DIGIT: u8 = 2;
const NUMBER_CHAR_DECIMAL: u8 = 3;
const NUMBER_CHAR_FRACTION_DIGIT: u8 = 4;
const NUMBER_CHAR_EXP_E: u8 = 5;
const NUMBER_CHAR_EXP_SIGN: u8 = 6;
const NUMBER_CHAR_EXP_DIGIT: u8 = 7;

// JsonScope
const EMPTY_ARRAY: u8 = 1;
const NONEMPTY_ARRAY: u8 = 2;
const EMPTY_OBJECT: u8 = 3;
const DANGLING_NAME: u8 = 4;
const NONEMPTY_OBJECT: u8 = 5;
const EMPTY_DOCUMENT: u8 = 6;
const NONEMPTY_DOCUMENT: u8 = 7;

const BUFFER_SIZE: usize = 1024;
const MIN_INCOMPLETE_INTEGER: i64 = i64::MIN / 10;

/// `TroubleshootingGuide.createUrl("malformed-json")`.
const MALFORMED_JSON_URL: &str =
    "https://github.com/google/gson/blob/main/Troubleshooting.md#malformed-json";

/// `JsonToken` of Gson.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GsonToken {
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

/// What a reader call throws.
#[derive(Debug)]
enum ReaderError {
    /// `MalformedJsonException` (an `IOException`).
    Malformed(String),
    /// `EOFException` (an `IOException`).
    Eof(String),
}

impl From<ReaderError> for ParseError {
    fn from(e: ReaderError) -> ParseError {
        match e {
            ReaderError::Malformed(m) | ReaderError::Eof(m) => ParseError::Io(m),
        }
    }
}

/// `JsonReader` over the decoded file (`InputStreamReader`, which hands out what is asked for
/// as long as there is input).
struct JsonReader {
    input: Vec<u16>,
    input_pos: usize,
    buffer: [u16; BUFFER_SIZE],
    pos: usize,
    limit: usize,
    line_number: i64,
    line_start: i64,
    peeked: u8,
    peeked_long: i64,
    peeked_number_length: usize,
    stack: Vec<u8>,
    path_names: Vec<Option<String>>,
    path_indices: Vec<i64>,
}

fn is_char(c: u16, ch: char) -> bool {
    c == ch as u16
}

impl JsonReader {
    fn new(input: Vec<u16>) -> JsonReader {
        JsonReader {
            input,
            input_pos: 0,
            buffer: [0; BUFFER_SIZE],
            pos: 0,
            limit: 0,
            line_number: 0,
            line_start: 0,
            peeked: PEEKED_NONE,
            peeked_long: 0,
            peeked_number_length: 0,
            stack: vec![EMPTY_DOCUMENT],
            path_names: vec![None],
            path_indices: vec![0],
        }
    }

    fn top(&self) -> u8 {
        *self.stack.last().expect("the document scope")
    }

    fn set_top(&mut self, scope: u8) {
        *self.stack.last_mut().expect("the document scope") = scope;
    }

    fn push(&mut self, scope: u8) {
        self.stack.push(scope);
        self.path_names.push(None);
        self.path_indices.push(0);
    }

    fn pop(&mut self) {
        self.stack.pop();
        self.path_names.pop();
        self.path_indices.pop();
    }

    fn begin_array(&mut self) -> Result<(), ReaderError> {
        let p = if self.peeked == PEEKED_NONE {
            self.do_peek()?
        } else {
            self.peeked
        };
        assert_eq!(
            p, PEEKED_BEGIN_ARRAY,
            "GsonParser calls beginArray after peek"
        );
        self.push(EMPTY_ARRAY);
        self.peeked = PEEKED_NONE;
        Ok(())
    }

    fn end_array(&mut self) -> Result<(), ReaderError> {
        let p = if self.peeked == PEEKED_NONE {
            self.do_peek()?
        } else {
            self.peeked
        };
        assert_eq!(p, PEEKED_END_ARRAY, "GsonParser calls endArray after peek");
        self.pop();
        *self.path_indices.last_mut().expect("a scope") += 1;
        self.peeked = PEEKED_NONE;
        Ok(())
    }

    fn begin_object(&mut self) -> Result<(), ReaderError> {
        let p = if self.peeked == PEEKED_NONE {
            self.do_peek()?
        } else {
            self.peeked
        };
        assert_eq!(
            p, PEEKED_BEGIN_OBJECT,
            "GsonParser calls beginObject after peek"
        );
        self.push(EMPTY_OBJECT);
        self.peeked = PEEKED_NONE;
        Ok(())
    }

    fn end_object(&mut self) -> Result<(), ReaderError> {
        let p = if self.peeked == PEEKED_NONE {
            self.do_peek()?
        } else {
            self.peeked
        };
        assert_eq!(
            p, PEEKED_END_OBJECT,
            "GsonParser calls endObject after peek"
        );
        self.pop();
        *self.path_indices.last_mut().expect("a scope") += 1;
        self.peeked = PEEKED_NONE;
        Ok(())
    }

    // Java: com/google/gson/stream/JsonReader.java JsonReader.peek
    fn peek(&mut self) -> Result<GsonToken, ReaderError> {
        let p = if self.peeked == PEEKED_NONE {
            self.do_peek()?
        } else {
            self.peeked
        };
        Ok(match p {
            PEEKED_BEGIN_OBJECT => GsonToken::BeginObject,
            PEEKED_END_OBJECT => GsonToken::EndObject,
            PEEKED_BEGIN_ARRAY => GsonToken::BeginArray,
            PEEKED_END_ARRAY => GsonToken::EndArray,
            PEEKED_DOUBLE_QUOTED_NAME => GsonToken::Name,
            PEEKED_TRUE | PEEKED_FALSE => GsonToken::Boolean,
            PEEKED_NULL => GsonToken::Null,
            PEEKED_DOUBLE_QUOTED => GsonToken::String,
            PEEKED_LONG | PEEKED_NUMBER => GsonToken::Number,
            PEEKED_EOF => GsonToken::EndDocument,
            _ => unreachable!("AssertionError"),
        })
    }

    // Java: com/google/gson/stream/JsonReader.java JsonReader.doPeek
    fn do_peek(&mut self) -> Result<u8, ReaderError> {
        let peek_stack = self.top();
        if peek_stack == EMPTY_ARRAY {
            self.set_top(NONEMPTY_ARRAY);
        } else if peek_stack == NONEMPTY_ARRAY {
            let c = self.next_non_whitespace(true)?;
            if c == ']' as i32 {
                self.peeked = PEEKED_END_ARRAY;
                return Ok(self.peeked);
            } else if c == ';' as i32 {
                return Err(self.check_lenient());
            } else if c != ',' as i32 {
                return Err(self.syntax_error("Unterminated array"));
            }
        } else if peek_stack == EMPTY_OBJECT || peek_stack == NONEMPTY_OBJECT {
            self.set_top(DANGLING_NAME);
            if peek_stack == NONEMPTY_OBJECT {
                let c = self.next_non_whitespace(true)?;
                if c == '}' as i32 {
                    self.peeked = PEEKED_END_OBJECT;
                    return Ok(self.peeked);
                } else if c == ';' as i32 {
                    return Err(self.check_lenient());
                } else if c != ',' as i32 {
                    return Err(self.syntax_error("Unterminated object"));
                }
            }
            let c = self.next_non_whitespace(true)?;
            if c == '"' as i32 {
                self.peeked = PEEKED_DOUBLE_QUOTED_NAME;
                return Ok(self.peeked);
            } else if c == '\'' as i32 {
                return Err(self.check_lenient());
            } else if c == '}' as i32 {
                if peek_stack != NONEMPTY_OBJECT {
                    self.peeked = PEEKED_END_OBJECT;
                    return Ok(self.peeked);
                }
                return Err(self.syntax_error("Expected name"));
            } else {
                // checkLenient() comes first: an unquoted name is never read in strict mode.
                return Err(self.check_lenient());
            }
        } else if peek_stack == DANGLING_NAME {
            self.set_top(NONEMPTY_OBJECT);
            let c = self.next_non_whitespace(true)?;
            if c == '=' as i32 {
                return Err(self.check_lenient());
            } else if c != ':' as i32 {
                return Err(self.syntax_error("Expected ':'"));
            }
        } else if peek_stack == EMPTY_DOCUMENT {
            // consumeNonExecutePrefix() is for the lenient mode only.
            self.set_top(NONEMPTY_DOCUMENT);
        } else if peek_stack == NONEMPTY_DOCUMENT {
            let c = self.next_non_whitespace(false)?;
            if c == -1 {
                self.peeked = PEEKED_EOF;
                return Ok(self.peeked);
            }
            return Err(self.check_lenient());
        }
        let c = self.next_non_whitespace(true)?;
        let ch = c as u16;
        if is_char(ch, ']') && peek_stack == EMPTY_ARRAY {
            self.peeked = PEEKED_END_ARRAY;
            return Ok(self.peeked);
        }
        if is_char(ch, ']') || is_char(ch, ';') || is_char(ch, ',') {
            if peek_stack == EMPTY_ARRAY || peek_stack == NONEMPTY_ARRAY {
                return Err(self.check_lenient());
            }
            return Err(self.syntax_error("Unexpected value"));
        }
        if is_char(ch, '\'') {
            return Err(self.check_lenient());
        }
        if is_char(ch, '"') {
            self.peeked = PEEKED_DOUBLE_QUOTED;
            return Ok(self.peeked);
        }
        if is_char(ch, '[') {
            self.peeked = PEEKED_BEGIN_ARRAY;
            return Ok(self.peeked);
        }
        if is_char(ch, '{') {
            self.peeked = PEEKED_BEGIN_OBJECT;
            return Ok(self.peeked);
        }
        self.pos -= 1; // Don't consume the first character in a literal value.
        let result = self.peek_keyword()?;
        if result != PEEKED_NONE {
            return Ok(result);
        }
        let result = self.peek_number()?;
        if result != PEEKED_NONE {
            return Ok(result);
        }
        if !self.is_literal(self.buffer[self.pos])? {
            return Err(self.syntax_error("Expected value"));
        }
        Err(self.check_lenient())
    }

    // Java: com/google/gson/stream/JsonReader.java JsonReader.peekKeyword
    fn peek_keyword(&mut self) -> Result<u8, ReaderError> {
        let c = self.buffer[self.pos];
        let (keyword, keyword_upper, peeking) = if is_char(c, 't') || is_char(c, 'T') {
            ("true", "TRUE", PEEKED_TRUE)
        } else if is_char(c, 'f') || is_char(c, 'F') {
            ("false", "FALSE", PEEKED_FALSE)
        } else if is_char(c, 'n') || is_char(c, 'N') {
            ("null", "NULL", PEEKED_NULL)
        } else {
            return Ok(PEEKED_NONE);
        };
        // allowsUpperCased: strictness != STRICT
        let length = keyword.len();
        for i in 0..length {
            if self.pos + i >= self.limit && !self.fill_buffer(i + 1) {
                return Ok(PEEKED_NONE);
            }
            let c = self.buffer[self.pos + i];
            let matched =
                c == keyword.as_bytes()[i] as u16 || c == keyword_upper.as_bytes()[i] as u16;
            if !matched {
                return Ok(PEEKED_NONE);
            }
        }
        if (self.pos + length < self.limit || self.fill_buffer(length + 1))
            && self.is_literal(self.buffer[self.pos + length])?
        {
            return Ok(PEEKED_NONE); // Don't match trues, falsey or nullsoft!
        }
        self.pos += length;
        self.peeked = peeking;
        Ok(peeking)
    }

    // Java: com/google/gson/stream/JsonReader.java JsonReader.peekNumber
    fn peek_number(&mut self) -> Result<u8, ReaderError> {
        let mut p = self.pos;
        let mut l = self.limit;
        let mut value: i64 = 0; // Negative to accommodate Long.MIN_VALUE more easily.
        let mut negative = false;
        let mut fits_in_long = true;
        let mut last = NUMBER_CHAR_NONE;
        let mut i = 0usize;
        loop {
            if p + i == l {
                if i == BUFFER_SIZE {
                    return Ok(PEEKED_NONE);
                }
                if !self.fill_buffer(i + 1) {
                    break;
                }
                p = self.pos;
                l = self.limit;
            }
            let c = self.buffer[p + i];
            if is_char(c, '-') {
                if last == NUMBER_CHAR_NONE {
                    negative = true;
                    last = NUMBER_CHAR_SIGN;
                } else if last == NUMBER_CHAR_EXP_E {
                    last = NUMBER_CHAR_EXP_SIGN;
                } else {
                    return Ok(PEEKED_NONE);
                }
            } else if is_char(c, '+') {
                if last == NUMBER_CHAR_EXP_E {
                    last = NUMBER_CHAR_EXP_SIGN;
                } else {
                    return Ok(PEEKED_NONE);
                }
            } else if is_char(c, 'e') || is_char(c, 'E') {
                if last == NUMBER_CHAR_DIGIT || last == NUMBER_CHAR_FRACTION_DIGIT {
                    last = NUMBER_CHAR_EXP_E;
                } else {
                    return Ok(PEEKED_NONE);
                }
            } else if is_char(c, '.') {
                if last == NUMBER_CHAR_DIGIT {
                    last = NUMBER_CHAR_DECIMAL;
                } else {
                    return Ok(PEEKED_NONE);
                }
            } else if !(b'0' as u16..=b'9' as u16).contains(&c) {
                if !self.is_literal(c)? {
                    break;
                }
                return Ok(PEEKED_NONE);
            } else {
                let digit = i64::from(c - b'0' as u16);
                if last == NUMBER_CHAR_SIGN || last == NUMBER_CHAR_NONE {
                    value = -digit;
                    last = NUMBER_CHAR_DIGIT;
                } else if last == NUMBER_CHAR_DIGIT {
                    if value == 0 {
                        return Ok(PEEKED_NONE); // Leading '0' prefix is not allowed.
                    }
                    let new_value = value.wrapping_mul(10).wrapping_sub(digit);
                    fits_in_long &= value > MIN_INCOMPLETE_INTEGER
                        || (value == MIN_INCOMPLETE_INTEGER && new_value < value);
                    value = new_value;
                } else if last == NUMBER_CHAR_DECIMAL {
                    last = NUMBER_CHAR_FRACTION_DIGIT;
                } else if last == NUMBER_CHAR_EXP_E || last == NUMBER_CHAR_EXP_SIGN {
                    last = NUMBER_CHAR_EXP_DIGIT;
                }
            }
            i += 1;
        }
        if last == NUMBER_CHAR_DIGIT
            && fits_in_long
            && (value != i64::MIN || negative)
            && (value != 0 || !negative)
        {
            self.peeked_long = if negative {
                value
            } else {
                value.wrapping_neg()
            };
            self.pos += i;
            self.peeked = PEEKED_LONG;
            Ok(PEEKED_LONG)
        } else if last == NUMBER_CHAR_DIGIT
            || last == NUMBER_CHAR_FRACTION_DIGIT
            || last == NUMBER_CHAR_EXP_DIGIT
        {
            self.peeked_number_length = i;
            self.peeked = PEEKED_NUMBER;
            Ok(PEEKED_NUMBER)
        } else {
            Ok(PEEKED_NONE)
        }
    }

    /// `isLiteral(c)`: `/ \ ; # =` throw (`checkLenient`), the structural characters and
    /// white space are not literal, anything else is.
    // Java: com/google/gson/stream/JsonReader.java JsonReader.isLiteral
    fn is_literal(&self, c: u16) -> Result<bool, ReaderError> {
        if [b'/', b'\\', b';', b'#', b'=']
            .iter()
            .any(|&b| c == b as u16)
        {
            return Err(self.check_lenient());
        }
        Ok(self.is_literal_no_throw(c))
    }

    /// The second half of `isLiteral(c)`: the structural characters and white space are not
    /// literal.
    fn is_literal_no_throw(&self, c: u16) -> bool {
        !matches!(
            char::from_u32(u32::from(c)),
            Some('{' | '}' | '[' | ']' | ':' | ',' | ' ' | '\t' | '\u{c}' | '\r' | '\n')
        )
    }

    // Java: com/google/gson/stream/JsonReader.java JsonReader.nextName
    fn next_name(&mut self) -> Result<String, ReaderError> {
        let p = if self.peeked == PEEKED_NONE {
            self.do_peek()?
        } else {
            self.peeked
        };
        assert_eq!(
            p, PEEKED_DOUBLE_QUOTED_NAME,
            "GsonParser calls nextName after peek"
        );
        let result = self.next_quoted_value('"')?;
        self.peeked = PEEKED_NONE;
        *self.path_names.last_mut().expect("a scope") = Some(result.clone());
        Ok(result)
    }

    // Java: com/google/gson/stream/JsonReader.java JsonReader.nextString
    fn next_string(&mut self) -> Result<String, ReaderError> {
        let p = if self.peeked == PEEKED_NONE {
            self.do_peek()?
        } else {
            self.peeked
        };
        let result = match p {
            PEEKED_DOUBLE_QUOTED => self.next_quoted_value('"')?,
            PEEKED_LONG => self.peeked_long.to_string(),
            PEEKED_NUMBER => {
                let text = String::from_utf16_lossy(
                    &self.buffer[self.pos..self.pos + self.peeked_number_length],
                );
                self.pos += self.peeked_number_length;
                text
            }
            _ => unreachable!("GsonParser calls nextString after peek"),
        };
        self.peeked = PEEKED_NONE;
        *self.path_indices.last_mut().expect("a scope") += 1;
        Ok(result)
    }

    // Java: com/google/gson/stream/JsonReader.java JsonReader.nextBoolean
    fn next_boolean(&mut self) -> bool {
        let result = self.peeked == PEEKED_TRUE;
        assert!(self.peeked == PEEKED_TRUE || self.peeked == PEEKED_FALSE);
        self.peeked = PEEKED_NONE;
        *self.path_indices.last_mut().expect("a scope") += 1;
        result
    }

    // Java: com/google/gson/stream/JsonReader.java JsonReader.nextNull
    fn next_null(&mut self) {
        assert_eq!(self.peeked, PEEKED_NULL);
        self.peeked = PEEKED_NONE;
        *self.path_indices.last_mut().expect("a scope") += 1;
    }

    // Java: com/google/gson/stream/JsonReader.java JsonReader.nextQuotedValue
    fn next_quoted_value(&mut self, quote: char) -> Result<String, ReaderError> {
        let mut builder: Vec<u16> = Vec::new();
        loop {
            let mut p = self.pos;
            let mut l = self.limit;
            let mut start = p;
            while p < l {
                let c = self.buffer[p];
                p += 1;
                // (unescaped control characters are refused in STRICT mode only)
                if is_char(c, quote) {
                    self.pos = p;
                    builder.extend_from_slice(&self.buffer[start..p - 1]);
                    return Ok(String::from_utf16_lossy(&builder));
                } else if is_char(c, '\\') {
                    self.pos = p;
                    builder.extend_from_slice(&self.buffer[start..p - 1]);
                    let escaped = self.read_escape_character()?;
                    builder.push(escaped);
                    p = self.pos;
                    l = self.limit;
                    start = p;
                } else if is_char(c, '\n') {
                    self.line_number += 1;
                    self.line_start = p as i64;
                }
            }
            builder.extend_from_slice(&self.buffer[start..p]);
            self.pos = p;
            if !self.fill_buffer(1) {
                return Err(self.syntax_error("Unterminated string"));
            }
        }
    }

    // Java: com/google/gson/stream/JsonReader.java JsonReader.fillBuffer
    fn fill_buffer(&mut self, mut minimum: usize) -> bool {
        self.line_start -= self.pos as i64;
        if self.limit != self.pos {
            self.limit -= self.pos;
            self.buffer.copy_within(self.pos..self.pos + self.limit, 0);
        } else {
            self.limit = 0;
        }
        self.pos = 0;
        // in.read(buffer, limit, buffer.length - limit): what is left, up to the free space.
        while self.input_pos < self.input.len() {
            let total = (BUFFER_SIZE - self.limit).min(self.input.len() - self.input_pos);
            self.buffer[self.limit..self.limit + total]
                .copy_from_slice(&self.input[self.input_pos..self.input_pos + total]);
            self.input_pos += total;
            self.limit += total;
            if self.line_number == 0
                && self.line_start == 0
                && self.limit > 0
                && self.buffer[0] == 0xfeff
            {
                self.pos += 1;
                self.line_start += 1;
                minimum += 1;
            }
            if self.limit >= minimum {
                return true;
            }
        }
        false
    }

    /// The next character that is not white space, as an `int` (`-1` at the end of the input
    /// when `throw_on_eof` is false). Comments are lenient (`/` before `/` or `*`, `#`).
    // Java: com/google/gson/stream/JsonReader.java JsonReader.nextNonWhitespace
    fn next_non_whitespace(&mut self, throw_on_eof: bool) -> Result<i32, ReaderError> {
        let mut p = self.pos;
        let mut l = self.limit;
        loop {
            if p == l {
                self.pos = p;
                if !self.fill_buffer(1) {
                    break;
                }
                p = self.pos;
                l = self.limit;
            }
            let c = self.buffer[p];
            p += 1;
            if is_char(c, '\n') {
                self.line_number += 1;
                self.line_start = p as i64;
                continue;
            } else if is_char(c, ' ') || is_char(c, '\r') || is_char(c, '\t') {
                continue;
            }
            if is_char(c, '/') {
                self.pos = p;
                if p == l {
                    self.pos -= 1; // push back '/' so it's still in the buffer when this method returns
                    let chars_loaded = self.fill_buffer(2);
                    self.pos += 1; // consume the '/' again
                    if !chars_loaded {
                        return Ok(i32::from(c));
                    }
                }
                return Err(self.check_lenient());
            } else if is_char(c, '#') {
                self.pos = p;
                return Err(self.check_lenient());
            } else {
                self.pos = p;
                return Ok(i32::from(c));
            }
        }
        if throw_on_eof {
            Err(ReaderError::Eof(format!(
                "End of input{}",
                self.location_string()
            )))
        } else {
            Ok(-1)
        }
    }

    /// `checkLenient()` in legacy-strict mode: always the syntax error.
    // Java: com/google/gson/stream/JsonReader.java JsonReader.checkLenient
    fn check_lenient(&self) -> ReaderError {
        self.syntax_error(
            "Use JsonReader.setStrictness(Strictness.LENIENT) to accept malformed JSON",
        )
    }

    // Java: com/google/gson/stream/JsonReader.java JsonReader.locationString
    fn location_string(&self) -> String {
        let line = self.line_number + 1;
        let column = self.pos as i64 - self.line_start + 1;
        format!(" at line {line} column {column} path {}", self.get_path())
    }

    // Java: com/google/gson/stream/JsonReader.java JsonReader.getPath
    fn get_path(&self) -> String {
        let mut result = String::from("$");
        for (i, scope) in self.stack.iter().enumerate() {
            match *scope {
                EMPTY_ARRAY | NONEMPTY_ARRAY => {
                    result.push_str(&format!("[{}]", self.path_indices[i]));
                }
                EMPTY_OBJECT | DANGLING_NAME | NONEMPTY_OBJECT => {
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

    // Java: com/google/gson/stream/JsonReader.java JsonReader.readEscapeCharacter
    fn read_escape_character(&mut self) -> Result<u16, ReaderError> {
        if self.pos == self.limit && !self.fill_buffer(1) {
            return Err(self.syntax_error("Unterminated escape sequence"));
        }
        let escaped = self.buffer[self.pos];
        self.pos += 1;
        match char::from_u32(u32::from(escaped)) {
            Some('u') => {
                if self.pos + 4 > self.limit && !self.fill_buffer(4) {
                    return Err(self.syntax_error("Unterminated escape sequence"));
                }
                let mut result: u16 = 0;
                for i in self.pos..self.pos + 4 {
                    let c = self.buffer[i];
                    result = result.wrapping_shl(4);
                    let digit = match char::from_u32(u32::from(c)) {
                        Some(d @ '0'..='9') => d as u16 - '0' as u16,
                        Some(d @ 'a'..='f') => d as u16 - 'a' as u16 + 10,
                        Some(d @ 'A'..='F') => d as u16 - 'A' as u16 + 10,
                        _ => {
                            let text =
                                String::from_utf16_lossy(&self.buffer[self.pos..self.pos + 4]);
                            return Err(
                                self.syntax_error(&format!("Malformed Unicode escape \\u{text}"))
                            );
                        }
                    };
                    result = result.wrapping_add(digit);
                }
                self.pos += 4;
                Ok(result)
            }
            Some('t') => Ok('\t' as u16),
            Some('b') => Ok(0x08),
            Some('n') => Ok('\n' as u16),
            Some('r') => Ok('\r' as u16),
            Some('f') => Ok(0x0c),
            Some('\n') => {
                self.line_number += 1;
                self.line_start = self.pos as i64;
                Ok(escaped)
            }
            Some('\'' | '"' | '\\' | '/') => Ok(escaped),
            _ => Err(self.syntax_error("Invalid escape sequence")),
        }
    }

    /// `syntaxError(message)`: the message, the location and the troubleshooting link.
    // Java: com/google/gson/stream/JsonReader.java JsonReader.syntaxError
    fn syntax_error(&self, message: &str) -> ReaderError {
        ReaderError::Malformed(format!(
            "{message}{}\nSee {MALFORMED_JSON_URL}",
            self.location_string()
        ))
    }
}

// ---------------------------------------------------------------------------------------------
// GsonParser and JsonParser.

/// google-http-client's `JsonToken`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token {
    StartArray,
    EndArray,
    StartObject,
    EndObject,
    FieldName,
    ValueString,
    ValueNumberInt,
    ValueNumberFloat,
    ValueTrue,
    ValueFalse,
    ValueNull,
}

impl Token {
    /// `JsonToken.toString()` (the constant's name).
    fn name(self) -> &'static str {
        match self {
            Token::StartArray => "START_ARRAY",
            Token::EndArray => "END_ARRAY",
            Token::StartObject => "START_OBJECT",
            Token::EndObject => "END_OBJECT",
            Token::FieldName => "FIELD_NAME",
            Token::ValueString => "VALUE_STRING",
            Token::ValueNumberInt => "VALUE_NUMBER_INT",
            Token::ValueNumberFloat => "VALUE_NUMBER_FLOAT",
            Token::ValueTrue => "VALUE_TRUE",
            Token::ValueFalse => "VALUE_FALSE",
            Token::ValueNull => "VALUE_NULL",
        }
    }
}

/// The class `parseValue` is asked for: the `GenericJson` of the file, or no type (the values
/// of its keys).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    GenericJson,
    Any,
}

/// The message of the NullPointerException of `switch (token)` on a null token (JDK 25's
/// helpful message; the library is compiled with its local variable names).
const NULL_TOKEN_MESSAGE: &str =
    "Cannot invoke \"com.google.api.client.json.JsonToken.ordinal()\" because \"token\" is null";

// Java: com/google/api/client/json/gson/GsonParser.java GsonParser
struct GsonParser {
    reader: JsonReader,
    current_name_stack: Vec<Option<String>>,
    current_token: Option<Token>,
    current_text: Option<String>,
}

impl GsonParser {
    fn new(reader: JsonReader) -> GsonParser {
        GsonParser {
            reader,
            current_name_stack: Vec::new(),
            current_token: None,
            current_text: None,
        }
    }

    // Java: com/google/api/client/json/gson/GsonParser.java GsonParser.getCurrentName
    fn current_name(&self) -> Option<&str> {
        self.current_name_stack.last().and_then(|n| n.as_deref())
    }

    // Java: com/google/api/client/json/gson/GsonParser.java GsonParser.nextToken
    fn next_token(&mut self) -> Result<Option<Token>, ParseError> {
        match self.current_token {
            Some(Token::StartArray) => {
                self.reader.begin_array()?;
                self.current_name_stack.push(None);
            }
            Some(Token::StartObject) => {
                self.reader.begin_object()?;
                self.current_name_stack.push(None);
            }
            _ => {}
        }
        // work around bug in GSON parser that it throws an EOFException for an empty document
        let peek = match self.reader.peek() {
            Ok(peek) => peek,
            Err(ReaderError::Eof(_)) => GsonToken::EndDocument,
            Err(e) => return Err(e.into()),
        };
        let (text, token) = match peek {
            GsonToken::BeginArray => (Some("[".to_string()), Some(Token::StartArray)),
            GsonToken::EndArray => {
                self.current_name_stack.pop();
                self.reader.end_array()?;
                (Some("]".to_string()), Some(Token::EndArray))
            }
            GsonToken::BeginObject => (Some("{".to_string()), Some(Token::StartObject)),
            GsonToken::EndObject => {
                self.current_name_stack.pop();
                self.reader.end_object()?;
                (Some("}".to_string()), Some(Token::EndObject))
            }
            GsonToken::Boolean => {
                if self.reader.next_boolean() {
                    (Some("true".to_string()), Some(Token::ValueTrue))
                } else {
                    (Some("false".to_string()), Some(Token::ValueFalse))
                }
            }
            GsonToken::Null => {
                self.reader.next_null();
                (Some("null".to_string()), Some(Token::ValueNull))
            }
            GsonToken::String => (Some(self.reader.next_string()?), Some(Token::ValueString)),
            GsonToken::Number => {
                let text = self.reader.next_string()?;
                let token = if text.contains('.') {
                    Token::ValueNumberFloat
                } else {
                    Token::ValueNumberInt
                };
                (Some(text), Some(token))
            }
            GsonToken::Name => {
                let name = self.reader.next_name()?;
                if let Some(top) = self.current_name_stack.last_mut() {
                    *top = Some(name.clone());
                }
                (Some(name), Some(Token::FieldName))
            }
            GsonToken::EndDocument => (None, None),
        };
        self.current_text = text;
        self.current_token = token;
        Ok(token)
    }

    /// `startParsing()`: the first token, or "no JSON input found".
    // Java: com/google/api/client/json/JsonParser.java JsonParser.startParsing
    fn start_parsing(&mut self) -> Result<Token, ParseError> {
        let current = match self.current_token {
            Some(token) => Some(token),
            None => self.next_token()?,
        };
        current.ok_or_else(|| ParseError::IllegalArgument("no JSON input found".to_string()))
    }

    // Java: com/google/api/client/json/JsonParser.java JsonParser.startParsingObjectOrArray
    fn start_parsing_object_or_array(&mut self) -> Result<Option<Token>, ParseError> {
        let current = self.start_parsing()?;
        match current {
            Token::StartObject => {
                let next = self.next_token()?;
                if next != Some(Token::FieldName) && next != Some(Token::EndObject) {
                    // Preconditions.checkArgument(..., currentToken): String.valueOf(token)
                    return Err(ParseError::IllegalArgument(
                        next.map_or("null", Token::name).to_string(),
                    ));
                }
                Ok(next)
            }
            Token::StartArray => self.next_token(),
            other => Ok(Some(other)),
        }
    }

    /// `parse(context, destination)` / `parseMap`: the fields of an object, the parser on
    /// its start or its first name.
    // Java: com/google/api/client/json/JsonParser.java JsonParser.parse
    // Java: com/google/api/client/json/JsonParser.java JsonParser.parseMap
    fn parse_object(&mut self) -> Result<Vec<(String, JavaJson)>, ParseError> {
        let mut entries: Vec<(String, JavaJson)> = Vec::new();
        let mut current = self.start_parsing_object_or_array()?;
        while current == Some(Token::FieldName) {
            let key = self.current_text.clone().unwrap_or_default();
            self.next_token()?;
            let value = self.parse_value(Destination::Any)?;
            // GenericData.set / Map.put: a key seen before keeps its place.
            match entries.iter_mut().find(|(k, _)| *k == key) {
                Some(entry) => entry.1 = value,
                None => entries.push((key, value)),
            }
            current = self.next_token()?;
        }
        Ok(entries)
    }

    // Java: com/google/api/client/json/JsonParser.java JsonParser.parseArray
    fn parse_array(&mut self) -> Result<Vec<JavaJson>, ParseError> {
        let mut items = Vec::new();
        let mut current = self.start_parsing_object_or_array()?;
        while current != Some(Token::EndArray) {
            items.push(self.parse_value(Destination::Any)?);
            current = self.next_token()?;
        }
        Ok(items)
    }

    /// `parseValue(null, valueType, ...)`: the value at the current token. An
    /// `IllegalArgumentException` from inside is rethrown with the current key as its message
    /// ("key <name>", or empty at the top).
    // Java: com/google/api/client/json/JsonParser.java JsonParser.parseValue
    fn parse_value(&mut self, destination: Destination) -> Result<JavaJson, ParseError> {
        let generic_json = destination == Destination::GenericJson;
        let result = match self.current_token {
            None => return Err(ParseError::NullPointer(NULL_TOKEN_MESSAGE.to_string())),
            Some(Token::StartArray | Token::EndArray) => {
                if generic_json {
                    Err(ParseError::IllegalArgument(
                        "expected collection or array type but got class com.google.api.client.json.GenericJson".to_string(),
                    ))
                } else {
                    self.parse_array().map(JavaJson::Array)
                }
            }
            Some(Token::FieldName | Token::StartObject | Token::EndObject) => {
                self.parse_object().map(JavaJson::Object)
            }
            Some(Token::ValueTrue | Token::ValueFalse) => {
                if generic_json {
                    Err(ParseError::IllegalArgument(
                        "expected type Boolean or boolean but got class com.google.api.client.json.GenericJson".to_string(),
                    ))
                } else {
                    Ok(JavaJson::Boolean(
                        self.current_token == Some(Token::ValueTrue),
                    ))
                }
            }
            Some(Token::ValueNumberInt | Token::ValueNumberFloat) => {
                if generic_json {
                    Err(ParseError::IllegalArgument(
                        "expected numeric type but got class com.google.api.client.json.GenericJson".to_string(),
                    ))
                } else {
                    let text = self.current_text.clone().unwrap_or_default();
                    // getDecimalValue(): new BigDecimal(text)
                    match big_decimal_error(&text) {
                        Some(message) => Err(ParseError::IllegalArgument(message)),
                        None => Ok(JavaJson::Number(text)),
                    }
                }
            }
            Some(Token::ValueString) => {
                if generic_json {
                    // Data.parsePrimitiveValue(GenericJson.class, text)
                    Err(ParseError::IllegalArgument(
                        "expected primitive class, but got: class com.google.api.client.json.GenericJson".to_string(),
                    ))
                } else {
                    Ok(JavaJson::String(
                        self.current_text.clone().unwrap_or_default(),
                    ))
                }
            }
            Some(Token::ValueNull) => {
                if generic_json {
                    // Data.nullOf(GenericJson.class): an empty GenericJson
                    Ok(JavaJson::Object(Vec::new()))
                } else {
                    Ok(JavaJson::Null)
                }
            }
        };
        match result {
            Err(ParseError::IllegalArgument(_)) => {
                let context = match self.current_name() {
                    Some(name) => format!("key {name}"),
                    None => String::new(),
                };
                Err(ParseError::IllegalArgument(context))
            }
            other => other,
        }
    }
}

/// The `NumberFormatException` of `new BigDecimal(text)` for a number Gson accepted (digits,
/// fraction, exponent): only a scale outside `int` (or an exponent of more than ten significant
/// digits) fails.
// Java: java/math/BigDecimal.java BigDecimal.<init>(char[], int, int, MathContext)
fn big_decimal_error(text: &str) -> Option<String> {
    let (mantissa, exponent) = match text.find(['e', 'E']) {
        Some(i) => (&text[..i], Some(&text[i + 1..])),
        None => (text, None),
    };
    let fraction_digits = mantissa.find('.').map_or(0, |i| mantissa.len() - i - 1) as i64;
    let exponent: i64 = match exponent {
        None => 0,
        Some(e) => {
            let (negative, digits) = match e.as_bytes().first() {
                Some(b'-') => (true, &e[1..]),
                Some(b'+') => (false, &e[1..]),
                _ => (false, e),
            };
            let significant = digits.trim_start_matches('0');
            if significant.len() > 10 {
                return Some("Too many nonzero exponent digits.".to_string());
            }
            let value: i64 = significant.parse().unwrap_or(0);
            if negative { -value } else { value }
        }
    };
    let scale = fraction_digits - exponent;
    if scale < i64::from(i32::MIN) || scale > i64::from(i32::MAX) {
        return Some("Scale out of range.".to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEE: &str =
        "\nSee https://github.com/google/gson/blob/main/Troubleshooting.md#malformed-json";

    fn outcome(bytes: &[u8]) -> Result<Vec<(String, JavaJson)>, ParseError> {
        parse_generic_json(bytes)
    }

    fn io(message: &str) -> Result<Vec<(String, JavaJson)>, ParseError> {
        Err(ParseError::Io(format!("{message}{SEE}")))
    }

    fn iae(message: &str) -> Result<Vec<(String, JavaJson)>, ParseError> {
        Err(ParseError::IllegalArgument(message.to_string()))
    }

    fn object(entries: &[(&str, JavaJson)]) -> Result<Vec<(String, JavaJson)>, ParseError> {
        Ok(entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect())
    }

    fn s(text: &str) -> JavaJson {
        JavaJson::String(text.to_string())
    }

    /// The rows of `scripts/remote/gauth-badkey-probe` whose text comes from the parser, with
    /// the oracle's messages (`~/.cache/blaze/work/remote-9/badkey-oracle.txt`); the rows the
    /// parser accepts give the object the credentials code then reads.
    #[test]
    fn the_oracles_bad_key_files() {
        assert_eq!(outcome(b"[1]"), iae(""));
        assert_eq!(outcome(b"1"), iae(""));
        assert_eq!(outcome(b"\"x\""), iae(""));
        assert_eq!(outcome(b"null"), object(&[]));
        assert_eq!(outcome(b"true"), iae(""));
        assert_eq!(outcome(b"[]"), iae(""));
        assert_eq!(outcome(b""), iae("no JSON input found"));
        assert_eq!(outcome(b"{"), iae(""));
        assert_eq!(
            outcome(b"nonsense"),
            io(
                "Use JsonReader.setStrictness(Strictness.LENIENT) to accept malformed JSON at line 1 column 1 path $"
            )
        );
        assert_eq!(
            outcome(br#"{"type":"service_account",}"#),
            io("Expected name at line 1 column 28 path $.type")
        );
        assert_eq!(
            outcome(b"{type: 1}"),
            io(
                "Use JsonReader.setStrictness(Strictness.LENIENT) to accept malformed JSON at line 1 column 3 path $."
            )
        );
        assert_eq!(
            outcome(br#"{"type":"x"#),
            io("Unterminated string at line 1 column 11 path $.type")
        );
        assert_eq!(
            outcome(br#"{"type":"\q"}"#),
            io("Invalid escape sequence at line 1 column 12 path $.type")
        );
        assert_eq!(outcome(b"{} {}"), object(&[]));
        assert_eq!(
            outcome(b"// c\n{}"),
            io(
                "Use JsonReader.setStrictness(Strictness.LENIENT) to accept malformed JSON at line 1 column 2 path $"
            )
        );
        assert_eq!(
            outcome(b"{'type':'x'}"),
            io(
                "Use JsonReader.setStrictness(Strictness.LENIENT) to accept malformed JSON at line 1 column 3 path $."
            )
        );
        assert_eq!(
            outcome(br#"{"a":1}"#),
            object(&[("a", JavaJson::Number("1".to_string()))])
        );
        assert_eq!(
            outcome(br#"{"type":1}"#),
            object(&[("type", JavaJson::Number("1".to_string()))])
        );
        assert_eq!(outcome(br#"{"type":"x"}"#), object(&[("type", s("x"))]));
        assert_eq!(
            outcome(br#"{"type":"#),
            Err(ParseError::NullPointer(NULL_TOKEN_MESSAGE.to_string()))
        );
        assert_eq!(
            outcome(br#"{"a":["#),
            Err(ParseError::NullPointer(NULL_TOKEN_MESSAGE.to_string()))
        );
        assert_eq!(outcome(br#"{"type":"x""#), object(&[("type", s("x"))]));
        assert_eq!(
            outcome(br#"{"type":true}"#),
            object(&[("type", JavaJson::Boolean(true))])
        );
        assert_eq!(
            outcome(br#"{"type":[]}"#),
            object(&[("type", JavaJson::Array(Vec::new()))])
        );
        assert_eq!(
            outcome(br#"{"type":{}}"#),
            object(&[("type", JavaJson::Object(Vec::new()))])
        );
        assert_eq!(
            outcome(br#"{"type":null}"#),
            object(&[("type", JavaJson::Null)])
        );
        assert_eq!(
            outcome(br#"{"type":NULL}"#),
            object(&[("type", JavaJson::Null)])
        );
        assert_eq!(outcome(br#"{"a":1e9999999999}"#), iae("key a"));
        assert_eq!(
            outcome(br#"{"type":"\uZZZZ"}"#),
            io("Malformed Unicode escape \\uZZZZ at line 1 column 12 path $.type")
        );
        assert_eq!(
            outcome(br#"{"type":"\u00"#),
            io("Unterminated escape sequence at line 1 column 12 path $.type")
        );
        assert_eq!(
            outcome(br#"{"a":01}"#),
            io(
                "Use JsonReader.setStrictness(Strictness.LENIENT) to accept malformed JSON at line 1 column 6 path $.a"
            )
        );
        assert_eq!(
            outcome(b"\xef\xbb\xbf{\"type\":\"x\"}"),
            object(&[("type", s("x"))])
        );
        assert_eq!(
            outcome(b"{\n  \"type\": \"x\",\n}"),
            io("Expected name at line 3 column 2 path $.type")
        );
        assert_eq!(
            outcome(b"{\"type\":\"a\tb\"}"),
            object(&[("type", s("a\tb"))])
        );
        assert_eq!(
            outcome(b"{\"type\":\"\xff\"}"),
            object(&[("type", s("\u{fffd}"))])
        );
        assert_eq!(outcome(br#"{"a":{"#), iae(""));
        assert_eq!(
            outcome(br#"{"a":1;"b":2}"#),
            io(
                "Use JsonReader.setStrictness(Strictness.LENIENT) to accept malformed JSON at line 1 column 6 path $.a"
            )
        );
    }

    /// Not in the oracle rows: a nested value, a repeated key, escapes and numbers.
    #[test]
    fn values_as_the_parser_stores_them() {
        assert_eq!(
            outcome(br#"{"a":{"b":[1,2.5,-0,"A\n"]},"a":false,"c":12345678901234567890}"#),
            object(&[
                ("a", JavaJson::Boolean(false)),
                ("c", JavaJson::Number("12345678901234567890".to_string())),
            ])
        );
        assert_eq!(
            outcome(br#"{"a":{"b":[1,2.5,-0,"A\n"]}}"#),
            object(&[(
                "a",
                JavaJson::Object(vec![(
                    "b".to_string(),
                    JavaJson::Array(vec![
                        JavaJson::Number("1".to_string()),
                        JavaJson::Number("2.5".to_string()),
                        JavaJson::Number("-0".to_string()),
                        s("A\n"),
                    ])
                )])
            )])
        );
        // An error inside a nested object names the innermost key.
        assert_eq!(outcome(br#"{"a":{"b":1e9999999999}}"#), iae("key b"));
    }

    #[test]
    fn class_cast_messages_name_the_parsers_classes() {
        assert_eq!(
            class_cast_message(&serde_json::json!(1), "java.lang.String"),
            "class java.math.BigDecimal cannot be cast to class java.lang.String (java.math.BigDecimal and java.lang.String are in module java.base of loader 'bootstrap')"
        );
        assert_eq!(
            class_cast_message(&serde_json::json!({}), "java.lang.String"),
            "class com.google.api.client.util.ArrayMap cannot be cast to class java.lang.String (com.google.api.client.util.ArrayMap is in unnamed module of loader 'app'; java.lang.String is in module java.base of loader 'bootstrap')"
        );
        assert_eq!(
            class_cast_message(&serde_json::Value::Null, "java.lang.String"),
            "class java.lang.Object cannot be cast to class java.lang.String (java.lang.Object and java.lang.String are in module java.base of loader 'bootstrap')"
        );
    }
}

#[cfg(test)]
mod message_tests {
    use super::*;

    /// Not in the Java tests: an exception made without a message prints as its class alone
    /// (`Throwable.toString()`), and as "null" where its message is concatenated.
    #[test]
    fn blaze_only_runtime_exception_without_message_prints_its_class_alone() {
        let e = runtime_exception_without_message(NULL_POINTER_EXCEPTION);
        let runtime = as_runtime_exception(&e).unwrap();
        assert_eq!(runtime.message, None);
        assert_eq!(runtime.to_java_string(), "java.lang.NullPointerException");
        assert_eq!(e.to_string(), "null");
        let e = runtime_exception(NULL_POINTER_EXCEPTION, "m");
        assert_eq!(
            as_runtime_exception(&e).unwrap().to_java_string(),
            "java.lang.NullPointerException: m"
        );
        assert_eq!(e.to_string(), "m");
    }
}
